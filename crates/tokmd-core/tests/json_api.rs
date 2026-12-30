//! Integration tests for the JSON API (FFI entrypoint).
//!
//! The FFI layer uses a consistent response envelope:
//! - Success: `{"ok": true, "data": {...receipt...}}`
//! - Error: `{"ok": false, "error": {"code": "...", "message": "..."}}`

use anyhow::Context as _;
use tokmd_core::ffi::{run_json, schema_version, version};

// ============================================================================
// Helper
// ============================================================================

/// Parse a run_json result and assert it is valid JSON with the expected `ok` value.
fn parse_envelope(result: &str) -> anyhow::Result<serde_json::Value> {
    let parsed: serde_json::Value =
        serde_json::from_str(result).context("run_json must always return valid JSON")?;
    assert!(
        parsed.get("ok").is_some(),
        "envelope must have 'ok' field: {result}"
    );
    Ok(parsed)
}

fn assert_ok(result: &str) -> anyhow::Result<serde_json::Value> {
    let parsed = parse_envelope(result)?;
    assert_eq!(parsed["ok"], true, "expected ok:true, got: {result}");
    Ok(parsed)
}

fn assert_err(result: &str) -> anyhow::Result<serde_json::Value> {
    let parsed = parse_envelope(result)?;
    assert_eq!(parsed["ok"], false, "expected ok:false, got: {result}");
    assert!(
        parsed.get("error").is_some(),
        "error envelope must have 'error' field"
    );
    Ok(parsed)
}

// ============================================================================
// Version mode
// ============================================================================

#[test]
fn run_json_version_mode() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let parsed = assert_ok(&result)?;

    let data = parsed.get("data").context("should have data field")?;
    assert!(data.get("version").is_some());
    assert!(data.get("schema_version").is_some());
    Ok(())
}

#[test]
fn version_data_contains_semver() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let parsed = assert_ok(&result)?;

    let ver = parsed
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("version should be a string")?;
    let parts: Vec<&str> = ver.split('.').collect();
    assert!(parts.len() >= 2, "version should be semver-like: {ver}");
    Ok(())
}

#[test]
fn version_schema_version_is_positive() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let parsed = assert_ok(&result)?;

    let sv = parsed
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("schema_version should be a number")?;
    assert!(sv > 0, "schema_version should be > 0");
    Ok(())
}

#[test]
fn version_ignores_extra_args() -> anyhow::Result<()> {
    // Extra keys in args should be silently ignored
    let result = run_json("version", r#"{"extra_key": 42, "another": true}"#);
    assert_ok(&result)?;
    Ok(())
}

// ============================================================================
// Lang mode
// ============================================================================

#[test]
fn run_json_lang_mode() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    let data = parsed.get("data").context("missing data")?;
    assert_eq!(data["mode"].as_str(), Some("lang"));
    assert!(data.get("schema_version").is_some());
    assert!(data.get("rows").is_some());
    Ok(())
}

#[test]
fn lang_mode_receipt_has_tool_info() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    let tool = parsed.pointer("/data/tool").context("missing data/tool")?;
    assert!(tool.get("name").is_some(), "receipt should have tool.name");
    assert!(
        tool.get("version").is_some(),
        "receipt should have tool.version"
    );
    Ok(())
}

#[test]
fn lang_mode_generated_at_ms_is_recent() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    let ts = parsed
        .pointer("/data/generated_at_ms")
        .and_then(serde_json::Value::as_u64)
        .context("generated_at_ms should be a number")?;
    // Should be a reasonable Unix timestamp in ms (after 2020-01-01)
    assert!(ts > 1_577_836_800_000, "timestamp looks too small: {ts}");
    Ok(())
}

#[test]
fn lang_mode_finds_rust() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    let rows = parsed
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows should be an array")?;
    let has_rust = rows
        .iter()
        .any(|r| r.get("lang").and_then(serde_json::Value::as_str) == Some("Rust"));
    assert!(has_rust, "should find Rust in this crate's src/");
    Ok(())
}

#[test]
fn lang_mode_with_top_limits_rows() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"], "top": 1}"#);
    let parsed = assert_ok(&result)?;

    let rows = parsed
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows should be an array")?;
    // top=1 means at most 1 real row + optional "Other"
    assert!(
        rows.len() <= 2,
        "top=1 should yield at most 2 rows, got {}",
        rows.len()
    );
    Ok(())
}

