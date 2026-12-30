#![cfg(feature = "analysis")]

//! E2E tests validating JSON output structure for all major CLI commands.
//!
//! These tests exercise `--format json` on each command and verify the
//! top-level shape of the emitted JSON using `serde_json`.

mod common;

use anyhow::Context;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// lang --format json
// ---------------------------------------------------------------------------

#[test]
fn json_output_lang_is_valid_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("lang")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd lang")?;

    assert!(output.status.success(), "tokmd lang failed");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert_eq!(json["mode"], "lang", "mode should be 'lang'");
    assert!(
        json["schema_version"].is_number(),
        "schema_version should be present"
    );
    assert!(
        json["generated_at_ms"].is_number(),
        "generated_at_ms should be present"
    );
    assert!(json["tool"].is_object(), "tool metadata should be present");
    assert!(json["rows"].is_array(), "rows array should be present");

    Ok(())
}

#[test]
fn json_output_lang_rows_have_expected_fields() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("lang")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd lang")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is an array")?;
    assert!(!rows.is_empty(), "should detect at least one language");

    let first = rows.first().context("missing first row")?;
    assert!(first["lang"].is_string(), "row should have a lang field");
    assert!(first["code"].is_number(), "row should have code count");
    assert!(first["lines"].is_number(), "row should have lines count");

    Ok(())
}

#[test]
fn json_output_lang_contains_rust() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("lang")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd lang")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is an array")?;
    let has_rust = rows
        .iter()
        .any(|r| r.get("lang").and_then(Value::as_str) == Some("Rust"));
    assert!(has_rust, "fixture should contain Rust files");

    Ok(())
}

#[test]
fn json_output_lang_total_present() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("lang")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd lang")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert!(json["total"].is_object(), "total object should be present");
    assert!(
        json["total"]["code"].is_number(),
        "total should have code count"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// module --format json
// ---------------------------------------------------------------------------

#[test]
fn json_output_module_is_valid_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("module")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd module")?;

    assert!(output.status.success(), "tokmd module failed");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert_eq!(json["mode"], "module", "mode should be 'module'");
    assert!(
        json["schema_version"].is_number(),
        "schema_version should be present"
    );
    assert!(
        json["generated_at_ms"].is_number(),
        "generated_at_ms should be present"
    );
    assert!(json["tool"].is_object(), "tool metadata should be present");
    assert!(json["rows"].is_array(), "rows array should be present");

    Ok(())
}

#[test]
fn json_output_module_rows_have_expected_fields() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("module")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd module")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is an array")?;
    assert!(!rows.is_empty(), "should detect at least one module");

    let first = rows.first().context("missing first row")?;
    assert!(
        first["module"].is_string(),
        "row should have a module field"
    );
    assert!(first["code"].is_number(), "row should have code count");

    Ok(())
}

#[test]
fn json_output_module_has_root() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("module")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd module")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is an array")?;
    let has_root = rows
        .iter()
        .any(|r| r.get("module").and_then(Value::as_str) == Some("(root)"));
    assert!(has_root, "fixture should have a (root) module");

    Ok(())
}

#[test]
fn json_output_module_total_present() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("module")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd module")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert!(json["total"].is_object(), "total should be present");

    Ok(())
}

// ---------------------------------------------------------------------------
// export --format json  (single JSON object)
// ---------------------------------------------------------------------------

#[test]
fn json_output_export_json_is_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("export")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd export")?;

    assert!(output.status.success(), "tokmd export --format json failed");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert_eq!(json["mode"], "export", "mode should be 'export'");
    assert!(
        json["schema_version"].is_number(),
        "schema_version should be present"
    );
    assert!(
        json["generated_at_ms"].is_number(),
        "generated_at_ms should be present"
    );

    Ok(())
}

#[test]
fn json_output_export_json_has_rows() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("export")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd export")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert!(json["rows"].is_array(), "rows array should be present");
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    assert!(!rows.is_empty(), "should have at least one file row");

    let first = rows.first().context("missing first row")?;
    assert!(first["path"].is_string(), "file row should have path");
    assert!(first["lang"].is_string(), "file row should have lang");
    assert!(first["code"].is_number(), "file row should have code count");

    Ok(())
}

// ---------------------------------------------------------------------------
// export --format jsonl  (newline-delimited JSON)
// ---------------------------------------------------------------------------

#[test]
fn json_output_export_jsonl_lines_are_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("export")
        .arg("--format")
        .arg("jsonl")
        .output()
        .context("failed to execute tokmd export")?;

    assert!(
        output.status.success(),
        "tokmd export --format jsonl failed"
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 2, "should have meta + at least one data row");

    // Every line must be valid JSON
    for (i, line) in lines.iter().enumerate() {
        let _: Value =
            serde_json::from_str(line).with_context(|| format!("invalid JSONL line {}", i + 1))?;
    }

    // First line is the meta record
    let meta: Value = serde_json::from_str(lines.first().context("missing header")?)?;
    assert_eq!(
        meta["mode"], "export",
        "meta record should have mode=export"
    );
    assert!(
        meta["schema_version"].is_number(),
        "meta should have schema_version"
    );

    Ok(())
}

#[test]
fn json_output_export_jsonl_data_rows_have_path() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("export")
        .arg("--format")
        .arg("jsonl")
        .output()
        .context("failed to execute tokmd export")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();

    // Data rows (skip meta)
    for line in lines.iter().skip(1) {
        let row: Value = serde_json::from_str(line)?;
        assert!(row["path"].is_string(), "data row should have a path field");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// analyze --format json --preset receipt
// ---------------------------------------------------------------------------

#[test]
fn json_output_analyze_receipt_is_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("analyze")
        .arg("--format")
        .arg("json")
        .arg("--preset")
        .arg("receipt")
        .output()
        .context("failed to execute tokmd analyze")?;

    assert!(output.status.success(), "tokmd analyze failed");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert_eq!(json["mode"], "analysis", "mode should be 'analysis'");
    assert!(
        json["schema_version"].is_number(),
        "schema_version should be present"
    );
    assert!(
        json["generated_at_ms"].is_number(),
        "generated_at_ms should be present"
    );
    assert!(json["source"].is_object(), "source should be present");
    assert!(json["args"].is_object(), "args should be present");

    Ok(())
}

#[test]
fn json_output_analyze_receipt_has_derived() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("analyze")
        .arg("--format")
        .arg("json")
        .arg("--preset")
        .arg("receipt")
        .output()
        .context("failed to execute tokmd analyze")?;
    assert!(output.status.success(), "command failed: {output:?}");

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output is not valid JSON")?;

    assert!(
        json["derived"].is_object(),
        "derived section should be present"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// badge (SVG output — no --format json, verify it still succeeds)
// ---------------------------------------------------------------------------

#[test]
fn json_output_badge_produces_svg() {
    tokmd_cmd()
        .arg("badge")
        .arg("--metric")
        .arg("lines")
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"));
}
