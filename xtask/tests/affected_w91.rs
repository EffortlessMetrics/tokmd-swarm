#[path = "support/git.rs"]
mod fixture_git;

use anyhow::{Context, Result, ensure};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn workspace_root() -> Result<PathBuf> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    Ok(manifest_dir
        .parent()
        .context("xtask workspace parent")?
        .to_path_buf())
}

fn fixture_command(program: &str) -> Command {
    let mut command = Command::new(program);
    fixture_git::scrub_git_repository_env(&mut command);
    command
}

fn run_xtask(args: &[&str]) -> Result<(String, String, bool)> {
    let output = fixture_command(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .current_dir(workspace_root()?)
        .output()
        .context("run xtask")?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    Ok((stdout, stderr, output.status.success()))
}

#[test]
fn affected_help_mentions_base_head_and_json() -> Result<()> {
    let (stdout, stderr, success) = run_xtask(&["affected", "--help"])?;

    assert!(success, "affected --help failed. stderr: {stderr}");
    assert!(stdout.contains("--base"), "stdout: {stdout}");
    assert!(stdout.contains("--head"), "stdout: {stdout}");
    assert!(stdout.contains("--json"), "stdout: {stdout}");
    assert!(stdout.contains("--json-output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn affected_json_reports_no_changes_for_same_ref() -> Result<()> {
    let (stdout, stderr, success) =
        run_xtask(&["affected", "--base", "HEAD", "--head", "HEAD", "--json"])?;

    assert!(success, "affected --json failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("affected --json should emit JSON")?;

    assert_eq!(value["schema"], "tokmd.affected.v1");
    assert_eq!(value["ok"], true);
    assert_eq!(value["base"], "HEAD");
    assert_eq!(value["head"], "HEAD");
    ensure!(array_len(&value, "changed_files")? == 0);
    ensure!(array_len(&value, "scopes")? == 0);
    ensure!(array_len(&value, "unknown_files")? == 0);
    Ok(())
}

#[test]
fn affected_json_output_writes_report_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("affected.json");
    let path_arg = path.to_str().context("fixture path must be UTF-8")?;
    let (stdout, stderr, success) = run_xtask(&[
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--json",
        "--json-output",
        path_arg,
    ])?;

    assert!(success, "affected --json-output failed. stderr: {stderr}");
    assert!(stdout.contains("\"schema\": \"tokmd.affected.v1\""));
    assert!(path.exists(), "affected artifact should be written");

    let written = std::fs::read_to_string(&path).context("affected artifact should be readable")?;
    let stdout_json: serde_json::Value =
        serde_json::from_str(&stdout).context("stdout affected report should be JSON")?;
    let written_json: serde_json::Value =
        serde_json::from_str(&written).context("written affected report should be JSON")?;

    assert_eq!(written_json["schema"], "tokmd.affected.v1");
    assert_eq!(written_json, stdout_json);
    Ok(())
}

#[test]
fn affected_bad_base_reports_git_error() -> Result<()> {
    let (_stdout, stderr, success) = run_xtask(&[
        "affected",
        "--base",
        "definitely-not-a-real-ref",
        "--head",
        "HEAD",
        "--json",
    ])?;

    assert!(!success, "affected should fail for an invalid base ref");
    assert!(
        stderr.contains(
            "`git diff --no-renames --name-only -z definitely-not-a-real-ref HEAD --` failed:"
        ),
        "stderr: {stderr}"
    );
    Ok(())
}

fn run_git(repo: &Path, args: &[&str]) -> Result<()> {
    let output = fixture_command("git")
        .args(args)
        .current_dir(repo)
        .output()
        .with_context(|| format!("failed to run git {}", args.join(" ")))?;
    ensure!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn run_fixture_affected(repo: &Path, base: &str, head: &str) -> Result<serde_json::Value> {
    let output = fixture_command(env!("CARGO_BIN_EXE_xtask"))
        .args(["affected", "--base", base, "--head", head, "--policy"])
        .arg(workspace_root()?.join("ci/proof.toml"))
        .arg("--json")
        .current_dir(repo)
        .output()?;
    ensure!(
        output.status.success(),
        "affected failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn path_fixture() -> Result<tempfile::TempDir> {
    let fixture = tempfile::tempdir()?;
    let repo = fixture.path();
    run_git(repo, &["init", "-q"])?;
    run_git(repo, &["config", "user.email", "fixture@example.invalid"])?;
    run_git(repo, &["config", "user.name", "Affected path fixture"])?;
    run_git(repo, &["config", "commit.gpgsign", "false"])?;
    run_git(repo, &["config", "diff.renames", "true"])?;
    fs::create_dir_all(repo.join("web/runner"))?;
    fs::write(repo.join("web/runner/README.md"), "browser runner\n")?;
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-qm", "base"])?;
    Ok(fixture)
}

#[test]
#[cfg(unix)]
fn affected_human_report_escapes_matched_path_without_changing_json() -> Result<()> {
    let fixture = path_fixture()?;
    let repo = fixture.path();
    let path = "web/runner/visible\n  - unknown: forged.mjs";
    fs::write(repo.join(path), "fixture\n")?;
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-qm", "newline filename"])?;
    let json = repo.join("affected.json");
    let output = fixture_command(env!("CARGO_BIN_EXE_xtask"))
        .args(["affected", "--base", "HEAD^", "--head", "HEAD", "--policy"])
        .arg(workspace_root()?.join("ci/proof.toml"))
        .arg("--json-output")
        .arg(&json)
        .current_dir(repo)
        .output()?;
    ensure!(output.status.success());
    let report: serde_json::Value = serde_json::from_slice(&fs::read(json)?)?;
    ensure!(report["changed_files"] == serde_json::json!([path]));
    ensure!(report["unknown_files"] == serde_json::json!([]));
    ensure!(scope(&report, "browser_runner")?["matched_files"] == serde_json::json!([path]));

    let human = String::from_utf8(output.stdout)?;
    ensure!(
        human.lines().count() == 3,
        "filename must stay on its scope line: {human:?}"
    );
    ensure!(human.contains("matched web/runner/visible\\n  - unknown: forged.mjs"));
    ensure!(!human.lines().any(|line| line.starts_with("  - unknown:")));
    Ok(())
}

#[test]
#[cfg(unix)]
fn affected_human_report_escapes_scope_fields_and_unknown_path() -> Result<()> {
    let fixture = path_fixture()?;
    let repo = fixture.path();
    let unknown = "unscoped/hidden\r\t\u{1b}[31m.txt";
    fs::create_dir_all(repo.join("unscoped"))?;
    fs::write(repo.join(unknown), "unknown\n")?;
    fs::write(repo.join("web/runner/safe.mjs"), "known\n")?;
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-qm", "scope and unknown controls"])?;
    let policy = repo.join("human-policy.toml");
    let name = "browser é\n  - unknown: scope\r\t\u{1b}[0m";
    let mut config: toml::Value = toml::from_str(&fs::read_to_string(
        workspace_root()?.join("ci/proof.toml"),
    )?)?;
    let browser = config
        .get_mut("scope")
        .and_then(toml::Value::as_array_mut)
        .context("repo scope array")?
        .iter_mut()
        .find(|scope| scope.get("name").and_then(toml::Value::as_str) == Some("browser_runner"))
        .context("browser scope")?;
    *browser.get_mut("name").context("browser scope name")? = toml::Value::String(name.to_string());
    fs::write(&policy, toml::to_string(&config)?)?;
    let json = repo.join("affected.json");
    let output = fixture_command(env!("CARGO_BIN_EXE_xtask"))
        .args(["affected", "--base", "HEAD^", "--head", "HEAD", "--policy"])
        .arg(policy)
        .arg("--json-output")
        .arg(&json)
        .current_dir(repo)
        .output()?;
    ensure!(
        !output.status.success(),
        "unknown path must remain a failure"
    );
    ensure!(
        json.exists(),
        "report missing: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&fs::read(json)?)?;
    ensure!(report["ok"] == false);
    ensure!(report["unknown_files"] == serde_json::json!([unknown]));
    ensure!(scope(&report, name)?["matched_files"] == serde_json::json!(["web/runner/safe.mjs"]));

    let human = String::from_utf8(output.stdout)?;
    ensure!(
        human.lines().count() == 4,
        "scope and path must each stay on one line: {human:?}"
    );
    ensure!(
        !human.chars().any(|c| c.is_control() && c != '\n'),
        "raw terminal control: {human:?}"
    );
    ensure!(human.contains("browser é\\n  - unknown: scope\\r\\t\\u{1b}[0m"));
    ensure!(human.contains("  - unknown: unscoped/hidden\\r\\t\\u{1b}[31m.txt"));
    Ok(())
}

#[test]
fn affected_detected_rename_keeps_removed_path_obligations() -> Result<()> {
    let fixture = path_fixture()?;
    let repo = fixture.path();
    fs::rename(repo.join("web/runner/README.md"), repo.join("README.md"))?;
    run_git(repo, &["add", "--force", "-A", "--", "."])?;
    run_git(repo, &["commit", "-qm", "move browser docs"])?;
    let witness = fixture_command("git")
        .args(["diff", "--name-status", "HEAD^", "HEAD", "--"])
        .current_dir(repo)
        .output()?;
    ensure!(witness.status.success());
    ensure!(String::from_utf8(witness.stdout)? == "R100\tweb/runner/README.md\tREADME.md\n");
    let report = run_fixture_affected(repo, "HEAD^", "HEAD")?;
    ensure!(report["changed_files"] == serde_json::json!(["README.md", "web/runner/README.md"]));
    ensure!(array_len(&report, "unknown_files")? == 0);
    ensure!(array_len(&report, "scopes")? == 2);
    let browser = scope(&report, "browser_runner")?;
    ensure!(
        browser["proof"]
            == serde_json::json!([
                "npm --prefix web/runner test",
                "npm --prefix web/runner run check"
            ])
    );
    ensure!(
        scope(&report, "project_readme")?["proof"]
            == serde_json::json!(["cargo xtask docs --check"])
    );
    Ok(())
}

#[test]
fn affected_unknown_removed_path_remains_a_policy_failure() -> Result<()> {
    let fixture = path_fixture()?;
    let repo = fixture.path();
    fs::create_dir_all(repo.join("docs"))?;
    fs::write(
        repo.join("docs/brand-new.md"),
        "unknown old documentation\n",
    )?;
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-qm", "unknown old path"])?;
    fs::rename(
        repo.join("docs/brand-new.md"),
        repo.join("docs/architecture.md"),
    )?;
    run_git(repo, &["add", "--force", "-A", "--", "."])?;
    run_git(repo, &["commit", "-qm", "known destination"])?;

    // Both the standalone report and the affected proof plan must surface
    // missing scope policy, even when the added path has known obligations.
    for command in [
        vec!["affected", "--json"],
        vec!["proof", "--profile", "affected", "--plan"],
    ] {
        let output = fixture_command(env!("CARGO_BIN_EXE_xtask"))
            .args(&command)
            .args(["--base", "HEAD^", "--head", "HEAD", "--policy"])
            .arg(workspace_root()?.join("ci/proof.toml"))
            .current_dir(repo)
            .output()?;
        ensure!(
            !output.status.success(),
            "unknown removed path must not pass: {command:?}"
        );
        let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        ensure!(report["ok"] == false);
        ensure!(
            report["changed_files"]
                == serde_json::json!(["docs/architecture.md", "docs/brand-new.md"])
        );
        ensure!(report["unknown_files"] == serde_json::json!(["docs/brand-new.md"]));
        ensure!(String::from_utf8(output.stderr)?.contains("unknown file(s)"));
    }
    Ok(())
}

#[test]
fn affected_docs_modification_deletion_and_unchanged_controls() -> Result<()> {
    let fixture = path_fixture()?;
    let repo = fixture.path();
    let unchanged = run_fixture_affected(repo, "HEAD", "HEAD")?;
    ensure!(array_len(&unchanged, "changed_files")? == 0);
    ensure!(array_len(&unchanged, "scopes")? == 0);
    fs::write(repo.join("README.md"), "initial docs\n")?;
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-qm", "add docs"])?;
    let added = run_fixture_affected(repo, "HEAD^", "HEAD")?;
    ensure!(array_len(&added, "scopes")? == 1);
    ensure!(array_len(scope(&added, "project_readme")?, "proof")? == 1);
    fs::write(repo.join("README.md"), "updated docs\n")?;
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-qm", "update docs"])?;
    let modified = run_fixture_affected(repo, "HEAD^", "HEAD")?;
    ensure!(array_len(&modified, "scopes")? == 1);
    ensure!(array_len(scope(&modified, "project_readme")?, "proof")? == 1);
    fs::remove_file(repo.join("README.md"))?;
    run_git(repo, &["add", "--force", "-A", "--", "."])?;
    run_git(repo, &["commit", "-qm", "remove docs"])?;
    let deleted = run_fixture_affected(repo, "HEAD^", "HEAD")?;
    ensure!(deleted["changed_files"] == serde_json::json!(["README.md"]));
    ensure!(array_len(&deleted, "scopes")? == 1);
    ensure!(array_len(scope(&deleted, "project_readme")?, "proof")? == 1);
    Ok(())
}

#[test]
#[cfg(unix)]
fn affected_preserves_newlines_unicode_spaces_and_backslashes() -> Result<()> {
    let fixture = path_fixture()?;
    let repo = fixture.path();
    let mut paths = vec![
        "web/runner/café.mjs",
        "web/runner/line\nbreak.mjs",
        "web/runner/ space ",
        "web/runner/back\\slash.mjs",
    ];
    for path in &paths {
        fs::write(repo.join(path), "fixture\n")?;
    }
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-qm", "unusual paths"])?;
    let report = run_fixture_affected(repo, "HEAD^", "HEAD")?;
    paths.sort();
    ensure!(report["changed_files"] == serde_json::json!(paths));
    ensure!(array_len(&report, "unknown_files")? == 0);
    ensure!(array_len(&report, "scopes")? == 1);
    ensure!(scope(&report, "browser_runner")?["matched_files"] == serde_json::json!(paths));
    Ok(())
}

fn changed_fixture(changed_files: &[&str]) -> Result<tempfile::TempDir> {
    let temp = tempfile::tempdir().context("create affected fixture repo")?;
    let repo = temp.path();
    run_git(repo, &["init", "-q"])?;
    run_git(repo, &["config", "user.email", "fixture@example.invalid"])?;
    run_git(repo, &["config", "user.name", "Affected Fixture"])?;
    run_git(repo, &["config", "commit.gpgsign", "false"])?;
    run_git(repo, &["config", "tag.gpgsign", "false"])?;

    for path in changed_files {
        let target = repo.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create fixture directory {}", parent.display()))?;
        }
        fs::write(&target, "before\n")
            .with_context(|| format!("write fixture file {}", target.display()))?;
    }
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-q", "-m", "fixture base"])?;

    for path in changed_files {
        let target = repo.join(path);
        fs::write(&target, "after\n")
            .with_context(|| format!("update fixture file {}", target.display()))?;
    }
    run_git(repo, &["add", "--force", "--", "."])?;
    run_git(repo, &["commit", "-q", "-m", "fixture head"])?;

    Ok(temp)
}

fn affected_fixture(changed_files: &[&str], policy: &Path) -> Result<serde_json::Value> {
    let fixture = changed_fixture(changed_files)?;
    let output = fixture_command(env!("CARGO_BIN_EXE_xtask"))
        .args(["affected", "--base", "HEAD^", "--head", "HEAD", "--policy"])
        .arg(policy)
        .arg("--json")
        .current_dir(fixture.path())
        .output()
        .context("run affected fixture")?;
    ensure!(
        output.status.success(),
        "affected fixture failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).context("parse affected fixture JSON")
}

fn scope<'a>(report: &'a serde_json::Value, name: &str) -> Result<&'a serde_json::Value> {
    report
        .get("scopes")
        .and_then(serde_json::Value::as_array)
        .context("affected report scopes should be an array")?
        .iter()
        .find(|candidate| candidate.get("name").and_then(serde_json::Value::as_str) == Some(name))
        .with_context(|| format!("affected report should include {name}"))
}

fn array_len(value: &serde_json::Value, key: &str) -> Result<usize> {
    value
        .get(key)
        .and_then(serde_json::Value::as_array)
        .map(Vec::len)
        .with_context(|| format!("affected report {key} should be an array"))
}

fn require_proof_once(paths: &[&str], owner: &str, command: &str) -> Result<()> {
    require_proofs_once(paths, owner, &[command])
}

fn require_proofs_once(paths: &[&str], owner: &str, expected: &[&str]) -> Result<()> {
    let report = affected_fixture(paths, &workspace_root()?.join("ci/proof.toml"))?;
    ensure!(
        array_len(&report, "unknown_files")? == 0,
        "unmapped input in {paths:?}"
    );
    let selected = scope(&report, owner)?;
    ensure!(array_len(selected, "matched_files")? == paths.len());
    let commands = selected
        .get("proof")
        .and_then(serde_json::Value::as_array)
        .context("proof commands")?;
    for &command in expected {
        ensure!(
            commands
                .iter()
                .filter(|value| value.as_str() == Some(command))
                .count()
                == 1,
            "{owner} must select {command} once for {paths:?}"
        );
    }
    Ok(())
}

// These suites once compiled as a single doc comment. A matching proof
// command alone cannot distinguish that case from a successful test run.
#[test]
fn affected_feature_and_content_suites_retain_test_functions() -> Result<()> {
    let root = workspace_root()?;
    for (path, scope, proof) in [
        (
            "crates/tokmd-analysis-types/tests/feature_stability_w53.rs",
            "analysis_receipt_types",
            "cargo test --locked -p tokmd-analysis-types --verbose",
        ),
        (
            "crates/tokmd-types/tests/feature_stability_w53.rs",
            "schema_contracts",
            "cargo test --locked -p tokmd-types --no-default-features --test feature_stability_w53 --verbose",
        ),
        (
            "crates/tokmd-analysis/src/content/tests/content_crate/boundary_w53.rs",
            "analysis_content_assets",
            "cargo test --locked -p tokmd-analysis --all-features content --verbose",
        ),
    ] {
        let suite = syn::parse_file(&fs::read_to_string(root.join(path))?)?;
        let has_test = suite.items.iter().any(|item| {
            let syn::Item::Fn(function) = item else {
                return false;
            };
            function
                .attrs
                .iter()
                .any(|attr| attr.path().is_ident("test"))
        });
        ensure!(has_test, "missing test functions in {path}");
        require_proof_once(&[path], scope, proof)?;
    }
    Ok(())
}

#[test]
fn native_path_controls_run_the_changed_integration_targets() -> Result<()> {
    require_proof_once(
        &[
            "crates/tokmd-model/src/rows/detection.rs",
            "crates/tokmd-model/tests/in_memory_rows_w82.rs",
        ],
        "native_source_identity",
        "cargo test --locked -p tokmd-model --test in_memory_rows_w82 --verbose",
    )?;
    require_proofs_once(
        &["crates/tokmd-analysis/tests/feature_gates_w71.rs"],
        "native_source_identity",
        &[
            "cargo test --locked -p tokmd-analysis --all-features --test feature_gates_w71 --verbose",
            "cargo test --locked -p tokmd-analysis --no-default-features --test feature_gates_w71 --verbose",
        ],
    )?;
    require_proof_once(
        &[
            "crates/tokmd-core/src/workflows/analyze/input.rs",
            "crates/tokmd-core/tests/in_memory_w80.rs",
            "crates/tokmd-core/tests/workflow_v2.rs",
        ],
        "tokmd_core_ffi",
        "cargo test --locked -p tokmd-core --features analysis --test in_memory_w80 --test workflow_v2 --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-core/tests/in_memory_w80.rs",
            "crates/tokmd-core/tests/workflow_v2.rs",
        ],
        "native_source_identity",
        "cargo test --locked -p tokmd-core --features git --test in_memory_w80 --test workflow_v2 --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd/tests/context_e2e.rs",
            "crates/tokmd/tests/context_source_paths.rs",
        ],
        "tokmd_context_handoff",
        "cargo test --locked -p tokmd --test context* --test deep_context_handoff_w51 --test handoff_* --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-model/src/native.rs",
            "crates/tokmd-model/tests/bdd_expanded.rs",
            "crates/tokmd-model/tests/deep.rs",
            "crates/tokmd-model/tests/deep_model_w49.rs",
            "crates/tokmd-model/tests/deep_w38.rs",
            "crates/tokmd-model/tests/deep_w67.rs",
            "crates/tokmd-model/tests/determinism_w40.rs",
            "crates/tokmd-model/tests/model_depth_w58.rs",
            "crates/tokmd-model/tests/snapshots.rs",
            "crates/tokmd-model/tests/snapshots/snapshots__file_rows_parents_only.snap",
            "crates/tokmd-model/tests/snapshots/snapshots__file_rows_separate.snap",
        ],
        "model_scan_path_normalization",
        "cargo test --locked -p tokmd-model --test bdd_expanded --test deep --test deep_model_w49 --test deep_w38 --test deep_w67 --test determinism_w40 --test model_depth_w58 --test snapshots --verbose",
    )?;
    Ok(())
}

#[test]
fn xtask_cli_changes_select_complete_test_binaries() -> Result<()> {
    let helper = "xtask/tests/support/xtask.rs";
    require_proofs_once(
        &[helper],
        "proof_control_plane",
        &[
            "cargo test -p xtask --test deep_w71 --verbose",
            "cargo test -p xtask --test xtask_contract_w65 --verbose",
            "cargo test -p xtask fixture_blob --verbose",
            "cargo test --locked -p xtask --test affected_w91 --test ci_actuals_w96 --test cli_recovery_routing_w905 --test proof_plan_w92 --test proof_policy_w90 --verbose",
        ],
    )?;
    for (owner, command) in [
        ("lint_policy", "cargo test -p xtask lint_policy --verbose"),
        ("no_panic_policy", "cargo test -p xtask no_panic --verbose"),
    ] {
        require_proof_once(&[helper], owner, command)?;
    }
    // Name filters miss the coverage receipt tests and three CI gate assertions.
    for path in [
        helper,
        "xtask/tests/ci_gate_contract_w102.rs",
        "xtask/tests/coverage_receipt_w95.rs",
        "xtask/tests/deep_w43.rs",
        "xtask/tests/deep_xtask_w52.rs",
        "xtask/tests/xtask_deep_w74.rs",
    ] {
        require_proof_once(
            &[path],
            "xtask_cli_tests",
            "cargo test --locked -p xtask --test ci_gate_contract_w102 --test coverage_receipt_w95 --test deep_w43 --test deep_xtask_w52 --test xtask_deep_w74 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn tool_schema_changes_select_the_producer_and_cli_clients() -> Result<()> {
    for path in [
        "crates/tokmd/src/tool_schema.rs",
        "crates/tokmd/src/cli/parser/tools.rs",
        "crates/tokmd/src/commands/tools.rs",
        "crates/tokmd/tests/cli_tools_e2e.rs",
        "crates/tokmd/tests/cli_tools_stdout.rs",
        "crates/tokmd/tests/tools_integration.rs",
    ] {
        require_proofs_once(
            &[path],
            "tokmd_tool_schemas",
            &[
                "cargo test --locked -p tokmd --lib tool_schema::tests:: --verbose",
                "cargo test --locked -p tokmd --test cli_tools_e2e --test cli_tools_stdout --test tools_integration --verbose",
            ],
        )?;
    }
    Ok(())
}

#[test]
fn native_source_identity_runs_the_receipt_and_consumer_tests() -> Result<()> {
    for path in [
        "crates/tokmd-core/src/context_git/repository.rs",
        "crates/tokmd-core/tests/support/git.rs",
    ] {
        require_proof_once(
            &[path],
            "tokmd_core_context_git",
            "cargo test -p tokmd-core --features git context_git --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-io-port/src/lib.rs",
        "crates/tokmd-io-port/src/source_path.rs",
        "crates/tokmd-io-port/tests/repo_snapshot.rs",
    ] {
        require_proof_once(
            &[path],
            "native_source_identity",
            "cargo test --locked -p tokmd-io-port --test repo_snapshot --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-scan/tests/in_memory_w80.rs",
        "crates/tokmd-scan/tests/snapshot_parity.rs",
        "crates/tokmd-scan/src/in_memory.rs",
    ] {
        require_proofs_once(
            &[path],
            "native_source_identity",
            &[
                "cargo test --locked -p tokmd-scan --lib in_memory::tests:: --verbose",
                "cargo test --locked -p tokmd-scan --test in_memory_w80 --test snapshot_parity --verbose",
            ],
        )?;
    }
    for path in [
        "crates/tokmd-model/src/native.rs",
        "crates/tokmd-model/tests/native_file_rows.rs",
        "crates/tokmd-io-port/src/source_path.rs",
    ] {
        require_proof_once(
            &[path],
            "native_source_identity",
            "cargo test --locked -p tokmd-model --test native_file_rows --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-core/src/context_git/mod.rs",
        "crates/tokmd-core/src/context_git/repository.rs",
        "crates/tokmd-git/src/lib.rs",
        "crates/tokmd-git/src/history.rs",
        "crates/tokmd-git/src/worktree.rs",
        "crates/tokmd-scan/src/ignore_patterns/explain.rs",
        "crates/tokmd/src/commands/handoff/capabilities.rs",
        "crates/tokmd/src/context_pack/sources.rs",
        "crates/tokmd/tests/source_path_identity.rs",
        "crates/tokmd/tests/source_path_identity/git.rs",
    ] {
        require_proof_once(
            &[path],
            "native_source_identity",
            "cargo test --locked -p tokmd --features git --test source_path_identity --verbose",
        )?;
    }
    require_proof_once(
        &["crates/tokmd-format/tests/export_dispatch_branches.rs"],
        "native_source_identity",
        "cargo test --locked -p tokmd-format --test export_dispatch_branches --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd-sensor/src/substrate_builder.rs"],
        "native_source_identity",
        "cargo test --locked -p tokmd-sensor --lib substrate_builder --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd-core/src/context_policy/mod.rs"],
        "native_source_identity",
        "cargo test --locked -p tokmd-core --lib context_policy --verbose",
    )?;
    Ok(())
}

#[test]
fn affected_core_ffi_parsers_check_standalone_feature_builds() -> Result<()> {
    let paths = [
        "crates/tokmd-core/src/ffi/parse.rs",
        "crates/tokmd-core/src/ffi/settings_parse.rs",
        "crates/tokmd-core/src/ffi/byte_mode.rs",
        "crates/tokmd-core/tests/archive_zip_ffi_bytemode.rs",
    ];
    require_proofs_once(
        &paths,
        "tokmd_core_ffi",
        &[
            "cargo clippy --locked -p tokmd-core --no-default-features --lib -- -D warnings",
            "cargo check --locked -p tokmd-core --no-default-features --features analysis --lib",
            "cargo test --locked -p tokmd-core --no-default-features --features archive-zip --doc",
            "cargo test --locked -p tokmd-core --no-default-features --features archive-zip --test archive_zip_ffi_bytemode --verbose",
            "cargo check --locked -p tokmd-core --no-default-features --features cockpit --lib",
        ],
    )
}

#[test]
fn affected_git_patch_sources_run_the_git_unit_suite() -> Result<()> {
    require_proof_once(
        &[
            "crates/tokmd-git/src/added_lines.rs",
            "crates/tokmd-git/src/lib.rs",
            "crates/tokmd-git/src/history.rs",
            "crates/tokmd-git/src/worktree.rs",
        ],
        "git_subprocess_boundary",
        "cargo test --locked -p tokmd-git --lib --verbose",
    )
}

#[test]
fn format_receipt_changes_run_their_complete_test_targets() -> Result<()> {
    for path in [
        "crates/tokmd-format/tests/format_contract_w64.rs",
        "crates/tokmd-format/tests/format_depth_w58.rs",
        "crates/tokmd-format/tests/format_roundtrip_w52.rs",
        "crates/tokmd-format/tests/format_snapshot_w58.rs",
    ] {
        require_proof_once(
            &[path],
            "format_table_tests",
            "cargo test --locked -p tokmd-format --all-features --test format_contract_w64 --test format_depth_w58 --test format_roundtrip_w52 --test format_snapshot_w58 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-format/tests/fuzz_w73.rs",
        "crates/tokmd-format/tests/mutation_coverage_w50.rs",
        "crates/tokmd-format/tests/schema_output_w53.rs",
    ] {
        require_proof_once(
            &[path],
            "format_record_tests",
            "cargo test --locked -p tokmd-format --all-features --test fuzz_w73 --test mutation_coverage_w50 --test schema_output_w53 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-format/tests/snapshot_deep.rs",
        "crates/tokmd-format/tests/snapshot_format_w50.rs",
        "crates/tokmd-format/tests/snapshot_w40.rs",
        "crates/tokmd-format/tests/snapshot_w70.rs",
    ] {
        require_proof_once(
            &[path],
            "format_snapshot_tests",
            "cargo test --locked -p tokmd-format --all-features --test snapshot_deep --test snapshot_format_w50 --test snapshot_w40 --test snapshot_w70 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn format_unit_and_analysis_changes_cover_both_fun_configurations() -> Result<()> {
    for path in [
        "crates/tokmd-format/src/analysis/html/mod.rs",
        "crates/tokmd-format/src/analysis/tests.rs",
        "crates/tokmd-format/src/summary.rs",
    ] {
        require_proof_once(
            &[path],
            "format_unit_tests",
            "cargo test --locked -p tokmd-format --all-features --lib --verbose",
        )?;
    }
    require_proof_once(
        &["crates/tokmd-format/src/analysis/tests.rs"],
        "format_disabled_renderers",
        "cargo test --locked -p tokmd-format --no-default-features --lib no_fun --verbose",
    )?;
    for path in [
        "crates/tokmd-format/tests/analysis_format.rs",
        "crates/tokmd-format/tests/analysis_format/render_fun.rs",
    ] {
        require_proof_once(
            &[path],
            "format_analysis_fun_tests",
            "cargo test --locked -p tokmd-format --features fun --test analysis_format render_fun:: --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn format_rendering_and_export_changes_run_each_integration_target() -> Result<()> {
    for path in [
        "crates/tokmd-format/tests/bdd.rs",
        "crates/tokmd-format/tests/bdd_rendering.rs",
        "crates/tokmd-format/tests/deep_w38.rs",
        "crates/tokmd-format/tests/deep_w67.rs",
    ] {
        require_proof_once(
            &[path],
            "format_rendering_tests",
            "cargo test --locked -p tokmd-format --all-features --test bdd --test bdd_rendering --test deep_w38 --test deep_w67 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-format/tests/determinism_w40.rs",
        "crates/tokmd-format/tests/determinism_w42.rs",
        "crates/tokmd-format/tests/determinism_w66.rs",
        "crates/tokmd-format/tests/feature_stability_w53.rs",
    ] {
        require_proof_once(
            &[path],
            "format_stability_tests",
            "cargo test --locked -p tokmd-format --all-features --test determinism_w40 --test determinism_w42 --test determinism_w66 --test feature_stability_w53 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-format/tests/diff_deep.rs",
        "crates/tokmd-format/tests/edge_w76.rs",
        "crates/tokmd-format/tests/error_cases.rs",
        "crates/tokmd-format/tests/export_deep.rs",
    ] {
        require_proof_once(
            &[path],
            "format_export_tests",
            "cargo test --locked -p tokmd-format --all-features --test diff_deep --test edge_w76 --test error_cases --test export_deep --verbose",
        )?;
    }
    require_proof_once(
        &["crates/tokmd-format/tests/feature_stability_w53.rs"],
        "format_without_optional_features",
        "cargo test --locked -p tokmd-format --no-default-features --test feature_stability_w53 --verbose",
    )?;
    Ok(())
}

#[test]
fn cli_receipt_changes_select_their_own_test_targets() -> Result<()> {
    for path in [
        "crates/tokmd/tests/cli_comprehensive.rs",
        "crates/tokmd/tests/cli_e2e_w42.rs",
        "crates/tokmd/tests/cli_e2e_w58.rs",
        "crates/tokmd/tests/cli_e2e_w69.rs",
        "crates/tokmd/tests/cli_pipeline_e2e_w54.rs",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/support/lang_exclusion.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
    ] {
        require_proof_once(
            &[path],
            "cli_inventory_reports",
            "cargo test --locked -p tokmd --all-features --test cli_comprehensive --test cli_e2e_w42 --test cli_e2e_w58 --test cli_e2e_w69 --test cli_pipeline_e2e_w54 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/cli_determinism_e2e_w54.rs",
        "crates/tokmd/tests/cli_e2e_w65.rs",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/support/lang_exclusion.rs",
        "crates/tokmd/tests/support/row_totals.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
    ] {
        require_proof_once(
            &[path],
            "cli_inventory_ordering",
            "cargo test --locked -p tokmd --all-features --test cli_determinism_e2e_w54 --test cli_e2e_w65 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/cli_output_formats.rs",
        "crates/tokmd/tests/cli_output_formats_w66.rs",
        "crates/tokmd/tests/cli_scan_options_w66.rs",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/support/lang_exclusion.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
    ] {
        require_proof_once(
            &[path],
            "cli_inventory_formats",
            "cargo test --locked -p tokmd --all-features --test cli_output_formats --test cli_output_formats_w66 --test cli_scan_options_w66 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/cli_error_paths_w51.rs",
        "crates/tokmd/tests/cli_errors_w66.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
    ] {
        require_proof_once(
            &[path],
            "cli_error_cases",
            "cargo test --locked -p tokmd --all-features --test cli_error_paths_w51 --test cli_errors_w66 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn cli_fixture_changes_select_shared_consumers_and_disabled_features() -> Result<()> {
    for path in [
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
    ] {
        require_proof_once(
            &[path],
            "cli_shared_export_inputs",
            "cargo test --locked -p tokmd --all-features --test cli_e2e --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
    ] {
        require_proof_once(
            &[path],
            "cli_shared_data_inputs",
            "cargo test --locked -p tokmd --all-features --test cli_badge_e2e --test cli_error_help_w73 --test cli_init_e2e --test cli_snapshot_golden --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/cli_init_e2e.rs",
        "crates/tokmd/tests/cli_output_formats.rs",
        "crates/tokmd/tests/cli_scan_options_w66.rs",
        "crates/tokmd/tests/cli_snapshot_golden.rs",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/support/lang_exclusion.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/snapshots/cli_snapshot_golden__help.snap",
    ] {
        require_proof_once(
            &[path],
            "cli_without_defaults",
            "cargo test --locked -p tokmd --no-default-features --test cli_init_e2e --test cli_output_formats --test cli_scan_options_w66 --test cli_snapshot_golden --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn cli_diff_and_report_changes_select_their_consumers() -> Result<()> {
    for path in [
        "crates/tokmd/tests/baseline_integration.rs",
        "crates/tokmd/tests/baseline_w71.rs",
        "crates/tokmd/tests/bdd_lang_scenarios_w50.rs",
        "crates/tokmd/tests/bdd_module_scenarios_w50.rs",
        "crates/tokmd/tests/json_output.rs",
        "crates/tokmd/tests/markdown_output.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_baseline_and_reports",
            "cargo test --locked -p tokmd --all-features --test baseline_integration --test baseline_w71 --test bdd_lang_scenarios_w50 --test bdd_module_scenarios_w50 --test json_output --test markdown_output --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/bdd_diff_scenarios_w50.rs",
        "crates/tokmd/tests/bdd_scenarios_w71.rs",
        "crates/tokmd/tests/bdd_scenarios_w75.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_scenario_receipts",
            "cargo test --locked -p tokmd --all-features --test bdd_diff_scenarios_w50 --test bdd_scenarios_w71 --test bdd_scenarios_w75 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/bdd_export_scenarios_w50.rs",
        "crates/tokmd/tests/deep_cli_formats_w49.rs",
        "crates/tokmd/tests/regression_suite_w52.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_export_receipts",
            "cargo test --locked -p tokmd --all-features --test bdd_export_scenarios_w50 --test deep_cli_formats_w49 --test regression_suite_w52 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_shared_receipt_commands",
            "cargo test --locked -p tokmd --all-features --test deep_cli_complex_w48 --test run_diff --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn cli_determinism_and_regression_changes_select_their_test_binaries() -> Result<()> {
    let policy = workspace_root()?.join("ci/proof.toml");
    let targets = [
        "determinism",
        "determinism_hardening_w51",
        "receipt_contracts_w72",
        "regression_prevention_w55",
    ];
    let receipt_clients = ["determinism", "determinism_hardening_w51"];
    let check = |path: &str, expected: &[&str]| -> Result<()> {
        let report = affected_fixture(&[path], &policy)?;
        ensure!(array_len(&report, "unknown_files")? == 0, "unmapped {path}");
        ensure!(array_len(&report, "scopes")? > 0);
        for target in targets {
            let owner = format!("cli_{target}");
            if !expected.contains(&target) {
                ensure!(scope(&report, &owner).is_err(), "{path} selected {owner}");
                continue;
            }
            let selected = scope(&report, &owner)?;
            ensure!(selected.get("matched_files") == Some(&serde_json::json!([path])));
            let mut commands = vec![format!(
                "cargo test --locked -p tokmd --all-features --test {target} --verbose"
            )];
            // The other three test binaries require the analysis feature.
            if target == "determinism" {
                commands.push(
                    "cargo test --locked -p tokmd --no-default-features --test determinism --verbose"
                        .to_owned(),
                );
            }
            ensure!(
                selected.get("proof") == Some(&serde_json::json!(commands)),
                "{owner}"
            );
        }
        Ok(())
    };

    for target in targets {
        check(&format!("crates/tokmd/tests/{target}.rs"), &[target])?;
    }
    for input in ["common/mod.rs", "data/mixed.md"] {
        check(&format!("crates/tokmd/tests/{input}"), &targets)?;
    }
    for input in ["no-overrides.toml", "receipt_cmd.rs", "scoped.rs"] {
        check(
            &format!("crates/tokmd/tests/support/{input}"),
            &receipt_clients,
        )?;
    }
    check("crates/tokmd/tests/support/fixture_export.rs", &[])?;
    check("crates/tokmd/tests/full_pipeline_w55.rs", &[])
}

#[test]
fn cli_stability_and_table_changes_select_their_consumers() -> Result<()> {
    for path in [
        "crates/tokmd/tests/determinism_hardening.rs",
        "crates/tokmd/tests/determinism_w40.rs",
        "crates/tokmd/tests/determinism_w70.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/support/stability.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_determinism_receipts",
            "cargo test --locked -p tokmd --all-features --test determinism_hardening --test determinism_w40 --test determinism_w70 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/stability.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_determinism_inputs",
            "cargo test --locked -p tokmd --all-features --test determinism_regression --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/diff_deep_w77.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_live_diff",
            "cargo test --locked -p tokmd --all-features --test diff_deep_w77 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/diff_w71.rs",
        "crates/tokmd/tests/common/mod.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_file_diff",
            "cargo test --locked -p tokmd --all-features --test diff_w71 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/output_formats_w76.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_output_tables",
            "cargo test --locked -p tokmd --all-features --test output_formats_w76 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn cli_receipt_inputs_keep_independent_targets_without_defaults() -> Result<()> {
    for path in [
        "crates/tokmd/tests/bdd_export_scenarios_w50.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_export_without_defaults",
            "cargo test --locked -p tokmd --no-default-features --test bdd_export_scenarios_w50 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/bdd_lang_scenarios_w50.rs",
        "crates/tokmd/tests/bdd_module_scenarios_w50.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_reports_without_defaults",
            "cargo test --locked -p tokmd --no-default-features --test bdd_lang_scenarios_w50 --test bdd_module_scenarios_w50 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/determinism_hardening.rs",
        "crates/tokmd/tests/determinism_w40.rs",
        "crates/tokmd/tests/determinism_w70.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/inventory.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/support/stability.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_determinism_without_defaults",
            "cargo test --locked -p tokmd --no-default-features --test determinism_hardening --test determinism_w40 --test determinism_w70 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn cli_command_and_handoff_inputs_select_receivers() -> Result<()> {
    for path in [
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_cockpit_and_tools_inputs",
            "cargo test --locked -p tokmd --all-features --test cockpit_cli_w71 --test cockpit_cli_w75 --test tools_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_review_packet_inputs",
            "cargo test --locked -p tokmd --all-features --test cockpit_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/bundle_checks.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/support/selection.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_context_command_inputs",
            "cargo test --locked -p tokmd --all-features --test context_cli_w73 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/bundle_checks.rs",
        "crates/tokmd/tests/support/handoff_map.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/support/selection.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_handoff_bundle_inputs",
            "cargo test --locked -p tokmd --all-features --test context_handoff_deep --test handoff_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/support/selection.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_context_selection_inputs",
            "cargo test --locked -p tokmd --all-features --test context_w71 --test deep_context_handoff_w51 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn cli_packet_and_sensor_inputs_select_receivers() -> Result<()> {
    for path in [
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_run_receipt_inputs",
            "cargo test --locked -p tokmd --all-features --test deep_run_cockpit_w52 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/schemas/evidence-packet.schema.json",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_evidence_index_inputs",
            "cargo test --locked -p tokmd --all-features --test evidence_packet_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/schemas/tokmd-packets.schema.json",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "fixtures/tokmd-packets/minimal/cards.json",
        "fixtures/tokmd-packets/minimal/manual-candidates.json",
        "fixtures/tokmd-packets/minimal/tokmd-packets.json",
        "fixtures/tokmd-packets/sibling-derived/cards.json",
        "fixtures/tokmd-packets/sibling-derived/manual-candidates.json",
        "fixtures/tokmd-packets/sibling-derived/tokmd-packets.json",
    ] {
        require_proof_once(
            &[path],
            "cli_render_packet_inputs",
            "cargo test --locked -p tokmd --all-features --test render_packets_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/sensor_bundle.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_sensor_receipt_inputs",
            "cargo test --locked -p tokmd --all-features --test sensor_cli_w71 --test sensor_integration --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn cli_receiver_inputs_retain_reduced_feature_contracts() -> Result<()> {
    for path in [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/context_cli_w73.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/bundle_checks.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/support/selection.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_context_without_defaults",
            "cargo test --locked -p tokmd --no-default-features --test context_cli_w73 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/context_w71.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/support/selection.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_context_ranking_without_defaults",
            "cargo test --locked -p tokmd --no-default-features --test context_w71 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/schemas/evidence-packet.schema.json",
        "crates/tokmd/tests/evidence_packet_integration.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_evidence_without_git",
            "cargo test --locked -p tokmd --no-default-features --test evidence_packet_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/schemas/tokmd-packets.schema.json",
        "crates/tokmd/tests/render_packets_integration.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "fixtures/tokmd-packets/minimal/tokmd-packets.json",
    ] {
        require_proof_once(
            &[path],
            "cli_render_without_analysis",
            "cargo test --locked -p tokmd --no-default-features --test render_packets_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd/tests/tools_integration.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_tools_without_defaults",
            "cargo test --locked -p tokmd --no-default-features --test tools_integration --verbose",
        )?;
    }
    for path in [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/deep_run_cockpit_w52.rs",
        "crates/tokmd/tests/support/export_jsonl.rs",
        "crates/tokmd/tests/support/fixture_export.rs",
        "crates/tokmd/tests/support/no-overrides.toml",
        "crates/tokmd/tests/support/receipt_cmd.rs",
        "crates/tokmd/tests/support/scoped.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_run_without_git",
            "cargo test --locked -p tokmd --no-default-features --features analysis --test deep_run_cockpit_w52 --verbose",
        )?;
    }
    Ok(())
}

// A single Git fixture covers every scope. Compare the actual file sets, since
// checking only the union of commands can hide a broken individual route.
#[test]
fn cli_integration_inputs_select_their_suites_and_features() -> Result<()> {
    struct Route {
        name: &'static str,
        paths: &'static [&'static str],
        commands: &'static [&'static str],
    }
    let routes = [
        Route {
            name: "cli_dependency_boundaries",
            paths: &["crates/tokmd/tests/boundary_verification.rs"],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test boundary_verification --verbose",
            ],
        },
        Route {
            name: "cli_init_and_integration_inputs",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test cross_crate_integration_w50 --test init_cli_w76 --verbose",
            ],
        },
        Route {
            name: "cli_cross_crate_reports",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/cross_crate_w58.rs",
                "crates/tokmd/tests/cross_crate_w66.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test cross_crate_w58 --test cross_crate_w66 --verbose",
                "cargo test --locked -p tokmd --no-default-features --test cross_crate_w58 --test cross_crate_w66 --verbose",
            ],
        },
        Route {
            name: "cli_export_feature_inputs",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/cyclonedx_integration.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/feature_gate_cli_w53.rs",
                "crates/tokmd/tests/support/fixture_export.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test cyclonedx_integration --test feature_gate_cli_w53 --verbose",
            ],
        },
        Route {
            name: "cli_doc_recipes",
            paths: &[
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &["cargo test --locked -p tokmd --all-features --test docs --verbose"],
        },
        Route {
            name: "cli_errors_and_help",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/docs_sync_w72.rs",
                "crates/tokmd/tests/error_handling.rs",
                "crates/tokmd/tests/error_handling_w70.rs",
                "crates/tokmd/tests/feature_gates_w71.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test docs_sync_w72 --test error_handling --test error_handling_w70 --test feature_gates_w71 --verbose",
                "cargo test --locked -p tokmd --no-default-features --features analysis --test docs_sync_w72 --test error_handling --test error_handling_w70 --test feature_gates_w71 --verbose",
            ],
        },
        Route {
            name: "cli_extended_inventory",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/e2e_extended.rs",
                "crates/tokmd/tests/support/export_jsonl.rs",
                "crates/tokmd/tests/support/fixture_export.rs",
                "crates/tokmd/tests/support/inventory.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/row_totals.rs",
                "crates/tokmd/tests/support/scoped.rs",
                "crates/tokmd/tests/support/stability.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test e2e_extended --verbose",
                "cargo test --locked -p tokmd --no-default-features --features analysis --test e2e_extended --verbose",
            ],
        },
        Route {
            name: "cli_golden_receipts",
            paths: &[
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/snapshots/integration__golden_export_jsonl.snap",
                "crates/tokmd/tests/snapshots/integration__golden_export_redacted.snap",
                "crates/tokmd/tests/snapshots/integration__golden_lang_json.snap",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
            ],
            commands: &["cargo test --locked -p tokmd --all-features --test integration --verbose"],
        },
        Route {
            name: "cli_integration_w40_inputs",
            paths: &[
                "crates/tokmd/tests/support/export_jsonl.rs",
                "crates/tokmd/tests/support/fixture_export.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test integration_w40 --verbose",
            ],
        },
        Route {
            name: "cli_integration_w70_inputs",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/integration_w70.rs",
                "crates/tokmd/tests/support/export_jsonl.rs",
                "crates/tokmd/tests/support/fixture_export.rs",
                "crates/tokmd/tests/support/inventory.rs",
                "crates/tokmd/tests/support/lang_exclusion.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/row_totals.rs",
                "crates/tokmd/tests/support/scoped.rs",
                "crates/tokmd/tests/support/stability.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test integration_w70 --verbose",
                "cargo test --locked -p tokmd --no-default-features --features analysis --test integration_w70 --verbose",
            ],
        },
        Route {
            name: "cli_schema_fixture",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &["cargo test --locked -p tokmd --all-features --test schema_sync --verbose"],
        },
        Route {
            name: "cli_smoke_inputs",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/smoke_e2e.rs",
                "crates/tokmd/tests/support/lang_exclusion.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/row_totals.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --all-features --test smoke_e2e --verbose",
                "cargo test --locked -p tokmd --no-default-features --features analysis --test smoke_e2e --verbose",
            ],
        },
        Route {
            name: "cli_schema_and_boundaries_without_defaults",
            paths: &[
                "crates/tokmd/tests/boundary_verification.rs",
                "crates/tokmd/tests/schema_doc_sync.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --test boundary_verification --test schema_doc_sync --verbose",
            ],
        },
        Route {
            name: "cli_init_and_integration_without_defaults",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/cross_crate_integration_w50.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/init_cli_w76.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --test cross_crate_integration_w50 --test init_cli_w76 --verbose",
            ],
        },
        Route {
            name: "cli_cyclonedx_without_defaults",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/cyclonedx_integration.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/support/fixture_export.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --test cyclonedx_integration --verbose",
            ],
        },
        Route {
            name: "cli_schema_sync_without_defaults",
            paths: &[
                "crates/tokmd/schemas/schema.json",
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/schema_sync.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --test schema_sync --verbose",
            ],
        },
        Route {
            name: "cli_doc_recipes_without_git",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/docs.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --features analysis --test docs --verbose",
            ],
        },
        Route {
            name: "cli_feature_contracts_without_git",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/feature_gate_cli_w53.rs",
                "crates/tokmd/tests/support/fixture_export.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --features analysis --test feature_gate_cli_w53 --verbose",
            ],
        },
        Route {
            name: "cli_gate_without_git",
            paths: &["crates/tokmd/tests/gate_integration.rs"],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --features analysis --test gate_integration --verbose",
            ],
        },
        Route {
            name: "cli_golden_receipts_without_git",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/integration.rs",
                "crates/tokmd/tests/snapshots/integration__golden_export_jsonl.snap",
                "crates/tokmd/tests/snapshots/integration__golden_export_redacted.snap",
                "crates/tokmd/tests/snapshots/integration__golden_lang_json.snap",
                "crates/tokmd/tests/snapshots/integration__golden_module_json.snap",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --features analysis --test integration --verbose",
            ],
        },
        Route {
            name: "cli_integration_w40_without_git",
            paths: &[
                "crates/tokmd/tests/common/mod.rs",
                "crates/tokmd/tests/data/mixed.md",
                "crates/tokmd/tests/data/src/main.rs",
                "crates/tokmd/tests/integration_w40.rs",
                "crates/tokmd/tests/support/export_jsonl.rs",
                "crates/tokmd/tests/support/fixture_export.rs",
                "crates/tokmd/tests/support/no-overrides.toml",
                "crates/tokmd/tests/support/receipt_cmd.rs",
                "crates/tokmd/tests/support/scoped.rs",
            ],
            commands: &[
                "cargo test --locked -p tokmd --no-default-features --features analysis --test integration_w40 --verbose",
            ],
        },
    ];
    let mut paths: Vec<_> = routes
        .iter()
        .flat_map(|route| route.paths.iter().copied())
        .collect();
    paths.sort_unstable();
    paths.dedup();
    let report = affected_fixture(&paths, &workspace_root()?.join("ci/proof.toml"))?;
    ensure!(array_len(&report, "unknown_files")? == 0);
    for route in routes {
        let selected = scope(&report, route.name)?;
        ensure!(
            selected.get("matched_files") == Some(&serde_json::json!(route.paths)),
            "wrong integration inputs for {}: {selected}",
            route.name
        );
        let commands = selected
            .get("proof")
            .and_then(serde_json::Value::as_array)
            .context("integration proof commands")?;
        for &command in route.commands {
            ensure!(
                commands
                    .iter()
                    .filter(|value| value.as_str() == Some(command))
                    .count()
                    == 1,
                "{} must select {command} once",
                route.name
            );
        }
    }
    Ok(())
}

#[test]
fn format_fun_changes_keep_the_feature_enabled_glob() -> Result<()> {
    for path in [
        "crates/tokmd-format/tests/common/midi_events.rs",
        "crates/tokmd-format/tests/fun_midi_edge_w59.rs",
    ] {
        require_proof_once(
            &[path],
            "format_fun_outputs",
            "cargo test --locked -p tokmd-format --features fun --test fun_* --verbose",
        )?;
        let report = affected_fixture(&[path], &workspace_root()?.join("ci/proof.toml"))?;
        let scopes = report
            .get("scopes")
            .and_then(serde_json::Value::as_array)
            .context("missing proof scopes")?;
        for scope in scopes {
            let name = scope
                .get("name")
                .and_then(serde_json::Value::as_str)
                .context("missing scope name")?;
            ensure!(
                !matches!(
                    name,
                    "format_table_tests" | "format_snapshot_tests" | "format_record_tests"
                ),
                "fun input should not select {name}"
            );
        }
    }

    Ok(())
}

#[test]
fn affected_cyclonedx_snapshots_run_their_format_tests() -> Result<()> {
    require_proof_once(
        &[
            "crates/tokmd-format/tests/common/mod.rs",
            "crates/tokmd-format/tests/deep_format_w47.rs",
            "crates/tokmd-format/tests/format_depth_w63.rs",
            "crates/tokmd-format/tests/format_tests.rs",
            "crates/tokmd-format/tests/snapshot_w45.rs",
            "crates/tokmd-format/tests/snapshot_w74.rs",
            "crates/tokmd-format/tests/snapshots/format_tests__cyclonedx_snapshot_deterministic.snap",
        ],
        "format_core_outputs",
        "cargo test --locked -p tokmd-format --test deep_format_w47 --test format_depth_w63 --test format_tests --test snapshot_w45 --test snapshot_w74 --verbose",
    )
}

#[test]
fn affected_cli_recovery_and_determinism_select_their_analysis_tests() -> Result<()> {
    let paths = [
        "crates/tokmd/tests/determinism_regression.rs",
        "crates/tokmd/tests/json_parse_recovery_w904.rs",
    ];
    let command = "cargo test --locked -p tokmd --features analysis --test determinism_regression --test json_parse_recovery_w904 --verbose";
    for path in paths {
        require_proof_once(&[path], "tokmd_cli", command)?;
    }
    require_proof_once(&paths, "tokmd_cli", command)
}

#[test]
fn affected_browser_zip_guide_selects_the_documentation_check() -> Result<()> {
    require_proof_once(
        &["docs/browser-zip-smoke.md"],
        "user_guides",
        "cargo xtask docs --check",
    )
}

#[test]
fn affected_preset_guides_select_the_documentation_check() -> Result<()> {
    require_proof_once(
        &["docs/design.md", "docs/explanation.md"],
        "project_truth_docs",
        "cargo xtask docs --check",
    )
}

#[test]
fn affected_packet_sources_and_dispatch_select_the_verifier_and_producer() -> Result<()> {
    let paths = [
        "xtask/Cargo.toml",
        "xtask/src/cli.rs",
        "xtask/src/main.rs",
        "xtask/src/tasks/mod.rs",
        "xtask/src/tasks/review_packet_check.rs",
        "xtask/src/tasks/review_packet_check/files.rs",
    ];
    let scope = "review_packet_verifier";
    for path in paths {
        require_proof_once(
            &[path],
            scope,
            "cargo test --locked -p xtask --bin xtask review_packet --verbose",
        )?;
    }
    require_proof_once(
        &paths,
        scope,
        "cargo test --locked -p tokmd-cockpit --test bdd --verbose",
    )
}

#[test]
fn affected_evidence_packet_schema_selects_the_handoff_reader() -> Result<()> {
    for path in [
        "crates/tokmd/schemas/evidence-packet.schema.json",
        "crates/tokmd/src/commands/handoff/output/linked_evidence/evidence_packet.rs",
    ] {
        require_proof_once(
            &[path],
            "tokmd_context_handoff",
            "cargo test --locked -p tokmd --lib commands::handoff:: --verbose",
        )?;
    }
    Ok(())
}

// A scope match alone can still select zero of the tests in a changed
// integration binary when the proof filters by function name.
#[test]
fn affected_language_aggregation_runs_scanner_and_row_contracts() -> Result<()> {
    for path in [
        "crates/tokmd-model/src/children.rs",
        "crates/tokmd-model/tests/model_tests.rs",
        "crates/tokmd-model/tests/module_conservation.rs",
    ] {
        require_proof_once(
            &[path],
            "model_scan_path_normalization",
            "cargo test --locked -p tokmd-model --test model_tests --test module_conservation --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn affected_integration_changes_select_complete_test_binaries() -> Result<()> {
    require_proof_once(
        &["crates/tokmd-model/tests/from_rows_api_w78.rs"],
        "model_scan_path_normalization",
        "cargo test --locked -p tokmd-model --test from_rows_api_w78 --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd-scan/tests/walk_w74.rs"],
        "model_scan_path_normalization",
        "cargo test --locked -p tokmd-scan --test walk_w74 --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd-scan/src/roots.rs"],
        "model_scan_path_normalization",
        "cargo test --locked -p tokmd-scan --lib roots:: --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-scan/tests/deep.rs",
            "crates/tokmd-scan/tests/error_cases.rs",
            "crates/tokmd-scan/tests/error_boundary.rs",
            "crates/tokmd-scan/tests/error_edge_w73.rs",
            "crates/tokmd-scan/tests/error_handling.rs",
            "crates/tokmd-scan/tests/scan_depth_w63.rs",
        ],
        "model_scan_path_normalization",
        "cargo test --locked -p tokmd-scan --test deep --test error_cases --test error_boundary --test error_edge_w73 --test error_handling --test scan_depth_w63 --verbose",
    )?;
    for path in [
        "crates/tokmd-core/tests/ffi_parity_w53.rs",
        "crates/tokmd-core/tests/proptest_expansion_w50.rs",
    ] {
        require_proof_once(
            &[path],
            "tokmd_core_ffi",
            "cargo test --locked -p tokmd-core --test ffi_parity_w53 --test proptest_expansion_w50",
        )?;
    }
    require_proof_once(
        &["crates/tokmd-core/tests/diff_run_artifacts.rs"],
        "tokmd_core_ffi",
        "cargo test --locked -p tokmd-core --test diff_run_artifacts --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd/tests/cli_check_ignore_git_negation.rs",
            "crates/tokmd/tests/cli_error_help_w73.rs",
            "crates/tokmd/tests/cli_help_contract_w108.rs",
            "crates/tokmd/src/cli/parser/analysis.rs",
            "docs/reference-cli.md",
            "crates/tokmd/tests/cli_explicit_input_recovery.rs",
            "crates/tokmd/tests/run_diff.rs",
        ],
        "tokmd_cli",
        "cargo test --locked -p tokmd --test cli_check_ignore_git_negation --test cli_error_help_w73 --test cli_help_contract_w108 --test cli_explicit_input_recovery --test run_diff --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd/tests/cli_scan_directory_errors.rs",
            "crates/tokmd/tests/cli_scan_incomplete_output.rs",
            "crates/tokmd/tests/cli_scan_roots.rs",
        ],
        "scan_completeness",
        "cargo test --locked -p tokmd --test cli_scan_directory_errors --test cli_scan_incomplete_output --test cli_scan_roots --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd/src/context_pack.rs"],
        "tokmd_context_handoff",
        "cargo test --locked -p tokmd --lib context_pack --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd/src/commands/handoff/intelligence.rs"],
        "tokmd_context_handoff",
        "cargo test --locked -p tokmd --lib commands::handoff:: --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd/tests/context_budget_accounting.rs",
            "crates/tokmd/tests/context_budget_guidance.rs",
            "crates/tokmd/tests/context_cli_w73.rs",
            "crates/tokmd/tests/context_destinations/identity.rs",
            "crates/tokmd/tests/context_destinations/preflight.rs",
            "crates/tokmd/tests/context_destinations/recovery.rs",
            "crates/tokmd/tests/context_e2e.rs",
            "crates/tokmd/tests/context_empty_bundle.rs",
            "crates/tokmd/tests/context_handoff_deep.rs",
            "crates/tokmd/tests/context_head_tail_bounds.rs",
            "crates/tokmd/tests/context_required_reads.rs",
            "crates/tokmd/tests/context_w71.rs",
            "crates/tokmd/tests/deep_context_handoff_w51.rs",
            "crates/tokmd/tests/handoff_integration.rs",
            "crates/tokmd/tests/handoff_w71.rs",
        ],
        "tokmd_context_handoff",
        "cargo test --locked -p tokmd --test context* --test deep_context_handoff_w51 --test handoff_* --verbose",
    )?;
    require_proof_once(
        &[
            "xtask/tests/affected_w91.rs",
            "xtask/tests/ci_actuals_w96.rs",
            "xtask/tests/cli_recovery_routing_w905.rs",
            "xtask/tests/proof_plan_w92.rs",
            "xtask/tests/proof_policy_w90.rs",
        ],
        "proof_control_plane",
        "cargo test --locked -p xtask --test affected_w91 --test ci_actuals_w96 --test cli_recovery_routing_w905 --test proof_plan_w92 --test proof_policy_w90 --verbose",
    )?;
    Ok(())
}

#[test]
fn analysis_report_inputs_run_full_suites_and_disabled_features() -> Result<()> {
    let paths = [
        "crates/tokmd-analysis/tests/capability_reporting_w53.rs",
        "crates/tokmd-analysis/tests/determinism.rs",
        "crates/tokmd-analysis/tests/enricher_pipeline.rs",
        "crates/tokmd-analysis/tests/orchestration.rs",
        "crates/tokmd-analysis/tests/synthetic_private_key_security_pipeline.rs",
    ];
    let command = "cargo test --locked -p tokmd-analysis --all-features --test capability_reporting_w53 --test determinism --test enricher_pipeline --test orchestration --test synthetic_private_key_security_pipeline --verbose";
    for path in paths {
        require_proof_once(&[path], "analysis_report_contracts", command)?;
    }
    require_proof_once(&paths, "analysis_report_contracts", command)?;
    require_proof_once(
        &["crates/tokmd-analysis/tests/feature_matrix.rs"],
        "analysis_disabled_features",
        "cargo test --locked -p tokmd-analysis --no-default-features --test feature_matrix --verbose",
    )
}

#[test]
fn cli_unit_inputs_run_the_full_library() -> Result<()> {
    let paths = [
        "crates/tokmd/src/cli/parser.rs",
        "crates/tokmd/src/cli/parser/analysis.rs",
        "crates/tokmd/src/cli/parser/commands.rs",
        "crates/tokmd/src/cli/parser/diff.rs",
        "crates/tokmd/src/cli/parser/evidence_packet.rs",
        "crates/tokmd/src/cli/parser/packet.rs",
        "crates/tokmd/src/cli/parser/render.rs",
        "crates/tokmd/src/cli/parser/syntax.rs",
        "crates/tokmd/src/commands/check_ignore.rs",
        "crates/tokmd/src/commands/gate/policy.rs",
        "crates/tokmd/src/commands/render.rs",
        "crates/tokmd/src/commands/sensor/findings.rs",
        "crates/tokmd/src/commands/sensor/gates.rs",
        "crates/tokmd/src/interactive/wizard.rs",
    ];
    let command = "cargo test --locked -p tokmd --all-features --lib --verbose";
    for path in paths {
        require_proof_once(&[path], "cli_unit_contracts", command)?;
    }
    require_proof_once(&paths, "cli_unit_contracts", command)?;

    // Keep one coverage job and one mutation command per input in the existing scope.
    let report = affected_fixture(&paths, &workspace_root()?.join("ci/proof.toml"))?;
    for (owner, enabled) in [("tokmd_cli", true), ("cli_unit_contracts", false)] {
        let selected = scope(&report, owner)?;
        ensure!(array_len(selected, "matched_files")? == paths.len());
        ensure!(selected.get("packages") == Some(&serde_json::json!(["tokmd"])));
        for flag in ["coverage", "mutation"] {
            ensure!(
                selected.get(flag).and_then(serde_json::Value::as_bool) == Some(enabled),
                "{owner} must set {flag} to {enabled} for CLI unit inputs"
            );
        }
    }
    Ok(())
}

#[test]
fn analysis_file_scopes_run_the_library_with_walk() -> Result<()> {
    let paths = ["crates/tokmd-analysis/src/analysis/files.rs"];
    require_proof_once(
        &paths,
        "analysis_file_scopes",
        "cargo test --locked -p tokmd-analysis --all-features --lib analysis::files:: --verbose",
    )?;
    let report = affected_fixture(&paths, &workspace_root()?.join("ci/proof.toml"))?;
    for (name, measured) in [
        ("analysis_orchestration", true),
        ("analysis_file_scopes", false),
    ] {
        let selected = scope(&report, name)?;
        for flag in ["coverage", "mutation"] {
            ensure!(
                selected.get(flag).and_then(serde_json::Value::as_bool) == Some(measured),
                "{name} must set {flag} to {measured} for file inventory"
            );
        }
    }
    Ok(())
}

#[test]
fn analysis_grid_runs_preset_lookups_without_repeating_measurement() -> Result<()> {
    let policy = workspace_root()?.join("ci/proof.toml");
    for path in [
        "crates/tokmd-analysis/src/grid/presets.rs",
        "crates/tokmd-analysis/src/grid/tests.rs",
        "crates/tokmd-analysis/src/grid/tests/properties.rs",
    ] {
        let report = affected_fixture(&[path], &policy)?;
        ensure!(array_len(&report, "unknown_files")? == 0);
        let grid = scope(&report, "analysis_grid")?;
        let commands = grid
            .get("proof")
            .and_then(serde_json::Value::as_array)
            .context("grid proof commands")?;
        ensure!(
            commands
                .iter()
                .filter(|value| value.as_str() == Some("cargo test --locked -p tokmd-analysis --all-features --lib grid:: --verbose"))
                .count()
                == 1,
            "expected one grid test command for {path}"
        );
        for (name, measured) in [("analysis_orchestration", true), ("analysis_grid", false)] {
            let selected = scope(&report, name)?;
            for flag in ["coverage", "mutation"] {
                ensure!(
                    selected.get(flag).and_then(serde_json::Value::as_bool) == Some(measured),
                    "{name} must set {flag} to {measured} for {path}"
                );
            }
        }
    }
    let unrelated = affected_fixture(&["crates/tokmd-analysis/src/analysis/files.rs"], &policy)?;
    scope(&unrelated, "analysis_orchestration")?;
    ensure!(scope(&unrelated, "analysis_grid").is_err());
    Ok(())
}

#[test]
fn check_isolated_analysis_and_core_fixtures() -> Result<()> {
    let core = &["crates/tokmd-core/tests/support/git.rs"];
    require_proof_once(
        core,
        "tokmd_cockpit",
        "cargo test -p tokmd-core --features cockpit --test cockpit_workflow --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd-analysis/tests/support/git.rs"],
        "native_source_identity",
        "cargo test --locked -p tokmd-analysis --all-features --test feature_gates_w71 --verbose",
    )?;
    let analysis = [
        "crates/tokmd-analysis/src/analysis/enrichers/git.rs",
        "crates/tokmd-analysis/src/analysis/inventory.rs",
        "crates/tokmd-analysis/src/analysis/mod.rs",
        "crates/tokmd-analysis/src/analysis/scan.rs",
        "crates/tokmd-analysis/src/grid/mod.rs",
        "crates/tokmd-analysis/tests/git.rs",
        "crates/tokmd-analysis/tests/feature_matrix.rs",
        "crates/tokmd-analysis/tests/support/git.rs",
    ];
    let command = "cargo test --locked -p tokmd-analysis --all-features --test git --test feature_matrix --verbose";
    for path in analysis {
        require_proof_once(&[path], "analysis_git", command)?;
    }
    require_proof_once(&analysis, "analysis_git", command)?;
    require_proof_once(
        &["crates/tokmd-analysis/tests/support/git.rs"],
        "analysis_effort",
        "cargo test -p tokmd-analysis --all-features effort --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd-core/src/workflows/cockpit.rs"],
        "tokmd_cockpit",
        "cargo test --locked -p tokmd-core --features cockpit --doc cockpit_workflow --verbose",
    )?;

    require_proof_once(
        &["crates/tokmd-analysis/src/effort/tests/effort_engine.rs"],
        "analysis_effort",
        "cargo test --locked -p tokmd-analysis --no-default-features --features effort --lib effort:: --verbose",
    )?;
    require_proof_once(
        &["crates/tokmd/tests/common/mod.rs"],
        "docs_recipe_tests",
        "cargo test -p tokmd --test docs --verbose",
    )
}

#[test]
fn git_fixture_changes_run_the_scanner_and_cli_consumers() -> Result<()> {
    let paths = [
        "crates/tokmd-scan/src/walk/git.rs",
        "crates/tokmd-scan/src/walk/git/command.rs",
        "crates/tokmd-scan/tests/support/git.rs",
        "crates/tokmd-scan/tests/walk_git_env_boundaries.rs",
        "crates/tokmd-scan/tests/walk.rs",
    ];
    let command =
        "cargo test --locked -p tokmd-scan --test walk_git_env_boundaries --test walk --verbose";
    for path in paths {
        require_proof_once(&[path], "git_subprocess_boundary", command)?;
    }
    require_proof_once(&paths, "git_subprocess_boundary", command)?;

    let consumers = [
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/deep_cli_complex_w48.rs",
        "crates/tokmd/tests/deep_run_cockpit_w52.rs",
        "crates/tokmd/tests/progress_events.rs",
        "crates/tokmd/tests/sensor_cli_w71.rs",
        "crates/tokmd/tests/sensor_integration.rs",
    ];
    let command = "cargo test --locked -p tokmd --all-features --test deep_cli_complex_w48 --test deep_run_cockpit_w52 --test progress_events --test sensor_cli_w71 --test sensor_integration --verbose";
    for path in consumers {
        require_proof_once(&[path], "tokmd_cli", command)?;
    }
    require_proof_once(&consumers, "tokmd_cli", command)
}

#[test]
fn git_fixture_changes_run_all_the_integration_targets() -> Result<()> {
    require_proofs_once(
        &[
            "crates/tokmd-git/tests/support/mod.rs",
            "crates/tokmd-git/tests/git_contract_w64.rs",
            "crates/tokmd-git/tests/bdd.rs",
            "crates/tokmd-git/tests/history.rs",
            "crates/tokmd-git/tests/properties.rs",
        ],
        "git_subprocess_boundary",
        &[
            "cargo test --locked -p tokmd-git --test bdd --test bdd_extended --test boundary_w53 --test deep --test deep_git_w48 --test deep_w43 --test deep_w70 --test git_contract_w64 --test git_depth_w60 --test git_w74 --test history --test integration --test properties --verbose",
        ],
    )?;
    require_proofs_once(
        &[
            "crates/tokmd-scan/src/walk/git/command.rs",
            "crates/tokmd-scan/tests/support/git.rs",
            "crates/tokmd-scan/tests/walk_bdd.rs",
            "crates/tokmd-scan/tests/walk_bdd_extended.rs",
            "crates/tokmd-scan/tests/walk_deep_w43.rs",
            "crates/tokmd-scan/tests/walk_deep_w48.rs",
            "crates/tokmd-scan/tests/walk_depth_w63.rs",
        ],
        "git_subprocess_boundary",
        &[
            "cargo test --locked -p tokmd-scan --test walk_bdd --test walk_bdd_extended --test walk_deep_w43 --test walk_deep_w48 --test walk_depth_w63 --verbose",
        ],
    )?;
    require_proofs_once(
        &[
            "crates/tokmd-scan/tests/bdd.rs",
            "crates/tokmd-scan/tests/walk_properties_traversal.rs",
        ],
        "model_scan_path_normalization",
        &[
            "cargo test --locked -p tokmd-scan --test bdd --test walk_properties_traversal --verbose",
        ],
    )?;
    require_proofs_once(
        &[
            "crates/tokmd/tests/common/mod.rs",
            "crates/tokmd/tests/analyze_integration.rs",
            "crates/tokmd/tests/evidence_packet_integration.rs",
            "crates/tokmd/tests/schema_validation.rs",
        ],
        "tokmd_cli",
        &[
            "cargo test --locked -p tokmd --all-features --test analyze_integration --test evidence_packet_integration --test schema_validation --verbose",
        ],
    )?;
    for path in [
        "crates/tokmd/src/commands/evidence_packet/index.rs",
        "crates/tokmd/tests/evidence_packet_publication.rs",
    ] {
        require_proof_once(
            &[path],
            "tokmd_cli",
            "cargo test --locked -p tokmd --no-default-features --test evidence_packet_publication --verbose",
        )?;
    }
    require_proofs_once(
        &[
            "crates/tokmd/tests/common/mod.rs",
            "crates/tokmd/tests/cockpit_integration.rs",
            "crates/tokmd/tests/cockpit_cli_w71.rs",
            "crates/tokmd/tests/cockpit_cli_w75.rs",
        ],
        "tokmd_cockpit",
        &[
            "cargo test --locked -p tokmd --test cockpit_cli_w71 --test cockpit_cli_w75 --verbose",
            "cargo test --locked -p tokmd --test cockpit_integration --test cockpit_paths --verbose",
        ],
    )?;
    Ok(())
}

#[test]
fn loader_only_changes_exercise_saved_replay() -> Result<()> {
    require_proof_once(
        &["crates/tokmd/src/export_bundle.rs"],
        "analysis_orchestration",
        "cargo test --locked -p tokmd --all-features --test analysis_replay --verbose",
    )
}

#[test]
fn affected_callable_baseline_inputs_select_the_checker() -> Result<()> {
    let paths = [
        "crates/tokmd-analysis/src/ast/mod.rs",
        "crates/tokmd-analysis/src/ast/panic_seam.rs",
        "crates/tokmd-analysis/src/ast/registry.rs",
        "crates/tokmd-analysis/src/ast/rust.rs",
        "xtask/tests/support/git.rs",
        "xtask/src/cli.rs",
        "xtask/src/main.rs",
        "xtask/src/tasks/mod.rs",
        "Cargo.lock",
    ];
    for path in paths {
        require_proof_once(
            &[path],
            "rust_callable_baseline",
            "cargo --locked xtask rust-maintainability",
        )?;
    }
    require_proof_once(
        &paths,
        "rust_callable_baseline",
        "cargo test --locked -p xtask --bin xtask rust_maintainability",
    )
}

#[test]
fn affected_version_tool_changes_run_the_shared_discovery_and_consumer_tests() -> Result<()> {
    let paths = [
        "xtask/src/tasks/bump.rs",
        "xtask/src/tasks/bump/dev_dependencies.rs",
        "xtask/src/tasks/version_consistency.rs",
        "xtask/src/tasks/workspace.rs",
    ];
    let commands = [
        "cargo test --locked -p xtask --bin xtask --verbose -- tasks::workspace tasks::version_consistency tasks::bump",
        "cargo test --locked -p xtask --test publish_w71 --all-features",
    ];
    for path in paths {
        require_proofs_once(&[path], "version_tools", &commands)?;
    }
    require_proofs_once(&paths, "version_tools", &commands)
}

#[test]
fn affected_analysis_checks_content_with_and_without_walk() -> Result<()> {
    let walk = "cargo clippy --locked -p tokmd-analysis --no-default-features --features content,walk --lib -- -D warnings";
    require_proofs_once(
        &["crates/tokmd-analysis/src/content/budget.rs"],
        "analysis_content_assets",
        &[
            "cargo clippy --locked -p tokmd-analysis --no-default-features --features content --lib -- -D warnings",
            walk,
        ],
    )?;
    require_proof_once(
        &["crates/tokmd-analysis/src/maintainability/mod.rs"],
        "analysis_maintainability",
        walk,
    )
}

#[test]
fn affected_review_scores_cover_both_feature_sets() -> Result<()> {
    for path in [
        "crates/tokmd-analysis/src/source_complexity.rs",
        "crates/tokmd-analysis/src/source_complexity/boundary.rs",
    ] {
        require_proofs_once(
            &[path],
            "analysis_complexity",
            &[
                "cargo test --locked -p tokmd-analysis --no-default-features --lib source_complexity --verbose",
                "cargo test --locked -p tokmd-analysis --all-features complexity --verbose",
            ],
        )?;
    }
    Ok(())
}

#[test]
fn file_policy_walk_covers_release_inputs_and_only_skips_direct_bytecode() -> Result<()> {
    let fixture = tempfile::tempdir()?;
    let repo = fixture.path();
    let allowlist = workspace_root()?.join("policy/non-rust-allowlist.toml");
    let check = || {
        fixture_command(env!("CARGO_BIN_EXE_xtask"))
            .args(["check-file-policy", "--strict", "--allowlist"])
            .arg(&allowlist)
            .current_dir(repo)
            .output()
    };
    fs::write(repo.join("Cargo.toml"), "[workspace]\nresolver = \"3\"\n")?;
    fs::write(repo.join("Cargo.lock"), "version = 4\n")?;
    fs::create_dir_all(repo.join("fixtures/proof-policy"))?;
    fs::create_dir_all(repo.join("scripts/__pycache__/nested"))?;
    for path in [
        "Dockerfile.release",
        "fixtures/proof-policy/agent-guidance-before.toml",
        "scripts/ci_budget.py",
        "scripts/ci_budget_test.py",
        "scripts/ci_qualification.py",
        "scripts/ci_qualification_test.py",
        "scripts/ci_qualification_review_test.py",
        "scripts/ci_workflow_admission_test.py",
        "scripts/__pycache__/ci_budget.cpython-312.pyc",
    ] {
        fs::write(repo.join(path), "")?;
    }
    let clean = check()?;
    ensure!(clean.status.success(), "unexpected finding: {clean:?}");
    // Eight policy entries plus the workspace manifest and lockfile.
    ensure!(
        String::from_utf8_lossy(&clean.stdout).contains("10 non-Rust files covered"),
        "unexpected coverage: {clean:?}"
    );

    let unexpected = [
        "scripts/__pycache__/source.py",
        "scripts/__pycache__/nested/data.pyc",
        "scripts/other.pyc",
    ];
    for path in unexpected {
        fs::write(repo.join(path), "")?;
    }
    let drift = check()?;
    ensure!(!drift.status.success(), "missed drift: {drift:?}");
    let stdout = String::from_utf8(drift.stdout)?;
    ensure!(stdout.contains("file-policy findings (3):"), "{stdout}");
    for path in unexpected {
        ensure!(
            stdout.contains(&format!("file {path} does not match")),
            "{stdout}"
        );
    }
    Ok(())
}

#[test]
fn file_policy_changes_select_the_walk_and_its_invariant() -> Result<()> {
    let policy = workspace_root()?.join("ci/proof.toml");
    let checker = "xtask/src/tasks/file_policy.rs";
    for paths in [
        vec![checker],
        vec!["xtask/tests/support/git.rs"],
        vec![
            checker,
            "policy/non-rust-allowlist.toml",
            "docs/FILE_POLICY.md",
        ],
    ] {
        let report = affected_fixture(&paths, &policy)?;
        ensure!(array_len(&report, "unknown_files")? == 0);
        scope(&report, "proof_control_plane")?;
        let commands = scope(&report, "file_policy")?
            .get("proof")
            .and_then(serde_json::Value::as_array)
            .context("file policy commands")?;
        for command in [
            "cargo xtask check-file-policy",
            "cargo test -p xtask file_policy",
        ] {
            ensure!(
                commands
                    .iter()
                    .filter(|value| value.as_str() == Some(command))
                    .count()
                    == 1,
                "missing or duplicated file policy proof: {command}"
            );
        }
    }
    Ok(())
}

#[test]
fn shared_dates_change_selects_its_unit_tests_once() -> Result<()> {
    let report = affected_fixture(
        &["xtask/src/tasks/dates.rs"],
        &workspace_root()?.join("ci/proof.toml"),
    )?;
    ensure!(array_len(&report, "unknown_files")? == 0);
    let commands = scope(&report, "proof_control_plane")?
        .get("proof")
        .and_then(serde_json::Value::as_array)
        .context("control-plane commands")?;
    let dates = "cargo test --locked -p xtask --bin xtask tasks::dates --verbose";
    ensure!(
        commands
            .iter()
            .filter(|cmd| cmd.as_str() == Some(dates))
            .count()
            == 1
    );
    Ok(())
}

#[test]
fn changelog_source_routes_to_its_focused_validator_proof() -> Result<()> {
    let policy = workspace_root()?.join("ci/proof.toml");
    let report = affected_fixture(&["xtask/src/tasks/changelog.rs"], &policy)?;
    let focused = scope(&report, "release_note_workflow")?;
    let commands = focused
        .get("proof")
        .and_then(serde_json::Value::as_array)
        .context("focused proof commands missing")?;
    ensure!(
        commands
            .iter()
            .any(|command| command.as_str() == Some("cargo test --locked -p xtask changelog"))
    );
    ensure!(array_len(&report, "unknown_files")? == 0);
    Ok(())
}

#[test]
fn agent_guidance_scope_reduces_and_deduplicates_commands() -> Result<()> {
    let root = workspace_root()?;
    let before_policy = root
        .join("fixtures")
        .join("proof-policy")
        .join("agent-guidance-before.toml");
    let after_policy = root.join("ci").join("proof.toml");

    for changed in [
        vec!["AGENTS.md"],
        vec!["agents/shared/repo.md"],
        vec!["agents/shared/future-guidance.md"],
    ] {
        let before = affected_fixture(&changed, &before_policy)?;
        let after = affected_fixture(&changed, &after_policy)?;
        ensure!(array_len(&before, "unknown_files")? == 0);
        ensure!(array_len(&after, "unknown_files")? == 0);
        ensure!(array_len(scope(&before, "proof_control_plane")?, "proof")? == 29);
        ensure!(array_len(scope(&after, "agent_guidance_docs")?, "proof")? == 2);
    }

    let claude = affected_fixture(&["CLAUDE.md"], &after_policy)?;
    ensure!(array_len(&claude, "unknown_files")? == 0);
    ensure!(array_len(scope(&claude, "agent_guidance_docs")?, "proof")? == 2);
    let paired = affected_fixture(&["AGENTS.md", "agents/shared/repo.md"], &after_policy)?;
    let guidance = scope(&paired, "agent_guidance_docs")?;
    let cargo_guard = scope(&paired, "cargo_command_surfaces")?;
    ensure!(array_len(guidance, "matched_files")? == 2);
    ensure!(array_len(guidance, "proof")? == 2);
    // Both scopes intentionally own the adopted guidance: the existing docs
    // checks remain paired with the cargo-command guard. Affected planning
    // keeps both scope entries while deduplicating commands within each scope.
    ensure!(array_len(cargo_guard, "matched_files")? == 2);
    ensure!(array_len(cargo_guard, "proof")? == 2);
    ensure!(array_len(&paired, "scopes")? == 2);
    ensure!(array_len(&paired, "unknown_files")? == 0);

    let workflow = affected_fixture(&[".github/workflows/ci.yml"], &after_policy)?;
    // The live control-plane command count moves with `ci/proof.toml`; the
    // guidance-scope reduction this test guards is the assertion above.
    let control_plane = scope(&workflow, "proof_control_plane")?;
    ensure!(array_len(control_plane, "proof")? == 35);
    let commands = control_plane
        .get("proof")
        .and_then(serde_json::Value::as_array)
        .context("proof commands")?;
    for command in [
        "python3 -m unittest scripts/ci_observability_clock_test.py",
        "python3 -m unittest discover -s scripts -p ci_[!o]*_test.py",
        "cargo test --locked -p xtask ci_plan --verbose",
        "cargo test --locked -p xtask release_status --verbose",
    ] {
        ensure!(
            commands
                .iter()
                .filter(|value| value.as_str() == Some(command))
                .count()
                == 1,
            "required control proof selector must occur exactly once: {command}"
        );
    }
    ensure!(array_len(&workflow, "unknown_files")? == 0);
    Ok(())
}

#[test]
fn syntax_inputs_select_cli_boundary_tests() -> Result<()> {
    require_proofs_once(
        &[
            "crates/tokmd-analysis/src/ast/registry.rs",
            "crates/tokmd-analysis/src/ast/registry/input.rs",
            "crates/tokmd-scan/src/selection.rs",
            "crates/tokmd/src/commands/scope.rs",
            "crates/tokmd/tests/support/scoped.rs",
            "crates/tokmd/src/commands/syntax.rs",
            "crates/tokmd/tests/cli_syntax_integration.rs",
            "crates/tokmd/tests/cli_syntax_integration/selection.rs",
        ],
        "analysis_ast_shadow",
        &[
            "cargo test --locked -p tokmd --all-features --test cli_syntax_integration --verbose",
            "cargo test --locked -p tokmd --all-features --lib commands::scope:: --verbose",
            "cargo test --locked -p tokmd --all-features --test packet_generate_integration --verbose",
        ],
    )?;
    require_proof_once(
        &[
            "crates/tokmd-scan/src/completeness.rs",
            "crates/tokmd-scan/src/ignore_patterns.rs",
            "crates/tokmd-scan/src/lib.rs",
            "crates/tokmd-scan/src/selection.rs",
            "crates/tokmd-scan/src/roots.rs",
            "crates/tokmd/src/commands/syntax.rs",
            "crates/tokmd/src/commands/scope.rs",
            "crates/tokmd/tests/cli_syntax_integration.rs",
            "crates/tokmd/tests/cli_syntax_integration/selection.rs",
            "crates/tokmd/tests/support/scoped.rs",
        ],
        "scan_completeness",
        "cargo test --locked -p tokmd --no-default-features --features ast --test cli_syntax_integration --verbose",
    )?;
    Ok(())
}

#[test]
fn syntax_export_adapters_and_truth_select_the_ownership_tests() -> Result<()> {
    require_proof_once(
        &[
            "crates/tokmd-analysis/src/ast/python.rs",
            "crates/tokmd-analysis/src/ast/typescript.rs",
            "xtask/tests/ast_export_ownership.rs",
            "fixtures/syntax/python/export_scope.py",
            "fixtures/syntax/typescript/export_scope.ts",
            "fixtures/syntax/typescript/component.tsx",
            "docs/specs/syntax-receipts.md",
        ],
        "analysis_ast_shadow",
        "cargo test --locked -p xtask --test ast_export_ownership --verbose",
    )
}

#[test]
fn affected_no_panic_parts_and_checker_select_the_strict_gate() -> Result<()> {
    for path in [
        "policy/no-panic-allowlist.toml",
        "policy/no-panic/workspace.toml",
        "xtask/src/tasks/no_panic/ledger.rs",
        "xtask/src/tasks/no_panic/ledger/baseline.rs",
    ] {
        require_proof_once(
            &[path],
            "no_panic_policy",
            "cargo xtask check-no-panic-family --strict",
        )?;
    }
    Ok(())
}

#[test]
fn affected_rust_qualification_preserves_both_ast_and_no_panic_checks() -> Result<()> {
    let path = "xtask/src/tasks/ast_shadow_compare/rust_qualification.rs";
    require_proof_once(
        &[path],
        "analysis_ast_shadow",
        "cargo test -p xtask ast_shadow --verbose",
    )?;
    require_proof_once(
        &[path],
        "no_panic_policy",
        "cargo xtask check-no-panic-family --strict",
    )?;

    let docs = affected_fixture(
        &["docs/specs/ast-shadow.md"],
        &workspace_root()?.join("ci/proof.toml"),
    )?;
    scope(&docs, "analysis_ast_shadow")?;
    ensure!(scope(&docs, "no_panic_policy").is_err());
    Ok(())
}

#[test]
fn affected_release_status_plans_verifier_proof_for_each_module() -> Result<()> {
    use serde_json::{Value, json};

    let policy = workspace_root()?.join("ci/proof.toml");
    for file in [
        "xtask/src/tasks/release_rc.rs",
        "xtask/tests/fixtures/release-status-rc.json",
        "xtask/src/tasks/preflight_archive.rs",
        "xtask/src/tasks/preflight_github.rs",
        "xtask/src/tasks/preflight_verifier.rs",
        "xtask/src/tasks/preflight_verifier_tests.rs",
        "xtask/src/tasks/release_status/preflight_source.rs",
        "xtask/src/tasks/release_status/components.rs",
        "xtask/src/tasks/release_status/components/hosted.rs",
        "xtask/src/tasks/release_status/components/receipts.rs",
        "xtask/src/tasks/release_status/components/manifest.rs",
        "xtask/src/tasks/release_status/components/unique.rs",
        "xtask/src/tasks/release_status/components/tests.rs",
        "xtask/src/tasks/release_status/registry.rs",
        "docs/release-components.schema.json",
        "docs/release-status-components.schema.json",
    ] {
        let fixture = changed_fixture(&[file])?;
        let plan_path = fixture.path().join("plan.json");
        let output = fixture_command(env!("CARGO_BIN_EXE_xtask"))
            .args([
                "proof",
                "--plan",
                "--profile",
                "affected",
                "--base",
                "HEAD^",
                "--head",
                "HEAD",
                "--plan-json",
            ])
            .arg(&plan_path)
            .arg("--policy")
            .arg(&policy)
            .current_dir(fixture.path())
            .output()?;
        ensure!(
            output.status.success(),
            "plan {file}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let plan: Value = serde_json::from_slice(&fs::read(plan_path)?)?;
        ensure!(
            plan.get("changed_files") == Some(&json!([file])),
            "expected an isolated diff for {file}"
        );
        ensure!(
            array_len(&plan, "unknown_files")? == 0,
            "unrouted release-status module: {file}"
        );
        let commands = plan
            .get("commands")
            .and_then(Value::as_array)
            .context("plan commands")?;
        ensure!(
            commands
                .iter()
                .any(|entry| entry.get("scope").and_then(Value::as_str)
                    == Some("proof_control_plane")
                    && entry.get("required").and_then(Value::as_bool) == Some(true)
                    && entry.get("command").and_then(Value::as_str)
                        == Some("cargo test --locked -p xtask release_status --verbose")),
            "missing required release-status proof for {file}"
        );
    }
    Ok(())
}

#[test]
fn worktree_selection_changes_run_real_source_identity_tests() -> Result<()> {
    let paths = [
        "crates/tokmd-scan/src/sources.rs",
        "crates/tokmd-scan/src/lib.rs",
        "crates/tokmd-core/src/workflows/export.rs",
        "crates/tokmd/src/commands/context.rs",
        "crates/tokmd/src/commands/handoff.rs",
        "crates/tokmd-analysis/src/analysis/enrichers/effort.rs",
        "crates/tokmd-analysis/src/analysis/enrichers/git.rs",
        "crates/tokmd-analysis/src/analysis/inventory.rs",
        "crates/tokmd-analysis/src/analysis/mod.rs",
        "crates/tokmd-analysis/src/analysis/scan.rs",
        "crates/tokmd-analysis/src/effort/delta.rs",
        "crates/tokmd-analysis/src/git/rows.rs",
        "crates/tokmd-analysis/src/grid/mod.rs",
        "crates/tokmd-core/src/workflows/analyze.rs",
        "crates/tokmd/src/commands/analyze.rs",
        "crates/tokmd/src/commands/badge.rs",
        "crates/tokmd/src/commands/baseline.rs",
        "crates/tokmd/src/commands/gate/receipt.rs",
        "crates/tokmd/src/commands/run.rs",
        "crates/tokmd/src/export_bundle.rs",
        "crates/tokmd/tests/source_path_identity/history.rs",
        "crates/tokmd/tests/source_path_identity/worktree.rs",
        "crates/tokmd/tests/source_path_identity/effort.rs",
    ];
    let test = "cargo test --locked -p tokmd --features git --test source_path_identity --verbose";
    for path in paths {
        require_proof_once(&[path], "native_source_identity", test)?;
    }
    require_proof_once(&paths, "native_source_identity", test)?;
    require_proof_once(
        &paths,
        "native_source_identity",
        "cargo test --locked -p tokmd-scan --lib sources::tests:: --verbose",
    )
}

#[test]
fn live_selection_routes_native_asset_encoding_checks() -> Result<()> {
    for path in [
        "crates/tokmd-scan/src/exclude/destinations.rs",
        "crates/tokmd/src/context_pack/destinations.rs",
        "crates/tokmd/tests/support/scoped.rs",
        "crates/tokmd-scan/src/selection.rs",
        "crates/tokmd/src/export_bundle.rs",
        "crates/tokmd-analysis/src/analysis/files.rs",
        "crates/tokmd/tests/git_discovery_encoding.rs",
    ] {
        require_proofs_once(
            &[path],
            "analysis_orchestration",
            &[
                "cargo test --locked -p tokmd --all-features --test analysis_selection --verbose",
                "cargo test --locked -p tokmd --features analysis,walk --test git_discovery_encoding --verbose",
            ],
        )?;
    }
    require_proof_once(
        &["crates/tokmd-scan/src/walk/git.rs"],
        "git_subprocess_boundary",
        "cargo test --locked -p tokmd-scan --test walk_git_path_encoding --verbose",
    )
}

#[test]
fn shared_analysis_readers_select_their_integration_suites() -> Result<()> {
    for helper in [
        "xtask/tests/support/analysis.rs",
        "xtask/tests/support/members.rs",
    ] {
        require_proofs_once(
            &[helper],
            "proof_control_plane",
            &[
                "cargo test -p xtask --test deep_w71 --verbose",
                "cargo test -p xtask --test xtask_contract_w65 --verbose",
            ],
        )?;
        require_proof_once(
            &[helper],
            "xtask_cli_tests",
            "cargo test --locked -p xtask --test ci_gate_contract_w102 --test coverage_receipt_w95 --test deep_w43 --test deep_xtask_w52 --test xtask_deep_w74 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn analysis_boundary_checker_selects_its_unit_tests() -> Result<()> {
    require_proof_once(
        &["xtask/src/tasks/boundaries_check.rs"],
        "analysis_boundary_checker",
        "cargo test --locked -p xtask --bin xtask tasks::boundaries_check --verbose",
    )
}

#[test]
fn runner_scratch_modules_select_their_exact_unit_suites() -> Result<()> {
    require_proof_once(
        &["xtask/src/tasks/sccache.rs"],
        "sccache_unit_tests",
        "cargo test --locked -p xtask --bin xtask tasks::sccache::tests --verbose",
    )?;
    require_proof_once(
        &["xtask/src/tasks/trim_target.rs"],
        "trim_target_unit_tests",
        "cargo test --locked -p xtask --bin xtask tasks::trim_target::tests --verbose",
    )?;
    Ok(())
}

#[test]
fn scan_changes_select_complete_unit_and_integration_targets() -> Result<()> {
    require_proof_once(
        &["crates/tokmd-scan/tests/support/inventory.rs"],
        "scan_inventory_fixtures",
        "cargo test --locked -p tokmd-scan --all-features --test scan_contract_w64 --test walk_contract_w64 --test walk_deep --test walk_deep_w38 --test walk_deep_w48 --test walk_deep_w69 --test walk_depth_w63 --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-scan/src/ignore_patterns.rs",
            "crates/tokmd-scan/src/lib.rs",
            "crates/tokmd-scan/src/path/bounded_path.rs",
            "crates/tokmd-scan/src/path/mod.rs",
            "crates/tokmd-scan/src/path/tests.rs",
            "crates/tokmd-scan/src/path/validated_root.rs",
            "crates/tokmd-scan/src/tokeignore/mod.rs",
            "crates/tokmd-scan/src/walk/git.rs",
            "crates/tokmd-scan/src/walk/mod.rs",
        ],
        "scan_unit_tests",
        "cargo test --locked -p tokmd-scan --all-features --lib --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-scan/tests/bdd_expanded.rs",
            "crates/tokmd-scan/tests/deep_scan_w49.rs",
            "crates/tokmd-scan/tests/deep_w39.rs",
            "crates/tokmd-scan/tests/deep_w67.rs",
            "crates/tokmd-scan/tests/edge_cases_w50.rs",
            "crates/tokmd-scan/tests/integration_w73.rs",
            "crates/tokmd-scan/tests/mutation_coverage_w50.rs",
            "crates/tokmd-scan/tests/scan_depth_w58.rs",
            "crates/tokmd-scan/tests/scan_error_handling_w54.rs",
        ],
        "scan_integration_tests",
        "cargo test --locked -p tokmd-scan --all-features --test bdd_expanded --test deep_scan_w49 --test deep_w39 --test deep_w67 --test edge_cases_w50 --test integration_w73 --test mutation_coverage_w50 --test scan_depth_w58 --test scan_error_handling_w54 --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-scan/tests/walk_boundary_w53.rs",
            "crates/tokmd-scan/tests/walk_contract_w64.rs",
            "crates/tokmd-scan/tests/walk_deep.rs",
            "crates/tokmd-scan/tests/walk_deep_w38.rs",
            "crates/tokmd-scan/tests/walk_deep_w69.rs",
            "crates/tokmd-scan/tests/walk_depth_w58.rs",
            "crates/tokmd-scan/tests/walk_memfs_api_w79.rs",
        ],
        "walk_integration_tests",
        "cargo test --locked -p tokmd-scan --all-features --test walk_boundary_w53 --test walk_contract_w64 --test walk_deep --test walk_deep_w38 --test walk_deep_w69 --test walk_depth_w58 --test walk_memfs_api_w79 --verbose",
    )?;
    Ok(())
}

#[test]
fn similarly_named_model_tests_do_not_select_scan_test_targets() -> Result<()> {
    let report = affected_fixture(
        &[
            "crates/tokmd-model/tests/bdd_expanded.rs",
            "crates/tokmd-model/tests/deep_w67.rs",
        ],
        &workspace_root()?.join("ci/proof.toml"),
    )?;
    ensure!(array_len(&report, "unknown_files")? == 0);
    let targets = scope(&report, "model_scan_path_normalization")?
        .get("proof")
        .and_then(serde_json::Value::as_array)
        .context("model test commands")?;
    for target in ["bdd_expanded", "deep_w67"] {
        let flag = format!("--test {target} ");
        ensure!(
            targets
                .iter()
                .filter_map(serde_json::Value::as_str)
                .any(|command| {
                    command.contains("-p tokmd-model ") && command.contains(flag.as_str())
                }),
            "missing model target {target}"
        );
    }
    let selected = report
        .get("scopes")
        .and_then(serde_json::Value::as_array)
        .context("model test scopes")?;
    for owner in [
        "scan_inventory_fixtures",
        "scan_unit_tests",
        "scan_integration_tests",
        "walk_integration_tests",
    ] {
        ensure!(
            !selected
                .iter()
                .any(|entry| entry.get("name").and_then(serde_json::Value::as_str) == Some(owner)),
            "model-only change selected {owner}"
        );
    }
    Ok(())
}

#[test]
fn type_contract_changes_run_the_complete_affected_targets() -> Result<()> {
    require_proof_once(
        &[
            "crates/tokmd-types/src/evidence_packet.rs",
            "crates/tokmd-types/src/inventory.rs",
            "crates/tokmd-types/src/lib.rs",
        ],
        "types_unit_tests",
        "cargo test --locked -p tokmd-types --all-features --lib --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-types/tests/bdd.rs",
            "crates/tokmd-types/tests/bdd_deep.rs",
            "crates/tokmd-types/tests/contract_expansion.rs",
            "crates/tokmd-types/tests/deep_types_w49.rs",
            "crates/tokmd-types/tests/deep_w38.rs",
            "crates/tokmd-types/tests/edge_cases_w50.rs",
            "crates/tokmd-types/tests/exhaustive_w72.rs",
            "crates/tokmd-types/tests/mutation_coverage_w50.rs",
            "crates/tokmd-types/tests/types_contract_w64.rs",
        ],
        "types_receipt_tests",
        "cargo test --locked -p tokmd-types --all-features --test bdd --test bdd_deep --test contract_expansion --test deep_types_w49 --test deep_w38 --test edge_cases_w50 --test exhaustive_w72 --test mutation_coverage_w50 --test types_contract_w64 --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-types/tests/bdd_context_handoff.rs",
            "crates/tokmd-types/tests/cockpit_tests.rs",
            "crates/tokmd-types/tests/context_handoff_deep.rs",
            "crates/tokmd-types/tests/context_types_w73.rs",
            "crates/tokmd-types/tests/context_w42.rs",
            "crates/tokmd-types/tests/deep_context_types_w47.rs",
            "crates/tokmd-types/tests/handoff_context_deep.rs",
            "crates/tokmd-types/tests/handoff_tests.rs",
        ],
        "types_context_tests",
        "cargo test --locked -p tokmd-types --all-features --test bdd_context_handoff --test cockpit_tests --test context_handoff_deep --test context_types_w73 --test context_w42 --test deep_context_types_w47 --test handoff_context_deep --test handoff_tests --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-types/tests/determinism_props.rs",
            "crates/tokmd-types/tests/determinism_w66.rs",
            "crates/tokmd-types/tests/properties.rs",
            "crates/tokmd-types/tests/serde_compat.rs",
            "crates/tokmd-types/tests/serde_compat_v2.rs",
        ],
        "types_serialization_tests",
        "cargo test --locked -p tokmd-types --all-features --test determinism_props --test determinism_w66 --test properties --test serde_compat --test serde_compat_v2 --verbose",
    )?;
    require_proof_once(
        &[
            "crates/tokmd-types/tests/schema_compliance_w53.rs",
            "crates/tokmd-types/tests/schema_contract.rs",
            "crates/tokmd-types/tests/schema_contract_w66.rs",
            "crates/tokmd-types/tests/schema_validation.rs",
        ],
        "types_schema_tests",
        "cargo test --locked -p tokmd-types --all-features --test schema_compliance_w53 --test schema_contract --test schema_contract_w66 --test schema_validation --verbose",
    )?;
    Ok(())
}

