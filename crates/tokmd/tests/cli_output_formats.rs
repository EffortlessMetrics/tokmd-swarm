//! Cross-command output-format tests validating structural invariants of
//! JSON, TSV, CSV, and JSONL outputs.

mod common;
#[path = "support/fixture_export.rs"]
mod fixture_export;
#[path = "support/inventory.rs"]
mod inventory;

use anyhow::Context;
#[path = "support/export_jsonl.rs"]
mod export_jsonl;
use assert_cmd::Command;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// ===========================================================================
// lang --format json
// ===========================================================================

#[test]
fn lang_json_has_schema_version_field() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["schema_version"].is_number(),
        "JSON output must include schema_version"
    );

    Ok(())
}

#[test]
fn lang_json_rows_sorted_descending_by_code() -> anyhow::Result<()> {
    let json: Value = serde_json::from_str(&inventory::run(
        common::fixture_root(),
        &["lang", "--format", "json"],
    )?)?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing language rows")?;
    let mut codes = Vec::new();
    for row in rows {
        let lang = row
            .get("lang")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .context("missing language")?;
        let code = row
            .get("code")
            .and_then(Value::as_u64)
            .context("missing row code")?;
        // A summary bucket can follow the sorted language rows.
        if lang != "Other" {
            codes.push(code);
        }
    }
    assert!(codes.len() >= 2, "expected at least two languages");
    assert!(
        codes.is_sorted_by(|a, b| a >= b),
        "codes should be descending: {codes:?}"
    );
    Ok(())
}

#[test]
fn lang_json_has_args_metadata() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["args"].is_object(),
        "JSON should contain args metadata"
    );

    Ok(())
}

// ===========================================================================
// lang --format tsv
// ===========================================================================

#[test]
fn lang_tsv_header_contains_expected_columns() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let header = stdout.lines().next().context("should have header line")?;
    assert!(header.contains('\t'), "header should be tab-separated");
    assert!(
        header.contains("Code") || header.contains("code"),
        "header should contain Code column"
    );

    Ok(())
}

#[test]
fn lang_tsv_data_rows_have_same_column_count_as_header() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "need header + data");

    let header_cols = lines.first().context("missing header")?.split('\t').count();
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

// ===========================================================================
// module --format json
// ===========================================================================

#[test]
fn module_json_rows_have_module_field() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows is array")?;

    for row in rows {
        assert!(
            row["module"].is_string(),
            "each row should have module field"
        );
        assert!(row["code"].is_number(), "each row should have code field");
    }

    Ok(())
}

#[test]
fn module_json_has_mode_field() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["mode"], "module");

    Ok(())
}

// ===========================================================================
// export --format csv
// ===========================================================================

#[test]
fn export_csv_header_contains_path_and_language() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let header = stdout.lines().next().context("should have header")?;
    assert!(
        header.contains("path") || header.contains("file"),
        "CSV header should have path/file column"
    );
    assert!(
        header.contains("language") || header.contains("lang"),
        "CSV header should have language column"
    );

    Ok(())
}

#[test]
fn export_csv_rows_have_consistent_column_count() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "need header + data");

    let header_cols = lines.first().context("missing header")?.split(',').count();
    for (i, line) in lines.iter().skip(1).enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols = line.split(',').count();
        assert_eq!(
            cols,
            header_cols,
            "CSV row {} has {} cols, header has {}",
            i + 1,
            cols,
            header_cols
        );
    }

    Ok(())
}

// ===========================================================================
// export --format jsonl
// ===========================================================================

#[test]
fn export_jsonl_meta_line_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let first = stdout.lines().next().context("should have first line")?;
    let meta: Value = serde_json::from_str(first).context("first line is JSON")?;
    assert!(
        meta["schema_version"].is_number(),
        "meta line should have schema_version"
    );

    Ok(())
}

#[test]
fn export_jsonl_data_rows_have_path_field() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["export", "--format", "jsonl"])?;
    let rows = export_jsonl::rows(&text)?;
    fixture_export::check(&rows, None)?;
    Ok(())
}

// ===========================================================================
// export --format json
// ===========================================================================

#[test]
fn export_json_envelope_has_mode_export() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["mode"], "export");
    assert!(json["schema_version"].is_number());
    assert!(json["rows"].is_array());

    Ok(())
}

#[test]
fn export_json_rows_have_code_and_language() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;

    for row in rows {
        assert!(row["code"].is_number(), "each row should have code");
        assert!(
            row["language"].is_string() || row["lang"].is_string(),
            "each row should have language"
        );
    }

    Ok(())
}

#[test]
fn jsonl_validation_checks_parent_identity_after_the_whole_stream() -> anyhow::Result<()> {
    let meta = r#"{"type":"meta","mode":"export","schema_version":2,"status":"complete","args":{"children":"separate"}}"#;
    let parent = r#"{"type":"row","kind":"parent","lang":"Markdown","path":"mixed.md","code":1}"#;
    let child = r#"{"type":"row","kind":"child","lang":"Rust","path":"mixed.md","code":3}"#;
    let valid = format!("{meta}\n{child}\n{parent}\n");
    let subset = export_jsonl::rows(&valid)?;
    assert!(
        fixture_export::check(&subset, None).is_err(),
        "a valid fragment is not the entire fixture"
    );
    for broken in [
        meta.to_owned(),
        format!("{meta}\n{child}"),
        format!("{meta}\n{parent}\n{parent}"),
        format!("{valid}{child}"),
        format!("{valid}null"),
        format!("{valid}{{"),
        valid.replacen("mixed.md", "other.md", 1),
        valid.replacen("path", "file", 1),
        valid.replacen("row", "meta", 1),
        valid.replacen("code", "bytes", 1),
        valid.replacen("complete", "partial", 1),
        valid.replacen("separate", "collapse", 1),
    ] {
        assert!(
            export_jsonl::rows(&broken).is_err(),
            "accepted malformed export: {broken}"
        );
    }
    Ok(())
}
