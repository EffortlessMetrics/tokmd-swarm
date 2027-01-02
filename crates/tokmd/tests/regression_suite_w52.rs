#![cfg(feature = "analysis")]

//! Regression test suite – W52
//!
//! Captures known-good behavior to prevent future regressions in receipt
//! structure, output formats, path handling, arithmetic invariants, and
//! serialization round-trips.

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

fn run_json(args: &[&str]) -> anyhow::Result<Value> {
    let output = tokmd_cmd()
        .args(args)
        .output()
        .context("failed to execute tokmd")?;
    assert!(
        output.status.success(),
        "tokmd failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).context("stdout is not valid JSON")
}

fn run_stdout(args: &[&str]) -> anyhow::Result<String> {
    let output = tokmd_cmd()
        .args(args)
        .output()
        .context("failed to execute tokmd")?;
    assert!(
        output.status.success(),
        "tokmd failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).context("non-UTF-8 stdout")
}

// ===========================================================================
// 1. Receipt structure regression
// ===========================================================================

#[test]
fn lang_json_receipt_has_required_keys() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    assert!(json["schema_version"].is_number(), "missing schema_version");
    assert!(json["rows"].is_array(), "missing rows");
    assert!(json["total"].is_object(), "missing total");
    assert!(json["args"].is_object(), "missing args");
    assert!(
        json["generated_at_ms"].is_number(),
        "missing generated_at_ms"
    );

    Ok(())
}

#[test]
fn module_json_receipt_has_required_keys() -> anyhow::Result<()> {
    let json = run_json(&["module", "--format", "json"])?;
    assert!(json["schema_version"].is_number(), "missing schema_version");
    assert!(json["rows"].is_array(), "missing rows");
    assert!(json["total"].is_object(), "missing total");
    assert!(json["args"].is_object(), "missing args");

    Ok(())
}

#[test]
fn export_json_receipt_has_required_keys() -> anyhow::Result<()> {
    let json = run_json(&["export", "--format", "json"])?;
    assert!(json["schema_version"].is_number(), "missing schema_version");
    assert!(json["rows"].is_array(), "missing rows");
    assert!(json["args"].is_object(), "missing args");

    Ok(())
}

#[test]
fn analysis_json_receipt_has_required_keys() -> anyhow::Result<()> {
    let json = run_json(&["analyze", "--preset", "receipt", "--format", "json"])?;
    assert!(json["schema_version"].is_number(), "missing schema_version");
    assert!(json["warnings"].is_array(), "missing warnings");
    assert!(
        json["mode"].as_str() == Some("analysis"),
        "mode != analysis"
    );
    assert!(json["args"].is_object(), "missing args");
    assert!(json["source"].is_object(), "missing source");
    // receipt preset always produces derived metrics
    assert!(
        json["derived"].is_object(),
        "missing derived with receipt preset"
    );

    Ok(())
}

#[test]
fn all_schema_versions_are_numeric() -> anyhow::Result<()> {
    let lang = run_json(&["lang", "--format", "json"])?;
    let module = run_json(&["module", "--format", "json"])?;
    let export = run_json(&["export", "--format", "json"])?;
    let analysis = run_json(&["analyze", "--preset", "receipt", "--format", "json"])?;

    for (name, json) in [
        ("lang", &lang),
        ("module", &module),
        ("export", &export),
        ("analysis", &analysis),
    ] {
        assert!(
            json["schema_version"].is_u64(),
            "{name} schema_version is not a u64"
        );
    }

    Ok(())
}

#[test]
fn all_receipts_include_tool_version() -> anyhow::Result<()> {
    let lang = run_json(&["lang", "--format", "json"])?;
    let module = run_json(&["module", "--format", "json"])?;
    let export = run_json(&["export", "--format", "json"])?;
    let analysis = run_json(&["analyze", "--preset", "receipt", "--format", "json"])?;

    for (name, json) in [
        ("lang", &lang),
        ("module", &module),
        ("export", &export),
        ("analysis", &analysis),
    ] {
        let version = json
            .get("tool")
            .context("missing tool")?
            .get("version")
            .context("missing version")?;
        assert!(version.is_string(), "{name} missing tool.version");
        assert!(
            version.as_str().is_some_and(|v| !v.is_empty()),
            "{name} tool.version is empty"
        );
    }

    Ok(())
}

#[test]
fn totals_values_are_non_negative() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    let total = json.get("total").context("missing total")?;
    for field in ["code", "lines", "files", "bytes", "tokens"] {
        assert!(
            total[field].is_u64(),
            "total.{field} is not a non-negative integer"
        );
    }

    Ok(())
}

