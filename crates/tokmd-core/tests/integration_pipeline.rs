//! Full cross-crate integration tests that verify the complete
//! scan → model → format and scan → analysis pipelines at the library level.
//!
//! Each test exercises multiple crate boundaries in a single invocation,
//! ensuring the entire pipeline composes correctly end-to-end.

use anyhow::Context as _;
use std::fs;
use std::io::Cursor;

use tempfile::TempDir;
use tokmd_core::ffi::run_json;
use tokmd_core::{
    diff_workflow, export_workflow, lang_workflow, module_workflow,
    settings::{DiffSettings, ExportSettings, LangSettings, ModuleSettings, ScanSettings},
};
use tokmd_types::SCHEMA_VERSION;

// ============================================================================
// Helpers
// ============================================================================

/// Create a temp directory with known source files across multiple languages.
fn create_fixture() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("should create temp dir")?;

    // Rust file
    fs::write(
        dir.path().join("main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )?;

    // Python file
    fs::write(
        dir.path().join("helper.py"),
        "def greet():\n    print(\"hello\")\n",
    )?;

    // Nested module directory
    fs::create_dir_all(dir.path().join("sub"))?;
    fs::write(
        dir.path().join("sub").join("lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )?;

    Ok(dir)
}

/// Create an empty temp directory with no source files.
fn create_empty_fixture() -> anyhow::Result<TempDir> {
    TempDir::new().context("should create temp dir")
}

fn scan_for(dir: &TempDir) -> ScanSettings {
    ScanSettings::for_paths(vec![dir.path().to_string_lossy().into_owned()])
}

// ============================================================================
// 1. Scan → Model → Format: Lang → JSON pipeline
// ============================================================================

#[test]
fn lang_json_pipeline_scan_model_format_parse_verify() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let lang = LangSettings::default();

    // Scan → Model → Receipt
    let receipt = lang_workflow(&scan, &lang).context("lang_workflow")?;

    // Format as JSON
    let json_str = serde_json::to_string_pretty(&receipt).context("serialize")?;

    // Parse JSON back
    let parsed: serde_json::Value = serde_json::from_str(&json_str).context("parse")?;

    // Verify structure
    assert!(parsed.is_object());
    assert_eq!(
        parsed["schema_version"].as_u64(),
        Some(u64::from(SCHEMA_VERSION))
    );
    assert_eq!(parsed["mode"].as_str(), Some("lang"));
    assert!(parsed["rows"].is_array());
    assert!(parsed["total"].is_object());
    assert!(parsed["tool"].is_object());
    assert!(parsed["scan"].is_object());
    assert!(parsed["args"].is_object());

    // Verify rows have expected shape
    let rows = parsed
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for rows")?;
    assert!(!rows.is_empty());
    for row in rows {
        assert!(row["lang"].is_string());
        assert!(row["code"].is_number());
        assert!(row["lines"].is_number());
        assert!(row["files"].is_number());
        assert!(row["bytes"].is_number());
        assert!(row["tokens"].is_number());
    }
    Ok(())
}

// ============================================================================
// 2. Scan → Model → Format: Module → Markdown pipeline
// ============================================================================

#[test]
fn module_markdown_pipeline_produces_valid_table() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings::default();

    // Scan → Model → Receipt
    let receipt = module_workflow(&scan, &module).context("module_workflow")?;

    // Format as Markdown via the format crate
    let module_args = tokmd_types::ModuleArgs {
        paths: vec![dir.path().to_path_buf()],
        format: tokmd_types::TableFormat::Md,
        top: 0,
        module_roots: vec![],
        module_depth: 2,
        children: tokmd_types::ChildIncludeMode::Separate,
    };
    let global = tokmd_settings::ScanOptions::default();

    let mut buf = Cursor::new(Vec::new());
    tokmd_format::write_module_report_to(&mut buf, &receipt.report, &global, &module_args)
        .context("markdown write")?;

    let md = String::from_utf8(buf.into_inner()).context("valid UTF-8")?;

    // Markdown tables must have pipe-delimited rows and a separator
    assert!(md.contains('|'), "markdown should contain table pipes");
    assert!(md.contains("---"), "markdown should contain separator row");

    // Should have at least header + separator + one data row
    let lines: Vec<&str> = md.lines().filter(|l| l.contains('|')).collect();
    assert!(
        lines.len() >= 3,
        "markdown table needs header + separator + data, got {} lines",
        lines.len()
    );
    Ok(())
}

// ============================================================================
// 3. Scan → Model → Format: Export → CSV pipeline
// ============================================================================

#[test]
fn export_csv_pipeline_produces_valid_csv() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let export_settings = ExportSettings::default();

    let receipt = export_workflow(&scan, &export_settings).context("export_workflow")?;

    let export_args = tokmd_types::ExportArgs {
        paths: vec![dir.path().to_path_buf()],
        format: tokmd_types::ExportFormat::Csv,
        output: None,
        module_roots: vec![],
        module_depth: 2,
        children: tokmd_types::ChildIncludeMode::Separate,
        min_code: 0,
        max_rows: 0,
        redact: tokmd_types::RedactMode::None,
        meta: false,
        strip_prefix: None,
    };

    let mut buf = Cursor::new(Vec::new());
    tokmd_format::write_export_csv_to(&mut buf, &receipt.data, &export_args)
        .context("CSV write")?;

    let csv_output = String::from_utf8(buf.into_inner()).context("valid UTF-8")?;
    let lines: Vec<&str> = csv_output.lines().collect();

    // Header + at least 3 data rows (main.rs, helper.py, sub/lib.rs)
    assert!(
        lines.len() >= 4,
        "CSV should have header + 3+ data rows, got {}",
        lines.len()
    );

    // Verify header columns
    let header = *lines.first().context("CSV header")?;
    for col in &[
        "path", "module", "lang", "kind", "code", "comments", "blanks", "lines", "bytes", "tokens",
    ] {
        assert!(header.contains(col), "CSV header missing column '{col}'");
    }

    // Verify consistent column count
    let header_cols = header.split(',').count();
    for (i, line) in lines.iter().enumerate().skip(1) {
        assert_eq!(
            line.split(',').count(),
            header_cols,
            "row {i} column count mismatch"
        );
    }
    Ok(())
}

