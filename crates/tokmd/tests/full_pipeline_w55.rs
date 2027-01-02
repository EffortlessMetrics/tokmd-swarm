#![cfg(feature = "analysis")]

//! Cross-crate full-pipeline integration tests (W55).
//!
//! Exercises the complete data flow across the tiered crate/module architecture:
//! types → scan → model → format → analysis, including CLI round-trips.

mod common;

use std::path::PathBuf;

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use tokmd_analysis::derive_report;
use tokmd_format::{
    badge_svg, compute_diff_rows, compute_diff_totals, create_diff_receipt, write_export_csv_to,
    write_export_cyclonedx_to, write_export_json_to, write_export_jsonl_to, write_lang_report_to,
    write_module_report_to,
};
use tokmd_model::{create_export_data, create_lang_report, create_module_report};
use tokmd_scan::scan;
use tokmd_settings::{ScanOptions, TomlConfig};
use tokmd_types::{
    ChildIncludeMode, ChildrenMode, ConfigMode, DiffRow, ExportArgs, ExportFormat, LangArgs,
    ModuleArgs, RedactMode, SCHEMA_VERSION, TableFormat,
};

// ===========================================================================
// Helpers
// ===========================================================================

fn fixture_path() -> PathBuf {
    common::fixture_root().to_path_buf()
}

fn default_scan_options() -> ScanOptions {
    ScanOptions {
        config: ConfigMode::None,
        no_ignore_vcs: true,
        ..Default::default()
    }
}

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

fn run_json(args: &[&str]) -> anyhow::Result<Value> {
    use anyhow::Context as _;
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
    use anyhow::Context as _;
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

fn default_lang_args(fmt: TableFormat) -> LangArgs {
    LangArgs {
        paths: vec![fixture_path()],
        format: fmt,
        top: 0,
        files: false,
        children: ChildrenMode::Collapse,
    }
}

fn default_module_args(fmt: TableFormat) -> ModuleArgs {
    ModuleArgs {
        paths: vec![fixture_path()],
        format: fmt,
        top: 0,
        module_roots: vec![],
        module_depth: 2,
        children: ChildIncludeMode::Separate,
    }
}

fn default_export_args(fmt: ExportFormat) -> ExportArgs {
    ExportArgs {
        paths: vec![fixture_path()],
        format: fmt,
        output: None,
        module_roots: vec![],
        module_depth: 2,
        children: ChildIncludeMode::Separate,
        min_code: 0,
        max_rows: 0,
        redact: RedactMode::None,
        meta: false,
        strip_prefix: None,
    }
}

// ===========================================================================
// 1. Scan → Model → Format (Lang) pipeline
// ===========================================================================

#[test]
fn pipeline_lang_markdown_produces_table() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let args = default_lang_args(TableFormat::Md);
    let mut buf = Vec::new();
    write_lang_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let output = String::from_utf8(buf)?;
    assert!(output.contains("|Lang|"), "markdown must have table header");
    assert!(
        output.contains("|**Total**|"),
        "markdown must have total row"
    );

    Ok(())
}

#[test]
fn pipeline_lang_tsv_has_correct_columns() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let args = default_lang_args(TableFormat::Tsv);
    let mut buf = Vec::new();
    write_lang_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let output = String::from_utf8(buf)?;
    let header = output.lines().next().context("no TSV output")?;
    assert!(header.contains('\t'), "TSV header must have tabs");

    Ok(())
}

#[test]
fn pipeline_lang_json_has_schema_version() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let args = default_lang_args(TableFormat::Json);
    let mut buf = Vec::new();
    write_lang_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    assert_eq!(
        v["schema_version"]
            .as_u64()
            .context("expected unsigned integer")?,
        u64::from(SCHEMA_VERSION)
    );
    assert_eq!(v["mode"].as_str().context("expected string")?, "lang");

    Ok(())
}

#[test]
fn pipeline_lang_with_files_includes_avg() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, true, ChildrenMode::Collapse);
    assert!(
        report.with_files,
        "with_files flag must be set in the report"
    );
    // avg_lines should be computed for non-empty rows
    for row in &report.rows {
        if row.files > 0 {
            assert!(
                row.avg_lines > 0,
                "avg_lines should be > 0 for lang {} with {} files",
                row.lang,
                row.files
            );
        }
    }

    Ok(())
}

