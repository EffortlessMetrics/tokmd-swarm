//! Error boundary tests for tokmd-core.
//!
//! Tests FFI run_json with invalid modes, malformed JSON, empty args,
//! non-existent paths, and workflow error propagation.

use anyhow::Context as _;
use serde_json::Value;
use tokmd_core::ffi::run_json;

// ── Helper ───────────────────────────────────────────────────────────

fn parse_envelope(result: &str) -> anyhow::Result<Value> {
    serde_json::from_str(result).context("run_json must always return valid JSON")
}

fn assert_err(result: &str) -> anyhow::Result<Value> {
    let parsed = parse_envelope(result)?;
    assert_eq!(parsed["ok"], false, "expected ok:false, got: {result}");
    assert!(parsed.get("error").is_some(), "must have error field");
    Ok(parsed)
}

fn assert_ok(result: &str) -> anyhow::Result<Value> {
    let parsed = parse_envelope(result)?;
    assert_eq!(parsed["ok"], true, "expected ok:true, got: {result}");
    Ok(parsed)
}

// ── Empty mode string ────────────────────────────────────────────────

#[test]
fn ffi_empty_mode_string_returns_unknown_mode() -> anyhow::Result<()> {
    let result = run_json("", "{}");
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "unknown_mode");
    Ok(())
}

// ── Invalid JSON args ────────────────────────────────────────────────

#[test]
fn ffi_invalid_json_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", "this is not json");
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "invalid_json");
    Ok(())
}

#[test]
fn ffi_truncated_json_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["."#);
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "invalid_json");
    Ok(())
}

#[test]
fn ffi_json_array_instead_of_object() -> anyhow::Result<()> {
    // run_json expects a JSON object for args
    let result = run_json("lang", "[1, 2, 3]");
    // Should either work with defaults or return an error
    let parsed = parse_envelope(&result)?;
    // A JSON array is valid JSON but not what's expected
    assert!(parsed.get("ok").is_some());
    Ok(())
}

// ── Valid mode, empty args ───────────────────────────────────────────

#[test]
fn ffi_lang_with_empty_object_scans_current_dir() -> anyhow::Result<()> {
    // Empty args defaults to scanning "."
    let result = run_json("lang", "{}");
    let parsed = assert_ok(&result)?;
    assert!(parsed["data"]["mode"] == "lang");
    Ok(())
}

#[test]
fn ffi_module_with_empty_object_scans_current_dir() -> anyhow::Result<()> {
    let result = run_json("module", "{}");
    let parsed = assert_ok(&result)?;
    assert!(parsed["data"]["mode"] == "module");
    Ok(())
}

#[test]
fn ffi_export_with_empty_object_scans_current_dir() -> anyhow::Result<()> {
    let result = run_json("export", "{}");
    let parsed = assert_ok(&result)?;
    assert!(parsed["data"]["mode"] == "export");
    Ok(())
}

// ── Unknown mode ─────────────────────────────────────────────────────

#[test]
fn ffi_unknown_mode_returns_error() -> anyhow::Result<()> {
    let result = run_json("nonexistent_mode", "{}");
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "unknown_mode");
    assert!(
        parsed["error"]["message"]
            .as_str()
            .unwrap()
            .contains("nonexistent_mode")
    );
    Ok(())
}

#[test]
fn ffi_mode_with_wrong_case_returns_error() -> anyhow::Result<()> {
    let result = run_json("LANG", "{}");
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "unknown_mode");
    Ok(())
}

// ── Non-existent path ────────────────────────────────────────────────

#[test]
fn ffi_lang_nonexistent_path_returns_error() -> anyhow::Result<()> {
    let result = run_json(
        "lang",
        r#"{"paths": ["/tmp/tokmd-absolutely-nonexistent-path-xyz"]}"#,
    );
    let parsed = assert_err(&result)?;
    let code = parsed
        .pointer("/error/code")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/code")?;
    assert_eq!(code, "path_not_found");
    assert!(
        parsed["error"]["message"]
            .as_str()
            .unwrap()
            .contains("tokmd-absolutely-nonexistent-path-xyz")
    );
    Ok(())
}

// ── Invalid field types in args ──────────────────────────────────────

#[test]
fn ffi_lang_top_as_string_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"top": "ten"}"#);
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "invalid_settings");
    Ok(())
}

#[test]
fn ffi_lang_files_as_string_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"files": "yes"}"#);
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "invalid_settings");
    Ok(())
}

#[test]
fn ffi_lang_top_as_negative_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"top": -5}"#);
    let parsed = assert_err(&result)?;
    assert_eq!(parsed["error"]["code"], "invalid_settings");
    Ok(())
}

// ── Version mode always succeeds ─────────────────────────────────────

#[test]
fn ffi_version_mode_returns_version() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let parsed = assert_ok(&result)?;
    assert!(parsed["data"]["version"].is_string());
    assert!(parsed["data"]["schema_version"].is_number());
    Ok(())
}

#[test]
fn ffi_version_mode_ignores_extra_args() -> anyhow::Result<()> {
    let result = run_json("version", r#"{"garbage": true}"#);
    let parsed = assert_ok(&result)?;
    assert!(parsed["data"]["version"].is_string());
    Ok(())
}

// ── Response envelope invariants ─────────────────────────────────────

#[test]
fn ffi_success_never_has_error_field() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let parsed = parse_envelope(&result)?;
    assert_eq!(parsed["ok"], true);
    // error should be null/absent
    assert!(
        parsed.get("error").is_none() || parsed["error"].is_null(),
        "success should not have error"
    );
    Ok(())
}

#[test]
fn ffi_error_never_has_data_field() -> anyhow::Result<()> {
    let result = run_json("bad_mode", "{}");
    let parsed = parse_envelope(&result)?;
    assert_eq!(parsed["ok"], false);
    // data should be null/absent
    assert!(
        parsed.get("data").is_none() || parsed["data"].is_null(),
        "error should not have data"
    );
    Ok(())
}
