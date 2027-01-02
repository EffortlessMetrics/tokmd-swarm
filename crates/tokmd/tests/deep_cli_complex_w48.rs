#![cfg(feature = "analysis")]

//! Deep CLI integration tests for complex commands: context, handoff, sensor,
//! baseline, diff.

mod common;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;

use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ===========================================================================
// Context command
// ===========================================================================

#[test]
fn context_list_mode_produces_file_paths() {
    tokmd_cmd()
        .args(["context", "--mode", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("src/main.rs"));
}

#[test]
fn context_json_mode_produces_valid_json_with_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json"])
        .output()
        .context("context --mode json")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let json: serde_json::Value = serde_json::from_str(&stdout).context("valid JSON")?;

    assert_eq!(json["schema_version"].as_u64(), Some(4));
    assert_eq!(json["mode"].as_str(), Some("context"));
    assert!(json["files"].is_array());
    assert!(json["tool"]["name"].as_str() == Some("tokmd"));

    Ok(())
}

#[test]
fn context_budget_respects_token_limit() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "1000"])
        .output()
        .context("context --budget 1000")?;

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let budget = json
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = json
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    assert_eq!(budget, 1000);
    assert!(
        used <= budget,
        "used_tokens ({used}) should not exceed budget_tokens ({budget})"
    );

    Ok(())
}

#[test]
fn context_invalid_strategy_fails_gracefully() {
    tokmd_cmd()
        .args(["context", "--strategy", "nonexistent_strategy_xyz"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("invalid").or(predicate::str::contains("possible values")),
        );
}

#[test]
fn context_help_exits_zero() {
    tokmd_cmd()
        .args(["context", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("context"));
}

#[test]
fn context_json_files_have_path_and_tokens() -> anyhow::Result<()> {
    let output = tokmd_cmd().args(["context", "--mode", "json"]).output()?;

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let files = json
        .get("files")
        .context("missing files")?
        .as_array()
        .context("expected an array")?;
    assert!(!files.is_empty());
    for f in files {
        assert!(f["path"].is_string(), "file row needs path");
        assert!(f["tokens"].is_number(), "file row needs tokens");
    }

    Ok(())
}

#[test]
fn context_json_utilization_within_bounds() -> anyhow::Result<()> {
    let output = tokmd_cmd().args(["context", "--mode", "json"]).output()?;

    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let pct = json
        .get("utilization_pct")
        .context("missing utilization_pct")?
        .as_f64()
        .context("expected a number")?;
    assert!(
        (0.0..=100.0).contains(&pct),
        "utilization_pct out of range: {pct}"
    );

    Ok(())
}

#[test]
fn context_bundle_mode_produces_output() {
    tokmd_cmd()
        .args(["context", "--mode", "bundle"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ===========================================================================
// Handoff command
// ===========================================================================

#[test]
fn handoff_produces_manifest_and_artifacts() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    assert!(out_dir.join("map.jsonl").exists());
    assert!(out_dir.join("intelligence.json").exists());
    assert!(out_dir.join("code.txt").exists());

    Ok(())
}

#[test]
fn handoff_manifest_is_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_json_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let json: serde_json::Value = serde_json::from_str(&content).context("valid manifest JSON")?;

    assert_eq!(json["schema_version"].as_u64(), Some(5));
    assert_eq!(json["mode"].as_str(), Some("handoff"));
    assert!(json["budget_tokens"].is_number());
    assert!(json["used_tokens"].is_number());
    assert!(json["artifacts"].is_array());
    assert!(json["included_files"].is_array());

    Ok(())
}

#[test]
fn handoff_preset_minimal_works() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_minimal_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .args(["--preset", "minimal"])
        .assert()
        .success();

    let intel = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let json: serde_json::Value = serde_json::from_str(&intel)?;
    assert!(json["tree"].is_string());
    // minimal preset should not have complexity or derived
    assert!(json["complexity"].is_null());
    assert!(json["derived"].is_null());

    Ok(())
}

#[test]
fn handoff_preset_standard_works() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_standard_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .args(["--preset", "standard"])
        .assert()
        .success();

    let intel = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let json: serde_json::Value = serde_json::from_str(&intel)?;
    assert!(json["tree"].is_string());
    assert!(json["complexity"].is_object());
    assert!(json["derived"].is_object());

    Ok(())
}

#[test]
fn handoff_budget_respects_token_limits() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_budget_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .args(["--budget", "1k"])
        .assert()
        .success();

    let content = fs::read_to_string(out_dir.join("manifest.json"))?;
    let json: serde_json::Value = serde_json::from_str(&content)?;

    let budget = json
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = json
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    assert!(used <= budget, "used ({used}) exceeds budget ({budget})");

    Ok(())
}

