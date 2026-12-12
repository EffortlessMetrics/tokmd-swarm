//! Property-based tests for tokmd-core (W50 expansion).
//!
//! Verifies FFI run_json never panics on malformed inputs,
//! response envelope structure, and error handling invariants.

use proptest::prelude::*;
use serde_json::Value;
use tokmd_core::ffi::run_json;

// ── FFI run_json never-panic tests ───────────────────────────────────────────

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn run_json_never_panics_on_arbitrary_mode(mode in "\\PC{0,30}") {
        let result = run_json(&mode, "{}");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        prop_assert!(parsed.is_object());
    }

    #[test]
    fn run_json_never_panics_on_arbitrary_json(json_str in "\\PC{0,100}") {
        let result = run_json("lang", &json_str);
        let parsed: Value = serde_json::from_str(&result).unwrap();
        prop_assert!(parsed.is_object());
    }

    #[test]
    fn run_json_never_panics_on_both_arbitrary(
        mode in "\\PC{0,30}",
        json_str in "\\PC{0,100}"
    ) {
        let result = run_json(&mode, &json_str);
        let parsed: Value = serde_json::from_str(&result).unwrap();
        prop_assert!(parsed.is_object());
    }
}

// Empty arguments can scan the working tree. Exercise each mode exactly once
// instead of repeatedly sampling the same eight inputs.
#[test]
fn run_json_empty_object_never_panics() -> serde_json::Result<()> {
    for mode in [
        "lang", "module", "export", "diff", "version", "analyze", "cockpit", "unknown",
    ] {
        let response = run_json(mode, "{}");
        let parsed: Value = serde_json::from_str(&response)?;
        assert!(
            parsed.get("ok").is_some_and(Value::is_boolean),
            "{mode}: {response}"
        );
    }
    Ok(())
}

// ── Response envelope structure tests ────────────────────────────────────────

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn response_always_has_ok_field(mode in "[a-z]{1,20}") {
        let result = run_json(&mode, "{}");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        prop_assert!(
            parsed.get("ok").is_some(),
            "Response missing 'ok' field: {}", result
        );
    }

    #[test]
    fn error_response_has_error_details(mode in "[a-z]{1,20}") {
        let result = run_json(&mode, "INVALID JSON");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        prop_assert!(parsed["ok"] == false);
        prop_assert!(parsed.get("error").is_some());
    }

    #[test]
    fn unknown_mode_returns_error(mode in "[A-Z]{3,10}") {
        let result = run_json(&mode, "{}");
        let parsed: Value = serde_json::from_str(&result).unwrap();
        prop_assert!(parsed["ok"] == false);
        let error = parsed.get("error").unwrap();
        prop_assert!(error.get("code").is_some());
        prop_assert!(error.get("message").is_some());
    }
}

#[test]
fn version_mode_always_succeeds() -> serde_json::Result<()> {
    let parsed: Value = serde_json::from_str(&run_json("version", "{}"))?;
    assert_eq!(parsed["ok"], true);
    assert_eq!(parsed["data"]["version"], tokmd_core::ffi::version());
    assert_eq!(
        parsed["data"]["schema_version"],
        tokmd_core::ffi::schema_version()
    );
    Ok(())
}

// ── Malformed input tests ────────────────────────────────────────────────────

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn malformed_json_returns_valid_response(garbage in "[a-z!@#$%^&*]{2,50}") {
        let result = run_json("lang", &garbage);
        let parsed: Value = serde_json::from_str(&result).unwrap();
        // Should always return a valid JSON object with ok field
        prop_assert!(parsed.get("ok").is_some());
    }
}

#[test]
fn invalid_field_types_return_error() -> serde_json::Result<()> {
    for top in [r#""not_a_number""#, "true", "[1,2,3]"] {
        let args = format!(r#"{{"paths": ["."], "top": {top}}}"#);
        let parsed: Value = serde_json::from_str(&run_json("lang", &args))?;
        assert_eq!(parsed["ok"], false, "{args}");
        assert_eq!(parsed["error"]["code"], "invalid_settings", "{args}");
    }
    Ok(())
}

#[test]
fn null_values_handled_gracefully() -> serde_json::Result<()> {
    for field in ["top", "files", "children", "format"] {
        let args = format!(r#"{{"paths": ["."], "{field}": null}}"#);
        let parsed: Value = serde_json::from_str(&run_json("lang", &args))?;
        if field == "children" {
            assert_eq!(parsed["ok"], false, "{args}");
            assert_eq!(parsed["error"]["code"], "invalid_settings", "{args}");
        } else {
            assert_eq!(parsed["ok"], true, "{args}");
        }
    }
    Ok(())
}

// ── Error type tests ─────────────────────────────────────────────────────────

fn roundtrip(mode: &str, ok: bool) -> serde_json::Result<()> {
    let parsed: Value = serde_json::from_str(&run_json(mode, "{}"))?;
    assert_eq!(parsed["ok"], ok, "{mode}");
    let reserialized = serde_json::to_string(&parsed)?;
    let reparsed: Value = serde_json::from_str(&reserialized)?;
    assert_eq!(parsed, reparsed);
    Ok(())
}

#[test]
fn response_envelope_json_roundtrip() -> serde_json::Result<()> {
    roundtrip("version", true)
}

#[test]
fn error_envelope_json_roundtrip() -> serde_json::Result<()> {
    roundtrip("nonexistent", false)
}
