//! Wave 43: Deep FFI entrypoint tests for `run_json`.
//!
//! Focuses on:
//! - Response envelope contract (ok/data/error fields)
//! - All modes: version, lang, module, export, diff
//! - Error handling: invalid JSON, unknown mode, bad settings
//! - Schema version propagation
//! - JSON validity invariant (every call returns parseable JSON)
//! - Idempotency of error envelopes
//! - Nested settings parsing through FFI boundary
//! - Mode-specific receipt field validation
//! - Edge-case inputs: empty strings, unicode, null fields

use anyhow::Context as _;
use serde_json::Value;
use tokmd_core::ffi::run_json;

// ═══════════════════════════════════════════════════════════════════
// Helpers
// ═══════════════════════════════════════════════════════════════════

fn parse(result: &str) -> anyhow::Result<Value> {
    serde_json::from_str(result)
        .with_context(|| format!("run_json must return valid JSON\nraw: {result}"))
}

fn ok(result: &str) -> anyhow::Result<Value> {
    let v = parse(result)?;
    assert_eq!(v["ok"], true, "expected ok=true: {result}");
    assert!(v.get("data").is_some(), "ok envelope must have 'data'");
    assert!(
        v.get("error").is_none(),
        "ok envelope must not have 'error'"
    );
    Ok(v)
}

fn err(result: &str) -> anyhow::Result<Value> {
    let v = parse(result)?;
    assert_eq!(v["ok"], false, "expected ok=false: {result}");
    assert!(v.get("error").is_some(), "error envelope must have 'error'");
    assert!(
        v.get("data").is_none(),
        "error envelope must not have 'data'"
    );
    Ok(v)
}

// ═══════════════════════════════════════════════════════════════════
// 1. Version mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_version_returns_ok() -> anyhow::Result<()> {
    ok(&run_json("version", "{}"))?;
    Ok(())
}

#[test]
fn w43_version_has_version_string() -> anyhow::Result<()> {
    let v = ok(&run_json("version", "{}"))?;
    let ver = v
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("version is string")?;
    assert!(!ver.is_empty());
    assert!(ver.contains('.'), "should be semver: {ver}");
    Ok(())
}

#[test]
fn w43_version_has_schema_version() -> anyhow::Result<()> {
    let v = ok(&run_json("version", "{}"))?;
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("schema_version")?;
    assert_eq!(sv, u64::from(tokmd_types::SCHEMA_VERSION));
    Ok(())
}

#[test]
fn w43_version_ignores_extra_fields() -> anyhow::Result<()> {
    let v = ok(&run_json("version", r#"{"extra": "stuff", "foo": 42}"#))?;
    assert!(v["data"]["version"].is_string());
    Ok(())
}

#[test]
fn w43_version_idempotent() {
    let r1 = run_json("version", "{}");
    let r2 = run_json("version", "{}");
    assert_eq!(r1, r2, "version should be byte-identical across calls");
}

// ═══════════════════════════════════════════════════════════════════
// 2. Lang mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_lang_default_args_returns_ok() -> anyhow::Result<()> {
    ok(&run_json("lang", "{}"))?;
    Ok(())
}

#[test]
fn w43_lang_receipt_has_mode_field() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", "{}"))?;
    assert_eq!(v["data"]["mode"].as_str(), Some("lang"));
    Ok(())
}

#[test]
fn w43_lang_receipt_has_schema_version() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", "{}"))?;
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;
    assert_eq!(sv, u64::from(tokmd_types::SCHEMA_VERSION));
    Ok(())
}

#[test]
fn w43_lang_receipt_has_generated_at_ms() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", "{}"))?;
    let ts = v
        .pointer("/data/generated_at_ms")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/generated_at_ms")?;
    // Should be after 2020-01-01
    assert!(ts > 1_577_836_800_000);
    Ok(())
}

#[test]
fn w43_lang_receipt_has_tool_info() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", "{}"))?;
    assert!(v["data"]["tool"]["name"].is_string());
    assert!(v["data"]["tool"]["version"].is_string());
    Ok(())
}

#[test]
fn w43_lang_receipt_has_rows_array() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", "{}"))?;
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

#[test]
fn w43_lang_receipt_has_scan_metadata() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", "{}"))?;
    assert!(v["data"]["scan"].is_object());
    Ok(())
}

#[test]
fn w43_lang_receipt_has_args_metadata() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", "{}"))?;
    assert!(v["data"]["args"].is_object());
    Ok(())
}

#[test]
fn w43_lang_with_top_parameter() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", r#"{"top": 1}"#))?;
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    // top=1 means at most 1 language row + optional "Other"
    assert!(rows.len() <= 2);
    Ok(())
}

#[test]
fn w43_lang_with_files_parameter() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", r#"{"files": true}"#))?;
    assert_eq!(v["data"]["args"]["with_files"], true);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 3. Module mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_module_default_args_returns_ok() -> anyhow::Result<()> {
    ok(&run_json("module", "{}"))?;
    Ok(())
}

#[test]
fn w43_module_receipt_has_mode() -> anyhow::Result<()> {
    let v = ok(&run_json("module", "{}"))?;
    assert_eq!(v["data"]["mode"].as_str(), Some("module"));
    Ok(())
}