#[test]
fn pipeline_lang_separate_children_has_embedded() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let options = ScanOptions {
        no_ignore_parent: true,
        ..default_scan_options()
    };
    let langs = scan(&[fixture_path()], &options).context("scan")?;
    let collapse = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let separate = create_lang_report(&langs, 0, false, ChildrenMode::Separate);
    assert!(separate.rows.len() > collapse.rows.len());
    assert_eq!(separate.children, ChildrenMode::Separate);
    assert_eq!(collapse.children, ChildrenMode::Collapse);
    // mixed.md embeds three lines of Rust and one of JavaScript.
    for (lang, code) in [("Rust (embedded)", 3), ("JavaScript (embedded)", 1)] {
        assert!(!collapse.rows.iter().any(|r| r.lang == lang));
        let row = separate
            .rows
            .iter()
            .find(|r| r.lang == lang)
            .with_context(|| format!("missing {lang}"))?;
        assert_eq!(row.code, code);
    }
    Ok(())
}

#[test]
fn pipeline_lang_top_limits_rows() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let full = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    assert!(full.rows.len() > 2, "fixture must exercise folding");
    let limited = create_lang_report(&langs, 1, false, ChildrenMode::Collapse);
    let [top, other] = limited.rows.as_slice() else {
        anyhow::bail!("top=1 must retain the top language and Other");
    };
    let first = full.rows.first().context("missing leading language")?;
    assert_eq!((&top.lang, top.code), (&first.lang, first.code));
    assert_eq!(other.lang, "Other");
    assert_eq!(
        other.code,
        full.rows.iter().skip(1).map(|r| r.code).sum::<usize>()
    );
    assert_eq!(limited.total.code, full.total.code);
    Ok(())
}

#[test]
fn pipeline_lang_total_equals_row_sum() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let sum_code: usize = report.rows.iter().map(|r| r.code).sum();
    let sum_files: usize = report.rows.iter().map(|r| r.files).sum();
    assert_eq!(report.total.code, sum_code, "total.code != row sum");
    assert_eq!(report.total.files, sum_files, "total.files != row sum");

    Ok(())
}

// ===========================================================================
// 2. Scan → Module → Format pipeline
// ===========================================================================

#[test]
fn pipeline_module_markdown_produces_table() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_module_report(&langs, &[], 2, ChildIncludeMode::Separate, 0);
    let args = default_module_args(TableFormat::Md);
    let mut buf = Vec::new();
    write_module_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let output = String::from_utf8(buf)?;
    assert!(
        output.contains('|'),
        "module markdown must contain table pipe chars"
    );

    Ok(())
}

#[test]
fn pipeline_module_json_has_schema_version() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_module_report(&langs, &[], 2, ChildIncludeMode::Separate, 0);
    let args = default_module_args(TableFormat::Json);
    let mut buf = Vec::new();
    write_module_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    assert_eq!(
        v["schema_version"]
            .as_u64()
            .context("expected unsigned integer")?,
        u64::from(SCHEMA_VERSION)
    );
    assert_eq!(v["mode"].as_str().context("expected string")?, "module");

    Ok(())
}

#[test]
fn pipeline_module_custom_depth_changes_granularity() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let depth1 = create_module_report(&langs, &[], 1, ChildIncludeMode::Separate, 0);
    let depth3 = create_module_report(&langs, &[], 3, ChildIncludeMode::Separate, 0);
    // Deeper depth should produce >= module rows (or equal for flat trees)
    assert!(
        depth3.rows.len() >= depth1.rows.len(),
        "depth=3 should yield >= rows than depth=1"
    );

    Ok(())
}

// ===========================================================================
// 3. Scan → Export → Format pipeline
// ===========================================================================

#[test]
fn pipeline_export_csv_has_header_and_data() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let args = default_export_args(ExportFormat::Csv);
    let mut buf = Vec::new();
    write_export_csv_to(&mut buf, &data, &args)?;
    let output = String::from_utf8(buf)?;
    let lines: Vec<&str> = output.lines().collect();
    assert!(lines.len() >= 2, "CSV must have header + data rows");
    assert!(lines[0].contains("path"), "CSV header must contain 'path'");

    Ok(())
}

