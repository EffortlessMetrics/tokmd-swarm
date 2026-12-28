//! Offline provenance checks. No release-status subprocess receives simulated GitHub evidence.

use super::{Manifest, ReleaseState, check_artifact, check_digest, check_run, preflight_archive};
use crate::{cli::ReleasePreflightArgs, tasks::release_preflight};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{Cursor, Write},
};
use zip::{ZipWriter, write::SimpleFileOptions};

const REPO: &str = "EffortlessMetrics/tokmd-swarm";
const REPO_ID: u64 = 1243934419;
const VERSION: &str = "1.15.0";
const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const BASE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const WORKFLOW_HEAD: &str = "dddddddddddddddddddddddddddddddddddddddd";
const REQUIRED: &[&str] = &[
    "identity_check",
    "affected_plan",
    "proof_plan",
    "fmt_check",
    "gate_check",
    "version_consistency",
    "publish_surface",
    "doc_artifacts",
    "docs_check",
    "proof_policy",
    "no_panic",
    "workspace_tests",
    "clippy",
    "cargo_deny",
    "publish_dry_run",
    "browser_tests",
    "browser_wasm_archive",
];
// Independent SHA-256 known-answer vector for the three bytes "abc".
const DIGEST: &str = "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn manifest() -> Result<Manifest> {
    Ok(serde_json::from_value(json!({
        "repository": REPO, "source_sha": SHA, "affected_base_sha": BASE, "tag": "v1.15.0",
        "release_kind": "stable", "run_id": 1001, "run_attempt": 2, "job_id": 2002,
        "artifact_id": 3003, "artifact_digest": DIGEST,
    }))?)
}

#[test]
fn manifest_binds_the_producers_explicit_release_kind_to_the_tag() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("expectations.json");
    let mut coordinates = json!({
        "repository": REPO, "source_sha": SHA, "affected_base_sha": BASE, "tag": "v1.15.0",
        "release_kind": "rc", "run_id": 1001, "run_attempt": 2, "job_id": 2002,
        "artifact_id": 3003, "artifact_digest": DIGEST,
    });
    fs::write(&path, serde_json::to_vec(&coordinates)?)?;
    ensure!(Manifest::read(&path, "v1.15.0", SHA, VERSION).is_err());
    *coordinates.get_mut("tag").context("fixture tag")? = json!("v1.15.0-rc.1");
    fs::write(&path, serde_json::to_vec(&coordinates)?)?;
    ensure!(Manifest::read(&path, "v1.15.0-rc.1", SHA, "1.15.0-rc.1")?.release_kind == "rc");
    *coordinates
        .get_mut("release_kind")
        .context("fixture kind")? = json!("stable");
    fs::write(&path, serde_json::to_vec(&coordinates)?)?;
    ensure!(Manifest::read(&path, "v1.15.0-rc.1", SHA, "1.15.0-rc.1").is_err());
    *coordinates.get_mut("tag").context("fixture tag")? = json!("v1.15.0");
    *coordinates
        .get_mut("release_kind")
        .context("fixture kind")? = json!("unknown");
    fs::write(&path, serde_json::to_vec(&coordinates)?)?;
    ensure!(Manifest::read(&path, "v1.15.0", SHA, VERSION).is_err());
    Ok(())
}

