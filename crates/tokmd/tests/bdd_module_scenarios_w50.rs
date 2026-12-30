//! BDD-style scenario tests for the `module` command.
//!
//! Each test follows the Given/When/Then pattern to verify key user-facing
//! workflows of the module breakdown command.

mod common;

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
// Scenario 1: Module keys use forward slashes
// ---------------------------------------------------------------------------

#[test]
fn given_nested_dirs_when_module_json_then_keys_use_forward_slashes() -> anyhow::Result<()> {
    // Given: a project with nested directories (fixture has src/)
    // When: I run `tokmd module --format json`
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("failed to execute tokmd module --format json")?;

    // Then: module keys use forward slashes (path normalization)
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;
    assert!(!rows.is_empty(), "should have at least one module");

    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module should be string")?;
        assert!(
            !module.contains('\\'),
            "module key should not contain backslashes: {module}"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 2: --module-depth 0 produces only top-level modules
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_depth_0_then_only_top_level_modules() -> anyhow::Result<()> {
    // Given: a project with nested directories
    // When: I run `tokmd module --format json --module-depth 0`
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--module-depth", "0"])
        .output()
        .context("failed to execute tokmd module --module-depth 0")?;

    // Then: only top-level modules appear (no nested slashes)
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.get("module_depth")
            .and_then(Value::as_u64)
            .context("expected module depth")?,
        0,
        "module_depth should be 0"
    );

    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;
    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module should be string")?;
        assert!(
            !module.contains('/'),
            "depth 0 should not produce nested modules, got: {module}"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 3: Single-file project produces one module entry
// ---------------------------------------------------------------------------

#[test]
fn given_single_file_project_when_module_then_one_entry() -> anyhow::Result<()> {
    // Given: a directory with a single source file
    let dir = tempdir()?;
    std::fs::create_dir_all(dir.path().join(".git")).context("create .git marker")?;
    std::fs::write(dir.path().join("main.rs"), "fn main() {}\n").context("write main.rs")?;

    // When: I run `tokmd module --format json`
    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .args(["module", "--format", "json"])
        .output()
        .context("failed to execute tokmd module")?;

    // Then: exactly one module entry exists
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;
    assert_eq!(rows.len(), 1, "single-file project should have one module");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 4: Module JSON has mode and total fields
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_module_json_then_has_mode_and_total() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd module --format json`
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("failed to execute tokmd module --format json")?;

    // Then: JSON has mode="module" and total object
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["mode"], "module", "mode should be 'module'");
    assert!(json["total"].is_object(), "total should be present");
    assert!(
        json["total"]["code"].is_number(),
        "total should have code count"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 5: Module rows have expected fields
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_module_json_then_rows_have_expected_fields() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd module --format json`
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("failed to execute tokmd module --format json")?;

    // Then: each row has module, code, lines fields
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;

    for row in rows {
        assert!(
            row["module"].is_string(),
            "each row should have module field"
        );
        assert!(row["code"].is_number(), "each row should have code field");
        assert!(row["lines"].is_number(), "each row should have lines field");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 6: Module with --children separate records the mode
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_module_children_separate_then_mode_recorded() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd module --format json --children separate`
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--children", "separate"])
        .output()
        .context("failed to execute tokmd module --children separate")?;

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
// Scenario 7: Module TSV output is tab-separated
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_module_tsv_then_tab_separated() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd module --format tsv`
    let output = tokmd_cmd()
        .args(["module", "--format", "tsv"])
        .output()
        .context("failed to execute tokmd module --format tsv")?;

    // Then: output is tab-separated with header
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "need header + data");

    let header = lines.first().context("missing header")?;
    assert!(header.contains('\t'), "TSV header should contain tabs");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 8: Module with --children parents-only records the mode
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_module_children_parents_only_then_mode_recorded() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd module --format json --children parents-only`
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--children", "parents-only"])
        .output()
        .context("failed to execute tokmd module --children parents-only")?;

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