#[test]
fn handoff_help_exits_zero() {
    tokmd_cmd()
        .args(["handoff", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("handoff"));
}

#[test]
fn handoff_map_jsonl_each_line_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_jsonl_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let map = fs::read_to_string(out_dir.join("map.jsonl"))?;
    let mut paths = std::collections::BTreeSet::new();
    for line in map.lines() {
        let row: serde_json::Value =
            serde_json::from_str(line).with_context(|| format!("invalid JSONL row: {line}"))?;
        assert_eq!(
            row.get("kind").and_then(serde_json::Value::as_str),
            Some("parent")
        );
        let path = row
            .get("path")
            .and_then(serde_json::Value::as_str)
            .context("missing handoff path")?;
        assert!(
            paths.insert(path.to_owned()),
            "duplicate handoff path {path}"
        );
    }
    assert_eq!(paths.len(), 7, "incomplete handoff map: {paths:?}");
    assert!(paths.contains("mixed.md") && paths.contains("src/main.rs"));

    Ok(())
}

#[test]
fn handoff_force_flag_allows_overwrite() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_force_w48");

    // First run
    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    // Second run with --force
    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .arg("--force")
        .assert()
        .success();

    Ok(())
}

#[test]
fn handoff_without_force_on_existing_dir_fails() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_noforce_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .failure()
        .stderr(predicate::str::contains("not empty").or(predicate::str::contains("--force")));

    Ok(())
}

// ===========================================================================
// Sensor command (requires git feature + git availability)
// ===========================================================================

#[cfg(feature = "git")]
mod sensor_tests {
    use super::*;

    fn setup_git_repo_with_feature_branch() -> anyhow::Result<Option<tempfile::TempDir>> {
        if !crate::common::git_available() {
            return Ok(None);
        }

        let dir = tempdir()?;
        crate::common::try_init_git_repo(dir.path())?;

        fs::create_dir_all(dir.path().join("src"))?;
        fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
        crate::common::try_git_add_commit(dir.path(), "Initial commit")?;

        common::try_git_checkout_new_branch(dir.path(), "feature")?;
        fs::write(
            dir.path().join("src/lib.rs"),
            "fn main() { println!(\"hello\"); }\n",
        )?;
        fs::write(dir.path().join("src/extra.rs"), "fn extra() {}\n")?;
        crate::common::try_git_add_commit(dir.path(), "Feature changes")?;

        Ok(Some(dir))
    }

    #[test]
    fn sensor_produces_report_v1_envelope() -> anyhow::Result<()> {
        let Some(dir) = setup_git_repo_with_feature_branch()? else {
            eprintln!("Skipping: git setup failed");
            return Ok(());
        };

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        let output = cmd
            .current_dir(dir.path())
            .args([
                "sensor", "--base", "main", "--head", "HEAD", "--format", "json",
            ])
            .output()
            .context("sensor json")?;

        if !output.status.success() {
            anyhow::bail!("sensor failed: {}", String::from_utf8_lossy(&output.stderr));
        }

        let json: serde_json::Value =
            serde_json::from_str(&String::from_utf8_lossy(&output.stdout)).context("valid JSON")?;

        assert_eq!(json["schema"], "sensor.report.v1");

        Ok(())
    }

