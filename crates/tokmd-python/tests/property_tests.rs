//! Check how the core FFI reports errors to the Python binding.
//!
//! These Rust tests exercise `run_json` directly. They check response shape,
//! invalid settings and panic handling. The installed extension has a
//! separate Python test suite.

use proptest::prelude::*;
use serde_json::Value;

use tokmd_core::ffi::run_json;

// A malformed test pattern must fail the case, never discard inputs or pass
// by substituting an empty string.
fn strings_matching(pattern: &str) -> BoxedStrategy<Result<String, TestCaseError>> {
    match proptest::string::string_regex(pattern) {
        Ok(strategy) => strategy.prop_map(Ok).boxed(),
        Err(error) => Just(Err(TestCaseError::fail(format!(
            "invalid test regex {pattern:?}: {error}"
        ))))
        .boxed(),
    }
}

fn checked_envelope(text: &str) -> std::io::Result<Value> {
    let value: Value = serde_json::from_str(text)?;
    if !value.get("ok").is_some_and(Value::is_boolean) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "expected an envelope with a boolean 'ok' field",
        ));
    }
    Ok(value)
}

#[test]
fn reject_malformed_envelopes_even_when_ok_is_present() -> std::io::Result<()> {
    for text in [
        "{",
        "[]",
        "{}",
        r#"{"ok":null}"#,
        r#"{"ok":"false"}"#,
        r#"{"ok":0}"#,
    ] {
        assert!(checked_envelope(text).is_err(), "accepted {text}");
    }
    for ok in [true, false] {
        let value = checked_envelope(&format!(r#"{{"ok":{ok}}}"#))?;
        assert_eq!(value.get("ok").and_then(Value::as_bool), Some(ok));
    }
    Ok(())
}

#[test]
fn pattern_errors_fail_the_case() -> Result<(), proptest::test_runner::Reason> {
    use proptest::strategy::ValueTree;
    let mut runner = proptest::test_runner::TestRunner::deterministic();
    let sample = strings_matching("(").new_tree(&mut runner)?;
    assert!(matches!(sample.current(), Err(TestCaseError::Fail(_))));
    Ok(())
}

/// Strategy for generating field names that accept boolean values
fn boolean_field_strategy() -> impl Strategy<Value = String> {
    prop_oneof!(
        Just("hidden".to_string()),
        Just("files".to_string()),
        Just("no_ignore".to_string()),
        Just("no_ignore_parent".to_string()),
        Just("no_ignore_dot".to_string()),
        Just("no_ignore_vcs".to_string()),
        Just("hidden".to_string()),
    )
}

/// Strategy for generating mode/field pairs for numeric settings that are
/// actually validated by that mode's JSON interface.
fn numeric_field_strategy() -> impl Strategy<Value = (String, String)> {
    prop_oneof!(
        Just(("lang".to_string(), "top".to_string())),
        Just(("module".to_string(), "top".to_string())),
        Just(("module".to_string(), "module_depth".to_string())),
        Just(("export".to_string(), "min_code".to_string())),
        Just(("export".to_string(), "max_rows".to_string())),
    )
}

/// Strategy for generating invalid string values that aren't valid for the field type
fn invalid_value_strategy() -> impl Strategy<Value = String> {
    prop_oneof!(
        Just("not_a_bool".to_string()),
        Just("invalid".to_string()),
        Just("string".to_string()),
        Just("abc".to_string()),
    )
}

/// Strategy for generating unknown mode strings
fn unknown_mode_strategy() -> impl Strategy<Value = String> {
    prop_oneof!(
        Just("unknown".to_string()),
        Just("invalid".to_string()),
        Just("foo".to_string()),
        Just("bar".to_string()),
        Just("baz".to_string()),
        Just("test_mode".to_string()),
        Just("mode_xyz".to_string()),
    )
}

// The first regex alternative can generate a valid object with leading
// whitespace. Keep malformed and non-object inputs exactly as generated.
// Add trailing junk only to valid objects so every case tests rejection.
fn invalid_request(mut input: String) -> String {
    if serde_json::from_str::<Value>(&input).is_ok_and(|value| value.is_object()) {
        input.push('!');
    }
    input
}

#[test]
fn leading_whitespace_does_not_make_an_object_invalid() -> std::io::Result<()> {
    let padded = " {}";
    let accepted = checked_envelope(&run_json("version", padded))?;
    assert_eq!(accepted.get("ok"), Some(&Value::Bool(true)));

    let invalid = invalid_request(padded.to_owned());
    assert_eq!(invalid, " {}!");
    let rejected = checked_envelope(&run_json("lang", &invalid))?;
    assert_eq!(rejected.get("ok"), Some(&Value::Bool(false)));
    assert_eq!(
        rejected.pointer("/error/code").and_then(Value::as_str),
        Some("invalid_json")
    );

    for input in [" {", "[", "[]", "null", "true", "0", " {}!", ""] {
        assert_eq!(invalid_request(input.to_owned()), input);
    }
    Ok(())
}

// Parse every response and require a nonempty message on error.
proptest! {
    /// Test that any mode string with any args returns valid JSON envelope.
    #[test]
    fn prop_run_json_always_returns_valid_json(
        mode in strings_matching("[a-zA-Z0-9_-]{0,50}"),
        args in strings_matching("\\{.*\\}|\\[.*\\]|null|true|false|[0-9]+|\"[^\"]*\"|")
    ) {
        let result = run_json(&mode?, &args?);

        let envelope = checked_envelope(&result)?;

        // Invariant: If ok=false, must have error field with message
        if envelope["ok"] == false {
            prop_assert!(
                envelope.get("error").is_some(),
                "Error envelope must contain 'error' field"
            );

            let error = &envelope["error"];
            prop_assert!(
                error.get("code").is_some(),
                "Error must contain 'code' field"
            );
            prop_assert!(
                error.get("message").is_some(),
                "Error must contain 'message' field"
            );

            // Verify error message is non-empty
            let msg = error["message"].as_str().unwrap_or("");
            prop_assert!(
                !msg.is_empty(),
                "Error message must not be empty"
            );
        }
    }

    /// Test that invalid JSON in args returns proper error envelope.
    #[test]
    fn prop_invalid_json_returns_error_envelope(
        invalid_json in strings_matching("[^\\{\\[][^:]*|\\{[^}]*|\\[.*")
    ) {
        let result = run_json("lang", &invalid_request(invalid_json?));
        let envelope = checked_envelope(&result)?;

        // Invalid JSON should produce error envelope
        prop_assert!(
            envelope["ok"] == false,
            "Invalid JSON input must produce error envelope"
        );

        // Error should indicate invalid_json
        let code = envelope["error"]["code"].as_str().unwrap_or("");
        prop_assert!(
            code == "invalid_json" || code == "invalid_settings",
            "Invalid JSON should produce invalid_json or invalid_settings error, got: {}",
            code
        );
    }

    /// Test that unknown mode returns error with unknown_mode code.
    #[test]
    fn prop_unknown_mode_returns_unknown_mode_error(
        unknown_mode in unknown_mode_strategy()
    ) {
        let result = run_json(&unknown_mode, "{}");
        let envelope = checked_envelope(&result)?;

        // Should be error envelope
        prop_assert!(
            envelope["ok"] == false,
            "Unknown mode must produce error envelope"
        );

        // Should have unknown_mode error code
        let code = envelope["error"]["code"].as_str().unwrap_or("");
        prop_assert_eq!(
            code, "unknown_mode",
            "Unknown mode should produce 'unknown_mode' error code, got: {}",
            code
        );
    }
}

// Invalid settings must produce errors instead of falling back to defaults.
proptest! {
    /// Test that invalid boolean field type produces error (not silent fallback).
    #[test]
    fn prop_strict_parsing_invalid_bool_type_produces_error(
        field in boolean_field_strategy(),
        invalid_value in invalid_value_strategy()
    ) {
        let args = format!(r#"{{"{}": "{}"}}"#, field, invalid_value);
        let result = run_json("lang", &args);
        let envelope = checked_envelope(&result)?;

        // Invalid type should produce error, not use default
        prop_assert!(
            envelope["ok"] == false,
            "Invalid type for '{}' should produce error, got success: {:?}",
            field, envelope
        );

        let code = envelope["error"]["code"].as_str().unwrap_or("");
        prop_assert_eq!(
            code, "invalid_settings",
            "Invalid type should produce 'invalid_settings' error"
        );
    }

    /// Test that invalid numeric field type produces error.
    #[test]
    fn prop_strict_parsing_invalid_numeric_type_produces_error(
        (mode, field) in numeric_field_strategy(),
        invalid_value in strings_matching("[a-z]+")
    ) {
        let invalid_value = invalid_value?;
        let args = format!(r#"{{"{}": "{}"}}"#, field, invalid_value);
        let result = run_json(&mode, &args);
        let envelope = checked_envelope(&result)?;

        // Invalid type should produce error
        prop_assert!(
            envelope["ok"] == false,
            "Invalid numeric type for '{}.{}' should produce error",
            mode, field
        );

        let code = envelope["error"]["code"].as_str().unwrap_or("");
        prop_assert_eq!(
            code, "invalid_settings",
            "Invalid numeric type should produce 'invalid_settings' error"
        );
    }
}

/// Test that empty string mode produces error.
#[test]
fn test_empty_mode_returns_error() -> std::io::Result<()> {
    let result = run_json("", "{}");
    let envelope = checked_envelope(&result)?;

    assert!(envelope["ok"] == false, "Empty mode should produce error");
    Ok(())
}

// Property 3: No Panic (Totality)
//
// Invariant: The run_json function must be total - it must return
// valid JSON for ALL possible string inputs without panicking.
proptest! {
    /// Test that ANY string input to run_json produces valid JSON output.
    /// This is the critical totality property.
    #[test]
    fn prop_run_json_is_total_function(
        mode_bytes in proptest::collection::vec(any::<u8>(), 0..100),
        args_bytes in proptest::collection::vec(any::<u8>(), 0..200)
    ) {
        // Convert arbitrary bytes to string (may contain invalid UTF-8)
        let mode = String::from_utf8_lossy(&mode_bytes);
        let args = String::from_utf8_lossy(&args_bytes);

        // CRITICAL INVARIANT: This must never panic
        let result = std::panic::catch_unwind(|| {
            run_json(&mode, &args)
        });

        let json_output = result.map_err(|_| TestCaseError::fail(
            "run_json must never panic, even on arbitrary byte input"
        ))?;
        checked_envelope(&json_output)?;
    }

    /// Test that deeply nested JSON doesn't cause stack overflow or panic.
    #[test]
    fn prop_deeply_nested_json_handled_gracefully(
        depth in 10usize..100
    ) {
        // Create deeply nested JSON: {"a":{"a":{"a":...}}}
        let mut nested = "0".to_string();
        for _ in 0..depth {
            nested = format!(r#"{{"a":{}}}"#, nested);
        }

        // Wrap in valid args structure
        let args = format!(r#"{{"scan": {}}}"#, nested);

        // Must not panic
        let result = std::panic::catch_unwind(|| {
            run_json("version", &args)
        });

        let json_output = result.map_err(|_| TestCaseError::fail(
            "Deeply nested JSON should not cause panic"
        ))?;
        checked_envelope(&json_output)?;
    }

    /// Test that very long strings don't cause panic or OOM.
    #[test]
    fn prop_long_strings_handled_gracefully(
        len in 1000usize..10000
    ) {
        let long_string = "x".repeat(len);
        let args = format!(r#"{{"paths": ["{}"]}}"#, long_string);

        // Must not panic
        let result = std::panic::catch_unwind(|| {
            run_json("lang", &args)
        });

        prop_assert!(
            result.is_ok(),
            "Very long strings should not cause panic"
        );
    }
}

/// Regression tests for specific discovered edge cases.
#[cfg(test)]
mod regression_tests {
    use super::*;

    /// Ensure that null bytes in strings are handled.
    #[test]
    fn null_byte_in_mode_string() -> std::io::Result<()> {
        let result = run_json("lang\0mode", "{}");
        checked_envelope(&result)?;
        Ok(())
    }

    /// Ensure that Unicode replacement characters are handled.
    #[test]
    fn unicode_replacement_characters() -> std::io::Result<()> {
        let result = run_json("\u{FFFD}\u{FFFE}", "{}");
        checked_envelope(&result)?;
        Ok(())
    }

    /// Ensure that control characters don't break JSON output.
    #[test]
    fn control_characters_in_error_messages() -> std::io::Result<()> {
        // This tests that error messages with special chars are properly escaped
        let result = run_json("<script>alert(1)</script>", "{}");
        let envelope = checked_envelope(&result)?;

        // Re-serialize to ensure it's valid JSON
        let re_encoded = serde_json::to_string(&envelope)?;
        assert!(!re_encoded.is_empty());
        Ok(())
    }
}