#[test]
fn empty_dir_produces_valid_receipt_with_zero_values() -> anyhow::Result<()> {
    let dir = tempfile::tempdir().context("create temp dir")?;
    std::fs::create_dir_all(dir.path().join(".git")).context("create .git marker")?;

    let output = Command::from_std(receipt_cmd::command(dir.path()))
        .args(["lang", "--format", "json"])
        .output()
        .context("failed to execute")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).context("not valid JSON")?;
    assert_eq!(json["total"]["code"], 0);
    assert_eq!(json["total"]["files"], 0);
    assert!(
        json.get("rows")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
    );

    Ok(())
}

// ===========================================================================
// 2. Output format regression
// ===========================================================================

#[test]
fn markdown_output_starts_with_header_or_table() -> anyhow::Result<()> {
    let stdout = run_stdout(&["lang"])?;
    let first_line = stdout.lines().next().context("no output")?;
    assert!(
        first_line.starts_with('#') || first_line.starts_with('|'),
        "markdown first line doesn't start with # or |: {first_line}"
    );

    Ok(())
}

#[test]
fn tsv_first_line_is_header() -> anyhow::Result<()> {
    let stdout = run_stdout(&["lang", "--format", "tsv"])?;
    let header = stdout.lines().next().context("no TSV output")?;
    assert!(header.contains('\t'), "TSV header has no tabs: {header}");
    let lower = header.to_lowercase();
    assert!(
        lower.contains("language") || lower.contains("lang") || lower.contains("code"),
        "TSV header missing expected column names: {header}"
    );

    Ok(())
}

#[test]
fn csv_consistent_column_count() -> anyhow::Result<()> {
    let stdout = run_stdout(&["export", "--format", "csv"])?;
    let mut counts = stdout.lines().map(|l| l.split(',').count());
    let first = counts.next().context("no CSV output")?;
    assert!(first > 1, "CSV has only one column");
    for (i, count) in counts.enumerate() {
        assert_eq!(
            count, first,
            "CSV row {i} has {count} columns, expected {first}"
        );
    }

    Ok(())
}

#[test]
fn jsonl_each_line_is_valid_json() -> anyhow::Result<()> {
    let stdout = run_stdout(&["export", "--format", "jsonl"])?;
    let rows = export_jsonl::rows(&stdout)?;
    fixture_export::check(&rows, None)?;
    Ok(())
}

#[test]
fn json_top_level_has_expected_keys() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    let obj = json.as_object().context("top-level is not an object")?;
    for key in ["schema_version", "mode", "tool", "rows", "total"] {
        assert!(obj.contains_key(key), "missing top-level key: {key}");
    }

    Ok(())
}

#[test]
fn xml_output_has_valid_root_element() -> anyhow::Result<()> {
    let stdout = run_stdout(&["analyze", "--preset", "receipt", "--format", "xml"])?;
    let trimmed = stdout.trim();
    assert!(
        trimmed.starts_with('<'),
        "XML output does not start with <: {}",
        &trimmed[..trimmed.len().min(80)]
    );
    assert!(trimmed.ends_with('>'), "XML output does not end with >");

    Ok(())
}

// ===========================================================================
// 3. Path handling regression
// ===========================================================================

#[test]
fn no_backslash_paths_in_json_output() -> anyhow::Result<()> {
    let json = run_json(&["export", "--format", "json"])?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is not an array")?;
    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("path should be a string")?;
        assert!(
            !path.contains('\\'),
            "backslash found in export path: {path}"
        );
    }

    Ok(())
}