#[test]
fn lang_mode_with_files_flag() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"], "files": true}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["with_files"].as_bool(), Some(true));
    Ok(())
}

#[test]
fn lang_mode_default_paths_uses_dot() -> anyhow::Result<()> {
    // Omitting "paths" should default to ["."]
    let result = run_json("lang", "{}");
    let parsed = assert_ok(&result)?;

    let scan = parsed.pointer("/data/scan").context("missing data/scan")?;
    // scan.paths should contain "."
    let paths = scan
        .get("paths")
        .and_then(serde_json::Value::as_array)
        .context("scan.paths should be an array")?;
    assert!(paths.iter().any(|p| p.as_str() == Some(".")));
    Ok(())
}

#[test]
fn lang_mode_with_children_collapse() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"], "children": "collapse"}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["children"].as_str(), Some("collapse"));
    Ok(())
}

#[test]
fn lang_mode_with_children_separate() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"], "children": "separate"}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["children"].as_str(), Some("separate"));
    Ok(())
}

#[test]
fn lang_mode_status_is_complete() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    // status field should indicate completion
    let status = parsed
        .pointer("/data/status")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    assert!(
        status.to_lowercase().contains("complete"),
        "status should be complete, got: {status}"
    );
    Ok(())
}

// ============================================================================
// Module mode
// ============================================================================

#[test]
fn run_json_module_mode() -> anyhow::Result<()> {
    let result = run_json("module", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    assert_eq!(parsed["data"]["mode"].as_str(), Some("module"));
    Ok(())
}

#[test]
fn module_mode_with_custom_depth() -> anyhow::Result<()> {
    let result = run_json("module", r#"{"paths": ["src"], "module_depth": 1}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["module_depth"].as_u64(), Some(1));
    Ok(())
}

#[test]
fn module_mode_with_custom_roots() -> anyhow::Result<()> {
    let result = run_json(
        "module",
        r#"{"paths": ["src"], "module_roots": ["src", "tests"]}"#,
    );
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    let roots = args
        .get("module_roots")
        .and_then(serde_json::Value::as_array)
        .context("module_roots should be an array")?;
    assert!(roots.iter().any(|r| r.as_str() == Some("src")));
    assert!(roots.iter().any(|r| r.as_str() == Some("tests")));
    Ok(())
}

#[test]
fn module_mode_with_top_setting() -> anyhow::Result<()> {
    let result = run_json("module", r#"{"paths": ["src"], "top": 1}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["top"].as_u64(), Some(1));
    Ok(())
}

// ============================================================================
// Export mode
// ============================================================================

#[test]
fn export_mode_success() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    assert_eq!(parsed["data"]["mode"].as_str(), Some("export"));
    // ExportData is flattened, so rows is at data.rows
    assert!(
        parsed["data"]["rows"].is_array(),
        "export should have data.rows"
    );
    Ok(())
}

#[test]
fn export_mode_has_file_rows() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"]}"#);
    let parsed = assert_ok(&result)?;

    let rows = parsed
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows should be an array")?;
    assert!(!rows.is_empty(), "export should find files");

    // Each row should have path and lang
    let first = rows.first().context("expected at least one row")?;
    assert!(first.get("path").is_some(), "row should have path");
    assert!(first.get("lang").is_some(), "row should have lang");
    Ok(())
}

#[test]
fn export_mode_with_min_code_filter() -> anyhow::Result<()> {
    let result_all = run_json("export", r#"{"paths": ["src"], "min_code": 0}"#);
    let parsed_all = assert_ok(&result_all)?;
    let rows_all = parsed_all
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows should be an array")?
        .len();

    let result_filtered = run_json("export", r#"{"paths": ["src"], "min_code": 9999}"#);
    let parsed_filtered = assert_ok(&result_filtered)?;
    let rows_filtered = parsed_filtered
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows should be an array")?
        .len();

    assert!(
        rows_filtered <= rows_all,
        "min_code filter should reduce or equal row count"
    );
    Ok(())
}

#[test]
fn export_mode_with_max_rows_limit() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"], "max_rows": 1}"#);
    let parsed = assert_ok(&result)?;

    let rows = parsed
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows should be an array")?;
    assert!(
        rows.len() <= 1,
        "max_rows=1 should limit to at most 1 row, got {}",
        rows.len()
    );
    Ok(())
}

#[test]
fn export_mode_with_redact_paths() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"], "redact": "paths"}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["redact"].as_str(), Some("paths"));
    Ok(())
}

#[test]
fn export_mode_with_format_json() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"], "format": "json"}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["format"].as_str(), Some("json"));
    Ok(())
}

