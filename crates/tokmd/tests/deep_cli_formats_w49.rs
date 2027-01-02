#![cfg(feature = "analysis")]

//! Comprehensive CLI output-format matrix tests for all core commands.
//!
//! Tests the full cross-product of commands × formats, verifying structural
//! invariants: exit code, non-empty output, valid JSON, tab/comma delimiters,
//! markdown headers, schema_version presence, and flag interactions.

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

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ===========================================================================
// lang --format md
// ===========================================================================

#[test]
fn lang_md_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "md"])
        .output()
        .context("lang --format md")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "md output must not be empty");

    Ok(())
}

#[test]
fn lang_md_contains_markdown_headers() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "md"])
        .output()
        .context("lang --format md")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('#') || stdout.contains('|'),
        "md output should contain markdown headers or table pipes"
    );

    Ok(())
}

// ===========================================================================
// lang --format tsv
// ===========================================================================

#[test]
fn lang_tsv_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("lang --format tsv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "tsv output must not be empty");

    Ok(())
}

#[test]
fn lang_tsv_has_tab_characters() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("lang --format tsv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('\t'),
        "tsv output must contain tab characters"
    );

    Ok(())
}

// ===========================================================================
// lang --format json
// ===========================================================================

#[test]
fn lang_json_exits_zero_and_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("lang --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    assert!(json.is_object(), "JSON output must be an object");

    Ok(())
}

#[test]
fn lang_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("lang --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["schema_version"].is_number(),
        "lang JSON must include schema_version"
    );

    Ok(())
}

#[test]
fn lang_json_has_rows_and_total() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("lang --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["rows"].is_array(), "must have rows array");
    assert!(json["total"].is_object(), "must have total object");

    Ok(())
}

// ===========================================================================
// module --format md
// ===========================================================================

#[test]
fn module_md_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "md"])
        .output()
        .context("module --format md")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "md output must not be empty");

    Ok(())
}

#[test]
fn module_md_contains_markdown_elements() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "md"])
        .output()
        .context("module --format md")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('#') || stdout.contains('|'),
        "module md should contain markdown headers or table pipes"
    );

    Ok(())
}

// ===========================================================================
// module --format tsv
// ===========================================================================

#[test]
fn module_tsv_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "tsv"])
        .output()
        .context("module --format tsv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "tsv output must not be empty");

    Ok(())
}

#[test]
fn module_tsv_has_tab_characters() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "tsv"])
        .output()
        .context("module --format tsv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('\t'),
        "module tsv must contain tab characters"
    );

    Ok(())
}

// ===========================================================================
// module --format json
// ===========================================================================

#[test]
fn module_json_exits_zero_and_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("module --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    assert_eq!(json["mode"], "module");

    Ok(())
}

#[test]
fn module_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("module --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["schema_version"].is_number(),
        "module JSON must include schema_version"
    );

    Ok(())
}

#[test]
fn module_json_rows_have_module_field() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("module --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is array")?;
    assert!(!rows.is_empty(), "module should have at least one row");
    for row in rows {
        assert!(row["module"].is_string(), "each row must have module field");
    }

    Ok(())
}

// ===========================================================================
// export --format csv
// ===========================================================================

#[test]
fn export_csv_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("export --format csv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "csv output must not be empty");

    Ok(())
}

#[test]
fn export_csv_has_commas() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("export --format csv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains(','), "csv output must contain commas");

    Ok(())
}

#[test]
fn export_csv_header_has_path_column() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("export --format csv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let header = stdout.lines().next().context("csv should have header")?;
    assert!(
        header.contains("path") || header.contains("file"),
        "CSV header should reference path or file"
    );

    Ok(())
}

// ===========================================================================
// export --format jsonl
// ===========================================================================

#[test]
fn export_jsonl_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("export --format jsonl")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "jsonl output must not be empty");

    Ok(())
}

#[test]
fn export_jsonl_each_line_is_valid_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("export --format jsonl")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let rows = export_jsonl::rows(&stdout)?;
    fixture_export::check(&rows, None)?;
    Ok(())
}

#[test]
fn export_jsonl_meta_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("export --format jsonl")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let first = stdout.lines().next().context("should have meta line")?;
    let meta: Value = serde_json::from_str(first).context("meta is valid JSON")?;
    assert!(
        meta["schema_version"].is_number(),
        "JSONL meta must have schema_version"
    );

    Ok(())
}

// ===========================================================================
// export --format json
// ===========================================================================

#[test]
fn export_json_exits_zero_and_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("export --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    assert_eq!(json["mode"], "export");

    Ok(())
}

#[test]
fn export_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("export --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["schema_version"].is_number(),
        "export JSON must include schema_version"
    );

    Ok(())
}

#[test]
fn export_json_has_rows_array() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("export --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is array")?;
    assert!(!rows.is_empty(), "export should have file rows");

    Ok(())
}

// ===========================================================================
// analyze --format md
// ===========================================================================

#[test]
fn analyze_md_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "md"])
        .output()
        .context("analyze --format md")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "analyze md must not be empty");

    Ok(())
}

