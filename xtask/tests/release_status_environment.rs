//! Local release facts must describe the discovered workspace, even when the
//! parent process carries Git settings for a different repository.

use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::process::Command;

fn fixture_git(root: &Path, args: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(args);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(name);
    }
    let output = command.output().context("run fixture Git")?;
    ensure!(
        output.status.success(),
        "fixture Git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn tagged_workspace(root: &Path, marker: &str, version: &str) -> Result<String> {
    let sha = committed_workspace(root, marker, version)?;
    fixture_git(root, &["tag", &format!("v{version}")])?;
    Ok(sha)
}

fn committed_workspace(root: &Path, marker: &str, version: &str) -> Result<String> {
    std::fs::create_dir(root)?;
    std::fs::write(
        root.join("Cargo.toml"),
        format!("[workspace.package]\nversion = \"{version}\"\n"),
    )?;
    std::fs::write(root.join("identity.txt"), marker)?;
    fixture_git(root, &["init", "--quiet"])?;
    fixture_git(
        root,
        &["config", "core.hooksPath", "disabled-fixture-hooks"],
    )?;
    fixture_git(root, &["add", "--", "Cargo.toml", "identity.txt"])?;
    fixture_git(
        root,
        &[
            "-c",
            "user.name=Release fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "-m",
            marker,
        ],
    )?;
    fixture_git(root, &["rev-parse", "HEAD"])
}

#[test]
fn release_status_rejects_hidden_source_edits_without_changing_the_index() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("workspace");
    let original = "clean tagged source";
    tagged_workspace(&workspace, original, "1.15.1")?;
    let file = workspace.join("identity.txt");
    let index = workspace.join(".git/index");
    let inspect = |expected: &str| -> Result<()> {
        let before = std::fs::read(&index)?;
        let path = temp.path().join("status.json");
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&workspace)
            .args(["release-status", "--tag", "v1.15.1", "--json"])
            .arg(&path)
            .output()?;
        ensure!(
            output.status.success(),
            "status inspection failed: {output:?}"
        );
        let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(receipt["source"]["state"] == expected, "{receipt}");
        ensure!(std::fs::read(&index)? == before, "Git index changed");
        Ok(())
    };
    for flag in ["assume-unchanged", "skip-worktree"] {
        fixture_git(
            &workspace,
            &["update-index", &format!("--{flag}"), "identity.txt"],
        )?;
        inspect("failed")?;
        std::fs::write(&file, "hidden edit")?;
        inspect("failed")?;
        std::fs::write(&file, original)?;
        fixture_git(
            &workspace,
            &["update-index", &format!("--no-{flag}"), "identity.txt"],
        )?;
        inspect("passed")?;
    }
    Ok(())
}

#[test]
fn release_status_ignores_ambient_repository_overrides() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("workspace");
    let foreign = temp.path().join("foreign");
    let expected = tagged_workspace(&workspace, "workspace identity", "1.15.1")?;
    let foreign_sha = tagged_workspace(&foreign, "foreign identity", "1.15.1")?;
    ensure!(expected != foreign_sha, "fixture commits must differ");
    let receipt_path = temp.path().join("status.json");

    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(&workspace)
        .args(["release-status", "--tag", "v1.15.1", "--json"])
        .arg(&receipt_path)
        .env("GIT_DIR", foreign.join(".git"))
        .env("GIT_WORK_TREE", &foreign)
        .env("GIT_COMMON_DIR", foreign.join(".git"))
        .env("GIT_INDEX_FILE", foreign.join(".git/index"))
        .env("GIT_OBJECT_DIRECTORY", foreign.join(".git/objects"))
        .output()
        .context("run just-built release-status with foreign Git environment")?;
    ensure!(
        output.status.success(),
        "release-status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(&receipt_path)?)?;
    ensure!(
        receipt
            .pointer("/source/sha")
            .and_then(serde_json::Value::as_str)
            == Some(expected.as_str()),
        "release source must be the discovered workspace, not foreign commit {foreign_sha}: {receipt}"
    );
    ensure!(
        receipt
            .pointer("/source/state")
            .and_then(serde_json::Value::as_str)
            == Some("passed")
    );
    ensure!(receipt.get("complete").and_then(serde_json::Value::as_bool) == Some(false));
    Ok(())
}

