//! FFI contract tests for `run_json` entrypoint.
//!
//! Verifies that the JSON API returns valid envelopes, correct error
//! shapes, and expected data for each mode.

use anyhow::Context as _;
use tokmd_core::ffi::run_json;

// ============================================================================
// Helpers
// ============================================================================

fn parse_envelope(result: &str) -> anyhow::Result<serde_json::Value> {
    serde_json::from_str(result).context("run_json must return valid JSON")
}

fn assert_ok(result: &str) -> anyhow::Result<serde_json::Value> {
    let v = parse_envelope(result)?;
    assert_eq!(v["ok"], true, "expected ok:true — got: {result}");
    Ok(v)
}

fn assert_err(result: &str) -> anyhow::Result<serde_json::Value> {
    let v = parse_envelope(result)?;
    assert_eq!(v["ok"], false, "expected ok:false — got: {result}");
    assert!(v.get("error").is_some(), "error envelope must have 'error'");
    Ok(v)
}

// ============================================================================
// run_json – version mode
// ============================================================================

#[test]
fn version_returns_ok_envelope() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let v = assert_ok(&result)?;
    assert!(v["data"].is_object());
    Ok(())
}

#[test]
fn version_contains_version_string() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let v = assert_ok(&result)?;
    let ver = v
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("version should be a string")?;
    assert!(ver.contains('.'), "version should look like semver: {ver}");
    Ok(())
}

#[test]
fn version_contains_schema_version() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let v = assert_ok(&result)?;
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("schema_version should be u64")?;
    assert_eq!(sv as u32, tokmd_types::SCHEMA_VERSION);
    Ok(())
}

// ============================================================================
// run_json – lang mode
// ============================================================================

#[test]
fn lang_mode_returns_ok_with_receipt() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"]}"#);
    let v = assert_ok(&result)?;
    assert_eq!(v["data"]["mode"], "lang");
    // LangReport is #[serde(flatten)]'d into LangReceipt, so rows is at top level
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

#[test]
fn lang_mode_receipt_is_parseable_json() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"paths": ["src"]}"#);
    let v = assert_ok(&result)?;
    let data = v.get("data").context("missing data")?;

    // Must have the standard receipt fields.
    assert!(data["schema_version"].is_number());
    assert!(data["generated_at_ms"].is_number());
    assert!(data["tool"].is_object());
    Ok(())
}

// ============================================================================
// run_json – module mode
// ============================================================================

#[test]
fn module_mode_returns_ok_with_receipt() -> anyhow::Result<()> {
    let result = run_json("module", r#"{"paths": ["src"]}"#);
    let v = assert_ok(&result)?;
    assert_eq!(v["data"]["mode"], "module");
    // ModuleReport is #[serde(flatten)]'d into ModuleReceipt, so rows is at top level
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

// ============================================================================
// run_json – export mode
// ============================================================================

#[test]
fn export_mode_returns_ok_with_receipt() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"paths": ["src"]}"#);
    let v = assert_ok(&result)?;
    assert_eq!(v["data"]["mode"], "export");
    // ExportData is #[serde(flatten)]'d into ExportReceipt, so rows is at top level
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

// ============================================================================
// run_json – error envelope format
// ============================================================================

#[test]
fn unknown_mode_returns_error() -> anyhow::Result<()> {
    let result = run_json("bogus_mode", "{}");
    let v = assert_err(&result)?;
    assert_eq!(v["error"]["code"], "unknown_mode");
    Ok(())
}

#[test]
fn invalid_json_returns_error() -> anyhow::Result<()> {
    let result = run_json("lang", "not valid json!!!");
    let v = assert_err(&result)?;
    assert_eq!(v["error"]["code"], "invalid_json");
    Ok(())
}

#[test]
fn invalid_field_type_returns_error() -> anyhow::Result<()> {
    // "top" must be a number, not a string.
    let result = run_json("lang", r#"{"paths": ["src"], "top": "wrong"}"#);
    let v = assert_err(&result)?;
    assert_eq!(v["error"]["code"], "invalid_settings");
    Ok(())
}

#[test]
fn error_envelope_has_message() -> anyhow::Result<()> {
    let result = run_json("bogus_mode", "{}");
    let v = assert_err(&result)?;
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("error should have message")?;
    assert!(!msg.is_empty(), "error message must not be empty");
    Ok(())
}

// ============================================================================
// JSON output validity
// ============================================================================

#[test]
fn all_modes_return_valid_json() -> anyhow::Result<()> {
    let cases = [
        ("version", "{}"),
        ("lang", r#"{"paths": ["src"]}"#),
        ("module", r#"{"paths": ["src"]}"#),
        ("export", r#"{"paths": ["src"]}"#),
    ];

    for (mode, args) in &cases {
        let result = run_json(mode, args);
        let _: serde_json::Value = serde_json::from_str(&result)
            .with_context(|| format!("mode '{mode}' returned invalid JSON"))?;
    }
    Ok(())
}

#[test]
fn success_envelope_never_has_error_field() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let v = assert_ok(&result)?;
    assert!(
        v.get("error").is_none(),
        "success envelope must not have 'error'"
    );
    Ok(())
}

#[test]
fn error_envelope_never_has_data_field() -> anyhow::Result<()> {
    let result = run_json("bogus_mode", "{}");
    let v = assert_err(&result)?;
    assert!(
        v.get("data").is_none(),
        "error envelope must not have 'data'"
    );
    Ok(())
}