#[test]
fn module_keys_never_start_with_slash() -> anyhow::Result<()> {
    let json = run_json(&["module", "--format", "json"])?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is not an array")?;
    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module should be a string")?;
        assert!(
            !module.starts_with('/'),
            "module key starts with /: {module}"
        );
    }

    Ok(())
}

#[test]
fn export_paths_are_relative() -> anyhow::Result<()> {
    let json = run_json(&["export", "--format", "json"])?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is not an array")?;
    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("path should be a string")?;
        assert!(
            !path.starts_with('/'),
            "export path is absolute (starts with /): {path}"
        );
        // Windows absolute paths
        assert!(
            !(path.len() >= 2 && path.as_bytes()[1] == b':'),
            "export path is absolute (drive letter): {path}"
        );
    }

    Ok(())
}

#[test]
fn export_rows_sorted_by_code_desc_then_path() -> anyhow::Result<()> {
    let json = run_json(&["export", "--format", "json"])?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is not an array")?;
    assert!(rows.len() >= 2, "fixture must exercise row ordering");
    for [left, right] in rows.array_windows::<2>() {
        let code_a = left
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let code_b = right
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let path_a = left
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        let path_b = right
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(
            code_a > code_b || (code_a == code_b && path_a <= path_b),
            "rows not sorted (code desc, path asc): ({code_a}, {path_a}) before ({code_b}, {path_b})"
        );
    }

    Ok(())
}

// ===========================================================================
// 4. Arithmetic regression
// ===========================================================================

#[test]
fn total_code_equals_sum_of_lang_code() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    let total_code = json
        .get("total")
        .context("missing total")?
        .get("code")
        .context("missing code")?
        .as_u64()
        .context("total.code")?;
    let sum: u64 = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?
        .iter()
        .try_fold(0_u64, |sum, row| {
            let n = row
                .get("code")
                .and_then(Value::as_u64)
                .context("missing code")?;
            sum.checked_add(n).context("code total overflow")
        })?;
    assert_eq!(
        total_code, sum,
        "total.code ({total_code}) != sum of rows ({sum})"
    );

    Ok(())
}

#[test]
fn file_lines_gte_code_plus_comments_plus_blanks() -> anyhow::Result<()> {
    let json = run_json(&["export", "--format", "json"])?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is not an array")?;
    for row in rows {
        let code = row
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected a row count")?;
        let comments = row
            .get("comments")
            .context("missing comments")?
            .as_u64()
            .context("expected a row count")?;
        let blanks = row
            .get("blanks")
            .context("missing blanks")?
            .as_u64()
            .context("expected a row count")?;
        let lines = row
            .get("lines")
            .context("missing lines")?
            .as_u64()
            .context("expected a row count")?;
        assert!(
            lines >= code + comments + blanks,
            "lines ({lines}) < code ({code}) + comments ({comments}) + blanks ({blanks}) for {}",
            row["path"].as_str().unwrap_or("?")
        );
    }

    Ok(())
}

#[test]
fn no_negative_values_in_any_numeric_field() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    for row in json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?
    {
        for field in ["code", "lines", "files", "bytes", "tokens"] {
            assert!(
                row[field].as_u64().is_some(),
                "row field {field} is negative or not a number: {:?}",
                row[field]
            );
        }
    }
    let total = json.get("total").context("missing total")?;
    for field in ["code", "lines", "files", "bytes", "tokens"] {
        assert!(
            total[field].as_u64().is_some(),
            "total.{field} is negative or not a number: {:?}",
            total[field]
        );
    }

    Ok(())
}