// ============================================================================
// 4. Scan → Model → Format: Export → JSONL pipeline
// ============================================================================

#[test]
fn export_jsonl_pipeline_each_line_is_valid_json() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let export_settings = ExportSettings::default();

    let receipt = export_workflow(&scan, &export_settings).context("export_workflow")?;

    let export_args = tokmd_types::ExportArgs {
        paths: vec![dir.path().to_path_buf()],
        format: tokmd_types::ExportFormat::Jsonl,
        output: None,
        module_roots: vec![],
        module_depth: 2,
        children: tokmd_types::ChildIncludeMode::Separate,
        min_code: 0,
        max_rows: 0,
        redact: tokmd_types::RedactMode::None,
        meta: false,
        strip_prefix: None,
    };
    let global = tokmd_settings::ScanOptions::default();

    let mut buf = Cursor::new(Vec::new());
    tokmd_format::write_export_jsonl_to(&mut buf, &receipt.data, &global, &export_args)
        .context("JSONL write")?;

    let output = String::from_utf8(buf.into_inner()).context("valid UTF-8")?;
    let lines: Vec<&str> = output.lines().collect();

    assert!(
        lines.len() >= 3,
        "JSONL should have 3+ lines for known files"
    );

    for (i, line) in lines.iter().enumerate() {
        let parsed: serde_json::Value = serde_json::from_str(line)
            .with_context(|| format!("JSONL line {i} is invalid JSON"))?;
        assert!(parsed.is_object(), "JSONL line {i} should be a JSON object");
        assert!(
            parsed.get("path").is_some(),
            "JSONL line {i} missing 'path'"
        );
        assert!(
            parsed.get("lang").is_some(),
            "JSONL line {i} missing 'lang'"
        );
        assert!(
            parsed.get("code").is_some(),
            "JSONL line {i} missing 'code'"
        );
    }
    Ok(())
}