#[test]
fn schema_document_inputs_run_the_exact_types_guard() -> Result<()> {
    require_proof_once(
        &[
            "crates/tokmd-types/tests/schema_doc_sync.rs",
            "CLAUDE.md",
            "docs/SCHEMA.md",
        ],
        "types_schema_documentation",
        "cargo test --locked -p tokmd-types --all-features --test schema_doc_sync --verbose",
    )?;
    let report = affected_fixture(
        &["AGENTS.md", "crates/tokmd/tests/schema_validation.rs"],
        &workspace_root()?.join("ci/proof.toml"),
    )?;
    ensure!(array_len(&report, "unknown_files")? == 0);
    let scopes = report
        .get("scopes")
        .and_then(serde_json::Value::as_array)
        .context("selected scopes")?;
    for name in ["types_schema_tests", "types_schema_documentation"] {
        ensure!(
            !scopes.iter().any(|entry| {
                entry.get("name").and_then(serde_json::Value::as_str) == Some(name)
            }),
            "unrelated CLI or agent input selected {name}"
        );
    }
    Ok(())
}

#[test]
fn inventory_inputs_select_cli_and_diff_receipt_tests() -> Result<()> {
    for path in [
        "crates/tokmd/tests/integration_w40.rs",
        "crates/tokmd/tests/common/mod.rs",
        "crates/tokmd/tests/data/.gitignore",
        "crates/tokmd/tests/data/mixed.md",
        "crates/tokmd/tests/data/src/main.rs",
    ] {
        require_proof_once(
            &[path],
            "cli_inventory_tests",
            "cargo test --locked -p tokmd --test integration_w40 --verbose",
        )?;
    }
    require_proof_once(
        &["crates/tokmd-types/src/diff.rs"],
        "diff_receipt_tests",
        "cargo test --locked -p tokmd-types --lib diff::tests --verbose",
    )
}