#[test]
fn pipeline_export_jsonl_valid_objects() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let args = default_export_args(ExportFormat::Jsonl);
    let mut buf = Vec::new();
    write_export_jsonl_to(&mut buf, &data, &default_scan_options(), &args)?;
    let output = String::from_utf8(buf)?;
    assert!(!args.meta);
    assert!(!data.rows.is_empty());
    assert_eq!(output.lines().count(), data.rows.len());
    for (i, (line, expected)) in output.lines().zip(&data.rows).enumerate() {
        let v: Value = serde_json::from_str(line)
            .with_context(|| format!("JSONL line {i} is not valid JSON"))?;
        assert!(v.is_object(), "JSONL line {i} must be an object");
        assert_eq!(v.get("type").and_then(Value::as_str), Some("row"));
        assert_eq!(
            v.get("path").and_then(Value::as_str),
            Some(expected.path.as_str())
        );
        assert_eq!(
            v.get("code").and_then(Value::as_u64),
            Some(expected.code as u64)
        );
    }
    Ok(())
}

#[test]
fn pipeline_export_json_with_meta_is_valid_receipt() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let mut args = default_export_args(ExportFormat::Json);
    args.meta = true;
    let mut buf = Vec::new();
    write_export_json_to(&mut buf, &data, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    assert_eq!(
        v["schema_version"]
            .as_u64()
            .context("expected unsigned integer")?,
        u64::from(SCHEMA_VERSION)
    );
    assert!(v["rows"].is_array(), "export JSON must have rows array");
    assert_eq!(v["mode"].as_str().context("expected string")?, "export");

    Ok(())
}

#[test]
fn pipeline_export_json_bare_is_array() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let args = default_export_args(ExportFormat::Json);
    let mut buf = Vec::new();
    write_export_json_to(&mut buf, &data, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    assert!(
        v.is_array(),
        "export JSON without meta must be a bare array"
    );

    Ok(())
}

#[test]
fn pipeline_export_forward_slash_paths() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    for row in &data.rows {
        assert!(
            !row.path.contains('\\'),
            "export path must use forward slashes: {}",
            row.path
        );
    }

    Ok(())
}

#[test]
fn pipeline_export_csv_consistent_column_count() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let args = default_export_args(ExportFormat::Csv);
    let mut buf = Vec::new();
    write_export_csv_to(&mut buf, &data, &args)?;
    let output = String::from_utf8(buf)?;
    let mut col_counts = output.lines().map(|l| l.split(',').count());
    let first = col_counts.next().context("missing CSV header")?;
    for (i, count) in col_counts.enumerate() {
        assert_eq!(
            count, first,
            "CSV row {i} has {count} columns, expected {first}"
        );
    }

    Ok(())
}

// ===========================================================================
// 4. CLI full pipeline tests
// ===========================================================================

#[test]
fn cli_lang_json_full_pipeline() -> anyhow::Result<()> {
    let json = run_json(&["lang", "--format", "json"])?;
    assert_eq!(
        json["schema_version"].as_u64().unwrap(),
        u64::from(SCHEMA_VERSION)
    );
    assert!(json["rows"].is_array());
    assert!(json["total"].is_object());
    assert!(json["tool"]["version"].is_string());
    Ok(())
}

#[test]
fn pipeline_export_cyclonedx_full() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let mut buf = Vec::new();
    write_export_cyclonedx_to(&mut buf, &data, RedactMode::None)?;
    let v: Value = serde_json::from_slice(&buf)?;
    assert_eq!(v["bomFormat"], "CycloneDX");
    assert_eq!(v["specVersion"], "1.6");
    assert!(v["components"].is_array());

    Ok(())
}

#[test]
fn cli_module_json_full_pipeline() -> anyhow::Result<()> {
    let json = run_json(&["module", "--format", "json"])?;
    assert_eq!(
        json["schema_version"].as_u64().unwrap(),
        u64::from(SCHEMA_VERSION)
    );
    assert!(json["rows"].is_array());
    assert!(json["total"].is_object());
    assert_eq!(json["mode"].as_str().unwrap(), "module");
    Ok(())
}

#[test]
fn cli_export_csv_full_pipeline() -> anyhow::Result<()> {
    let stdout = run_stdout(&["export", "--format", "csv"])?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "CSV must have header + data");
    assert!(lines[0].contains("path"), "CSV header must contain 'path'");
    Ok(())
}