#[test]
fn export_jsonl_lines_match_export_receipt_rows() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let export_settings = ExportSettings::default();

    let receipt = export_workflow(&scan, &export_settings).context("export_workflow")?;

    // Each row serialized individually should be valid JSON
    for (i, row) in receipt.data.rows.iter().enumerate() {
        let json_line =
            serde_json::to_string(row).with_context(|| format!("row {i} serialize failed"))?;
        let parsed: serde_json::Value = serde_json::from_str(&json_line)
            .with_context(|| format!("row {i} round-trip failed"))?;
        assert_eq!(
            parsed["path"].as_str().unwrap(),
            row.path.as_str(),
            "row {i} path mismatch"
        );
    }
    Ok(())
}

// ============================================================================
// 5. Scan → Analysis pipeline (feature-gated)
// ============================================================================

#[cfg(feature = "analysis")]
#[test]
fn analysis_receipt_has_density_distribution_cocomo() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let analyze = tokmd_core::settings::AnalyzeSettings::default();

    let receipt = tokmd_core::analyze_workflow(&scan, &analyze).context("analyze_workflow")?;

    let derived = receipt
        .derived
        .as_ref()
        .context("should have derived metrics")?;

    // Verify density metrics
    let derived_json = serde_json::to_value(derived).context("serialize derived")?;
    assert!(
        derived_json.get("doc_density").is_some(),
        "derived should have doc_density"
    );
    assert!(
        derived_json.get("distribution").is_some(),
        "derived should have distribution"
    );
    assert!(
        derived_json.get("cocomo").is_some(),
        "derived should have cocomo"
    );
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analysis_json_has_schema_version_field() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let analyze = tokmd_core::settings::AnalyzeSettings::default();

    let receipt = tokmd_core::analyze_workflow(&scan, &analyze).context("analyze_workflow")?;

    let json = serde_json::to_value(receipt).context("serialize")?;
    assert_eq!(
        json["schema_version"].as_u64(),
        Some(u64::from(tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION)),
        "analysis schema_version should match constant"
    );
    assert!(json.get("mode").is_some());
    assert!(json.get("source").is_some());
    assert!(json.get("args").is_some());
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analysis_cocomo_fields_are_plausible() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let analyze = tokmd_core::settings::AnalyzeSettings::default();

    let receipt = tokmd_core::analyze_workflow(&scan, &analyze).context("analyze_workflow")?;

    let derived = receipt.derived.as_ref().context("derived")?;
    let cocomo_json = serde_json::to_value(&derived.cocomo).context("serialize cocomo")?;
    if let Some(cocomo) = cocomo_json.as_object() {
        // COCOMO should have positive effort and duration for non-empty code
        let kloc = cocomo.get("kloc").and_then(|v| v.as_f64()).unwrap_or(0.0);
        assert!(kloc > 0.0, "kloc should be positive for fixture with code");
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analysis_distribution_stats_present() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let analyze = tokmd_core::settings::AnalyzeSettings::default();

    let receipt = tokmd_core::analyze_workflow(&scan, &analyze).context("analyze_workflow")?;

    let derived = receipt.derived.as_ref().context("derived")?;
    let dist_json =
        serde_json::to_value(&derived.distribution).context("serialize distribution")?;
    let dist = dist_json.as_object().context("distribution is object")?;

    // Distribution should have statistical summary fields
    for field in &["count", "min", "max", "mean", "median"] {
        assert!(
            dist.get(*field).is_some(),
            "distribution missing field '{field}'"
        );
    }
    Ok(())
}

// ============================================================================
// 6. Receipt round-trip: JSON → parse → re-serialize → compare (idempotency)
// ============================================================================

#[test]
fn lang_receipt_json_roundtrip_is_idempotent() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let lang = LangSettings::default();

    let receipt = lang_workflow(&scan, &lang).context("lang_workflow")?;

    // First serialization
    let json1 = serde_json::to_string(&receipt).context("serialize 1")?;

    // Parse back
    let parsed: tokmd_types::LangReceipt = serde_json::from_str(&json1).context("parse")?;

    // Re-serialize
    let json2 = serde_json::to_string(&parsed).context("serialize 2")?;

    // Must be identical
    assert_eq!(json1, json2, "JSON round-trip should be idempotent");
    Ok(())
}

#[test]
fn module_receipt_json_roundtrip_is_idempotent() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings::default();

    let receipt = module_workflow(&scan, &module).context("module_workflow")?;

    let json1 = serde_json::to_string(&receipt).context("serialize 1")?;
    let parsed: tokmd_types::ModuleReceipt = serde_json::from_str(&json1).context("parse")?;
    let json2 = serde_json::to_string(&parsed).context("serialize 2")?;

    assert_eq!(
        json1, json2,
        "module receipt round-trip should be idempotent"
    );
    Ok(())
}