#[test]
fn exact_attempt_and_artifact_repository_are_checked_independently() -> Result<()> {
    let manifest = manifest()?;
    let repo = json!({"id": REPO_ID, "full_name": REPO});
    let mut run = json!({
        "id": 1001, "run_attempt": 2, "repository": repo, "head_repository": repo,
        "path": ".github/workflows/release-preflight.yml", "event": "workflow_dispatch",
        "status": "completed", "conclusion": "success", "head_sha": WORKFLOW_HEAD,
        "display_title": format!("Release preflight {SHA} (stable)")
    });
    check_run(&run, &manifest)?;
    let binding = super::Binding::ProtectedMain;
    ensure!(binding.check_producer(&run, &manifest).is_err());
    let mut exact = run.clone();
    *exact.get_mut("head_sha").context("workflow head")? = json!(SHA);
    exact
        .as_object_mut()
        .context("workflow")?
        .insert("head_branch".into(), json!("main"));
    binding.check_producer(&exact, &manifest)?;
    *exact.get_mut("head_branch").context("workflow branch")? = json!("other");
    ensure!(binding.check_producer(&exact, &manifest).is_err());
    let mut queued = run.clone();
    *queued.get_mut("status").context("fixture run status")? = json!("queued");
    check_run(&queued, &manifest)?;
    ensure!(super::pending_fact(&queued, b"different producer").is_err());
    ensure!(
        super::pending_fact(&queued, super::WORKFLOW_BYTES)?
            .is_some_and(|s| s.state == ReleaseState::Pending)
    );
    let mut different_dispatch = run.clone();
    *different_dispatch
        .get_mut("display_title")
        .context("fixture display_title")? = json!(format!("Release preflight {BASE} (stable)"));
    ensure!(
        check_run(&different_dispatch, &manifest).is_err(),
        "workflow dispatch approved a different source"
    );
    *run.get_mut("run_attempt").context("fixture run_attempt")? = json!(1);
    ensure!(
        check_run(&run, &manifest).is_err(),
        "wrong attempt accepted"
    );
    let mut artifact = json!({
        "id": 3003, "name": format!("release-preflight-{SHA}"), "expired": false,
        "digest": DIGEST, "workflow_run": {
            "id": 1001, "repository_id": REPO_ID, "head_repository_id": REPO_ID, "head_sha": WORKFLOW_HEAD
        }
    });
    check_artifact(&artifact, &manifest, REPO_ID, WORKFLOW_HEAD)?;
    *artifact
        .pointer_mut("/workflow_run/repository_id")
        .context("fixture artifact owner")? = json!(1);
    ensure!(
        check_artifact(&artifact, &manifest, REPO_ID, WORKFLOW_HEAD).is_err(),
        "foreign artifact accepted"
    );
    Ok(())
}

#[test]
fn attempt_job_must_match_its_workflow_revision_and_attempt() -> Result<()> {
    let manifest = manifest()?;
    let job_list = json!({"total_count":1, "jobs":[{
        "id":2002, "run_id":1001, "run_attempt":2, "head_sha":WORKFLOW_HEAD,
        "name":super::JOB, "status":"completed", "steps":[{
            "name":super::UPLOAD,"status":"completed","conclusion":"success","number":8
        }]
    }]});
    ensure!(super::check_job(&job_list, &manifest, WORKFLOW_HEAD)?.1 == 8);
    for (path, value) in [
        ("/jobs/0/run_attempt", json!(1)),
        ("/jobs/0/run_attempt", Value::Null),
        ("/jobs/0/head_sha", json!(SHA)),
        ("/jobs/0/head_sha", Value::Null),
    ] {
        let mut wrong = job_list.clone();
        *wrong.pointer_mut(path).context("fixture job field")? = value;
        ensure!(super::check_job(&wrong, &manifest, WORKFLOW_HEAD).is_err());
    }
    Ok(())
}

#[test]
fn changed_download_bytes_reject_original_digest() -> Result<()> {
    check_digest(b"abc", DIGEST)?;
    ensure!(
        check_digest(b"ab\x64", DIGEST).is_err(),
        "changed bytes accepted"
    );
    Ok(())
}

const BODY: &str = "# tokmd 1.15.0\n\nVerified copy.\n";
fn fixture_archive(bytes: Vec<u8>, m: &Manifest, version: &str) -> Result<super::StateFact> {
    Ok(preflight_archive::verify_archive(bytes, m, version, || {
        Ok((BODY.into(), expected_plans()))
    })?
    .fact)
}

struct Contents(BTreeMap<String, Vec<u8>>);

impl Contents {
    fn produced(sha: &str, skip: Option<&str>) -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let input = temp.path().join("input.json");
        let output = temp.path().join("receipt.json");
        let mut members = BTreeMap::new();
        let mut commands = Vec::new();
        for &id in REQUIRED {
            let log = format!("logs/{id}.log");
            members.insert(log.clone(), b"offline validator fixture\n".to_vec());
            if Some(id) != skip {
                commands.push(json!({"id":id,"log":log,"status":"passed","duration_ms":1}));
            }
        }
        if skip.is_none() {
            members.insert("release-body.md".into(), BODY.as_bytes().to_vec());
            for (name, bytes) in expected_plans() {
                members.insert(name.into(), bytes);
            }
        }
        let mut observations = Vec::new();
        for command in &commands {
            serde_json::to_writer(&mut observations, command)?;
            observations.push(b'\n');
        }
        members.insert("commands.jsonl".into(), observations);
        let bytes = serde_json::to_vec(&json!({
            "schema": "tokmd.release_preflight_input.v2", "schema_version": 2,
            "source_sha": sha, "affected_base_sha": BASE, "resolved_source_sha": sha,
            "resolved_affected_base_sha": BASE, "source_object_type": "commit",
            "affected_base_object_type": "commit", "expected_version": VERSION,
            "release_kind": "stable", "commands": commands
        }))?;
        fs::write(&input, &bytes)?;
        let result = release_preflight::run(ReleasePreflightArgs {
            input,
            output: output.clone(),
        });
        ensure!(
            result.is_ok() == skip.is_none(),
            "unexpected producer result: {result:?}"
        );
        members.insert("input.json".into(), bytes);
        members.insert("receipt.json".into(), fs::read(output)?);
        Ok(Self(members))
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in &self.0 {
            archive.start_file(name.as_str(), SimpleFileOptions::default())?;
            archive.write_all(bytes)?;
        }
        Ok(archive.finish()?.into_inner())
    }
}