#[test]
fn analyze_md_contains_markdown_headers() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "md"])
        .output()
        .context("analyze --format md")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('#') || stdout.contains('|'),
        "analyze md should contain markdown headers or table pipes"
    );

    Ok(())
}

// ===========================================================================
// analyze --format json
// ===========================================================================

#[test]
fn analyze_json_exits_zero_and_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()
        .context("analyze --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    assert!(json.is_object(), "analyze JSON must be an object");

    Ok(())
}

#[test]
fn analyze_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()
        .context("analyze --format json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["schema_version"].is_number(),
        "analyze JSON must include schema_version"
    );

    Ok(())
}

// ===========================================================================
// analyze --format xml
// ===========================================================================

#[test]
fn analyze_xml_exits_zero_and_nonempty() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "xml"])
        .output()
        .context("analyze --format xml")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "analyze xml must not be empty");

    Ok(())
}

#[test]
fn analyze_xml_has_xml_structure() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "xml"])
        .output()
        .context("analyze --format xml")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('<') && stdout.contains('>'),
        "analyze xml must contain XML angle brackets"
    );

    Ok(())
}

// ===========================================================================
// --top N filtering
// ===========================================================================

#[test]
fn lang_top_1_limits_rows_plus_other() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--top", "1"])
        .output()
        .context("lang --top 1")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is array")?;
    // --top 1 yields 1 primary row + 1 "Other" bucket when there are multiple langs
    assert!(
        rows.len() <= 2,
        "top 1 should yield at most 2 rows (1 + Other), got {}",
        rows.len()
    );
    assert!(!rows.is_empty(), "top 1 should yield at least 1 row");

    Ok(())
}

#[test]
fn lang_top_2_limits_rows_plus_other() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--top", "2"])
        .output()
        .context("lang --top 2")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is array")?;
    // --top 2 yields up to 2 primary rows + 1 "Other" bucket
    assert!(
        rows.len() <= 3,
        "top 2 should yield at most 3 rows (2 + Other), got {}",
        rows.len()
    );

    Ok(())
}

#[test]
fn module_top_1_limits_rows_plus_other() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--top", "1"])
        .output()
        .context("module --top 1")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is array")?;
    // --top 1 yields 1 primary row + 1 "Other" bucket when there are multiple modules
    assert!(
        rows.len() <= 2,
        "module top 1 should yield at most 2 rows (1 + Other), got {}",
        rows.len()
    );

    Ok(())
}

// ===========================================================================
// --children collapse vs separate
// ===========================================================================

#[test]
fn lang_children_collapse_vs_separate_differ() -> anyhow::Result<()> {
    let collapse_output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "collapse"])
        .output()
        .context("lang --children collapse")?;

    let separate_output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "separate"])
        .output()
        .context("lang --children separate")?;

    assert!(collapse_output.status.success());
    assert!(separate_output.status.success());

    let collapse_json: Value = serde_json::from_slice(&collapse_output.stdout)?;
    let separate_json: Value = serde_json::from_slice(&separate_output.stdout)?;

    assert_eq!(
        collapse_json
            .pointer("/args/children")
            .and_then(Value::as_str)
            .context("expected child mode")?,
        "collapse"
    );
    assert_eq!(
        separate_json
            .pointer("/args/children")
            .and_then(Value::as_str)
            .context("expected child mode")?,
        "separate"
    );

    // The same four embedded lines contribute to Markdown in collapse mode.
    let counts = |doc: &Value| -> anyhow::Result<std::collections::BTreeMap<String, u64>> {
        let rows = doc
            .get("rows")
            .and_then(Value::as_array)
            .context("missing rows")?;
        let mut result = std::collections::BTreeMap::new();
        for row in rows {
            let label = row
                .get("lang")
                .and_then(Value::as_str)
                .context("missing label")?;
            let code = row
                .get("code")
                .and_then(Value::as_u64)
                .context("missing code")?;
            assert!(
                result.insert(label.to_owned(), code).is_none(),
                "duplicate {label}"
            );
        }
        Ok(result)
    };
    let mut collapsed = counts(&collapse_json)?;
    let mut separate = counts(&separate_json)?;
    assert_eq!(collapsed.remove("Markdown"), Some(4));
    assert_eq!(separate.remove("Rust (embedded)"), Some(3));
    assert_eq!(separate.remove("JavaScript (embedded)"), Some(1));
    assert!(collapsed.contains_key("Rust") && collapsed.contains_key("JavaScript"));
    assert_eq!(separate, collapsed);
    for receipt in [&collapse_json, &separate_json] {
        assert_eq!(
            receipt.pointer("/total/files").and_then(Value::as_u64),
            Some(7)
        );
        assert_eq!(
            receipt.pointer("/total/code").and_then(Value::as_u64),
            Some(26)
        );
    }

    Ok(())
}