#[test]
fn cli_export_jsonl_full_pipeline() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let stdout = run_stdout(&["export", "--format", "jsonl"])?;
    let mut lines = stdout.lines();
    let meta: Value = serde_json::from_str(lines.next().context("missing metadata")?)?;
    assert_eq!(meta.get("type").and_then(Value::as_str), Some("meta"));
    assert_eq!(meta.get("mode").and_then(Value::as_str), Some("export"));
    let expected = run_json(&["export", "--format", "json"])?;
    let rows = expected
        .get("rows")
        .and_then(Value::as_array)
        .context("missing export rows")?;
    assert!(!rows.is_empty());
    assert_eq!(lines.clone().count(), rows.len());
    for (i, (line, row)) in lines.zip(rows).enumerate() {
        let mut value: Value = serde_json::from_str(line)
            .with_context(|| format!("JSONL row {i} is not valid JSON"))?;
        let obj = value.as_object_mut().context("expected a JSONL object")?;
        assert_eq!(obj.remove("type"), Some(Value::String("row".into())));
        assert_eq!(&value, row, "row {i} differs from JSON export");
    }
    Ok(())
}

#[test]
fn cli_export_json_full_pipeline() -> anyhow::Result<()> {
    let json = run_json(&["export", "--format", "json"])?;
    assert_eq!(
        json["schema_version"].as_u64().unwrap(),
        u64::from(SCHEMA_VERSION)
    );
    assert_eq!(json["mode"].as_str().unwrap(), "export");
    assert!(json["rows"].is_array());
    Ok(())
}

#[test]
fn cli_analyze_receipt_json_pipeline() -> anyhow::Result<()> {
    let json = run_json(&["analyze", "--preset", "receipt", "--format", "json"])?;
    assert_eq!(json["schema_version"].as_u64().unwrap(), 9);
    assert_eq!(json["mode"].as_str().unwrap(), "analysis");
    assert!(
        json["derived"].is_object(),
        "receipt preset must have derived"
    );
    Ok(())
}

#[test]
fn cli_analyze_health_json_pipeline() -> anyhow::Result<()> {
    let json = run_json(&["analyze", "--preset", "health", "--format", "json"])?;
    assert_eq!(json["schema_version"].as_u64().unwrap(), 9);
    assert_eq!(json["mode"].as_str().unwrap(), "analysis");
    assert!(json["derived"].is_object());
    Ok(())
}

// ===========================================================================
// 5. Cross-crate type flow
// ===========================================================================

#[test]
fn types_flow_scan_to_model_to_format() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Verify types produced by scan are consumed by model, then format
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    assert!(!report.rows.is_empty(), "fixture must produce rows");
    let args = default_lang_args(TableFormat::Json);
    let mut buf = Vec::new();
    write_lang_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    assert_eq!(
        v["rows"].as_array().context("expected array")?.len(),
        report.rows.len()
    );

    Ok(())
}

#[test]
fn lang_row_fields_preserved_through_pipeline() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let args = default_lang_args(TableFormat::Json);
    let mut buf = Vec::new();
    write_lang_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    let json_rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected array")?;
    for (i, row) in report.rows.iter().enumerate() {
        let jr = json_rows.get(i).context("missing json_rows entry")?;
        assert_eq!(jr["lang"].as_str().context("expected string")?, row.lang);
        assert_eq!(
            jr["code"].as_u64().context("expected unsigned integer")?,
            row.code as u64
        );
        assert_eq!(
            jr["files"].as_u64().context("expected unsigned integer")?,
            row.files as u64
        );
        assert_eq!(
            jr["lines"].as_u64().context("expected unsigned integer")?,
            row.lines as u64
        );
    }

    Ok(())
}

#[test]
fn file_row_fields_preserved_through_export() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    // Use bare JSON (no meta) which produces a plain array
    let args = default_export_args(ExportFormat::Json);
    let mut buf = Vec::new();
    write_export_json_to(&mut buf, &data, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    let json_rows = v.as_array().context("expected array")?;
    for (i, row) in data.rows.iter().enumerate() {
        let jr = json_rows.get(i).context("missing json_rows entry")?;
        assert_eq!(jr["path"].as_str().context("expected string")?, row.path);
        assert_eq!(
            jr["code"].as_u64().context("expected unsigned integer")?,
            row.code as u64
        );
    }

    Ok(())
}