#[test]
fn release_status_rejects_staged_and_unstaged_source_changes_at_the_tag() -> Result<()> {
    for staged in [false, true] {
        let temp = tempfile::tempdir()?;
        let workspace = temp.path().join("workspace");
        tagged_workspace(&workspace, "clean tagged source", "1.15.1")?;
        std::fs::write(workspace.join("identity.txt"), "modified source")?;
        if staged {
            fixture_git(&workspace, &["add", "--", "identity.txt"])?;
        }
        let before = fixture_git(&workspace, &["diff", "HEAD", "--", "identity.txt"])?;
        let receipt_path = temp.path().join("status.json");
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&workspace)
            .args(["release-status", "--tag", "v1.15.1", "--json"])
            .arg(&receipt_path)
            .output()?;
        ensure!(
            output.status.success(),
            "status inspection failed: {output:?}"
        );
        let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(receipt_path)?)?;
        ensure!(
            receipt
                .pointer("/source/state")
                .and_then(serde_json::Value::as_str)
                == Some("failed"),
            "dirty source (staged={staged}) must not pass: {receipt}"
        );
        ensure!(
            receipt
                .pointer("/source/detail")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|detail| detail.contains("tracked changes")),
            "dirty source needs a specific diagnostic"
        );
        ensure!(fixture_git(&workspace, &["diff", "HEAD", "--", "identity.txt"])? == before);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn release_status_preflight_requires_live_evidence_and_rejects_stale_manifest_before_remote_lookup()
