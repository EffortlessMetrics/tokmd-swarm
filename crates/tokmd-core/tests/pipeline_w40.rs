//! Wave-40 cross-crate integration tests.
//!
//! These tests verify the full scan → model → format pipeline and
//! scan → analysis → analysis-format pipeline through the tokmd-core
//! library façade, using controlled temp-dir fixtures.

use anyhow::Context as _;
use std::fs;

use tempfile::TempDir;
use tokmd_core::{
    diff_workflow, export_workflow, lang_workflow, module_workflow,
    settings::{DiffSettings, ExportSettings, LangSettings, ModuleSettings, ScanSettings},
};

// ============================================================================
// Helpers
// ============================================================================

/// Create a temp dir with Rust, Python, and nested sub-module files.
fn fixture() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create temp dir")?;

    fs::write(
        dir.path().join("main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )?;

    fs::write(
        dir.path().join("util.py"),
        "def add(a, b):\n    return a + b\n\ndef sub(a, b):\n    return a - b\n",
    )?;

    fs::create_dir_all(dir.path().join("sub"))?;
    fs::write(
        dir.path().join("sub").join("lib.rs"),
        "pub fn greet() -> &'static str {\n    \"hi\"\n}\n",
    )?;

    fs::create_dir_all(dir.path().join("deep").join("nested"))?;
    fs::write(
        dir.path().join("deep").join("nested").join("mod.rs"),
        "pub const X: i32 = 42;\n",
    )?;

    Ok(dir)
}

fn fixture_v2() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create temp dir")?;
    fs::write(
        dir.path().join("main.rs"),
        concat!(
            "fn main() {\n",
            "    let x = 1;\n",
            "    let y = 2;\n",
            "    println!(\"{}\", x + y);\n",
            "}\n",
            "\n",
            "fn helper() -> i32 { 42 }\n",
        ),
    )?;
    Ok(dir)
}

fn scan_for(dir: &TempDir) -> ScanSettings {
    ScanSettings::for_paths(vec![dir.path().to_string_lossy().into_owned()])
}

fn strip_volatile(v: &mut serde_json::Value) {
    if let Some(obj) = v.as_object_mut() {
        obj.remove("generated_at_ms");
        obj.remove("scan_duration_ms");
        obj.remove("export_generated_at_ms");
        for (_, child) in obj.iter_mut() {
            strip_volatile(child);
        }
    }
    if let Some(arr) = v.as_array_mut() {
        for child in arr.iter_mut() {
            strip_volatile(child);
        }
    }
}

// ============================================================================
// 1. Scan → Model → Format: valid output
// ============================================================================

#[test]
fn pipeline_lang_produces_valid_receipt() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())
        .context("lang_workflow should succeed")?;

    assert_eq!(receipt.mode, "lang");
    assert_eq!(receipt.schema_version, tokmd_types::SCHEMA_VERSION);
    assert!(!receipt.report.rows.is_empty());
    assert!(receipt.report.total.code > 0);
    assert!(receipt.report.total.files > 0);
    Ok(())
}

#[test]
fn pipeline_lang_finds_known_languages() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())?;

    let langs: Vec<&str> = receipt
        .report
        .rows
        .iter()
        .map(|r| r.lang.as_str())
        .collect();
    assert!(langs.contains(&"Rust"), "expected Rust, got {langs:?}");
    assert!(langs.contains(&"Python"), "expected Python, got {langs:?}");
    Ok(())
}

// ============================================================================
// 2. Scan → Model → Format → JSON: valid JSON
// ============================================================================

#[test]
fn pipeline_lang_json_round_trips() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())?;

    let json_str = serde_json::to_string_pretty(&receipt).context("serialize")?;
    let back: tokmd_types::LangReceipt =
        serde_json::from_str(&json_str).context("deserialize round-trip")?;

    assert_eq!(receipt.mode, back.mode);
    assert_eq!(receipt.schema_version, back.schema_version);
    assert_eq!(receipt.report.rows.len(), back.report.rows.len());
    assert_eq!(receipt.report.total.code, back.report.total.code);
    Ok(())
}