#[test]
fn export_mode_with_format_csv() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"], "format": "csv"}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["format"].as_str(), Some("csv"));
    Ok(())
}

#[test]
fn export_mode_with_format_jsonl() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"], "format": "jsonl"}"#);
    assert_ok(&result)?;
    Ok(())
}

// ============================================================================
// Diff mode
// ============================================================================

#[test]
fn diff_mode_missing_from_returns_error() -> anyhow::Result<()> {
    let result = run_json("diff", r#"{"to": "."}"#);
    let parsed = assert_err(&result)?;

    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("from")
    );
    Ok(())
}

#[test]
fn diff_mode_missing_to_returns_error() -> anyhow::Result<()> {
    let result = run_json("diff", r#"{"from": "."}"#);
    let parsed = assert_err(&result)?;

    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("to")
    );
    Ok(())
}

#[test]
fn diff_mode_both_missing_returns_error() -> anyhow::Result<()> {
    let result = run_json("diff", "{}");
    let parsed = assert_err(&result)?;

    // Should fail on the first missing field ("from")
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("from")
    );
    Ok(())
}

#[test]
fn diff_mode_non_string_from_returns_error() -> anyhow::Result<()> {
    let result = run_json("diff", r#"{"from": 123, "to": "."}"#);
    let parsed = assert_err(&result)?;

    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("from")
    );
    Ok(())
}

#[test]
fn diff_mode_non_string_to_returns_error() -> anyhow::Result<()> {
    let result = run_json("diff", r#"{"from": ".", "to": false}"#);
    let parsed = assert_err(&result)?;

    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("to")
    );
    Ok(())
}

#[test]
fn diff_mode_with_directory_paths() -> anyhow::Result<()> {
    // Diff between two scans of the same directory should succeed
    let result = run_json("diff", r#"{"from": "src", "to": "src"}"#);
    let parsed = assert_ok(&result)?;

    // A self-diff should have zero or near-zero deltas
    assert!(parsed["data"].is_object());
    Ok(())
}

// ============================================================================
// Analyze mode (feature-gated)
// ============================================================================

#[test]
#[cfg(not(feature = "analysis"))]
fn analyze_without_feature_returns_not_implemented() -> anyhow::Result<()> {
    let result = run_json("analyze", "{}");
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("not_implemented"));
    Ok(())
}

#[test]
#[cfg(not(feature = "cockpit"))]
fn cockpit_without_feature_returns_not_implemented() -> anyhow::Result<()> {
    let result = run_json("cockpit", "{}");
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("not_implemented"));
    Ok(())
}

// ============================================================================
// Unknown / error modes
// ============================================================================

#[test]
fn run_json_unknown_mode_returns_error() -> anyhow::Result<()> {
    let result = run_json("unknown_mode", "{}");
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("unknown_mode"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("unknown_mode")
    );
    Ok(())
}

#[test]
fn run_json_empty_mode_returns_error() -> anyhow::Result<()> {
    let result = run_json("", "{}");
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

#[test]
fn run_json_mode_is_case_sensitive() -> anyhow::Result<()> {
    // "Lang" should not match "lang"
    let result = run_json("Lang", "{}");
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

#[test]
fn run_json_mode_with_whitespace() -> anyhow::Result<()> {
    let result = run_json(" lang ", "{}");
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

// ============================================================================
// Invalid JSON input
// ============================================================================

#[test]
fn run_json_invalid_json_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", "not valid json");
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

#[test]
fn run_json_empty_string_args_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", "");
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

#[test]
fn run_json_array_as_args_returns_error_or_processes() -> anyhow::Result<()> {
    // A JSON array is not a valid args object
    let result = run_json("lang", "[]");
    // Should either error or treat as empty object — either way, valid envelope
    let _parsed = parse_envelope(&result)?;
    Ok(())
}

#[test]
fn run_json_number_as_args_returns_error_or_processes() -> anyhow::Result<()> {
    let result = run_json("lang", "123");
    let _parsed = parse_envelope(&result)?;
    Ok(())
}

#[test]
fn run_json_null_as_args_returns_error_or_processes() -> anyhow::Result<()> {
    let result = run_json("lang", "null");
    let _parsed = parse_envelope(&result)?;
    Ok(())
}

// ============================================================================
// Invalid settings (type errors)
// ============================================================================

#[test]
fn run_json_invalid_children_mode_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"children": "invalid"}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("children")
    );
    Ok(())
}