#[test]
fn archive_rejects_duplicate_central_entries() -> Result<()> {
    let mut files = BTreeMap::new();
    files.insert("one.txt".to_owned(), b"1".to_vec());
    files.insert("two.txt".to_owned(), b"2".to_vec());
    let mut bytes = Contents(files).bytes()?;
    // Both the local header and directory now alias the first entry. Construct
    // this after writing because ZipWriter disallows duplicates.
    let mut occurrences = 0;
    for index in 0..bytes.len() {
        if let Some(name) = bytes.get_mut(index..index + 7)
            && name == b"two.txt"
        {
            name.copy_from_slice(b"one.txt");
            occurrences += 1;
        }
    }
    ensure!(occurrences == 2);
    ensure!(preflight_archive::open_archive(bytes).is_err());
    Ok(())
}

#[test]
fn command_stream_must_equal_the_archived_input() -> Result<()> {
    let manifest = manifest()?;
    let mut contents = Contents::produced(SHA, None)?;
    let stream = contents.0.get("commands.jsonl").context("command stream")?;
    let changed = std::str::from_utf8(stream)?.replacen("passed", "failed", 1);
    contents
        .0
        .insert("commands.jsonl".into(), changed.into_bytes());
    ensure!(fixture_archive(contents.bytes()?, &manifest, VERSION).is_err());
    contents.0.remove("commands.jsonl");
    ensure!(fixture_archive(contents.bytes()?, &manifest, VERSION).is_err());
    Ok(())
}

#[test]
fn release_inputs_must_not_come_from_untracked_or_ignored_files() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    let m = manifest()?;
    let mut git = super::super::local_git_command(root, std::ffi::OsStr::new("git"));
    ensure!(git.args(["init", "--quiet"]).status()?.success());
    fs::create_dir_all(root.join("docs/releases"))?;
    fs::create_dir_all(root.join(".changes"))?;
    fs::write(root.join(".gitignore"), "*\n")?;
    fs::write(root.join("docs/releases/other.md"), "unrelated")?;
    super::check_inputs(root, &m)?;
    for file in [
        "docs/releases/1.15.0.md",
        "docs/releases/1.15.0-readiness.md",
        "docs/releases/1.15.0-ledger.md",
        ".changes/1.15.0.md",
        "CHANGELOG.md",
        ".changie.yaml",
        ".changie-version",
        "Cargo.toml",
        "CITATION.cff",
    ] {
        let path = root.join(file);
        fs::write(&path, "untracked")?;
        ensure!(super::check_inputs(root, &m).is_err(), "{file}");
        fs::remove_file(path)?;
    }
    Ok(())
}