#[test]
fn pipeline_module_json_round_trips() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = module_workflow(&scan_for(&dir), &ModuleSettings::default())?;

    let json_str = serde_json::to_string(&receipt).context("serialize")?;
    let back: tokmd_types::ModuleReceipt =
        serde_json::from_str(&json_str).context("deserialize round-trip")?;

    assert_eq!(receipt.mode, back.mode);
    assert_eq!(receipt.report.rows.len(), back.report.rows.len());
    Ok(())
}

#[test]
fn pipeline_export_json_round_trips() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = export_workflow(&scan_for(&dir), &ExportSettings::default())?;

    let json_str = serde_json::to_string(&receipt).context("serialize")?;
    let back: tokmd_types::ExportReceipt =
        serde_json::from_str(&json_str).context("deserialize round-trip")?;

    assert_eq!(receipt.mode, back.mode);
    assert_eq!(receipt.data.rows.len(), back.data.rows.len());
    Ok(())
}

// ============================================================================
// 3. Scan → Analysis → Analysis-format pipeline (feature-gated)
// ============================================================================

#[cfg(feature = "analysis")]
#[test]
fn pipeline_analysis_receipt_preset() -> anyhow::Result<()> {
    let dir = fixture()?;
    let analyze = tokmd_core::settings::AnalyzeSettings::default();
    let receipt = tokmd_core::analyze_workflow(&scan_for(&dir), &analyze)
        .context("analyze_workflow should succeed")?;

    assert_eq!(receipt.mode, "analysis");
    assert_eq!(
        receipt.schema_version,
        tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION
    );
    assert!(receipt.derived.is_some(), "receipt preset includes derived");
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn pipeline_analysis_derived_serializes_to_json() -> anyhow::Result<()> {
    let dir = fixture()?;
    let analyze = tokmd_core::settings::AnalyzeSettings::default();
    let receipt = tokmd_core::analyze_workflow(&scan_for(&dir), &analyze)?;

    let json = serde_json::to_value(receipt).context("serialize")?;
    assert!(json["derived"].is_object());
    assert!(json["schema_version"].is_number());
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn pipeline_analysis_deterministic() -> anyhow::Result<()> {
    let dir = fixture()?;
    let analyze = tokmd_core::settings::AnalyzeSettings::default();

    let r1 = tokmd_core::analyze_workflow(&scan_for(&dir), &analyze)?;
    let r2 = tokmd_core::analyze_workflow(&scan_for(&dir), &analyze)?;

    let mut j1 = serde_json::to_value(r1)?;
    let mut j2 = serde_json::to_value(r2)?;
    strip_volatile(&mut j1);
    strip_volatile(&mut j2);
    assert_eq!(j1, j2, "analysis output should be deterministic");
    Ok(())
}

// ============================================================================
// 4. lang_workflow: receipt with all required fields
// ============================================================================

#[test]
fn lang_receipt_has_all_envelope_fields() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())?;
    let json = serde_json::to_value(receipt).context("serialize")?;

    for field in [
        "schema_version",
        "generated_at_ms",
        "tool",
        "mode",
        "status",
        "scan",
        "args",
        "rows",
        "total",
    ] {
        assert!(json.get(field).is_some(), "missing field: {field}");
    }
    Ok(())
}

#[test]
fn lang_receipt_tool_info_populated() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())?;

    assert!(!receipt.tool.name.is_empty());
    assert!(!receipt.tool.version.is_empty());
    assert!(receipt.tool.version.contains('.'));
    Ok(())
}

#[test]
fn lang_receipt_timestamp_reasonable() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())?;
    // After 2024-01-01
    assert!(receipt.generated_at_ms > 1_704_067_200_000);
    Ok(())
}