-> Result<()> {
    use serde_json::{Value, json};
    use std::fs;
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("workspace");
    let sha = tagged_workspace(&workspace, "clean offline preflight fixture", "1.15.0")?;
    let status_path = temp.path().join("status.json");
    let fixture_path = temp.path().join("fixture.json");
    let manifest_path = temp.path().join("manifest.json");

    // Inspect real local Git, with no hosting client or credentials available.
    let tools = temp.path().join("tools");
    fs::create_dir(&tools)?;
    let path = std::env::var_os("PATH").context("fixture needs system Git")?;
    let git = std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|path| path.is_file())
        .context("locate fixture Git")?;
    symlink(fs::canonicalize(git)?, tools.join("git"))?;
    let cli = || {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_xtask"));
        cmd.current_dir(&workspace)
            .env_clear()
            .env("PATH", &tools)
            .env("HOME", temp.path())
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["release-status", "--tag", "v1.15.0", "--json"])
            .arg(&status_path);
        cmd
    };
    let result = cli().output()?;
    ensure!(result.status.success(), "local status: {result:?}");
    let mut baseline: Value = serde_json::from_slice(&fs::read(&status_path)?)?;
    ensure!(baseline.pointer("/source/sha").and_then(Value::as_str) == Some(sha.as_str()));
    ensure!(baseline.pointer("/source/state").and_then(Value::as_str) == Some("passed"));
    ensure!(baseline.get("complete").and_then(Value::as_bool) == Some(false));
    ensure!(
        baseline.get("preflight").is_none(),
        "preflight requested implicitly"
    );

    fs::remove_file(&status_path)?;
    for claim in [
        Value::Null,
        json!({"state":"passed","detail":"offline fixture","evidence":"fixture"}),
    ] {
        baseline
            .as_object_mut()
            .context("local receipt shape")?
            .insert("preflight".into(), claim);
        fs::write(&fixture_path, serde_json::to_vec(&baseline)?)?;
        let result = cli().arg("--fixture").arg(&fixture_path).output()?;
        ensure!(
            !result.status.success(),
            "fixture supplied a live preflight"
        );
        ensure!(
            String::from_utf8_lossy(&result.stderr).contains("invalid release status fixture"),
            "{result:?}"
        );
        ensure!(!status_path.exists());
    }

    let stale = "cccccccccccccccccccccccccccccccccccccccc";
    ensure!(stale != sha);
    fs::write(
        &manifest_path,
        serde_json::to_vec(&json!({
            "repository":"EffortlessMetrics/tokmd-swarm", "source_sha":stale,
            "affected_base_sha":sha, "tag":"v1.15.0", "release_kind":"stable",
            "run_id":1001, "run_attempt":2, "job_id":2002, "artifact_id":3003,
            "artifact_digest":format!("sha256:{}", "0".repeat(64)),
        }))?,
    )?;
    let conflict = cli()
        .arg("--fixture")
        .arg(&fixture_path)
        .arg("--preflight-manifest")
        .arg(&manifest_path)
        .output()?;
    ensure!(!conflict.status.success() && !status_path.exists());
    let message = String::from_utf8(conflict.stderr)?;
    ensure!(
        message.contains("--fixture") && message.contains("--preflight-manifest"),
        "{message}"
    );

    let local = cli()
        .arg("--preflight-manifest")
        .arg(&manifest_path)
        .output()?;
    ensure!(local.status.success(), "preflight inspection: {local:?}");
    let receipt: Value = serde_json::from_slice(&fs::read(&status_path)?)?;
    ensure!(
        receipt.pointer("/preflight/state").and_then(Value::as_str) == Some("unavailable"),
        "{receipt}"
    );
    ensure!(
        receipt
            .pointer("/preflight/detail")
            .and_then(Value::as_str)
            .is_some_and(|text| text.contains("verified release source/tag")),
        "stale source should be rejected before a hosting client is needed: {receipt}"
    );
    ensure!(receipt.get("complete").and_then(Value::as_bool) == Some(false));

    // Reuse an existing status file. Comparing input identities must not
    // open a FIFO, even when the receipt already exists.
    ensure!(status_path.is_file());
    let fifo = temp.path().join("preflight.fifo");
    ensure!(Command::new("mkfifo").arg(&fifo).status()?.success());
    let mut child = cli().arg("--preflight-manifest").arg(&fifo).spawn()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            anyhow::bail!("release-status blocked on a nonregular manifest");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    ensure!(status.success());
    let receipt: Value = serde_json::from_slice(&fs::read(status_path)?)?;
    ensure!(receipt.pointer("/preflight/state").and_then(Value::as_str) == Some("unavailable"));
    ensure!(
        receipt
            .pointer("/preflight/detail")
            .and_then(Value::as_str)
            .is_some_and(|text| text.contains("regular manifest file"))
    );
    Ok(())
}

#[test]
fn release_status_output_preserves_input_source_and_git_metadata() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("workspace");
    tagged_workspace(&workspace, "clean tagged source", "1.15.1")?;
    let fixture = workspace.join("sample.json");
    let alias = workspace.join("alias.json");
    let golden = include_bytes!("fixtures/release-status-complete.json");
    std::fs::write(&fixture, golden)?;
    std::fs::hard_link(&fixture, &alias)?;
    let inspect = |path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&workspace)
            .args(["release-status", "--tag", "v1.15.1", "--fixture"])
            .arg(&fixture)
            .arg("--json")
            .arg(path)
            .output()
    };
    for file in [
        "identity.txt",
        "Cargo.toml",
        ".git/HEAD",
        ".git/index",
        "sample.json",
        "alias.json",
    ] {
        let path = workspace.join(file);
        let before = std::fs::read(&path)?;
        ensure!(!inspect(&path)?.status.success(), "accepted {file}");
        ensure!(std::fs::read(&path)? == before, "modified {file}");
    }
    let protected = workspace.join(".git/unused/status.json");
    ensure!(!inspect(&protected)?.status.success());
    ensure!(!workspace.join(".git/unused").exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(workspace.join(".git"), temp.path().join("metadata"))?;
        ensure!(
            !inspect(&temp.path().join("metadata/HEAD"))?
                .status
                .success()
        );
        std::os::unix::fs::symlink(&fixture, workspace.join("linked.json"))?;
        ensure!(!inspect(&workspace.join("linked.json"))?.status.success());
    }
    fixture_git(&workspace, &["rm", "--quiet", "identity.txt"])?;
    ensure!(!inspect(&workspace.join("identity.txt"))?.status.success());
    ensure!(
        !inspect(&workspace.join("identity.txt/sub/status.json"))?
            .status
            .success()
    );
    ensure!(!workspace.join("identity.txt").exists());

    let output = workspace.join("target/release/status.json");
    for _ in 0..2 {
        let result = inspect(&output)?;
        ensure!(
            result.status.success(),
            "failed to write an untracked receipt: {result:?}"
        );
        let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(&output)?)?;
        ensure!(receipt.get("complete").and_then(serde_json::Value::as_bool) == Some(true));
    }
    Ok(())
}