#[test]
fn totals_consistent_model_to_json() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let args = default_lang_args(TableFormat::Json);
    let mut buf = Vec::new();
    write_lang_report_to(&mut buf, &report, &default_scan_options(), &args)?;
    let v: Value = serde_json::from_slice(&buf)?;
    assert_eq!(
        v["total"]["code"]
            .as_u64()
            .context("expected unsigned integer")?,
        report.total.code as u64
    );
    assert_eq!(
        v["total"]["files"]
            .as_u64()
            .context("expected unsigned integer")?,
        report.total.files as u64
    );

    Ok(())
}

// ===========================================================================
// 6. Diff pipeline
// ===========================================================================

#[test]
fn diff_identical_reports_produces_no_rows() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let diff_rows = compute_diff_rows(&report, &report);
    assert!(
        diff_rows.is_empty(),
        "diff of identical reports should be empty"
    );

    Ok(())
}

#[test]
fn diff_totals_zero_for_identical() {
    let diff_rows: Vec<DiffRow> = vec![];
    let totals = compute_diff_totals(&diff_rows);
    assert_eq!(totals.delta_code, 0);
    assert_eq!(totals.delta_lines, 0);
    assert_eq!(totals.delta_files, 0);
}

#[test]
fn diff_receipt_has_correct_structure() {
    let rows = vec![DiffRow {
        lang: "Rust".into(),
        old_code: 100,
        new_code: 150,
        delta_code: 50,
        old_lines: 120,
        new_lines: 180,
        delta_lines: 60,
        old_files: 3,
        new_files: 4,
        delta_files: 1,
        old_bytes: 3000,
        new_bytes: 5000,
        delta_bytes: 2000,
        old_tokens: 800,
        new_tokens: 1200,
        delta_tokens: 400,
    }];
    let totals = compute_diff_totals(&rows);
    let receipt = create_diff_receipt("from.json", "to.json", rows, totals);
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);
    assert_eq!(receipt.mode, "diff");
    assert_eq!(receipt.from_source, "from.json");
    assert_eq!(receipt.to_source, "to.json");
    assert_eq!(receipt.diff_rows.len(), 1);
    assert_eq!(receipt.totals.delta_code, 50);
}

#[test]
fn diff_receipt_serializes_to_valid_json() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let rows = vec![DiffRow {
        lang: "Python".into(),
        old_code: 50,
        new_code: 0,
        delta_code: -50,
        old_lines: 80,
        new_lines: 0,
        delta_lines: -80,
        old_files: 2,
        new_files: 0,
        delta_files: -2,
        old_bytes: 2000,
        new_bytes: 0,
        delta_bytes: -2000,
        old_tokens: 500,
        new_tokens: 0,
        delta_tokens: -500,
    }];
    let totals = compute_diff_totals(&rows);
    let receipt = create_diff_receipt("a.json", "b.json", rows, totals);
    let json = serde_json::to_value(&receipt)?;
    assert_eq!(
        json["schema_version"]
            .as_u64()
            .context("expected unsigned integer")?,
        u64::from(SCHEMA_VERSION)
    );
    assert!(json["diff_rows"].is_array());
    assert_eq!(
        json["diff_rows"][0]["delta_code"]
            .as_i64()
            .context("expected signed integer")?,
        -50
    );

    Ok(())
}

// ===========================================================================
// 7. Analysis pipeline
// ===========================================================================

#[test]
fn analysis_derived_from_export_data() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let derived = derive_report(&data, None);
    assert!(derived.totals.files > 0, "derived totals must have files");
    assert!(derived.totals.code > 0, "derived totals must have code");

    Ok(())
}

#[test]
fn analysis_density_ratio_bounded() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let derived = derive_report(&data, None);
    let ratio = derived.doc_density.total.ratio;
    assert!(
        (0.0..=1.0).contains(&ratio),
        "doc_density ratio must be in [0,1], got {ratio}"
    );

    Ok(())
}

#[test]
fn analysis_integrity_hash_present() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    let derived = derive_report(&data, None);
    assert!(
        !derived.integrity.hash.is_empty(),
        "integrity hash must be present"
    );

    Ok(())
}

// ===========================================================================
// 8. Badge generation pipeline
// ===========================================================================

#[test]
fn badge_from_scan_data_produces_svg() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let svg = badge_svg("lines", &report.total.lines.to_string());
    assert!(svg.contains("<svg"), "badge must be valid SVG");
    assert!(svg.contains("lines"), "badge must contain label");

    Ok(())
}

