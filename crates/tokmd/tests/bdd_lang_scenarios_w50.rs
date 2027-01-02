//! BDD-style scenario tests for the `lang` command.
//!
//! Each test follows the Given/When/Then pattern to verify key user-facing
//! workflows of the language summary command.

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
// Scenario 1: JSON output with schema and sorted rows
// ---------------------------------------------------------------------------

#[test]
fn given_rust_project_when_lang_json_then_valid_json_with_schema_and_sorted_rows()
-> anyhow::Result<()> {
    // Given: a Rust project (the fixture contains .rs files)
    // When: I run `tokmd lang --format json`
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("failed to execute tokmd lang --format json")?;

    // Then: I get valid JSON with schema_version and rows sorted by code desc
    assert!(output.status.success(), "command should succeed");
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output should be valid JSON")?;

    assert!(
        json["schema_version"].is_number(),
        "should have schema_version"
    );
    assert_eq!(json["mode"], "lang", "mode should be 'lang'");

    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be an array")?;
    assert!(!rows.is_empty(), "should detect at least one language");

    // Verify descending sort by code (excluding "Other" bucket)
    let mut code_vals = Vec::new();
    for row in rows {
        let lang = row
            .get("lang")
            .and_then(Value::as_str)
            .context("missing language")?;
        if lang != "Other" {
            code_vals.push(
                row.get("code")
                    .and_then(Value::as_u64)
                    .context("missing code")?,
            );
        }
    }
    assert!(code_vals.len() >= 2, "need two languages for sort check");
    for window in code_vals.windows(2) {
        assert!(
            window[0] >= window[1],
            "rows should be sorted descending by code: {} < {}",
            window[0],
            window[1]
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 2: Empty directory produces zero totals
// ---------------------------------------------------------------------------

#[test]
fn given_empty_directory_when_lang_then_zero_totals() -> anyhow::Result<()> {
    // Given: an empty directory
    let dir = tempdir().context("should create temp dir")?;
    std::fs::create_dir_all(dir.path().join(".git")).context("create .git marker")?;

    // When: I run `tokmd lang --format json`
    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .args(["lang", "--format", "json"])
        .output()
        .context("failed to execute tokmd lang on empty dir")?;

    // Then: I get a summary with zero totals
    assert!(
        output.status.success(),
        "command should succeed on empty dir"
    );
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output should be valid JSON")?;

    let total = json.get("total").context("missing total")?;
    assert_eq!(
        total.get("code").and_then(Value::as_u64),
        Some(0),
        "code should be 0"
    );
    assert_eq!(
        total.get("lines").and_then(Value::as_u64),
        Some(0),
        "lines should be 0"
    );
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;
    assert!(rows.is_empty(), "rows should be empty for empty dir");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 3: --top 2 limits to 2 rows plus "Other"
// ---------------------------------------------------------------------------

#[test]
fn given_mixed_language_project_when_top_2_then_at_most_3_rows() -> anyhow::Result<()> {
    // Given: a mixed-language project (fixture has .rs, .js, .md, .toml files)
    // When: I run `tokmd lang --format json --top 2`
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--top", "2"])
        .output()
        .context("failed to execute tokmd lang --top 2")?;

    // Then: I get at most 2 primary rows plus an "Other" bucket
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;

    assert!(!rows.is_empty(), "should have at least 1 row");
    assert!(
        rows.len() <= 3,
        "with --top 2, at most 3 rows expected (2 + Other), got {}",
        rows.len()
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 4: --children collapse merges embedded stats
// ---------------------------------------------------------------------------

#[test]
fn given_project_with_embedded_code_when_children_collapse_then_mode_recorded() -> anyhow::Result<()>
{
    // Given: a project with embedded code (fixture has mixed.md with code blocks)
    // When: I run `tokmd lang --format json --children collapse`
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "collapse"])
        .output()
        .context("failed to execute tokmd lang --children collapse")?;

    // Then: the children mode is recorded as "collapse" in args
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.pointer("/args/children")
            .and_then(Value::as_str)
            .context("expected child mode")?,
        "collapse",
        "args should record children=collapse"
    );

    // And: no row should have "(embedded)" in the lang name
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;
    for row in rows {
        let lang = row
            .get("lang")
            .context("missing lang")?
            .as_str()
            .context("lang should be a string")?;
        assert!(
            !lang.contains("(embedded)"),
            "collapse mode should not have (embedded) rows, found: {lang}"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 5: --children separate produces separate embedded rows
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_children_separate_then_mode_recorded() -> anyhow::Result<()> {
    // Given: a project with files
    // When: I run `tokmd lang --format json --children separate`
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "separate"])
        .output()
        .context("failed to execute tokmd lang --children separate")?;

    // Then: the children mode is recorded as "separate"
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
// Scenario 6: TSV format has tab-separated columns with header
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_lang_tsv_then_tab_separated_with_header() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd lang --format tsv`
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("failed to execute tokmd lang --format tsv")?;

    // Then: output has tab-separated columns with a header row
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();

    assert!(lines.len() >= 2, "need header + at least one data row");

    let header = lines.first().context("missing header")?;
    assert!(header.contains('\t'), "header should be tab-separated");
    assert!(
        header.contains("Code") || header.contains("code"),
        "header should contain Code column"
    );

    // All data rows should have the same column count as the header
    let header_cols = header.split('\t').count();
    for (i, line) in lines.iter().skip(1).enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols = line.split('\t').count();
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
// Scenario 7: JSON output has expected row fields
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_lang_json_then_rows_have_expected_fields() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd lang --format json`
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("failed to execute tokmd lang --format json")?;

    // Then: each row has lang, code, lines, blanks, comments fields
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;
    assert!(!rows.is_empty());

    for row in rows {
        assert!(row["lang"].is_string(), "row should have lang field");
        assert!(row["code"].is_number(), "row should have code field");
        assert!(row["lines"].is_number(), "row should have lines field");
        assert!(row["files"].is_number(), "row should have files field");
        assert!(row["bytes"].is_number(), "row should have bytes field");
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 8: JSON output contains tool metadata
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_lang_json_then_has_tool_and_args_metadata() -> anyhow::Result<()> {
    // Given: a project
    // When: I run `tokmd lang --format json`
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("failed to execute tokmd lang --format json")?;

    // Then: output contains tool and args metadata
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["tool"].is_object(), "should have tool metadata");
    assert!(json["args"].is_object(), "should have args metadata");
    assert!(
        json["generated_at_ms"].is_number(),
        "should have generated_at_ms"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 9: Markdown format produces table
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_lang_md_then_markdown_table_output() -> anyhow::Result<()> {
    // Given: a project with source files
    // When: I run `tokmd lang --format md`
    let output = tokmd_cmd()
        .args(["lang", "--format", "md"])
        .output()
        .context("failed to execute tokmd lang --format md")?;

    // Then: output contains a markdown table with pipe delimiters
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('|'),
        "markdown output should contain pipe characters"
    );
    assert!(
        stdout
            .lines()
            .any(|l| l.contains("|---") || l.contains("|:--")),
        "markdown output should contain table separator"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 10: Rust is detected in the fixture
// ---------------------------------------------------------------------------

#[test]
fn given_rust_project_when_lang_json_then_rust_detected() -> anyhow::Result<()> {
    // Given: a project with .rs files
    // When: I run `tokmd lang --format json`
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("failed to execute tokmd lang --format json")?;

    // Then: Rust appears in the rows
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows should be array")?;
    let has_rust = rows
        .iter()
        .any(|r| r.get("lang").and_then(Value::as_str) == Some("Rust"));
    assert!(has_rust, "should detect Rust in fixture project");

    Ok(())
}