#[test]
fn run_json_invalid_format_returns_error() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"format": "yaml"}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("format")
    );
    Ok(())
}

#[test]
fn run_json_top_as_string_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"top": "ten"}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("top")
    );
    Ok(())
}

#[test]
fn run_json_top_as_negative_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"top": -1}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    Ok(())
}

#[test]
fn run_json_hidden_as_string_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"hidden": "yes"}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("hidden")
    );
    Ok(())
}

#[test]
fn run_json_paths_as_string_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": "src"}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("paths")
    );
    Ok(())
}

#[test]
fn run_json_paths_with_non_string_element_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src", 42]}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    // Should include index in message
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("paths[1]")
    );
    Ok(())
}

#[test]
fn run_json_invalid_redact_returns_error() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"redact": "maybe"}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("redact")
    );
    Ok(())
}

#[test]
fn run_json_invalid_config_mode_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"config": "invalid"}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("config")
    );
    Ok(())
}

// ============================================================================
// Nested object parsing
// ============================================================================

#[test]
fn nested_scan_object_works() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"scan": {"paths": ["src"], "hidden": true}}"#);
    assert_ok(&result)?;
    Ok(())
}

#[test]
fn nested_lang_object_works() -> anyhow::Result<()> {
    let result = run_json(
        "lang",
        r#"{"paths": ["src"], "lang": {"top": 3, "files": true}}"#,
    );
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["top"].as_u64(), Some(3));
    assert_eq!(args["with_files"].as_bool(), Some(true));
    Ok(())
}

#[test]
fn nested_scan_invalid_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"scan": {"hidden": "yes"}}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    Ok(())
}

// ============================================================================
// Null value handling
// ============================================================================

#[test]
fn null_values_use_defaults() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"top": null, "files": null}"#);
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["top"].as_u64(), Some(0));
    assert_eq!(args["with_files"].as_bool(), Some(false));
    Ok(())
}

#[test]
fn null_paths_returns_invalid_settings() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": null, "top": null, "files": null}"#);
    let parsed = assert_err(&result)?;

    assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(
        parsed["error"]["message"]
            .as_str()
            .expect("error message should be a string")
            .contains("paths")
    );
    Ok(())
}

// ============================================================================
// Version / schema version helpers
// ============================================================================

#[test]
fn version_returns_cargo_version() {
    let v = version();
    assert!(!v.is_empty());
    assert!(v.contains('.'), "version should contain dots");
}

#[test]
fn schema_version_matches_types() {
    let sv = schema_version();
    assert_eq!(sv, tokmd_types::SCHEMA_VERSION);
}

#[test]
fn run_json_with_settings() -> anyhow::Result<()> {
    let result = run_json(
        "lang",
        r#"{
            "paths": ["src"],
            "top": 5,
            "files": true
        }"#,
    );
    let parsed = assert_ok(&result)?;

    let args = parsed.pointer("/data/args").context("missing data/args")?;
    assert_eq!(args["top"].as_u64(), Some(5));
    assert_eq!(args["with_files"].as_bool(), Some(true));
    Ok(())
}

// ============================================================================
// Envelope totality: run_json ALWAYS returns valid JSON with `ok` field
// ============================================================================

