//! Deep tests for tokmd-core (w64).
//!
//! Exercises workflow functions, FFI run_json, version reporting,
//! error propagation, deterministic output, and edge cases.

use anyhow::Context as _;
use serde_json::Value;
use tokmd_core::error::{ErrorCode, ResponseEnvelope, TokmdError};
use tokmd_core::ffi::run_json;
use tokmd_core::settings::{
    DiffSettings, ExportSettings, LangSettings, ModuleSettings, ScanSettings,
};
use tokmd_core::types::SCHEMA_VERSION;

// ═══════════════════════════════════════════════════════════════════
// Helpers
// ═══════════════════════════════════════════════════════════════════

fn envelope(json_str: &str) -> anyhow::Result<Value> {
    serde_json::from_str(json_str).context("response must be valid JSON")
}

fn scan_cwd() -> ScanSettings {
    ScanSettings::current_dir()
}

// ═══════════════════════════════════════════════════════════════════
// 1. lang_workflow tests
// ═══════════════════════════════════════════════════════════════════

#[test]
fn lang_workflow_default_settings_produces_receipt() -> anyhow::Result<()> {
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &LangSettings::default())
        .context("lang_workflow should succeed")?;
    assert_eq!(receipt.mode, "lang");
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);
    Ok(())
}

#[test]
fn lang_workflow_receipt_has_rows() -> anyhow::Result<()> {
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &LangSettings::default())?;
    assert!(
        !receipt.report.rows.is_empty(),
        "should find at least one language"
    );
    Ok(())
}

#[test]
fn lang_workflow_with_top_limits_rows() -> anyhow::Result<()> {
    let settings = LangSettings {
        top: 2,
        ..LangSettings::default()
    };
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &settings)?;
    // top=2 means at most 2 real rows + possibly an "Other" row
    assert!(receipt.report.rows.len() <= 3);
    Ok(())
}

#[test]
fn lang_workflow_with_files_flag() -> anyhow::Result<()> {
    let settings = LangSettings {
        files: true,
        ..LangSettings::default()
    };
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &settings)?;
    assert!(receipt.args.with_files);
    Ok(())
}

#[test]
fn lang_workflow_status_is_complete() -> anyhow::Result<()> {
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &LangSettings::default())?;
    assert!(matches!(
        receipt.status,
        tokmd_core::types::ScanStatus::Complete
    ));
    Ok(())
}

#[test]
fn lang_workflow_tool_info_populated() -> anyhow::Result<()> {
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &LangSettings::default())?;
    assert!(!receipt.tool.name.is_empty());
    assert!(!receipt.tool.version.is_empty());
    Ok(())
}

#[test]
fn lang_workflow_generated_at_ms_nonzero() -> anyhow::Result<()> {
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &LangSettings::default())?;
    assert!(receipt.generated_at_ms > 0);
    Ok(())
}

#[test]
fn lang_workflow_warnings_empty_for_normal_scan() -> anyhow::Result<()> {
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &LangSettings::default())?;
    assert!(receipt.warnings.is_empty());
    Ok(())
}

#[test]
fn lang_workflow_top_zero_shows_all() -> anyhow::Result<()> {
    let settings = LangSettings {
        top: 0,
        ..LangSettings::default()
    };
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &settings)?;
    // With top=0, all languages should appear (no "Other" row)
    let has_other = receipt.report.rows.iter().any(|r| r.lang == "Other");
    assert!(!has_other, "top=0 should not produce an 'Other' row");
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 2. module_workflow tests
// ═══════════════════════════════════════════════════════════════════

#[test]
fn module_workflow_default_settings_produces_receipt() -> anyhow::Result<()> {
    let receipt = tokmd_core::module_workflow(&scan_cwd(), &ModuleSettings::default())
        .context("module_workflow should succeed")?;
    assert_eq!(receipt.mode, "module");
    Ok(())
}

#[test]
fn module_workflow_has_rows() -> anyhow::Result<()> {
    let receipt = tokmd_core::module_workflow(&scan_cwd(), &ModuleSettings::default())?;
    assert!(!receipt.report.rows.is_empty());
    Ok(())
}