#[test]
fn export_children_separate_vs_parents_only_differ() -> anyhow::Result<()> {
    let separate_output = tokmd_cmd()
        .args(["export", "--format", "json", "--children", "separate"])
        .output()
        .context("export --children separate")?;

    let parents_only_output = tokmd_cmd()
        .args(["export", "--format", "json", "--children", "parents-only"])
        .output()
        .context("export --children parents-only")?;

    assert!(separate_output.status.success());
    assert!(parents_only_output.status.success());

    let separate_json: Value = serde_json::from_slice(&separate_output.stdout)?;
    let parents_json: Value = serde_json::from_slice(&parents_only_output.stdout)?;

    assert_eq!(
        separate_json
            .pointer("/args/children")
            .and_then(Value::as_str),
        Some("separate")
    );
    assert_eq!(
        parents_json
            .pointer("/args/children")
            .and_then(Value::as_str),
        Some("parents-only")
    );
    let separate_rows = separate_json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing separate rows")?;
    let parent_rows = parents_json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing parent rows")?;
    fixture_export::check(separate_rows, None)?;
    let expected: Vec<_> = separate_rows
        .iter()
        .filter(|row| row.get("kind").and_then(Value::as_str) == Some("parent"))
        .collect();
    assert_eq!(
        parent_rows.iter().collect::<Vec<_>>(),
        expected,
        "parents-only must preserve the same physical rows"
    );

    Ok(())
}

// ===========================================================================
// --redact paths in export
// ===========================================================================

#[test]
fn export_redact_paths_json_hides_real_filenames() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json", "--redact", "paths"])
        .output()
        .context("export --redact paths")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(!rows.is_empty(), "should have rows");

    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("each row has path")?;
        // Redacted paths are hashed (hex string + extension preserved).
        // They should NOT contain original filenames like "main", "script", etc.
        assert!(
            !path.contains("main") && !path.contains("script") && !path.contains("README"),
            "redacted path should not contain original filename: {path}"
        );
    }

    Ok(())
}

#[test]
fn export_redact_paths_jsonl_meta_indicates_redaction() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl", "--redact", "paths"])
        .output()
        .context("export --redact paths jsonl")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let first = stdout.lines().next().context("meta line")?;
    let meta: Value = serde_json::from_str(first).context("valid meta JSON")?;
    assert_eq!(
        meta["args"]["redact"].as_str(),
        Some("paths"),
        "meta should indicate redact mode"
    );

    Ok(())
}

// ===========================================================================
// Cross-command: all JSON outputs have schema_version
// ===========================================================================

#[test]
fn all_json_outputs_include_schema_version() -> anyhow::Result<()> {
    let commands: Vec<Vec<&str>> = vec![
        vec!["lang", "--format", "json"],
        vec!["module", "--format", "json"],
        vec!["export", "--format", "json"],
        vec!["analyze", "--preset", "receipt", "--format", "json"],
    ];

    for args in &commands {
        let output = tokmd_cmd()
            .args(args)
            .output()
            .with_context(|| format!("run tokmd {args:?}"))?;

        assert!(output.status.success(), "{:?} should exit 0", args);

        let json: Value = serde_json::from_slice(&output.stdout)
            .with_context(|| format!("invalid JSON from {args:?}"))?;

        assert!(
            json["schema_version"].is_number(),
            "{:?} JSON missing schema_version",
            args
        );
    }

    Ok(())
}

// ===========================================================================
// Format consistency: TSV column counts match across rows
// ===========================================================================

#[test]
fn lang_tsv_consistent_column_count() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("lang tsv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 2, "need header + data");

    let header_cols = lines.first().context("missing header")?.split('\t').count();
    for (i, line) in lines.iter().skip(1).enumerate() {
        let cols = line.split('\t').count();
        assert_eq!(
            cols,
            header_cols,
            "lang tsv row {} has {} cols, header has {}",
            i + 1,
            cols,
            header_cols
        );
    }

    Ok(())
}

#[test]
fn module_tsv_consistent_column_count() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "tsv"])
        .output()
        .context("module tsv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 2, "need header + data");

    let header_cols = lines.first().context("missing header")?.split('\t').count();
    for (i, line) in lines.iter().skip(1).enumerate() {
        let cols = line.split('\t').count();
        assert_eq!(
            cols,
            header_cols,
            "module tsv row {} has {} cols, header has {}",
            i + 1,
            cols,
            header_cols
        );
    }

    Ok(())
}

// ===========================================================================
// CSV column count consistency for export
// ===========================================================================

#[test]
fn export_csv_consistent_column_count() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("export csv")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 2, "need header + data");

    let header_cols = lines.first().context("missing header")?.split(',').count();
    for (i, line) in lines.iter().skip(1).enumerate() {
        let cols = line.split(',').count();
        assert_eq!(
            cols,
            header_cols,
            "export csv row {} has {} cols, header has {}",
            i + 1,
            cols,
            header_cols
        );
    }

    Ok(())
}

// ===========================================================================
// Analyze preset interaction with format
// ===========================================================================

#[test]
fn analyze_health_json_exits_zero() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "health", "--format", "json"])
        .output()
        .context("analyze health json")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    assert!(
        json["schema_version"].is_number(),
        "health JSON must have schema_version"
    );

    Ok(())
}

#[test]
fn analyze_health_md_exits_zero() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "health", "--format", "md"])
        .output()
        .context("analyze health md")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(!stdout.trim().is_empty(), "health md must not be empty");

    Ok(())
}