#[test]
fn top_n_other_row_preserves_remaining_totals() -> anyhow::Result<()> {
    // Get full results first
    let full = run_json(&["lang", "--format", "json"])?;
    let full_rows = full
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    assert!(full_rows.len() > 1, "fixture must exercise truncation");

    let top = run_json(&["lang", "--format", "json", "--top", "1"])?;
    let top_rows = top
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    let top_total = top
        .get("total")
        .context("missing total")?
        .get("code")
        .context("missing code")?
        .as_u64()
        .context("expected an unsigned count")?;

    let [leader, other] = top_rows.as_slice() else {
        anyhow::bail!("expected a leader and the remaining rows: {top_rows:?}")
    };
    let (first, tail) = full_rows
        .split_first()
        .context("missing full-scan leader")?;
    assert_eq!(leader, first, "wrong top-1 leader");
    assert_eq!(other.get("lang").and_then(Value::as_str), Some("Other"));
    for key in ["code", "lines", "files", "bytes", "tokens"] {
        let count = |row: &Value| {
            row.get(key)
                .and_then(Value::as_u64)
                .with_context(|| format!("missing {key} in {row}"))
        };
        let remaining = tail.iter().try_fold(0_u64, |sum, row| {
            sum.checked_add(count(row)?).context("tail total overflow")
        })?;
        assert_eq!(count(other)?, remaining, "wrong Other {key}");
        let sum = count(leader)?
            .checked_add(remaining)
            .context("total overflow")?;
        assert_eq!(
            sum,
            count(top.get("total").context("missing top total")?)?,
            "top-1 {key}"
        );
    }

    // Total should match full scan total
    let full_total = full
        .get("total")
        .context("missing total")?
        .get("code")
        .context("missing code")?
        .as_u64()
        .context("expected an unsigned count")?;
    assert_eq!(top_total, full_total, "top-1 total differs from full total");

    Ok(())
}

// ===========================================================================
// 5. Serde regression
// ===========================================================================

#[test]
fn lang_receipt_roundtrips_through_json() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    let serialized = serde_json::to_string(&json).context("re-serialize")?;
    let roundtrip: Value = serde_json::from_str(&serialized).context("re-parse")?;
    assert_eq!(
        json, roundtrip,
        "lang receipt did not roundtrip through JSON"
    );

    Ok(())
}

#[test]
fn receipt_enums_serialize_to_expected_strings() -> anyhow::Result<()> {
    let lang = run_json(&["lang", "--format", "json"])?;
    assert_eq!(lang["mode"].as_str(), Some("lang"), "lang mode");
    assert_eq!(lang["status"].as_str(), Some("complete"), "lang status");

    let module = run_json(&["module", "--format", "json"])?;
    assert_eq!(module["mode"].as_str(), Some("module"), "module mode");

    let export = run_json(&["export", "--format", "json"])?;
    assert_eq!(export["mode"].as_str(), Some("export"), "export mode");

    let analysis = run_json(&["analyze", "--preset", "receipt", "--format", "json"])?;
    assert_eq!(analysis["mode"].as_str(), Some("analysis"), "analysis mode");

    Ok(())
}

#[test]
fn unknown_format_does_not_crash() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "bogus"])
        .output()
        .context("failed to execute")?;
    // Should fail gracefully (non-zero exit), not panic
    assert!(
        !output.status.success(),
        "expected failure for unknown format"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    // clap produces an error message, not a panic backtrace
    assert!(
        !stderr.contains("panicked"),
        "tokmd panicked on unknown format: {stderr}"
    );

    Ok(())
}

#[test]
fn flatten_puts_report_fields_at_top_level() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    let obj = json.as_object().context("expected an object")?;
    // rows and total come from flattened LangReport
    assert!(obj.contains_key("rows"), "rows not at top level");
    assert!(obj.contains_key("total"), "total not at top level");
    // Should NOT be nested under a "report" key
    assert!(
        !obj.contains_key("report"),
        "report field should be flattened"
    );

    let module = run_json(&["module", "--format", "json"])?;
    let mobj = module.as_object().context("expected an object")?;
    assert!(mobj.contains_key("rows"), "module rows not at top level");
    assert!(mobj.contains_key("total"), "module total not at top level");
    assert!(
        !mobj.contains_key("report"),
        "module report should be flattened"
    );

    let export = run_json(&["export", "--format", "json"])?;
    let eobj = export.as_object().context("expected an object")?;
    assert!(eobj.contains_key("rows"), "export rows not at top level");
    assert!(
        !eobj.contains_key("data"),
        "export data should be flattened"
    );

    Ok(())
}