// These placeholders are byte comparisons against the separately rendered
// fixture outputs. Exercise their actual source and policy binding below.
fn expected_plans() -> [(&'static str, Vec<u8>); 3] {
    [
        (
            "affected.json",
            br#"{"changed_files":["src/lib.rs"]}"#.to_vec(),
        ),
        ("proof-plan.json", br#"{"profile":"affected"}"#.to_vec()),
        (
            "proof-evidence.json",
            br#"{"execution_status":"not_executed"}"#.to_vec(),
        ),
    ]
}

#[test]
fn passing_preflight_requires_all_three_unchanged_planning_outputs() -> Result<()> {
    let m = manifest()?;
    let mut files = Contents::produced(SHA, None)?;
    for (name, expected) in expected_plans() {
        let original = files.0.remove(name).context("fixture output")?;
        ensure!(original == expected);
        ensure!(
            fixture_archive(files.bytes()?, &m, VERSION).is_err(),
            "accepted missing {name}"
        );
        let mut changed = original.clone();
        let byte = changed
            .iter_mut()
            .find(|b| b.is_ascii_lowercase())
            .context("fixture byte")?;
        *byte = b'Z';
        for bad in [
            Vec::new(),
            changed,
            b"{\"execution_status\":\"executed\"}".to_vec(),
        ] {
            files.0.insert(name.into(), bad);
            ensure!(
                fixture_archive(files.bytes()?, &m, VERSION).is_err(),
                "accepted altered {name}"
            );
        }
        files.0.insert(name.into(), original);
    }
    ensure!(fixture_archive(files.bytes()?, &m, VERSION)?.state == ReleaseState::Passed);
    Ok(())
}

#[test]
fn passing_workspace_tests_cannot_be_backed_by_an_empty_log() -> Result<()> {
    let m = manifest()?;
    let mut files = Contents::produced(SHA, None)?;
    files.0.insert("logs/fmt_check.log".into(), Vec::new());
    ensure!(fixture_archive(files.bytes()?, &m, VERSION)?.state == ReleaseState::Passed);
    files
        .0
        .insert("logs/workspace_tests.log".into(), Vec::new());
    ensure!(
        fixture_archive(files.bytes()?, &m, VERSION).is_err(),
        "accepted empty workspace output"
    );
    let mut incomplete = Contents::produced(SHA, Some("workspace_tests"))?;
    incomplete
        .0
        .insert("logs/workspace_tests.log".into(), Vec::new());
    ensure!(fixture_archive(incomplete.bytes()?, &m, VERSION)?.state == ReleaseState::NotRun);
    Ok(())
}

#[test]
fn archive_requires_the_requested_source_and_each_command_log() -> Result<()> {
    let manifest = manifest()?;
    let mut contents = Contents::produced(SHA, None)?;
    let fact = fixture_archive(contents.bytes()?, &manifest, VERSION)?;
    ensure!(
        fact.state == ReleaseState::Passed,
        "valid offline archive rejected"
    );
    contents
        .0
        .remove("logs/cargo_deny.log")
        .context("fixture missing baseline log")?;
    let missing = fixture_archive(contents.bytes()?, &manifest, VERSION);
    ensure!(missing.is_err(), "absent command log accepted");

    // The stale archive must pass its own identity check before we reject its source.
    let stale = Contents::produced(WORKFLOW_HEAD, None)?;
    ensure!(
        fixture_archive(stale.bytes()?, &manifest, VERSION).is_err(),
        "different source accepted"
    );
    Ok(())
}

#[test]
fn archive_rejects_repeated_ids_even_if_input_receipt_and_manifest_agree() -> Result<()> {
    let mut manifest = manifest()?;
    manifest.affected_base_sha = SHA.to_owned();
    let mut files = Contents::produced(SHA, None)?;
    for name in ["input.json", "receipt.json"] {
        let data = files.0.get_mut(name).context("archive member")?;
        let text = std::str::from_utf8(data)?;
        ensure!(text.matches(BASE).count() == 2);
        *data = text.replace(BASE, SHA).into_bytes();
    }
    let error = fixture_archive(files.bytes()?, &manifest, VERSION)
        .err()
        .context("accepted a passing receipt with a repeated identity")?;
    ensure!(
        error
            .to_string()
            .contains("invalid archived preflight commands")
    );
    Ok(())
}

#[test]
fn passing_archive_requires_the_exact_source_body() -> Result<()> {
    let manifest = manifest()?;
    let mut files = Contents::produced(SHA, None)?;
    let verified = preflight_archive::verify_archive(files.bytes()?, &manifest, VERSION, || {
        Ok((BODY.into(), expected_plans()))
    })?;
    ensure!(verified.body.as_deref() == Some(BODY));
    for value in [
        None,
        Some(Vec::new()),
        Some(vec![0xff]),
        Some(BODY.trim_end().as_bytes().to_vec()),
        Some(BODY.replace("1.15", "1.14").into_bytes()),
        Some(BODY.replace("Verified", "Modified").into_bytes()),
        Some(BODY.replace('\n', "\r\n").into_bytes()),
    ] {
        files.0.remove("release-body.md");
        if let Some(value) = value {
            files.0.insert("release-body.md".into(), value);
        }
        ensure!(fixture_archive(files.bytes()?, &manifest, VERSION).is_err());
    }
    let incomplete = Contents::produced(SHA, Some("doc_artifacts"))?;
    let observed =
        preflight_archive::verify_archive(incomplete.bytes()?, &manifest, VERSION, || {
            anyhow::bail!("no copy available when the producer did not run")
        })?;
    ensure!(observed.fact.state == ReleaseState::NotRun && observed.body.is_none());
    Ok(())
}

#[test]
fn missing_required_command_cannot_be_overridden_by_a_passed_summary() -> Result<()> {
    let manifest = manifest()?;
    let mut contents = Contents::produced(SHA, Some("cargo_deny"))?;
    let fact = fixture_archive(contents.bytes()?, &manifest, VERSION)?;
    ensure!(
        fact.state == ReleaseState::NotRun,
        "missing command must be not_run"
    );
    let existing = contents
        .0
        .get_mut("receipt.json")
        .context("fixture receipt")?;
    let mut receipt: Value = serde_json::from_slice(existing)?;
    *receipt.get_mut("overall").context("fixture overall")? = json!("passed");
    *existing = serde_json::to_vec(&receipt)?;
    ensure!(
        fixture_archive(contents.bytes()?, &manifest, VERSION).is_err(),
        "contradictory aggregate accepted"
    );
    Ok(())
}

#[test]
fn artifact_identity_must_appear_in_the_attempts_upload_step() -> Result<()> {
    let manifest = manifest()?;
    let stamp = "2026-11-24T09:39:49.1234567Z";
    let record = format!(
        "{stamp} SHA256 digest of uploaded artifact is {}\n{stamp} Artifact release-preflight-{} successfully finalized. Artifact ID {}\n",
        DIGEST.strip_prefix("sha256:").context("fixture digest")?,
        SHA,
        manifest.artifact_id
    );
    let path = format!("{}/12_upload.txt", super::JOB);
    let mut contents = Contents(BTreeMap::from([(path.clone(), record.as_bytes().to_vec())]));
    super::check_upload_log(contents.bytes()?, 12, &manifest)?;
    ensure!(super::check_upload_log(contents.bytes()?, 11, &manifest).is_err());
    contents.0.insert(
        format!("{}/12_second.txt", super::JOB),
        record.as_bytes().to_vec(),
    );
    ensure!(super::check_upload_log(contents.bytes()?, 12, &manifest).is_err());
    let wrong_id = record.replace("Artifact ID 3003", "Artifact ID 9001");
    for extra in [
        format!(
            "{stamp} Artifact release-preflight-{SHA} successfully finalized. Artifact ID 9001\n"
        ),
        format!(
            "{stamp} SHA256 digest of uploaded artifact is {}\n",
            "0".repeat(64)
        ),
        record.clone(),
    ] {
        let mixed = Contents(BTreeMap::from([(
            path.clone(),
            format!("{record}{extra}").into_bytes(),
        )]));
        ensure!(super::check_upload_log(mixed.bytes()?, 12, &manifest).is_err());
    }
    let contents = Contents(BTreeMap::from([(path, wrong_id.into_bytes())]));
    ensure!(super::check_upload_log(contents.bytes()?, 12, &manifest).is_err());
    Ok(())
}

#[test]
fn a_pre_tag_receipt_must_recheck_the_same_protected_main() -> Result<()> {
    let branch = json!({"name": "main", "protected": true, "commit": {"sha": SHA}});
    super::check_main(&branch, SHA)?;
    for (path, invalid) in [
        ("/name", json!("other")),
        ("/protected", json!(false)),
        ("/protected", json!("true")),
        ("/commit/sha", json!(BASE)),
        ("/commit", Value::Null),
    ] {
        let mut changed = branch.clone();
        *changed.pointer_mut(path).context("fixture branch fact")? = invalid;
        ensure!(super::check_main(&changed, SHA).is_err());
    }
    for length in [40, 64] {
        ensure!(super::commit_id(&"a".repeat(length)));
        ensure!(!super::commit_id(&"0".repeat(length)));
        ensure!(!super::commit_id(&"F".repeat(length)));
    }
    Ok(())
}

#[test]
fn rejected_archive_values_stay_out_of_diagnostics() -> Result<()> {
    let manifest = manifest()?;
    for receipt in [true, false] {
        let mut contents = Contents::produced(SHA, None)?;
        let private = "private-value-sentinel";
        let corruptions: &[(&str, &str)] = if receipt {
            &[("receipt.json", "passed")]
        } else {
            &[
                ("commands.jsonl", "identity_check"),
                ("input.json", "identity_check"),
            ]
        };
        for (name, needle) in corruptions {
            let data = contents.0.get_mut(*name).context("archive member")?;
            let text = std::str::from_utf8(data)?;
            ensure!(text.contains(*needle));
            *data = text.replace(needle, private).into_bytes();
        }
        let error = fixture_archive(contents.bytes()?, &manifest, VERSION)
            .err()
            .context("accepted invalid preflight archive")?;
        ensure!(error.to_string().contains("invalid archived preflight"));
        ensure!(!error.to_string().contains(private));
    }
    Ok(())
}

#[test]
fn preflight_plans_use_the_committed_policy_and_both_rename_paths() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let git = |args: &[&str]| -> Result<String> {
        let output = super::super::local_git_command(root, std::ffi::OsStr::new("git"))
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .args(args)
            .output()?;
        ensure!(output.status.success(), "git fixture failed on {args:?}");
        Ok(String::from_utf8(output.stdout)?.trim_end().to_owned())
    };
    git(&["init", "--quiet"])?;
    fs::create_dir(root.join("ci"))?;
    let policy = root.join("ci/proof.toml");
    fs::write(
        &policy,
        r#"schema = "tokmd.proof_policy.v1"
[proof_run.pr]
default_enabled = true
profile = "fast"
required = false
artifact_name = "fast-proof-run"

[[dependency_boundary]]
name = "retired_config"
packages = ["*"]
forbid = ["tokmd-config"]
reason = "Retired package."

[[scope]]
name = "fixture"
kind = "rust"
paths = ["old file.rs", "new file.rs"]
packages = ["demo"]
proof = ["cargo test -p demo"]
coverage = true
"#,
    )?;
    fs::write(root.join("old file.rs"), "fn test() {}\n")?;
    git(&["add", "-Af"])?;
    let base = git(&["commit-tree", &git(&["write-tree"])?, "-m", "base"])?;
    fs::rename(root.join("old file.rs"), root.join("new file.rs"))?;
    git(&["add", "-Af"])?;
    let head = git(&[
        "commit-tree",
        &git(&["write-tree"])?,
        "-p",
        &base,
        "-m",
        "rename",
    ])?;
    fs::write(&policy, "invalid worktree copy")?;
    let mut m = manifest()?;
    m.source_sha = head.clone();
    m.affected_base_sha = base.clone();
    let plans = super::checked_plans(root, &m)?;
    git(&["config", "--local", "diff.relative", "true"])?;
    ensure!(super::checked_plans(&root.join("ci"), &m)? == plans);
    let [
        ("affected.json", paths),
        ("proof-plan.json", plan),
        ("proof-evidence.json", evidence),
    ] = plans
    else {
        anyhow::bail!("unexpected plan names");
    };
    let paths: Value = serde_json::from_slice(&paths)?;
    let plan: Value = serde_json::from_slice(&plan)?;
    let evidence: Value = serde_json::from_slice(&evidence)?;
    for doc in [&paths, &plan, &evidence] {
        ensure!(doc.get("base") == Some(&json!(base)));
        ensure!(doc.get("head") == Some(&json!(head)));
        ensure!(doc.get("changed_files") == Some(&json!(["new file.rs", "old file.rs"])));
    }
    ensure!(plan.pointer("/commands/0/command") == Some(&json!("cargo test -p demo")));
    ensure!(evidence.get("status") == Some(&json!("planned")));
    ensure!(evidence.get("execution_status") == Some(&json!("not_executed")));
    ensure!(evidence.pointer("/counts/required_total") == Some(&json!(1)));
    ensure!(evidence.pointer("/counts/coverage/executed") == Some(&json!(0)));

    m.affected_base_sha.truncate(12);
    ensure!(super::checked_plans(root, &m).is_err());
    m.affected_base_sha = head.clone();
    ensure!(super::checked_plans(root, &m).is_err());
    m.source_sha = base;
    ensure!(super::checked_plans(root, &m).is_err());
    fs::write(root.join("unknown.rs"), "fn other() {}\n")?;
    git(&["add", "-f", "--", "unknown.rs"])?;
    m.source_sha = git(&[
        "commit-tree",
        &git(&["write-tree"])?,
        "-p",
        &head,
        "-m",
        "unknown",
    ])?;
    ensure!(super::checked_plans(root, &m).is_err());
    Ok(())
}