#[test]
fn export_receipt_json_roundtrip_is_idempotent() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let export = ExportSettings::default();

    let receipt = export_workflow(&scan, &export).context("export_workflow")?;

    let json1 = serde_json::to_string(&receipt).context("serialize 1")?;
    let parsed: tokmd_types::ExportReceipt = serde_json::from_str(&json1).context("parse")?;
    let json2 = serde_json::to_string(&parsed).context("serialize 2")?;

    assert_eq!(
        json1, json2,
        "export receipt round-trip should be idempotent"
    );
    Ok(())
}

#[test]
fn diff_receipt_json_roundtrip_is_idempotent() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let path = dir.path().to_string_lossy().into_owned();

    let settings = DiffSettings {
        from: path.clone(),
        to: path,
    };
    let receipt = diff_workflow(&settings).context("diff_workflow")?;

    let json1 = serde_json::to_string(&receipt).context("serialize 1")?;
    let parsed: tokmd_types::DiffReceipt = serde_json::from_str(&json1).context("parse")?;
    let json2 = serde_json::to_string(&parsed).context("serialize 2")?;

    assert_eq!(json1, json2, "diff receipt round-trip should be idempotent");
    Ok(())
}

// ============================================================================
// 7. Receipt required fields per schema
// ============================================================================

#[test]
fn lang_receipt_has_all_required_fields() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let lang = LangSettings::default();

    let receipt = lang_workflow(&scan, &lang).context("lang_workflow")?;
    let json = serde_json::to_value(receipt).context("serialize")?;

    let required = [
        "schema_version",
        "generated_at_ms",
        "tool",
        "mode",
        "status",
        "warnings",
        "scan",
        "args",
        "rows",
        "total",
    ];
    for field in &required {
        assert!(
            json.get(*field).is_some(),
            "LangReceipt missing required field '{field}'"
        );
    }
    Ok(())
}

#[test]
fn module_receipt_has_all_required_fields() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings::default();

    let receipt = module_workflow(&scan, &module).context("module_workflow")?;
    let json = serde_json::to_value(receipt).context("serialize")?;

    let required = [
        "schema_version",
        "generated_at_ms",
        "tool",
        "mode",
        "status",
        "warnings",
        "scan",
        "args",
        "rows",
        "total",
    ];
    for field in &required {
        assert!(
            json.get(*field).is_some(),
            "ModuleReceipt missing required field '{field}'"
        );
    }
    Ok(())
}

#[test]
fn export_receipt_has_all_required_fields() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let export = ExportSettings::default();

    let receipt = export_workflow(&scan, &export).context("export_workflow")?;
    let json = serde_json::to_value(receipt).context("serialize")?;

    let required = [
        "schema_version",
        "generated_at_ms",
        "tool",
        "mode",
        "status",
        "warnings",
        "scan",
        "args",
        "rows",
        "module_roots",
        "module_depth",
        "children",
    ];
    for field in &required {
        assert!(
            json.get(*field).is_some(),
            "ExportReceipt missing required field '{field}'"
        );
    }
    Ok(())
}

#[test]
fn diff_receipt_has_all_required_fields() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let path = dir.path().to_string_lossy().into_owned();

    let settings = DiffSettings {
        from: path.clone(),
        to: path,
    };
    let receipt = diff_workflow(&settings).context("diff_workflow")?;
    let json = serde_json::to_value(receipt).context("serialize")?;

    let required = [
        "schema_version",
        "generated_at_ms",
        "tool",
        "mode",
        "from_source",
        "to_source",
        "diff_rows",
        "totals",
    ];
    for field in &required {
        assert!(
            json.get(*field).is_some(),
            "DiffReceipt missing required field '{field}'"
        );
    }
    Ok(())
}

// ============================================================================
// 8. Envelope compliance: schema_version matches constant
// ============================================================================

#[test]
fn lang_receipt_schema_version_matches_constant() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let lang = LangSettings::default();

    let receipt = lang_workflow(&scan, &lang).context("lang_workflow")?;
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);
    Ok(())
}

