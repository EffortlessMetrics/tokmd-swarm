#![cfg(feature = "analysis")]

//! CLI-level feature gate boundary tests.
//!
//! Verifies that the tokmd CLI correctly surfaces feature availability
//! through JSON output structure, help text, and graceful degradation.
//! Enforces the "no green by omission" invariant at the CLI boundary.

mod common;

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

// -- help text feature visibility --

/// Analyze help must list all known presets so users know what's available.
#[test]
fn analyze_help_lists_preset_values() {
    tokmd()
        .args(["analyze", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("receipt"))
        .stdout(predicate::str::contains("deep"));
}

/// Analyze help mentions format options.
#[test]
fn analyze_help_mentions_format_option() {
    tokmd()
        .args(["analyze", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--format"));
}

/// Analyze help mentions the git override flag.
#[test]
fn analyze_help_mentions_git_flag() {
    tokmd()
        .args(["analyze", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("git"));
}

// -- JSON output structure tests --

/// Analyze receipt preset JSON output includes warnings array.
#[test]
fn analyze_receipt_json_includes_warnings_array() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("warnings")
            .is_some_and(serde_json::Value::is_array),
        "warnings must be an array"
    );

    Ok(())
}

/// Analyze receipt preset JSON output includes status field.
#[test]
fn analyze_receipt_json_includes_status_field() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let status = json
        .get("status")
        .context("missing field")?
        .as_str()
        .context("expected text")?;
    assert!(
        status == "complete" || status == "partial",
        "status must be 'complete' or 'partial', got: {status}"
    );

    Ok(())
}

/// Deep preset JSON output has schema_version and derived section.
#[test]
fn analyze_deep_json_has_schema_and_derived() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "deep", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64)
            == Some(u64::from(tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION))
    );
    assert!(
        json.get("derived")
            .is_some_and(serde_json::Value::is_object),
        "deep must produce derived"
    );

    Ok(())
}

/// Deep preset JSON includes tool.name = "tokmd".
#[test]
fn analyze_deep_json_tool_name() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "deep", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let tool_name = json
        .get("tool")
        .context("missing tool")?
        .get("name")
        .context("missing name")?
        .as_str()
        .context("expected text")?;
    assert_eq!(tool_name, "tokmd");

    Ok(())
}

/// Health preset JSON always has warnings array (possibly non-empty
/// if content/walk features are missing).
#[test]
fn analyze_health_json_has_warnings() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "health", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("warnings")
            .is_some_and(serde_json::Value::is_array)
    );

    Ok(())
}

// -- graceful degradation --

/// Invalid preset name returns non-zero exit code.
#[test]
fn analyze_invalid_preset_fails() {
    tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "nonexistent_w71"])
        .assert()
        .failure();
}

/// Analyze with --no-git flag suppresses git enricher (deep preset).
#[test]
fn analyze_deep_no_git_flag_suppresses_git() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args([
            "analyze", "--preset", "deep", "--format", "json", "--no-git",
        ])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["mode"], "analysis");
    assert_eq!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64),
        Some(u64::from(tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION))
    );
    assert!(
        json.get("derived")
            .is_some_and(serde_json::Value::is_object)
    );
    // A fixture with no usable history can also yield null without the flag.
    assert_eq!(
        json.pointer("/args/git")
            .and_then(serde_json::Value::as_bool),
        Some(false)
    );
    assert!(
        json.get("git").is_some_and(serde_json::Value::is_null),
        "the git field must be present and null with --no-git"
    );

    Ok(())
}

/// Analyze receipt preset exits successfully -- it requires no optional features.
#[test]
fn analyze_receipt_always_succeeds() {
    tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .assert()
        .success();
}

/// Analyze with --preset deep includes all available features.
#[test]
fn analyze_deep_includes_available_features() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "deep", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;

    assert!(
        json.get("derived")
            .is_some_and(serde_json::Value::is_object),
        "deep must include derived"
    );
    assert_eq!(json["mode"], "analysis");

    Ok(())
}

// -- all presets produce valid JSON --

/// Every preset produces parseable JSON with required envelope fields.
#[test]
fn all_presets_produce_valid_json_envelope() -> anyhow::Result<()> {
    let presets = [
        "receipt",
        "health",
        "risk",
        "supply",
        "architecture",
        "security",
        "deep",
    ];
    for preset in presets {
        let output = tokmd()
            .current_dir(fixture())
            .args(["analyze", "--preset", preset, "--format", "json"])
            .output()?;
        assert!(
            output.status.success(),
            "preset '{preset}' must succeed, stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let json: serde_json::Value =
            serde_json::from_slice(&output.stdout).with_context(|| {
                format!(
                    "invalid {preset} output: {}",
                    String::from_utf8_lossy(&output.stdout)
                )
            })?;
        assert_eq!(
            json.get("mode").and_then(serde_json::Value::as_str),
            Some("analysis")
        );
        if json.get("status").and_then(serde_json::Value::as_str) == Some("partial") {
            assert!(
                json.get("warnings")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|items| !items.is_empty()),
                "missing reason for partial {preset}"
            );
        }
        assert!(
            json.get("schema_version")
                .and_then(serde_json::Value::as_u64)
                == Some(u64::from(tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION)),
            "preset '{preset}' must have schema_version"
        );
        assert!(
            json.get("warnings")
                .is_some_and(serde_json::Value::is_array),
            "preset '{preset}' must have warnings"
        );
        assert!(
            matches!(
                json.get("status").and_then(serde_json::Value::as_str),
                Some("complete" | "partial")
            ),
            "preset '{preset}' must have status"
        );
        assert!(
            json.pointer("/tool/name")
                .and_then(serde_json::Value::as_str)
                == Some("tokmd"),
            "preset '{preset}' must have tool"
        );
    }

    Ok(())
}

/// Receipt-mode JSON never includes git, entropy, or assets sections.
#[test]
fn receipt_json_excludes_optional_sections() -> anyhow::Result<()> {
    let output = tokmd()
        .current_dir(fixture())
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()?;
    assert!(output.status.success());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout)?;

    assert!(
        json.get("git").is_some_and(serde_json::Value::is_null),
        "receipt must not include git"
    );
    assert!(
        json.get("entropy").is_some_and(serde_json::Value::is_null),
        "receipt must not include entropy"
    );
    assert!(
        json.get("assets").is_some_and(serde_json::Value::is_null),
        "receipt must not include assets"
    );

    Ok(())
}