#[test]
fn cli_badge_produces_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "lines"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("lines"));
}

// ===========================================================================
// 9. Determinism
// ===========================================================================

#[test]
fn pipeline_deterministic_json_output() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let normalize = |s: &str| -> anyhow::Result<String> {
        let re_ts = regex::Regex::new(r#""generated_at_ms"\s*:\s*\d+"#)?;
        let re_ver = regex::Regex::new(r#""version"\s*:\s*"[^"]+""#)?;
        let s = re_ts.replace_all(s, r#""generated_at_ms":0"#);
        let s = re_ver.replace_all(&s, r#""version":"0.0.0""#);
        Ok(s.to_string())
    };

    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let args = default_lang_args(TableFormat::Json);

    let mut buf1 = Vec::new();
    write_lang_report_to(&mut buf1, &report, &default_scan_options(), &args)?;
    let mut buf2 = Vec::new();
    write_lang_report_to(&mut buf2, &report, &default_scan_options(), &args)?;

    let out1 = normalize(&String::from_utf8(buf1)?)?;
    let out2 = normalize(&String::from_utf8(buf2)?)?;
    assert_eq!(out1, out2, "repeated formatting must be deterministic");

    Ok(())
}

#[test]
fn pipeline_deterministic_markdown_output() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let args = default_lang_args(TableFormat::Md);

    let mut buf1 = Vec::new();
    write_lang_report_to(&mut buf1, &report, &default_scan_options(), &args)?;
    let mut buf2 = Vec::new();
    write_lang_report_to(&mut buf2, &report, &default_scan_options(), &args)?;
    assert_eq!(buf1, buf2, "repeated markdown must be byte-identical");

    Ok(())
}

// ===========================================================================
// 10. Config → Scan → Output pipeline
// ===========================================================================

#[test]
fn config_exclude_filters_languages() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let opts = ScanOptions {
        excluded: vec!["*.js".to_string()],
        config: ConfigMode::None,
        no_ignore_vcs: true,
        ..Default::default()
    };
    let langs = scan(&[fixture_path()], &opts).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let has_js = report.rows.iter().any(|r| r.lang == "JavaScript");
    assert!(!has_js, "JavaScript should be excluded by *.js pattern");

    Ok(())
}

#[test]
fn config_toml_parse_roundtrip() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let toml_str = r#"
[scan]
exclude = ["*.md", "vendor/**"]
"#;
    let config = TomlConfig::parse(toml_str).context("valid TOML")?;
    let excludes = config.scan.exclude.unwrap_or_default();
    assert_eq!(excludes.len(), 2);
    assert!(excludes.contains(&"*.md".to_string()));
    assert!(excludes.contains(&"vendor/**".to_string()));

    Ok(())
}

// ===========================================================================
// 11. Feature-gated paths graceful degradation
// ===========================================================================

#[test]
fn cli_analyze_without_git_range_succeeds() {
    // analyze with receipt preset doesn't require git range
    tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .assert()
        .success();
}

#[test]
fn cli_help_succeeds() {
    tokmd_cmd()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("tokmd"));
}

#[test]
fn cli_lang_help_succeeds() {
    tokmd_cmd()
        .args(["lang", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("lang"));
}

// ===========================================================================
// 12. Export sort order determinism
// ===========================================================================

#[test]
fn export_rows_sorted_by_code_desc_then_path_asc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let data = create_export_data(
        &langs,
        &[],
        2,
        ChildIncludeMode::Separate,
        Some(fixture_path().as_path()),
        0,
        0,
    );
    for window in data.rows.windows(2) {
        let a = window.first().context("missing window entry")?;
        let b = window.get(1).context("missing window entry")?;
        let ok = a.code > b.code || (a.code == b.code && a.path <= b.path);
        assert!(
            ok,
            "rows must be sorted: {} ({}) vs {} ({})",
            a.path, a.code, b.path, b.code
        );
    }

    Ok(())
}

#[test]
fn lang_rows_sorted_by_code_desc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let langs = scan(&[fixture_path()], &default_scan_options()).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    for window in report.rows.windows(2) {
        assert!(
            window[0].code >= window[1].code,
            "lang rows must be sorted desc by code: {} ({}) vs {} ({})",
            window[0].lang,
            window[0].code,
            window[1].lang,
            window[1].code
        );
    }

    Ok(())
}