#[test]
fn module_receipt_schema_version_matches_constant() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings::default();

    let receipt = module_workflow(&scan, &module).context("module_workflow")?;
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);
    Ok(())
}

#[test]
fn export_receipt_schema_version_matches_constant() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);
    let export = ExportSettings::default();

    let receipt = export_workflow(&scan, &export).context("export_workflow")?;
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);
    Ok(())
}

#[test]
fn diff_receipt_schema_version_matches_constant() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let path = dir.path().to_string_lossy().into_owned();

    let settings = DiffSettings {
        from: path.clone(),
        to: path,
    };
    let receipt = diff_workflow(&settings).context("diff_workflow")?;
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);
    Ok(())
}

#[test]
fn ffi_envelope_has_ok_and_data_keys() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let path = dir.path().to_string_lossy().into_owned();
    let args = format!(r#"{{"paths": ["{}"]}}"#, path.replace('\\', "\\\\"));

    let result = run_json("lang", &args);
    let v: serde_json::Value = serde_json::from_str(&result).context("valid JSON")?;

    assert_eq!(v["ok"], true);
    assert!(v.get("data").is_some(), "success envelope must have 'data'");
    assert!(
        v.get("error").is_none(),
        "success envelope must not have 'error'"
    );
    Ok(())
}

#[test]
fn ffi_error_envelope_has_ok_false_and_error_key() -> anyhow::Result<()> {
    let result = run_json("bad_mode", "{}");
    let v: serde_json::Value = serde_json::from_str(&result).context("valid JSON")?;

    assert_eq!(v["ok"], false);
    assert!(v.get("error").is_some(), "error envelope must have 'error'");
    assert!(v["error"]["code"].is_string(), "error must have code");
    assert!(v["error"]["message"].is_string(), "error must have message");
    Ok(())
}

// ============================================================================
// 9. Error propagation: non-existent path
// ============================================================================

#[test]
fn lang_workflow_nonexistent_path_returns_error() {
    let scan = ScanSettings::for_paths(vec![
        "/definitely/does/not/exist/tokmd_test_9999".to_string(),
    ]);
    let lang = LangSettings::default();

    let result = lang_workflow(&scan, &lang);
    assert!(result.is_err(), "non-existent path should produce an error");
}

#[test]
fn module_workflow_nonexistent_path_returns_error() {
    let scan = ScanSettings::for_paths(vec![
        "/definitely/does/not/exist/tokmd_test_9999".to_string(),
    ]);
    let module = ModuleSettings::default();

    let result = module_workflow(&scan, &module);
    assert!(result.is_err(), "non-existent path should produce an error");
}

#[test]
fn export_workflow_nonexistent_path_returns_error() {
    let scan = ScanSettings::for_paths(vec![
        "/definitely/does/not/exist/tokmd_test_9999".to_string(),
    ]);
    let export = ExportSettings::default();

    let result = export_workflow(&scan, &export);
    assert!(result.is_err(), "non-existent path should produce an error");
}

#[test]
fn ffi_nonexistent_path_returns_error_envelope() -> anyhow::Result<()> {
    let args = r#"{"paths": ["/definitely/does/not/exist/tokmd_test_9999"]}"#;
    let result = run_json("lang", args);
    let v: serde_json::Value = serde_json::from_str(&result).context("valid JSON")?;

    assert_eq!(v["ok"], false, "non-existent path should fail");
    assert!(v.get("error").is_some());
    Ok(())
}

// ============================================================================
// 10. Error propagation: empty scan results
// ============================================================================

#[test]
fn lang_workflow_empty_dir_produces_empty_rows() -> anyhow::Result<()> {
    let dir = create_empty_fixture()?;
    let scan = scan_for(&dir);
    let lang = LangSettings::default();

    // An empty directory should succeed but produce zero rows
    let result = lang_workflow(&scan, &lang);
    match result {
        Ok(receipt) => {
            assert!(
                receipt.report.rows.is_empty(),
                "empty dir should produce no language rows"
            );
            assert_eq!(receipt.report.total.code, 0);
        }
        Err(_) => {
            // Some implementations may error on empty — that's also acceptable
        }
    }
    Ok(())
}