#[test]
fn module_workflow_args_meta_captures_settings() -> anyhow::Result<()> {
    let settings = ModuleSettings {
        top: 5,
        module_depth: 3,
        module_roots: vec!["src".to_string()],
        ..ModuleSettings::default()
    };
    let receipt = tokmd_core::module_workflow(&scan_cwd(), &settings)?;
    assert_eq!(receipt.args.top, 5);
    assert_eq!(receipt.args.module_depth, 3);
    assert!(receipt.args.module_roots.contains(&"src".to_string()));
    Ok(())
}

#[test]
fn module_workflow_schema_version_matches() -> anyhow::Result<()> {
    let receipt = tokmd_core::module_workflow(&scan_cwd(), &ModuleSettings::default())?;
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 3. export_workflow tests
// ═══════════════════════════════════════════════════════════════════

#[test]
fn export_workflow_default_settings_produces_receipt() -> anyhow::Result<()> {
    let receipt = tokmd_core::export_workflow(&scan_cwd(), &ExportSettings::default())
        .context("export_workflow should succeed")?;
    assert_eq!(receipt.mode, "export");
    Ok(())
}

#[test]
fn export_workflow_has_file_rows() -> anyhow::Result<()> {
    let receipt = tokmd_core::export_workflow(&scan_cwd(), &ExportSettings::default())?;
    assert!(!receipt.data.rows.is_empty(), "should find files in cwd");
    Ok(())
}

#[test]
fn export_workflow_min_code_filters() -> anyhow::Result<()> {
    let settings = ExportSettings {
        min_code: 100_000,
        ..ExportSettings::default()
    };
    let receipt = tokmd_core::export_workflow(&scan_cwd(), &settings)?;
    // Very high min_code should filter out most files
    for row in &receipt.data.rows {
        assert!(row.code >= 100_000);
    }
    Ok(())
}

#[test]
fn export_workflow_max_rows_limits() -> anyhow::Result<()> {
    let settings = ExportSettings {
        max_rows: 3,
        ..ExportSettings::default()
    };
    let receipt = tokmd_core::export_workflow(&scan_cwd(), &settings)?;
    assert!(receipt.data.rows.len() <= 3);
    Ok(())
}

#[test]
fn export_workflow_args_meta_reflects_settings() -> anyhow::Result<()> {
    let settings = ExportSettings {
        min_code: 10,
        max_rows: 50,
        ..ExportSettings::default()
    };
    let receipt = tokmd_core::export_workflow(&scan_cwd(), &settings)?;
    assert_eq!(receipt.args.min_code, 10);
    assert_eq!(receipt.args.max_rows, 50);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 4. FFI run_json — version mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn ffi_version_ok_field() -> anyhow::Result<()> {
    let v = envelope(&run_json("version", "{}"))?;
    assert_eq!(v["ok"], true);
    Ok(())
}

#[test]
fn ffi_version_has_version_key() -> anyhow::Result<()> {
    let v = envelope(&run_json("version", "{}"))?;
    assert!(v["data"]["version"].is_string());
    Ok(())
}

#[test]
fn ffi_version_has_schema_version_key() -> anyhow::Result<()> {
    let v = envelope(&run_json("version", "{}"))?;
    assert!(v["data"]["schema_version"].is_number());
    Ok(())
}

#[test]
fn ffi_version_schema_matches_constant() -> anyhow::Result<()> {
    let v = envelope(&run_json("version", "{}"))?;
    assert_eq!(
        v["data"]["schema_version"].as_u64().unwrap(),
        u64::from(SCHEMA_VERSION)
    );
    Ok(())
}

#[test]
fn ffi_version_with_extra_args_still_works() -> anyhow::Result<()> {
    let v = envelope(&run_json("version", r#"{"extra": true}"#))?;
    assert_eq!(v["ok"], true);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 5. FFI run_json — lang mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn ffi_lang_default_args() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":["."]}"#))?;
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"]["mode"], "lang");
    Ok(())
}

#[test]
fn ffi_lang_with_top() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":["."],"top":3}"#))?;
    assert_eq!(v["ok"], true);
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(rows.len() <= 4); // 3 + possible "Other"
    Ok(())
}

#[test]
fn ffi_lang_with_files_true() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":["."],"files":true}"#))?;
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"]["args"]["with_files"], true);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 6. FFI run_json — module mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn ffi_module_default_args() -> anyhow::Result<()> {
    let v = envelope(&run_json("module", r#"{"paths":["."]}"#))?;
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"]["mode"], "module");
    Ok(())
}

#[test]
fn ffi_module_custom_depth() -> anyhow::Result<()> {
    let v = envelope(&run_json("module", r#"{"paths":["."],"module_depth":1}"#))?;
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"]["args"]["module_depth"], 1);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 7. FFI run_json — export mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn ffi_export_default_args() -> anyhow::Result<()> {
    let v = envelope(&run_json("export", r#"{"paths":["."]}"#))?;
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"]["mode"], "export");
    Ok(())
}

#[test]
fn ffi_export_with_min_code() -> anyhow::Result<()> {
    let v = envelope(&run_json("export", r#"{"paths":["."],"min_code":999999}"#))?;
    assert_eq!(v["ok"], true);
    let rows = v
        .pointer("/data/data/rows")
        .and_then(serde_json::Value::as_array);
    // With flattened serde, rows might be at data.rows directly
    let rows = rows
        .or_else(|| {
            v.pointer("/data/rows")
                .and_then(serde_json::Value::as_array)
        })
        .context("export rows")?;
    // Very high min_code likely yields zero rows
    for row in rows {
        assert!(row["code"].as_u64().unwrap() >= 999_999);
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 8. FFI run_json — error cases
// ═══════════════════════════════════════════════════════════════════

#[test]
fn ffi_unknown_mode_error() -> anyhow::Result<()> {
    let v = envelope(&run_json("nope", "{}"))?;
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "unknown_mode");
    Ok(())
}

#[test]
fn ffi_invalid_json_error() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", "{broken"))?;
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "invalid_json");
    Ok(())
}

#[test]
fn ffi_empty_mode_string_error() -> anyhow::Result<()> {
    let v = envelope(&run_json("", "{}"))?;
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"], "unknown_mode");
    Ok(())
}

#[test]
fn ffi_invalid_type_for_top_field() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":["."],"top":"abc"}"#))?;
    assert_eq!(v["ok"], false);
    assert!(v["error"]["message"].as_str().unwrap().contains("top"));
    Ok(())
}

#[test]
fn ffi_invalid_type_for_files_field() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":["."],"files":"yes"}"#))?;
    assert_eq!(v["ok"], false);
    assert!(v["error"]["message"].as_str().unwrap().contains("files"));
    Ok(())
}

#[test]
fn ffi_invalid_children_value() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":["."],"children":"bad"}"#))?;
    assert_eq!(v["ok"], false);
    assert!(v["error"]["message"].as_str().unwrap().contains("children"));
    Ok(())
}

#[test]
fn ffi_paths_wrong_type_error() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":"not_an_array"}"#))?;
    assert_eq!(v["ok"], false);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 9. Deterministic output
// ═══════════════════════════════════════════════════════════════════

#[test]
fn lang_workflow_deterministic_rows() -> anyhow::Result<()> {
    let settings = LangSettings::default();
    let r1 = tokmd_core::lang_workflow(&scan_cwd(), &settings)?;
    let r2 = tokmd_core::lang_workflow(&scan_cwd(), &settings)?;
    // Row order and content should be identical
    assert_eq!(r1.report.rows.len(), r2.report.rows.len());
    for (a, b) in r1.report.rows.iter().zip(r2.report.rows.iter()) {
        assert_eq!(a.lang, b.lang);
        assert_eq!(a.code, b.code);
    }
    Ok(())
}

#[test]
fn module_workflow_deterministic_rows() -> anyhow::Result<()> {
    let settings = ModuleSettings::default();
    let r1 = tokmd_core::module_workflow(&scan_cwd(), &settings)?;
    let r2 = tokmd_core::module_workflow(&scan_cwd(), &settings)?;
    assert_eq!(r1.report.rows.len(), r2.report.rows.len());
    for (a, b) in r1.report.rows.iter().zip(r2.report.rows.iter()) {
        assert_eq!(a.module, b.module);
        assert_eq!(a.code, b.code);
    }
    Ok(())
}

#[test]
fn export_workflow_deterministic_rows() -> anyhow::Result<()> {
    let settings = ExportSettings::default();
    let r1 = tokmd_core::export_workflow(&scan_cwd(), &settings)?;
    let r2 = tokmd_core::export_workflow(&scan_cwd(), &settings)?;
    assert_eq!(r1.data.rows.len(), r2.data.rows.len());
    for (a, b) in r1.data.rows.iter().zip(r2.data.rows.iter()) {
        assert_eq!(a.path, b.path);
        assert_eq!(a.code, b.code);
    }
    Ok(())
}

#[test]
fn ffi_lang_deterministic_json() -> anyhow::Result<()> {
    let j1 = run_json("lang", r#"{"paths":["."],"top":5}"#);
    let j2 = run_json("lang", r#"{"paths":["."],"top":5}"#);
    let v1: Value = serde_json::from_str(&j1)?;
    let v2: Value = serde_json::from_str(&j2)?;
    // Compare rows (timestamps will differ); report is flattened so rows are at data.rows
    assert_eq!(v1["data"]["rows"], v2["data"]["rows"]);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 10. Error type tests
// ═══════════════════════════════════════════════════════════════════

#[test]
fn tokmd_error_display_contains_code() {
    let err = TokmdError::new(ErrorCode::ScanError, "something broke");
    assert!(err.to_string().contains("scan_error"));
    assert!(err.to_string().contains("something broke"));
}

#[test]
fn tokmd_error_to_json_roundtrip() -> anyhow::Result<()> {
    let err = TokmdError::path_not_found("/tmp/nope");
    let json = err.to_json();
    let parsed: TokmdError = serde_json::from_str(&json)?;
    assert_eq!(parsed.code, ErrorCode::PathNotFound);
    Ok(())
}

#[test]
fn tokmd_error_with_details_serializes() -> anyhow::Result<()> {
    let err = TokmdError::with_details(ErrorCode::IoError, "read failed", "file locked");
    let json = err.to_json();
    let v: Value = serde_json::from_str(&json)?;
    assert_eq!(v["details"], "file locked");
    Ok(())
}

#[test]
fn tokmd_error_with_suggestions_serializes() -> anyhow::Result<()> {
    let err = TokmdError::with_suggestions(
        ErrorCode::PathNotFound,
        "missing",
        vec!["check path".to_string()],
    );
    let json = err.to_json();
    let v: Value = serde_json::from_str(&json)?;
    assert!(v["suggestions"].is_array());
    Ok(())
}

#[test]
fn response_envelope_success_shape() {
    let data = serde_json::json!({"key": "value"});
    let env = ResponseEnvelope::success(data.clone());
    assert!(env.ok);
    assert_eq!(env.data, Some(data));
    assert!(env.error.is_none());
}

#[test]
fn response_envelope_error_shape() {
    let err = TokmdError::unknown_mode("bad");
    let env = ResponseEnvelope::error(&err);
    assert!(!env.ok);
    assert!(env.data.is_none());
    assert_eq!(env.error.as_ref().unwrap().code, "unknown_mode");
}

#[test]
fn response_envelope_to_json_valid() -> anyhow::Result<()> {
    let env = ResponseEnvelope::success(serde_json::json!(42));
    let json = env.to_json();
    let v: Value = serde_json::from_str(&json)?;
    assert_eq!(v["ok"], true);
    assert_eq!(v["data"], 42);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 11. BDD-style scenarios
// ═══════════════════════════════════════════════════════════════════

#[test]
fn given_scan_settings_when_lang_then_receipt_has_correct_mode() -> anyhow::Result<()> {
    // Given
    let scan = ScanSettings::for_paths(vec![".".to_string()]);
    let lang = LangSettings::default();
    // When
    let receipt = tokmd_core::lang_workflow(&scan, &lang)?;
    // Then
    assert_eq!(receipt.mode, "lang");
    Ok(())
}

#[test]
fn given_scan_settings_when_module_then_receipt_has_correct_mode() -> anyhow::Result<()> {
    // Given
    let scan = ScanSettings::for_paths(vec![".".to_string()]);
    let module = ModuleSettings::default();
    // When
    let receipt = tokmd_core::module_workflow(&scan, &module)?;
    // Then
    assert_eq!(receipt.mode, "module");
    Ok(())
}

#[test]
fn given_scan_settings_when_export_then_receipt_has_correct_mode() -> anyhow::Result<()> {
    // Given
    let scan = ScanSettings::for_paths(vec![".".to_string()]);
    let export = ExportSettings::default();
    // When
    let receipt = tokmd_core::export_workflow(&scan, &export)?;
    // Then
    assert_eq!(receipt.mode, "export");
    Ok(())
}

#[test]
fn given_top_n_when_lang_then_args_meta_matches() -> anyhow::Result<()> {
    // Given
    let lang = LangSettings {
        top: 7,
        files: true,
        ..LangSettings::default()
    };
    // When
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &lang)?;
    // Then
    assert_eq!(receipt.args.top, 7);
    assert!(receipt.args.with_files);
    Ok(())
}

#[test]
fn given_ffi_json_when_version_then_envelope_ok() -> anyhow::Result<()> {
    // Given
    let args = "{}";
    // When
    let result = run_json("version", args);
    let v = envelope(&result)?;
    // Then
    assert_eq!(v["ok"], true);
    assert!(v["data"]["version"].is_string());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 12. Edge cases — nonexistent paths
// ═══════════════════════════════════════════════════════════════════

#[test]
fn ffi_nonexistent_path_still_returns_valid_json() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":["/nonexistent/w64/path"]}"#))?;
    // Should be valid JSON regardless (may be ok with empty rows or error)
    assert!(v["ok"].is_boolean());
    Ok(())
}

#[test]
fn ffi_module_nonexistent_path_returns_json() -> anyhow::Result<()> {
    let v = envelope(&run_json("module", r#"{"paths":["/w64/nowhere"]}"#))?;
    assert!(v["ok"].is_boolean());
    Ok(())
}

#[test]
fn ffi_export_nonexistent_path_returns_json() -> anyhow::Result<()> {
    let v = envelope(&run_json("export", r#"{"paths":["/w64/gone"]}"#))?;
    assert!(v["ok"].is_boolean());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 13. Multiple path inputs
// ═══════════════════════════════════════════════════════════════════

#[test]
fn ffi_lang_multiple_paths() -> anyhow::Result<()> {
    let v = envelope(&run_json("lang", r#"{"paths":[".", "."]}"#))?;
    assert_eq!(v["ok"], true);
    Ok(())
}

#[test]
fn lang_workflow_multiple_paths() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec![".".to_string(), ".".to_string()]);
    let receipt = tokmd_core::lang_workflow(&scan, &LangSettings::default())?;
    assert!(!receipt.report.rows.is_empty());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 14. Settings defaults
// ═══════════════════════════════════════════════════════════════════

#[test]
fn scan_settings_current_dir_path() {
    let s = ScanSettings::current_dir();
    assert_eq!(s.paths, [".".to_string()]);
}

#[test]
fn lang_settings_default_values() {
    let s = LangSettings::default();
    assert_eq!(s.top, 0);
    assert!(!s.files);
    assert!(s.redact.is_none());
}

#[test]
fn module_settings_default_values() {
    let s = ModuleSettings::default();
    assert_eq!(s.top, 0);
    assert_eq!(s.module_depth, 2);
    assert!(s.module_roots.contains(&"crates".to_string()));
    assert!(s.module_roots.contains(&"packages".to_string()));
}

#[test]
fn export_settings_default_values() {
    let s = ExportSettings::default();
    assert_eq!(s.min_code, 0);
    assert_eq!(s.max_rows, 0);
    assert_eq!(s.module_depth, 2);
    assert!(s.meta);
    assert!(s.strip_prefix.is_none());
}

#[test]
fn diff_settings_default_values() {
    let s = DiffSettings::default();
    assert!(s.from.is_empty());
    assert!(s.to.is_empty());
}

// ═══════════════════════════════════════════════════════════════════
// 15. Receipt serialization
// ═══════════════════════════════════════════════════════════════════

#[test]
fn lang_receipt_serializes_to_json() -> anyhow::Result<()> {
    let receipt = tokmd_core::lang_workflow(&scan_cwd(), &LangSettings::default())?;
    let json = serde_json::to_string(&receipt).context("serialize")?;
    let v: Value = serde_json::from_str(&json)?;
    assert_eq!(v["mode"], "lang");
    assert!(v["schema_version"].is_number());
    Ok(())
}

#[test]
fn module_receipt_serializes_to_json() -> anyhow::Result<()> {
    let receipt = tokmd_core::module_workflow(&scan_cwd(), &ModuleSettings::default())?;
    let json = serde_json::to_string(&receipt).context("serialize")?;
    let v: Value = serde_json::from_str(&json)?;
    assert_eq!(v["mode"], "module");
    Ok(())
}

#[test]
fn export_receipt_serializes_to_json() -> anyhow::Result<()> {
    let receipt = tokmd_core::export_workflow(&scan_cwd(), &ExportSettings::default())?;
    let json = serde_json::to_string(&receipt).context("serialize")?;
    let v: Value = serde_json::from_str(&json)?;
    assert_eq!(v["mode"], "export");
    Ok(())
}
