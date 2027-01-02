#![cfg(feature = "git")]
//! Deep round-2 context and handoff CLI integration tests (W51).

mod common;

#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/selection.rs"]
mod selection;
use anyhow::Context as _;
use assert_cmd::Command;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// context --mode list
// ---------------------------------------------------------------------------

#[test]
fn context_list_mode_succeeds() {
    tokmd_cmd()
        .args(["context", "--mode", "list", "--budget", "1000"])
        .assert()
        .success();
}

#[test]
fn context_list_mode_contains_file_paths() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "list", "--budget", "50000"])
        .output()
        .context("failed to run")?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let paths: Vec<_> = stdout
        .lines()
        .filter_map(|line| {
            line.strip_prefix('|')?
                .split_once('|')
                .map(|(name, _)| name)
        })
        .filter(|name| *name != "Path" && !name.starts_with("---"))
        .collect();
    let expected = [
        "Cargo.toml",
        "README.md",
        "large.rs",
        "mixed.md",
        "script.js",
        "space file.rs",
        "src/main.rs",
    ];
    assert_eq!(paths.len(), expected.len());
    assert!(
        expected.iter().all(|path| paths.contains(path)),
        "unexpected list {paths:?}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// context --mode json
// ---------------------------------------------------------------------------

#[test]
fn context_json_mode_produces_valid_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "50000"])
        .output()
        .context("failed to run")?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value =
        serde_json::from_str(&stdout).with_context(|| format!("invalid JSON, stdout {stdout}"))?;
    assert!(parsed.is_object());

    Ok(())
}

#[test]
fn context_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "50000"])
        .output()
        .context("failed to run")?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert_eq!(
        parsed["schema_version"].as_u64(),
        Some(4),
        "context schema_version should be 4"
    );

    Ok(())
}

#[test]
fn context_json_has_required_fields() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "50000"])
        .output()
        .context("failed to run")?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert!(parsed["budget_tokens"].is_number());
    assert!(parsed["used_tokens"].is_number());
    assert!(parsed["files"].is_array());
    assert!(parsed["mode"].as_str() == Some("context"));

    Ok(())
}

// ---------------------------------------------------------------------------
// context --budget
// ---------------------------------------------------------------------------

#[test]
fn context_budget_limits_tokens() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "500"])
        .output()
        .context("failed to run")?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert_eq!(parsed["budget_tokens"], 500);
    selection::selected(&parsed, false)?;
    Ok(())
}

#[test]
fn context_budget_k_suffix_works() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "2k"])
        .output()
        .context("failed to run")?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert_eq!(parsed["budget_tokens"].as_u64(), Some(2000));

    Ok(())
}

// ---------------------------------------------------------------------------
// context with filters
// ---------------------------------------------------------------------------

#[test]
fn context_exclude_filter_reduces_output() -> anyhow::Result<()> {
    let with_all = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "50000"])
        .output()
        .context("failed to run")?;
    let with_exclude = tokmd_cmd()
        .args([
            "context",
            "--mode",
            "json",
            "--budget",
            "50000",
            "--exclude",
            "*.md",
        ])
        .output()
        .context("failed to run")?;

    assert!(with_all.status.success());
    assert!(with_exclude.status.success());

    let all_json: serde_json::Value = serde_json::from_slice(&with_all.stdout)?;
    let excl_json: serde_json::Value = serde_json::from_slice(&with_exclude.stdout)?;

    let all = selection::selected(&all_json, false)?;
    let excluded = selection::selected(&excl_json, true)?;
    assert_eq!(all.len(), excluded.len() + 2);
    Ok(())
}

// ---------------------------------------------------------------------------
// handoff
// ---------------------------------------------------------------------------

#[test]
fn handoff_minimal_preset_succeeds() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir().context("create temp dir")?;
    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "minimal",
            "--budget",
            "5000",
            "--out-dir",
        ])
        .arg(tmp.path().join("handoff"))
        .assert()
        .success();

    Ok(())
}

#[test]
fn handoff_creates_manifest_json() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir().context("create temp dir")?;
    let out_dir = tmp.path().join("handoff");
    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "minimal",
            "--budget",
            "5000",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    let manifest_path = out_dir.join("manifest.json");
    assert!(manifest_path.exists(), "manifest.json should exist");

    let manifest_str = std::fs::read_to_string(&manifest_path)?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest_str)?;
    assert_eq!(
        manifest["schema_version"].as_u64(),
        Some(5),
        "handoff schema_version should be 5"
    );

    Ok(())
}

#[test]
fn handoff_manifest_has_artifacts_list() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir().context("create temp dir")?;
    let out_dir = tmp.path().join("handoff");
    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "minimal",
            "--budget",
            "5000",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    let manifest_str = std::fs::read_to_string(out_dir.join("manifest.json"))?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest_str)?;
    assert!(manifest["artifacts"].is_array());
    assert!(
        !manifest
            .get("artifacts")
            .and_then(serde_json::Value::as_array)
            .context("missing artifacts")?
            .is_empty(),
        "handoff should produce at least one artifact"
    );

    Ok(())
}

#[test]
fn handoff_manifest_mode_is_handoff() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir().context("create temp dir")?;
    let out_dir = tmp.path().join("handoff");
    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "minimal",
            "--budget",
            "5000",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    let manifest_str = std::fs::read_to_string(out_dir.join("manifest.json"))?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest_str)?;
    assert_eq!(manifest["mode"].as_str(), Some("handoff"));

    Ok(())
}

#[test]
fn handoff_standard_preset_succeeds() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir().context("create temp dir")?;
    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "standard",
            "--budget",
            "10000",
            "--out-dir",
        ])
        .arg(tmp.path().join("handoff"))
        .assert()
        .success();

    Ok(())
}

#[test]
fn handoff_no_git_flag_accepted() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir().context("create temp dir")?;
    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "minimal",
            "--budget",
            "5000",
            "--no-git",
            "--out-dir",
        ])
        .arg(tmp.path().join("handoff"))
        .assert()
        .success();

    Ok(())
}