#[test]
fn export_workflow_empty_dir_produces_empty_rows() -> anyhow::Result<()> {
    let dir = create_empty_fixture()?;
    let scan = scan_for(&dir);
    let export = ExportSettings::default();

    let result = export_workflow(&scan, &export);
    match result {
        Ok(receipt) => {
            assert!(
                receipt.data.rows.is_empty(),
                "empty dir should produce no export rows"
            );
        }
        Err(_) => {
            // Also acceptable
        }
    }
    Ok(())
}

#[test]
fn module_workflow_empty_dir_graceful() -> anyhow::Result<()> {
    let dir = create_empty_fixture()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings::default();

    let result = module_workflow(&scan, &module);
    match result {
        Ok(receipt) => {
            assert!(
                receipt.report.rows.is_empty(),
                "empty dir should produce no module rows"
            );
        }
        Err(_) => {
            // Also acceptable
        }
    }
    Ok(())
}

// ============================================================================
// 11. Cross-pipeline consistency
// ============================================================================

#[test]
fn lang_and_export_total_code_consistent() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);

    let lang_receipt = lang_workflow(&scan, &LangSettings::default()).context("lang")?;
    let export_receipt = export_workflow(&scan, &ExportSettings::default()).context("export")?;

    let lang_total: usize = lang_receipt.report.rows.iter().map(|r| r.code).sum();
    let export_total: usize = export_receipt.data.rows.iter().map(|r| r.code).sum();

    assert_eq!(
        lang_total, export_total,
        "lang total code ({lang_total}) should match export total code ({export_total})"
    );
    Ok(())
}

#[test]
fn all_receipt_modes_have_correct_mode_string() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default()).context("lang")?;
    assert_eq!(lang.mode, "lang");

    let module = module_workflow(&scan, &ModuleSettings::default()).context("module")?;
    assert_eq!(module.mode, "module");

    let export = export_workflow(&scan, &ExportSettings::default()).context("export")?;
    assert_eq!(export.mode, "export");

    let path = dir.path().to_string_lossy().into_owned();
    let diff = diff_workflow(&DiffSettings {
        from: path.clone(),
        to: path,
    })
    .context("diff")?;
    assert_eq!(diff.mode, "diff");
    Ok(())
}

#[test]
fn tool_info_consistent_across_receipts() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default()).context("lang")?;
    let module = module_workflow(&scan, &ModuleSettings::default()).context("module")?;
    let export = export_workflow(&scan, &ExportSettings::default()).context("export")?;

    // All receipts should report the same tool name and version
    assert_eq!(lang.tool.name, module.tool.name);
    assert_eq!(lang.tool.name, export.tool.name);
    assert_eq!(lang.tool.version, module.tool.version);
    assert_eq!(lang.tool.version, export.tool.version);
    assert_eq!(lang.tool.name, "tokmd");
    Ok(())
}

// ============================================================================
// 12. FFI round-trip consistency
// ============================================================================

#[test]
fn ffi_export_envelope_matches_workflow_row_count() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let path = dir.path().to_string_lossy().into_owned();
    let scan = scan_for(&dir);

    // Direct workflow
    let direct = export_workflow(&scan, &ExportSettings::default()).context("direct")?;

    // FFI call
    let args = format!(r#"{{"paths": ["{}"]}}"#, path.replace('\\', "\\\\"));
    let result = run_json("export", &args);
    let v: serde_json::Value = serde_json::from_str(&result).context("parse")?;
    assert_eq!(v["ok"], true);

    let ffi_rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("ffi rows")?;
    assert_eq!(
        direct.data.rows.len(),
        ffi_rows.len(),
        "workflow and FFI should produce the same number of export rows"
    );
    Ok(())
}

#[test]
fn ffi_module_envelope_has_correct_schema_version() -> anyhow::Result<()> {
    let dir = create_fixture()?;
    let path = dir.path().to_string_lossy().into_owned();
    let args = format!(r#"{{"paths": ["{}"]}}"#, path.replace('\\', "\\\\"));

    let result = run_json("module", &args);
    let v: serde_json::Value = serde_json::from_str(&result).context("parse")?;
    assert_eq!(v["ok"], true);
    assert_eq!(
        v["data"]["schema_version"].as_u64(),
        Some(u64::from(SCHEMA_VERSION))
    );
    Ok(())
}