#[test]
fn lang_receipt_status_complete() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())?;
    assert_eq!(format!("{:?}", receipt.status), "Complete");
    Ok(())
}

#[test]
fn lang_receipt_rows_have_positive_metrics() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = lang_workflow(&scan_for(&dir), &LangSettings::default())?;

    for row in &receipt.report.rows {
        assert!(row.code > 0, "{} should have code > 0", row.lang);
        assert!(row.files > 0, "{} should have files > 0", row.lang);
        assert!(row.lines > 0, "{} should have lines > 0", row.lang);
    }
    Ok(())
}

// ============================================================================
// 5. module_workflow: receipt with correct depth
// ============================================================================

#[test]
fn module_receipt_respects_depth_1() -> anyhow::Result<()> {
    let dir = fixture()?;
    let module = ModuleSettings {
        module_depth: 1,
        ..Default::default()
    };
    let receipt = module_workflow(&scan_for(&dir), &module)?;

    assert_eq!(receipt.args.module_depth, 1);
    assert_eq!(receipt.report.module_depth, 1);
    Ok(())
}

#[test]
fn module_receipt_respects_depth_3() -> anyhow::Result<()> {
    let dir = fixture()?;
    let module = ModuleSettings {
        module_depth: 3,
        ..Default::default()
    };
    let receipt = module_workflow(&scan_for(&dir), &module)?;

    assert_eq!(receipt.args.module_depth, 3);
    assert_eq!(receipt.report.module_depth, 3);
    Ok(())
}

#[test]
fn module_receipt_has_valid_envelope() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = module_workflow(&scan_for(&dir), &ModuleSettings::default())?;

    assert_eq!(receipt.mode, "module");
    assert_eq!(receipt.schema_version, tokmd_types::SCHEMA_VERSION);
    assert_eq!(format!("{:?}", receipt.status), "Complete");
    assert!(!receipt.report.rows.is_empty());
    Ok(())
}

// ============================================================================
// 6. export_workflow: all requested formats
// ============================================================================

#[test]
fn export_receipt_contains_all_fixture_files() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = export_workflow(&scan_for(&dir), &ExportSettings::default())?;

    let paths: Vec<&str> = receipt.data.rows.iter().map(|r| r.path.as_str()).collect();
    assert!(
        paths.iter().any(|p| p.ends_with("main.rs")),
        "missing main.rs in {paths:?}"
    );
    assert!(
        paths.iter().any(|p| p.ends_with("util.py")),
        "missing util.py in {paths:?}"
    );
    assert!(
        paths.iter().any(|p| p.ends_with("lib.rs")),
        "missing lib.rs in {paths:?}"
    );
    Ok(())
}

#[test]
fn export_forward_slash_paths() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = export_workflow(&scan_for(&dir), &ExportSettings::default())?;

    for row in &receipt.data.rows {
        assert!(!row.path.contains('\\'), "backslash in path: {}", row.path);
    }
    Ok(())
}

#[test]
fn export_min_code_filter_reduces_rows() -> anyhow::Result<()> {
    let dir = fixture()?;
    let scan = scan_for(&dir);

    let all = export_workflow(&scan, &ExportSettings::default())?;
    let filtered = export_workflow(
        &scan,
        &ExportSettings {
            min_code: 99999,
            ..Default::default()
        },
    )?;

    assert!(filtered.data.rows.len() < all.data.rows.len());
    Ok(())
}

#[test]
fn export_max_rows_limits_output() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = export_workflow(
        &scan_for(&dir),
        &ExportSettings {
            max_rows: 1,
            ..Default::default()
        },
    )?;

    assert!(receipt.data.rows.len() <= 1);
    Ok(())
}

#[test]
fn export_rows_serializable_as_jsonl() -> anyhow::Result<()> {
    let dir = fixture()?;
    let receipt = export_workflow(&scan_for(&dir), &ExportSettings::default())?;

    for row in &receipt.data.rows {
        let line = serde_json::to_string(row).context("row should serialize")?;
        let parsed: serde_json::Value = serde_json::from_str(&line)?;
        assert!(parsed.get("path").is_some());
        assert!(parsed.get("code").is_some());
    }
    Ok(())
}