    #[test]
    fn sensor_output_is_valid_json() -> anyhow::Result<()> {
        let Some(dir) = setup_git_repo_with_feature_branch()? else {
            eprintln!("Skipping: git setup failed");
            return Ok(());
        };

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        let output = cmd
            .current_dir(dir.path())
            .args([
                "sensor", "--base", "main", "--head", "HEAD", "--format", "json",
            ])
            .output()
            .context("sensor json")?;

        assert!(output.status.success());
        let _: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))
            .context("stdout should be valid JSON")?;

        Ok(())
    }

    #[test]
    fn sensor_report_has_required_envelope_fields() -> anyhow::Result<()> {
        let Some(dir) = setup_git_repo_with_feature_branch()? else {
            eprintln!("Skipping: git setup failed");
            return Ok(());
        };

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        let output = cmd
            .current_dir(dir.path())
            .args([
                "sensor", "--base", "main", "--head", "HEAD", "--format", "json",
            ])
            .output()
            .context("sensor json")?;

        assert!(output.status.success());
        let json: serde_json::Value =
            serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

        assert_eq!(json["schema"], "sensor.report.v1");
        assert_eq!(json["tool"]["name"], "tokmd");
        assert!(json.get("data").is_some(), "envelope must have data");
        assert!(
            json.get("artifacts").is_some(),
            "envelope must have artifacts"
        );
        assert!(json.get("verdict").is_some(), "envelope must have verdict");
        assert!(
            json.get("findings").is_some(),
            "envelope must have findings"
        );

        Ok(())
    }

    #[test]
    fn sensor_artifacts_include_receipt_and_cockpit() -> anyhow::Result<()> {
        let Some(dir) = setup_git_repo_with_feature_branch()? else {
            eprintln!("Skipping: git setup failed");
            return Ok(());
        };

        let output_path = dir
            .path()
            .join("artifacts")
            .join("tokmd")
            .join("report.json");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        let output = cmd
            .current_dir(dir.path())
            .args(["sensor", "--base", "main", "--head", "HEAD", "--output"])
            .arg(&output_path)
            .args(["--format", "json"])
            .output()
            .context("sensor with output")?;

        assert!(output.status.success());
        let json: serde_json::Value =
            serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

        let artifacts = json
            .get("artifacts")
            .context("missing artifacts")?
            .as_array()
            .context("artifacts array")?;
        let ids: Vec<&str> = artifacts
            .iter()
            .map(|a| {
                a.get("id")
                    .and_then(serde_json::Value::as_str)
                    .context("missing id")
            })
            .collect::<anyhow::Result<_>>()?;
        assert!(ids.contains(&"receipt"), "missing receipt artifact");
        assert!(ids.contains(&"cockpit"), "missing cockpit artifact");

        Ok(())
    }

    #[test]
    fn sensor_md_format_produces_markdown() -> anyhow::Result<()> {
        let Some(dir) = setup_git_repo_with_feature_branch()? else {
            eprintln!("Skipping: git setup failed");
            return Ok(());
        };

        let output_path = dir.path().join("artifacts/tokmd/report.json");

        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        let output = cmd
            .current_dir(dir.path())
            .args(["sensor", "--base", "main", "--head", "HEAD", "--output"])
            .arg(&output_path)
            .args(["--format", "md"])
            .output()
            .context("sensor md")?;

        assert!(output.status.success());
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("## Sensor Report: tokmd"),
            "md format should contain report header"
        );

        Ok(())
    }

    #[test]
    fn sensor_help_exits_zero() {
        Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .args(["sensor", "--help"])
            .assert()
            .success()
            .stdout(predicate::str::contains("sensor"));
    }
}

// ===========================================================================
// Baseline command
// ===========================================================================

#[test]
fn baseline_generates_valid_json_file() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("baseline.json");

    tokmd_cmd()
        .args(["baseline", "--output"])
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    let json: serde_json::Value = serde_json::from_str(&content).context("valid baseline JSON")?;

    assert_eq!(json["baseline_version"].as_u64(), Some(1));
    assert!(
        json.get("metrics").is_some(),
        "baseline should have metrics"
    );

    Ok(())
}

#[test]
fn baseline_output_has_expected_metrics() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("baseline_metrics.json");

    tokmd_cmd()
        .args(["baseline", "--output"])
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    let json: serde_json::Value = serde_json::from_str(&content)?;

    let metrics = json.get("metrics").context("missing metrics")?;
    assert!(metrics.is_object(), "metrics should be an object");

    Ok(())
}

#[test]
fn baseline_help_exits_zero() {
    tokmd_cmd()
        .args(["baseline", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("baseline"));
}

#[test]
fn baseline_force_overwrites_existing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("baseline_force.json");

    // First run
    tokmd_cmd()
        .args(["baseline", "--output"])
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    // A successful no-op must not pass the overwrite check.
    let first: serde_json::Value = serde_json::from_slice(&fs::read(&out_file)?)?;
    assert_eq!(
        first
            .get("baseline_version")
            .and_then(serde_json::Value::as_u64),
        Some(1)
    );
    fs::write(&out_file, r#"{"sentinel":true}"#)?;

    // Second run with --force should also succeed
    tokmd_cmd()
        .args(["baseline", "--output"])
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    let second: serde_json::Value =
        serde_json::from_str(&content).context("valid JSON after overwrite")?;
    assert_eq!(
        second
            .get("baseline_version")
            .and_then(serde_json::Value::as_u64),
        Some(1)
    );
    assert!(second.get("sentinel").is_none());
    assert_eq!(
        second
            .pointer("/metrics/total_files")
            .and_then(serde_json::Value::as_u64),
        Some(7)
    );

    Ok(())
}

#[test]
fn baseline_without_determinism_has_no_determinism_field() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("baseline_nodet.json");

    tokmd_cmd()
        .args(["baseline", "--output"])
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    let json: serde_json::Value = serde_json::from_str(&content)?;

    assert!(
        json.get("determinism").is_none(),
        "determinism should be absent without --determinism flag"
    );

    Ok(())
}

// ===========================================================================
// Diff command
// ===========================================================================