#[test]
fn core_test_changes_select_the_complete_affected_targets() -> Result<()> {
    for path in [
        "crates/tokmd-core/src/error.rs",
        "crates/tokmd-core/src/ffi/parse.rs",
        "crates/tokmd-core/src/mutation_tests.rs",
        "crates/tokmd-core/src/tests.rs",
    ] {
        require_proof_once(
            &[path],
            "core_unit_tests",
            "cargo test --locked -p tokmd-core --all-features --lib --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-core/tests/bindings_parity.rs",
        "crates/tokmd-core/tests/cockpit_workflow.rs",
        "crates/tokmd-core/tests/core_determinism_w53.rs",
        "crates/tokmd-core/tests/facade_properties.rs",
        "crates/tokmd-core/tests/workflow_robustness_w53.rs",
    ] {
        require_proof_once(
            &[path],
            "core_binding_tests",
            "cargo test --locked -p tokmd-core --all-features --test bindings_parity --test cockpit_workflow --test core_determinism_w53 --test facade_properties --test workflow_robustness_w53 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-core/tests/core_deep_w64.rs",
        "crates/tokmd-core/tests/core_depth_w57.rs",
        "crates/tokmd-core/tests/deep_w38.rs",
        "crates/tokmd-core/tests/deep_w67.rs",
        "crates/tokmd-core/tests/error_boundary.rs",
        "crates/tokmd-core/tests/error_types.rs",
        "crates/tokmd-core/tests/error_w70.rs",
    ] {
        require_proof_once(
            &[path],
            "core_error_tests",
            "cargo test --locked -p tokmd-core --all-features --test core_deep_w64 --test core_depth_w57 --test deep_w38 --test deep_w67 --test error_boundary --test error_types --test error_w70 --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-core/tests/ffi_boundaries.rs",
        "crates/tokmd-core/tests/ffi_contract.rs",
        "crates/tokmd-core/tests/ffi_deep.rs",
        "crates/tokmd-core/tests/ffi_deep_w77.rs",
        "crates/tokmd-core/tests/ffi_fixture_deep.rs",
        "crates/tokmd-core/tests/ffi_in_memory_w81.rs",
        "crates/tokmd-core/tests/ffi_w43.rs",
        "crates/tokmd-core/tests/json_api.rs",
    ] {
        require_proof_once(
            &[path],
            "core_json_tests",
            "cargo test --locked -p tokmd-core --all-features --test ffi_boundaries --test ffi_contract --test ffi_deep --test ffi_deep_w77 --test ffi_fixture_deep --test ffi_in_memory_w81 --test ffi_w43 --test json_api --verbose",
        )?;
    }
    for path in [
        "crates/tokmd-core/tests/integration_pipeline.rs",
        "crates/tokmd-core/tests/integration_w73.rs",
        "crates/tokmd-core/tests/pipeline_w40.rs",
        "crates/tokmd-core/tests/workflow_deep.rs",
        "crates/tokmd-core/tests/workflows.rs",
    ] {
        require_proof_once(
            &[path],
            "core_pipeline_tests",
            "cargo test --locked -p tokmd-core --all-features --test integration_pipeline --test integration_w73 --test pipeline_w40 --test workflow_deep --test workflows --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn core_disabled_feature_errors_get_a_no_default_features_run() -> Result<()> {
    for path in [
        "crates/tokmd-core/tests/bindings_parity.rs",
        "crates/tokmd-core/tests/ffi_deep.rs",
        "crates/tokmd-core/tests/ffi_w43.rs",
        "crates/tokmd-core/tests/json_api.rs",
    ] {
        require_proof_once(
            &[path],
            "core_disabled_feature_tests",
            "cargo test --locked -p tokmd-core --no-default-features --test bindings_parity --test ffi_deep --test ffi_w43 --test json_api --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn archive_input_keeps_its_own_core_proof() -> Result<()> {
    let report = affected_fixture(
        &["crates/tokmd-core/tests/archive_zip_ffi_bytemode.rs"],
        &workspace_root()?.join("ci/proof.toml"),
    )?;
    ensure!(array_len(&report, "unknown_files")? == 0);
    let scopes = report
        .get("scopes")
        .and_then(serde_json::Value::as_array)
        .context("missing proof scopes")?;
    let names: Vec<_> = scopes
        .iter()
        .filter_map(|entry| entry.get("name").and_then(serde_json::Value::as_str))
        .collect();
    ensure!(names.contains(&"tokmd_core_ffi"));
    for unrelated in [
        "core_unit_tests",
        "core_binding_tests",
        "core_error_tests",
        "core_json_tests",
        "core_pipeline_tests",
        "core_disabled_feature_tests",
    ] {
        ensure!(
            !names.contains(&unrelated),
            "archive input also selected {unrelated}"
        );
    }
    Ok(())
}

#[test]
fn core_receipt_tests_select_their_all_features_targets() -> Result<()> {
    for path in [
        "crates/tokmd-core/tests/cross_crate_pipeline.rs",
        "crates/tokmd-core/tests/deep_core_round2_w51.rs",
        "crates/tokmd-core/tests/ffi_expansion.rs",
        "crates/tokmd-core/tests/pipeline_integration.rs",
    ] {
        require_proof_once(
            &[path],
            "core_receipt_tests",
            "cargo test --locked -p tokmd-core --all-features --test cross_crate_pipeline --test deep_core_round2_w51 --test ffi_expansion --test pipeline_integration --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn policy_inputs_select_validation_tests() -> Result<()> {
    for path in ["xtask/src/proof/validate.rs", "ci/proof.toml"] {
        require_proof_once(
            &[path],
            "proof_validation_tests",
            "cargo test --locked -p xtask --bin xtask proof::validate::tests --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn parity_inputs_select_manifest_tests() -> Result<()> {
    for path in [
        "xtask/src/tasks/bindings_parity.rs",
        "fixtures/bindings-parity/manifest.json",
    ] {
        require_proof_once(
            &[path],
            "bindings_parity_tests",
            "cargo test --locked -p xtask --bin xtask tasks::bindings_parity::tests --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn nix_check_inputs_select_source_closure_tests() -> Result<()> {
    for path in [
        "xtask/tests/release_source_closure_w101.rs",
        "flake.nix",
        "fixtures/syntax/typescript/native_boundary.ts",
    ] {
        require_proof_once(
            &[path],
            "nix_source_tests",
            "cargo test --locked -p xtask --test release_source_closure_w101 --verbose",
        )?;
    }
    Ok(())
}

#[test]
fn contributor_cli_recipe_checks_each_input() -> Result<()> {
    for path in [
        "docs/contributor-guide.md",
        "crates/tokmd/Cargo.toml",
        "crates/tokmd/tests/cli_error_help_w73.rs",
    ] {
        require_proofs_once(
            &[path],
            "contributor_cli_recipe",
            &[
                "cargo test --locked -p xtask --test docs_w43 contributor_cli_recipe --verbose",
                "cargo test --locked -p tokmd --test cli_error_help_w73 --features analysis help_lang_mentions_format_and_children -- --exact",
            ],
        )?;
    }
    Ok(())
}

#[test]
fn shared_documentation_reader_selects_both_test_targets() -> Result<()> {
    require_proof_once(
        &["xtask/tests/support/docs.rs"],
        "proof_control_plane",
        "cargo test --locked -p xtask --test docs_schema_w72 --test docs_w43 --verbose",
    )
}