#[test]
fn w43_module_receipt_has_schema_version() -> anyhow::Result<()> {
    let v = ok(&run_json("module", "{}"))?;
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;
    assert_eq!(sv, u64::from(tokmd_types::SCHEMA_VERSION));
    Ok(())
}

#[test]
fn w43_module_receipt_has_rows() -> anyhow::Result<()> {
    let v = ok(&run_json("module", "{}"))?;
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 4. Export mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_export_default_args_returns_ok() -> anyhow::Result<()> {
    ok(&run_json("export", "{}"))?;
    Ok(())
}

#[test]
fn w43_export_receipt_has_mode() -> anyhow::Result<()> {
    let v = ok(&run_json("export", "{}"))?;
    assert_eq!(v["data"]["mode"].as_str(), Some("export"));
    Ok(())
}

#[test]
fn w43_export_receipt_has_schema_version() -> anyhow::Result<()> {
    let v = ok(&run_json("export", "{}"))?;
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;
    assert_eq!(sv, u64::from(tokmd_types::SCHEMA_VERSION));
    Ok(())
}

#[test]
fn w43_export_receipt_has_rows() -> anyhow::Result<()> {
    let v = ok(&run_json("export", "{}"))?;
    assert!(v["data"]["rows"].is_array());
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(!rows.is_empty(), "should find files in cwd");
    Ok(())
}

#[test]
fn w43_export_rows_have_path_and_lang() -> anyhow::Result<()> {
    let v = ok(&run_json("export", "{}"))?;
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    for row in rows.iter().take(5) {
        assert!(row["path"].is_string(), "row must have path: {row}");
        assert!(row["lang"].is_string(), "row must have lang: {row}");
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 5. Invalid mode
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_invalid_mode_returns_error_envelope() -> anyhow::Result<()> {
    let v = err(&run_json("invalid_mode", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

#[test]
fn w43_invalid_mode_message_includes_mode_name() -> anyhow::Result<()> {
    let v = err(&run_json("foobar", "{}"))?;
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(
        msg.contains("foobar"),
        "error should mention the mode: {msg}"
    );
    Ok(())
}

#[test]
fn w43_empty_mode_is_unknown() -> anyhow::Result<()> {
    let v = err(&run_json("", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

#[test]
fn w43_case_sensitive_mode() -> anyhow::Result<()> {
    // "Lang" is not "lang"
    let v = err(&run_json("Lang", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

#[test]
fn w43_mode_with_spaces() -> anyhow::Result<()> {
    let v = err(&run_json(" lang ", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 6. Invalid JSON input
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_invalid_json_returns_error_envelope() -> anyhow::Result<()> {
    let v = err(&run_json("lang", "invalid json"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

#[test]
fn w43_empty_string_input_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", ""))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

#[test]
fn w43_truncated_json_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"paths": ["sr"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

#[test]
fn w43_json_array_is_parseable_but_may_succeed_or_fail() -> anyhow::Result<()> {
    // A JSON array parses fine but field extraction uses defaults
    let result = run_json("lang", "[]");
    let v = parse(&result)?;
    assert!(v["ok"].is_boolean());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 7. Envelope contract invariants
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_every_response_has_ok_boolean() -> anyhow::Result<()> {
    let cases = [
        ("version", "{}"),
        ("lang", "{}"),
        ("module", "{}"),
        ("export", "{}"),
        ("bogus", "{}"),
        ("lang", "bad"),
        ("diff", "{}"),
    ];
    for (mode, args) in &cases {
        let result = run_json(mode, args);
        let v = parse(&result)?;
        assert!(
            v["ok"].is_boolean(),
            "ok must be bool for mode={mode} args={args}"
        );
    }
    Ok(())
}

#[test]
fn w43_success_envelope_has_data_not_error() -> anyhow::Result<()> {
    let v = ok(&run_json("version", "{}"))?;
    assert!(v.get("data").is_some());
    assert!(v.get("error").is_none());
    Ok(())
}

#[test]
fn w43_error_envelope_has_error_not_data() -> anyhow::Result<()> {
    let v = err(&run_json("bogus", "{}"))?;
    assert!(v.get("error").is_some());
    assert!(v.get("data").is_none());
    Ok(())
}

#[test]
fn w43_error_envelope_has_code_and_message() -> anyhow::Result<()> {
    let v = err(&run_json("bogus", "{}"))?;
    let e = v.get("error").context("missing error")?;
    assert!(e["code"].is_string(), "error.code must be string");
    assert!(e["message"].is_string(), "error.message must be string");
    Ok(())
}

#[test]
fn w43_all_responses_are_valid_json() {
    let cases = [
        ("", ""),
        ("lang", ""),
        ("lang", "null"),
        ("lang", "42"),
        ("\0", "{}"),
        ("lang", r#"{"top": -1}"#),
        ("export", r#"{"format": "yaml"}"#),
        ("module", r#"{"module_depth": "deep"}"#),
        ("diff", r#"{"from":"a"}"#),
    ];
    for (mode, args) in &cases {
        let result = run_json(mode, args);
        let parsed: Result<Value, _> = serde_json::from_str(&result);
        assert!(
            parsed.is_ok(),
            "Invalid JSON for mode={mode:?} args={args:?}: {result}"
        );
    }
}

// ═══════════════════════════════════════════════════════════════════
// 8. Strict settings validation through FFI
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_lang_invalid_top_type_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"top": "ten"}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(v["error"]["message"].as_str().unwrap().contains("top"));
    Ok(())
}

#[test]
fn w43_lang_invalid_files_type_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"files": "yes"}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(v["error"]["message"].as_str().unwrap().contains("files"));
    Ok(())
}

#[test]
fn w43_lang_invalid_children_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"children": "merge"}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(v["error"]["message"].as_str().unwrap().contains("children"));
    Ok(())
}

#[test]
fn w43_export_invalid_format_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("export", r#"{"format": "xml"}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(v["error"]["message"].as_str().unwrap().contains("format"));
    Ok(())
}

#[test]
fn w43_export_invalid_redact_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("export", r#"{"redact": "partial"}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    assert!(v["error"]["message"].as_str().unwrap().contains("redact"));
    Ok(())
}

#[test]
fn w43_scan_invalid_hidden_type_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"hidden": 1}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    Ok(())
}

#[test]
fn w43_scan_invalid_paths_type_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"paths": "not-array"}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    Ok(())
}

#[test]
fn w43_scan_invalid_config_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"config": "invalid"}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 9. Nested scan object settings through FFI
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_nested_scan_object_works() -> anyhow::Result<()> {
    let v = ok(&run_json("lang", r#"{"scan": {"paths": ["."]}}"#))?;
    assert_eq!(v["data"]["mode"].as_str(), Some("lang"));
    Ok(())
}

#[test]
fn w43_nested_scan_invalid_field_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("lang", r#"{"scan": {"hidden": "nope"}}"#))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_settings"));
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 10. Diff mode errors
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_diff_missing_from_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("diff", r#"{"to": "."}"#))?;
    assert!(v["error"]["message"].as_str().unwrap().contains("from"));
    Ok(())
}

#[test]
fn w43_diff_missing_to_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("diff", r#"{"from": "."}"#))?;
    assert!(v["error"]["message"].as_str().unwrap().contains("to"));
    Ok(())
}

#[test]
fn w43_diff_missing_both_returns_error() -> anyhow::Result<()> {
    err(&run_json("diff", "{}"))?;
    Ok(())
}

#[test]
fn w43_diff_self_returns_zero_deltas() -> anyhow::Result<()> {
    let v = ok(&run_json("diff", r#"{"from": ".", "to": "."}"#))?;
    let rows = v
        .pointer("/data/diff_rows")
        .and_then(serde_json::Value::as_array)
        .context("self-diff must include a diff_rows array")?;
    assert_eq!(
        v.pointer("/data/totals/delta_code")
            .and_then(serde_json::Value::as_i64),
        Some(0)
    );
    for row in rows {
        assert_eq!(row["delta_code"].as_i64(), Some(0));
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 11. Unicode and special characters
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_unicode_in_mode_returns_error() -> anyhow::Result<()> {
    let v = err(&run_json("日本語", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("unknown_mode"));
    Ok(())
}

#[test]
fn w43_null_args_json_produces_valid_json() -> anyhow::Result<()> {
    let result = run_json("lang", "null");
    let v = parse(&result)?;
    assert!(v["ok"].is_boolean());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 12. Feature-gated modes
// ═══════════════════════════════════════════════════════════════════

#[test]
#[cfg(not(feature = "analysis"))]
fn w43_analyze_without_feature_returns_not_implemented() -> anyhow::Result<()> {
    let v = err(&run_json("analyze", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("not_implemented"));
    Ok(())
}

#[test]
#[cfg(not(feature = "cockpit"))]
fn w43_cockpit_without_feature_returns_not_implemented() -> anyhow::Result<()> {
    let v = err(&run_json("cockpit", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("not_implemented"));
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 13. Error code consistency
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w43_error_codes_are_snake_case() -> anyhow::Result<()> {
    let cases = [
        ("bogus", "{}"),
        ("lang", "bad json"),
        ("lang", r#"{"top": "x"}"#),
        ("export", r#"{"format": "yaml"}"#),
    ];
    for (mode, args) in &cases {
        let v = err(&run_json(mode, args))?;
        let code = v
            .pointer("/error/code")
            .and_then(serde_json::Value::as_str)
            .context("expected string for error/code")?;
        assert!(
            code.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "error code must be snake_case: {code} for mode={mode}"
        );
    }
    Ok(())
}

#[test]
fn w43_error_messages_are_non_empty() -> anyhow::Result<()> {
    let cases = [("bogus", "{}"), ("lang", ""), ("diff", "{}")];
    for (mode, args) in &cases {
        let v = err(&run_json(mode, args))?;
        let msg = v
            .pointer("/error/message")
            .and_then(serde_json::Value::as_str)
            .context("expected string for error/message")?;
        assert!(
            !msg.is_empty(),
            "error message must not be empty for mode={mode}"
        );
    }
    Ok(())
}
