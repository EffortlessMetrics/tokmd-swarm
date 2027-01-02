//! BDD-style scenario tests for the `export` command.
//!
//! Each test follows the Given/When/Then pattern to verify key user-facing
//! workflows of the file-level export command.

mod common;
#[path = "support/export_jsonl.rs"]
mod export_jsonl;
#[path = "support/fixture_export.rs"]
mod fixture_export;

use anyhow::Context;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use assert_cmd::Command;
use serde_json::Value;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// Scenario 1: JSONL export produces valid JSON on each line
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_jsonl_then_each_line_is_valid_json() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I export as JSONL
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("tokmd export JSONL command should succeed")?;

    // Then: each line is valid JSON
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("tokmd output should be valid UTF-8")?;
    let rows = export_jsonl::rows(&stdout)?;
    fixture_export::check(&rows, None)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 2: JSONL meta line has schema_version
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_jsonl_then_meta_has_schema_version() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I export as JSONL
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("tokmd export JSONL command should succeed")?;

    // Then: the first line (meta) has schema_version
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("tokmd output should be valid UTF-8")?;
    let first_line = stdout
        .lines()
        .next()
        .context("JSONL output should have at least one line for metadata")?;
    let meta: Value =
        serde_json::from_str(first_line).context("JSONL meta line should be valid JSON")?;
    assert!(
        meta["schema_version"].is_number(),
        "meta line should have schema_version"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 3: CSV export has header with expected columns
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_csv_then_header_matches_expected_columns() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I export as CSV
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("tokmd export CSV command should succeed")?;

    // Then: header row has expected columns
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("tokmd output should be valid UTF-8")?;
    let header = stdout
        .lines()
        .next()
        .context("CSV output should have a header line")?;

    assert!(
        header.contains("path") || header.contains("file"),
        "CSV header should contain path/file column"
    );
    assert!(
        header.contains("language") || header.contains("lang"),
        "CSV header should contain language column"
    );
    assert!(
        header.contains("code"),
        "CSV header should contain code column"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 4: CSV rows have consistent column count
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_csv_then_rows_have_consistent_columns() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I export as CSV
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("tokmd export CSV command should succeed")?;

    // Then: all data rows have the same column count as the header
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("tokmd output should be valid UTF-8")?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "need header + at least one data row");

    let header_cols = lines.first().context("missing header")?.split(',').count();
    for (i, line) in lines.iter().skip(1).enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols = line.split(',').count();
        assert_eq!(
            cols,
            header_cols,
            "row {} has {} cols, header has {}",
            i + 1,
            cols,
            header_cols
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 5: --redact paths hides real file paths
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_redact_paths_then_no_real_paths() -> anyhow::Result<()> {
    // Given: a project with source files (e.g., main.rs, script.js)
    // When: I export as JSON with --redact paths
    let output = tokmd_cmd()
        .args(["export", "--format", "json", "--redact", "paths"])
        .output()
        .context("tokmd export with path redaction command should succeed")?;

    // Then: no real file paths appear in output
    assert!(output.status.success());
    let json: Value =
        serde_json::from_slice(&output.stdout).context("tokmd output should be valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("JSON output rows field should be an array")?;
    assert!(!rows.is_empty(), "should have rows");

    let known_filenames = ["main.rs", "script.js", "large.rs", "README.md", "mixed.md"];
    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("JSON row path field should be a string")?;
        for name in &known_filenames {
            assert!(
                !path.contains(name),
                "redacted output should not contain '{name}', found in path: {path}"
            );
        }
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 6: JSON export has mode and schema_version
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_json_then_has_mode_and_schema() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I export as JSON
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("tokmd export JSON command should succeed")?;

    // Then: output has mode="export" and schema_version
    assert!(output.status.success());
    let json: Value =
        serde_json::from_slice(&output.stdout).context("tokmd output should be valid JSON")?;
    assert_eq!(json["mode"], "export", "mode should be 'export'");
    assert!(
        json["schema_version"].is_number(),
        "should have schema_version"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 7: Export rows have path and language fields
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_json_then_rows_have_path_and_language() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I export as JSON
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("tokmd export JSON command should succeed")?;

    // Then: each row has path and language fields
    assert!(output.status.success());
    let json: Value =
        serde_json::from_slice(&output.stdout).context("tokmd output should be valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("JSON output rows field should be an array")?;
    assert!(!rows.is_empty());

    for row in rows {
        assert!(row["path"].is_string(), "each row should have path");
        assert!(row["lang"].is_string(), "each row should have lang");
        assert!(row["code"].is_number(), "each row should have code count");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 8: Empty directory export produces empty rows
// ---------------------------------------------------------------------------

#[test]
fn given_empty_dir_when_export_json_then_empty_rows() -> anyhow::Result<()> {
    // Given: an empty directory
    let dir =
        tempdir().context("creation of temporary directory for empty dir test should succeed")?;
    std::fs::create_dir_all(dir.path().join(".git")).context("create .git marker")?;

    // When: I export as JSON
    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .args(["export", "--format", "json"])
        .output()
        .context("tokmd export command on empty directory should succeed")?;

    // Then: rows array is empty
    assert!(output.status.success());
    let json: Value =
        serde_json::from_slice(&output.stdout).context("tokmd output should be valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("JSON output rows field should be an array")?;
    assert!(rows.is_empty(), "empty dir should produce no export rows");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 9: Export with --children separate records the mode
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_children_separate_then_mode_recorded() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd export --format json --children separate`
    let output = tokmd_cmd()
        .args(["export", "--format", "json", "--children", "separate"])
        .output()
        .context("failed to execute tokmd export --children separate")?;

    // Then: the children mode is recorded in args
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.pointer("/args/children")
            .and_then(Value::as_str)
            .context("expected child mode")?,
        "separate",
        "args should record children=separate"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 10: Export with --children parents-only records the mode
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_export_children_parents_only_then_mode_recorded() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd export --format json --children parents-only`
    let output = tokmd_cmd()
        .args(["export", "--format", "json", "--children", "parents-only"])
        .output()
        .context("failed to execute tokmd export --children parents-only")?;

    // Then: the children mode is recorded in args
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.pointer("/args/children")
            .and_then(Value::as_str)
            .context("expected child mode")?,
        "parents-only",
        "args should record children=parents-only"
    );

    Ok(())
}