#[test]
fn diff_no_args_shows_error() {
    tokmd_cmd().arg("diff").assert().failure().stderr(
        predicate::str::contains("--from")
            .or(predicate::str::contains("Provide"))
            .or(predicate::str::contains("refs/paths")),
    );
}

#[test]
fn diff_same_receipt_twice_shows_zero_diff() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run_dir = dir.path().join("run_for_diff");

    // Generate a run
    tokmd_cmd()
        .args(["run", "--output-dir"])
        .arg(&run_dir)
        .arg(".")
        .assert()
        .success();

    let receipt = run_dir.join("receipt.json");
    assert!(receipt.exists());

    // Diff same file against itself
    let out = tokmd_cmd()
        .args(["diff", "--from"])
        .arg(&receipt)
        .arg("--to")
        .arg(&receipt)
        .output()?;
    assert!(out.status.success(), "diff failed: {out:?}");
    let text = std::str::from_utf8(&out.stdout)?;
    assert!(text.contains("## Diff:"), "{text}");
    for metric in ["LOC", "Lines", "Files", "Bytes", "Tokens"] {
        let prefix = format!("|{metric}|");
        let line = text
            .lines()
            .find(|s| s.starts_with(&prefix))
            .with_context(|| format!("missing {metric} row in {text}"))?;
        assert_eq!(
            line.split('|').nth(4),
            Some("0"),
            "expected zero delta in {line}"
        );
    }
    Ok(())
}

#[test]
fn diff_json_format_produces_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run_dir = dir.path().join("run_diff_json");

    tokmd_cmd()
        .args(["run", "--output-dir"])
        .arg(&run_dir)
        .arg(".")
        .assert()
        .success();

    let receipt = run_dir.join("receipt.json");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    let output = cmd
        .args(["diff", "--format", "json", "--from"])
        .arg(&receipt)
        .arg("--to")
        .arg(&receipt)
        .output()
        .context("diff json")?;

    assert!(output.status.success());
    let _: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))
        .context("diff JSON output should be valid")?;

    Ok(())
}

#[test]
fn diff_help_exits_zero() {
    tokmd_cmd()
        .args(["diff", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("diff"));
}

#[test]
fn diff_compact_mode_works() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run_dir = dir.path().join("run_compact");

    tokmd_cmd()
        .args(["run", "--output-dir"])
        .arg(&run_dir)
        .arg(".")
        .assert()
        .success();

    let receipt = run_dir.join("receipt.json");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.arg("diff")
        .arg("--compact")
        .arg("--from")
        .arg(&receipt)
        .arg("--to")
        .arg(&receipt)
        .assert()
        .success()
        .stdout(predicate::str::contains("|Metric|Value|"));

    Ok(())
}

// ===========================================================================
// General: all subcommands accept --help
// ===========================================================================

#[test]
fn all_complex_commands_accept_help() {
    for subcmd in ["context", "handoff", "baseline", "diff"] {
        tokmd_cmd().args([subcmd, "--help"]).assert().success();
    }
}

// ===========================================================================
// General: invalid flags produce helpful errors
// ===========================================================================

#[test]
fn context_invalid_mode_produces_error() {
    tokmd_cmd()
        .args(["context", "--mode", "invalid_mode_xyz"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("invalid").or(predicate::str::contains("possible values")),
        );
}

#[test]
fn handoff_invalid_preset_produces_error() -> anyhow::Result<()> {
    let dir = tempdir()?;
    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(dir.path().join("bad"))
        .args(["--preset", "nonexistent_preset"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("invalid").or(predicate::str::contains("possible values")),
        );

    Ok(())
}

#[test]
fn diff_invalid_format_produces_error() {
    tokmd_cmd()
        .args(["diff", "--format", "bogus_format"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("invalid").or(predicate::str::contains("possible values")),
        );
}

// ===========================================================================
// JSON validity across commands
// ===========================================================================

#[test]
fn context_json_output_is_parseable() -> anyhow::Result<()> {
    let output = tokmd_cmd().args(["context", "--mode", "json"]).output()?;
    assert!(output.status.success());
    let _: serde_json::Value =
        serde_json::from_str(&String::from_utf8_lossy(&output.stdout)).context("valid JSON")?;

    Ok(())
}

#[test]
fn baseline_json_output_is_parseable() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("bl_parse.json");

    tokmd_cmd()
        .args(["baseline", "--output"])
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    let _: serde_json::Value = serde_json::from_str(&content).context("valid baseline JSON")?;

    Ok(())
}

#[test]
fn handoff_intelligence_json_is_parseable() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_parse_w48");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let content = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let json: serde_json::Value = serde_json::from_str(&content).context("valid JSON")?;
    assert!(json["tree"].is_string());

    Ok(())
}