#[test]
fn release_status_diagnostics_omit_private_paths_and_rejected_values() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let secret = "private-value-sentinel";
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.15.1\"\n",
    )?;
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", root.join(secret).display()),
    )?;
    let inspect = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command
            .current_dir(root)
            .args(["release-status", "--tag", "v1.15.1"]);
        command
    };
    // A broken Git link is an unavailable fact. Write outside that checkout.
    let external = tempfile::tempdir()?;
    let output = external.path().join("status.json");
    let result = inspect().arg("--json").arg(&output).output()?;
    ensure!(result.status.success(), "{result:?}");
    let receipt = std::fs::read_to_string(&output)?;
    ensure!(!receipt.contains(secret) && !receipt.contains(root.to_string_lossy().as_ref()));
    let decoded: serde_json::Value = serde_json::from_str(&receipt)?;
    ensure!(
        decoded
            .pointer("/source/state")
            .and_then(serde_json::Value::as_str)
            == Some("unavailable")
    );

    let fixture = root.join("fixture.json");
    let mut input: serde_json::Value =
        serde_json::from_slice(include_bytes!("fixtures/release-status-complete.json"))?;
    *input
        .pointer_mut("/source/state")
        .context("missing fixture state")? = serde_json::json!(secret);
    std::fs::write(&fixture, serde_json::to_vec(&input)?)?;
    let result = inspect().arg("--fixture").arg(&fixture).output()?;
    let errors = String::from_utf8(result.stderr)?;
    ensure!(!result.status.success() && errors.contains("line") && errors.contains("column"));
    ensure!(!errors.contains(secret) && !errors.contains(root.to_string_lossy().as_ref()));
    Ok(())
}

#[cfg(unix)]
#[test]
fn release_status_temporary_output_errors_omit_paths() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir()?;
    let fixture = temp.path().join("fixture.json");
    std::fs::write(
        &fixture,
        include_bytes!("fixtures/release-status-complete.json"),
    )?;
    let secret = "private-value-sentinel";
    let directory = temp.path().join(secret);
    std::fs::create_dir(&directory)?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o500))?;
    let output = directory.join("status.json");
    let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(temp.path())
        .args(["release-status", "--tag", "v1.15.1", "--fixture"])
        .arg(&fixture)
        .arg("--json")
        .arg(&output)
        .output()?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
    // Privileged builders can still create files in a read-only directory.
    if result.status.success() {
        ensure!(output.is_file());
    } else {
        let errors = String::from_utf8(result.stderr)?;
        ensure!(errors.contains("prepare release status temporary file"));
        ensure!(
            !errors.contains(secret) && !errors.contains(temp.path().to_string_lossy().as_ref())
        );
        ensure!(!output.exists());
    }
    Ok(())
}