#[test]
fn run_json_always_returns_valid_json_for_known_edge_cases() -> anyhow::Result<()> {
    let cases: Vec<(&str, &str)> = vec![
        ("", ""),
        ("lang", ""),
        ("lang", "null"),
        ("lang", "[]"),
        ("lang", "123"),
        ("lang", r#"{"paths": null}"#),
        ("lang", r#"{"top": -1}"#),
        ("\0", "{}"),
        ("lang", r#"{"paths": [1, 2, 3]}"#),
        ("export", r#"{"format": "invalid"}"#),
        ("unknown_mode", "{}"),
        ("version", "{}"),
        ("version", ""),
        ("diff", "{}"),
        ("module", r#"{"module_depth": -5}"#),
        ("export", r#"{"max_rows": "all"}"#),
    ];

    for (mode, args) in &cases {
        let result = run_json(mode, args);
        let parsed: serde_json::Value = serde_json::from_str(&result).with_context(|| {
            format!("Invalid JSON for mode={mode:?} args={args:?}\nraw: {result}")
        })?;
        assert!(
            parsed.get("ok").is_some(),
            "Missing 'ok' for mode={mode:?} args={args:?}"
        );
    }
    Ok(())
}

// ============================================================================
// Envelope shape invariants
// ============================================================================

#[test]
fn success_envelope_has_data_no_error() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let parsed = assert_ok(&result)?;

    assert!(parsed.get("data").is_some());
    // In the envelope, error should be absent (not just null)
    assert!(
        parsed.get("error").is_none(),
        "success envelope should not have error key"
    );
    Ok(())
}

#[test]
fn error_envelope_has_error_no_data() -> anyhow::Result<()> {
    let result = run_json("unknown", "{}");
    let parsed = assert_err(&result)?;

    // data should be absent in error envelope
    assert!(
        parsed.get("data").is_none(),
        "error envelope should not have data key"
    );
    let err = parsed.get("error").context("missing error")?;
    assert!(err["code"].is_string(), "error.code should be string");
    assert!(err["message"].is_string(), "error.message should be string");
    Ok(())
}

// ============================================================================
// Property tests: run_json envelope contract
// ============================================================================

mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn run_json_always_returns_valid_json_for_any_mode(
            mode in "\\PC{0,30}"
        ) {
            let result = run_json(&mode, "{}");
            let parsed: Result<serde_json::Value, _> = serde_json::from_str(&result);
            prop_assert!(parsed.is_ok(), "Invalid JSON for mode={:?}: {}", mode, result);
            let val = parsed.expect("should parse as valid JSON");
            prop_assert!(val.get("ok").is_some(), "Missing 'ok' for mode={:?}", mode);
        }

        #[test]
        fn run_json_always_returns_valid_json_for_any_args(
            args in "\\PC{0,200}"
        ) {
            let result = run_json("lang", &args);
            let parsed: Result<serde_json::Value, _> = serde_json::from_str(&result);
            prop_assert!(parsed.is_ok(), "Invalid JSON for args={:?}: {}", args, result);
            let val = parsed.expect("should parse as valid JSON");
            prop_assert!(val.get("ok").is_some(), "Missing 'ok' for args={:?}", args);
        }

        #[test]
        fn unknown_modes_always_produce_error_envelope(
            mode in "[a-z]{1,20}"
        ) {
            // Skip known modes
            if matches!(mode.as_str(), "lang" | "module" | "export" | "analyze" | "diff" | "version" | "cockpit") {
                return Ok(());
            }
            let result = run_json(&mode, "{}");
            let parsed: serde_json::Value = serde_json::from_str(&result).expect("should parse as valid JSON");
            prop_assert_eq!(&parsed["ok"], &serde_json::Value::Bool(false));
            prop_assert_eq!(parsed["error"]["code"].as_str(), Some("unknown_mode"));
        }

        #[test]
        fn version_mode_ignores_arbitrary_json_args(
            args in r#"\{"[a-z]+": (true|false|null|42|"x")\}"#
        ) {
            let result = run_json("version", &args);
            let parsed: serde_json::Value = serde_json::from_str(&result).expect("should parse as valid JSON");
            prop_assert_eq!(&parsed["ok"], &serde_json::Value::Bool(true));
        }

        #[test]
        fn invalid_json_always_produces_invalid_json_error(
            garbage in "[^{}\\[\\]\"0-9ntf]{1,50}"
        ) {
            let result = run_json("lang", &garbage);
            let parsed: serde_json::Value = serde_json::from_str(&result).expect("should parse as valid JSON");
            prop_assert_eq!(&parsed["ok"], &serde_json::Value::Bool(false));
            prop_assert_eq!(parsed["error"]["code"].as_str(), Some("invalid_json"));
        }
    }
}