// ============================================================================
// 7. Multiple workflows on same scan produce consistent totals
// ============================================================================

#[test]
fn lang_and_export_totals_consistent() -> anyhow::Result<()> {
    let dir = fixture()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let export = export_workflow(&scan, &ExportSettings::default())?;

    // Total code from lang receipt should match sum of export file rows
    let export_code_sum: usize = export.data.rows.iter().map(|r| r.code).sum();
    assert_eq!(
        lang.report.total.code, export_code_sum,
        "lang total.code ({}) should match sum of export rows ({})",
        lang.report.total.code, export_code_sum
    );
    Ok(())
}

#[test]
fn lang_and_module_totals_consistent() -> anyhow::Result<()> {
    let dir = fixture()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let module = module_workflow(&scan, &ModuleSettings::default())?;

    assert_eq!(
        lang.report.total.code, module.report.total.code,
        "lang total.code ({}) should match module total.code ({})",
        lang.report.total.code, module.report.total.code
    );

    assert_eq!(
        lang.report.total.files, module.report.total.files,
        "lang total.files ({}) should match module total.files ({})",
        lang.report.total.files, module.report.total.files
    );
    Ok(())
}

#[test]
fn two_lang_runs_identical() -> anyhow::Result<()> {
    let dir = fixture()?;
    let scan = scan_for(&dir);
    let settings = LangSettings::default();

    let r1 = lang_workflow(&scan, &settings)?;
    let r2 = lang_workflow(&scan, &settings)?;

    let mut j1 = serde_json::to_value(r1)?;
    let mut j2 = serde_json::to_value(r2)?;
    strip_volatile(&mut j1);
    strip_volatile(&mut j2);
    assert_eq!(j1, j2);
    Ok(())
}

// ============================================================================
// 8. Diff workflow integration
// ============================================================================

#[test]
fn diff_detects_changes() -> anyhow::Result<()> {
    let d1 = fixture()?;
    let d2 = fixture_v2()?;
    let settings = DiffSettings {
        from: d1.path().to_string_lossy().into_owned(),
        to: d2.path().to_string_lossy().into_owned(),
    };

    let receipt = diff_workflow(&settings)?;
    assert_eq!(receipt.mode, "diff");
    assert!(!receipt.diff_rows.is_empty());
    assert!(
        receipt.diff_rows.iter().any(|r| r.delta_code != 0),
        "should detect code changes"
    );
    Ok(())
}

#[test]
fn diff_self_has_zero_deltas() -> anyhow::Result<()> {
    let dir = fixture()?;
    let path = dir.path().to_string_lossy().into_owned();
    let settings = DiffSettings {
        from: path.clone(),
        to: path,
    };

    let receipt = diff_workflow(&settings)?;
    for row in &receipt.diff_rows {
        assert_eq!(row.delta_code, 0, "self-diff delta != 0 for {}", row.lang);
    }
    assert_eq!(receipt.totals.delta_code, 0);
    Ok(())
}

// ============================================================================
// 9. FFI layer
// ============================================================================

#[test]
fn ffi_lang_returns_ok_envelope() -> anyhow::Result<()> {
    let dir = fixture()?;
    let path = dir.path().to_string_lossy().into_owned();
    let args = format!(r#"{{"paths": ["{}"]}}"#, path.replace('\\', "\\\\"));

    let result = tokmd_core::ffi::run_json("lang", &args);
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"]["mode"], "lang");
    Ok(())
}

#[test]
fn ffi_version_returns_semver() -> anyhow::Result<()> {
    let result = tokmd_core::ffi::run_json("version", "{}");
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], true);
    let ver = v
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("expected string for data/version")?;
    assert!(ver.contains('.'));
    Ok(())
}