#[test]
fn release_status_pre_tag_source_is_explicit_clean_and_does_not_pass_missing_tags() -> Result<()> {
    use serde_json::{Value, json};
    use std::fs;

    let temp = tempfile::tempdir()?;
    let root = temp.path().join("workspace");
    let sha = committed_workspace(&root, "source for preflight", "1.15.1")?;
    let input = temp.path().join("preflight.json");
    let alias = temp.path().join("same-file.json");
    let status = temp.path().join("status.json");
    let stale = "c".repeat(40);
    ensure!(sha != stale);
    let expected = serde_json::to_vec(&json!({
        "repository":"EffortlessMetrics/tokmd-swarm", "source_sha":stale,
        "affected_base_sha":sha, "tag":"v1.15.1", "release_kind":"stable",
        "run_id":1001, "run_attempt":2, "job_id":2002, "artifact_id":3003,
        "artifact_digest":format!("sha256:{}", "0".repeat(64)),
    }))?;
    fs::write(&input, &expected)?;
    fs::hard_link(&input, &alias)?;

    let inspect = |source: Option<&str>, output: &Path| -> Result<Value> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command
            .current_dir(&root)
            .args(["release-status", "--tag", "v1.15.1", "--preflight-manifest"])
            .arg(&input)
            .arg("--json")
            .arg(output);
        if let Some(source) = source {
            command.arg("--preflight-source").arg(source);
        }
        let result = command.output()?;
        if output != status {
            ensure!(!result.status.success());
            ensure!(fs::read(&input)? == expected);
            return Ok(Value::Null);
        }
        ensure!(result.status.success(), "{result:?}");
        let receipt: Value = serde_json::from_slice(&fs::read(&status)?)?;
        ensure!(receipt.pointer("/preflight/state").and_then(Value::as_str) == Some("unavailable"));
        ensure!(receipt.pointer("/source/state").and_then(Value::as_str) == Some("missing"));
        ensure!(receipt.pointer("/git_tag/state").and_then(Value::as_str) == Some("missing"));
        ensure!(receipt.get("complete").and_then(Value::as_bool) == Some(false));
        Ok(receipt)
    };
    let detail = |receipt: Value| -> Result<String> {
        Ok(receipt
            .pointer("/preflight/detail")
            .and_then(Value::as_str)
            .context("detail")?
            .to_string())
    };
    // A different expected source fails before any hosting lookup.
    ensure!(detail(inspect(None, &status)?)?.contains("local source and tag"));
    ensure!(detail(inspect(Some(&sha), &status)?)?.contains("verified release source/tag"));
    ensure!(detail(inspect(Some(&stale), &status)?)?.contains("clean, matching workspace"));
    for output in [&input, &alias] {
        inspect(Some(&sha), output)?;
    }
    fs::write(root.join("identity.txt"), "dirty")?;
    ensure!(detail(inspect(Some(&sha), &status)?)?.contains("clean, matching workspace"));
    fixture_git(
        &root,
        &["update-index", "--assume-unchanged", "identity.txt"],
    )?;
    ensure!(detail(inspect(Some(&sha), &status)?)?.contains("clean, matching workspace"));
    ensure!(fixture_git(&root, &["tag", "--list"])?.is_empty());
    Ok(())
}

#[test]
fn release_status_preserves_absent_manifests_and_handles_reused_destinations() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("work");
    tagged_workspace(&root, "evidence destination", "1.15.1")?;
    let missing = root.join("unused/input.json");
    let result = root.join("other.json");
    let inspect = |source: &Path, destination: &Path| {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&root)
            .args(["release-status", "--tag", "v1.15.1", "--preflight-manifest"])
            .arg(source)
            .arg("--json")
            .arg(destination)
            .output()
    };
    for _ in 0..2 {
        let output = inspect(&missing, &result)?;
        ensure!(output.status.success(), "{output:?}");
        let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(&result)?)?;
        ensure!(
            receipt
                .pointer("/preflight/state")
                .and_then(serde_json::Value::as_str)
                == Some("unavailable")
        );
        ensure!(!missing.exists());
    }
    ensure!(!inspect(&missing, &missing)?.status.success());
    #[cfg(unix)]
    {
        let alias = temp.path().join("work-alias");
        std::os::unix::fs::symlink(&root, &alias)?;
        ensure!(
            !inspect(&alias.join("unused/input.json"), &missing)?
                .status
                .success()
        );
        let leaf = root.join("input-alias");
        std::os::unix::fs::symlink(&missing, &leaf)?;
        ensure!(!inspect(&leaf, &missing)?.status.success());
    }
    ensure!(!root.join("unused").exists());
    Ok(())
}
