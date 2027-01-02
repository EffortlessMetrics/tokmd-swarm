#![cfg(feature = "analysis")]

//! CLI feature-gate boundary tests.
//!
//! Verifies that the tokmd CLI degrades gracefully when optional features
//! may be absent, that help text is accurate, and that JSON output always
//! has the expected structure.

mod common;

#[path = "support/fixture_export.rs"]
mod fixture_export;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;

fn tokmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

fn fixture() -> std::path::PathBuf {
    common::fixture_root().to_path_buf()
}

// ── help text tests ──────────────────────────────────────────────────

#[test]
fn help_text_exits_successfully() {
    tokmd().arg("--help").assert().success();
}

#[test]
fn help_text_mentions_analyze() {
    tokmd()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("analyze"));
}

#[test]
fn analyze_help_text_mentions_preset() {
    tokmd()
        .args(["analyze", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("preset"));
}

#[test]
fn export_help_text_exits_successfully() {
    tokmd().args(["export", "--help"]).assert().success();
}

#[test]
fn lang_help_text_exits_successfully() {
    tokmd().args(["lang", "--help"]).assert().success();
}

#[test]
fn module_help_text_exits_successfully() {
    tokmd().args(["module", "--help"]).assert().success();
}

// ── JSON output structure tests ──────────────────────────────────────

#[test]
fn lang_json_output_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["lang", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64)
            == Some(u64::from(tokmd_types::SCHEMA_VERSION)),
        "JSON must include schema_version"
    );

    Ok(())
}

#[test]
fn module_json_output_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["module", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64)
            == Some(u64::from(tokmd_types::SCHEMA_VERSION))
    );

    Ok(())
}

#[test]
fn analyze_receipt_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64),
        Some(u64::from(tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION))
    );
    Ok(())
}

#[test]
fn analyze_receipt_json_has_warnings_field() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("warnings")
            .is_some_and(serde_json::Value::is_array),
        "analyze JSON must include warnings array"
    );

    Ok(())
}

#[test]
fn analyze_receipt_json_has_status_field() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        matches!(
            json.get("status").and_then(serde_json::Value::as_str),
            Some("complete" | "partial")
        ),
        "analyze JSON must include status"
    );

    Ok(())
}

#[test]
fn analyze_receipt_json_has_tool_field() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let tool = json.get("tool").context("must have tool field")?;
    assert_eq!(
        tool.get("name").and_then(serde_json::Value::as_str),
        Some("tokmd")
    );

    Ok(())
}

// ── graceful degradation tests ───────────────────────────────────────

#[test]
fn analyze_with_unknown_preset_shows_error() {
    tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "nonexistent_w53"])
        .assert()
        .failure();
}

#[test]
fn export_json_produces_valid_json() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["export", "--format", "json"])
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        receipt.get("mode").and_then(serde_json::Value::as_str),
        Some("export")
    );
    let rows = receipt
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("missing export rows")?;
    assert_eq!(fixture_export::check(rows, None)?, 7);
    Ok(())
}

#[test]
fn version_flag_exits_successfully() {
    tokmd().arg("--version").assert().success();
}

// ── cockpit command feature gate ─────────────────────────────────────

#[cfg(feature = "git")]
#[test]
fn cockpit_help_mentions_base_and_head() {
    tokmd()
        .args(["cockpit", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--base"))
        .stdout(predicate::str::contains("--head"));
}

#[cfg(not(feature = "git"))]
#[test]
fn cockpit_without_git_feature_fails_with_message() {
    tokmd()
        .current_dir(fixture())
        .args(["cockpit"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("requires the 'git' feature"));
}
