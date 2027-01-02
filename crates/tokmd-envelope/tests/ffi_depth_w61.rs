//! Wave 61: Depth tests for `tokmd-envelope::ffi`.
//!
//! Covers: envelope construction edge cases, error formatting boundary
//! conditions, extraction pipeline fidelity, determinism guarantees,
//! type coercion rules, serialization round-trips, and stress scenarios.

use serde_json::{Value, json};
use tokmd_envelope::ffi::{
    EnvelopeExtractError, extract_data, extract_data_from_json, extract_data_json,
    format_error_message, parse_envelope,
};

// ═══════════════════════════════════════════════════════════════════
// 1. Envelope construction — ok field coercion matrix
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_ok_true_bool_extracts_data() -> Result<(), Box<dyn std::error::Error>> {
    let data = extract_data(json!({"ok": true, "data": 1}))?;
    assert_eq!(data, 1);
    Ok(())
}

#[test]
fn w61_ok_false_bool_returns_upstream_error() {
    let err = extract_data(json!({"ok": false})).unwrap_err();
    assert!(matches!(err, EnvelopeExtractError::Upstream(_)));
}

#[test]
fn w61_ok_zero_integer_treated_as_false() {
    assert!(extract_data(json!({"ok": 0, "data": 1})).is_err());
}

#[test]
fn w61_ok_empty_string_treated_as_false() {
    assert!(extract_data(json!({"ok": "", "data": 1})).is_err());
}

#[test]
fn w61_ok_array_treated_as_false() {
    assert!(extract_data(json!({"ok": [], "data": 1})).is_err());
}

#[test]
fn w61_ok_object_treated_as_false() {
    assert!(extract_data(json!({"ok": {}, "data": 1})).is_err());
}

#[test]
fn w61_ok_float_treated_as_false() {
    assert!(extract_data(json!({"ok": 1.0, "data": 1})).is_err());
}

// ═══════════════════════════════════════════════════════════════════
// 2. Extract data — success with diverse data shapes
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_extract_data_nested_arrays_of_objects() -> Result<(), Box<dyn std::error::Error>> {
    let env = json!({"ok": true, "data": [{"a": [1, 2]}, {"b": [3, 4]}]});
    let data = extract_data(env)?;
    assert_eq!(data[0]["a"][1], 2);
    assert_eq!(data[1]["b"][0], 3);
    Ok(())
}

#[test]
fn w61_extract_data_with_numeric_string_keys() -> Result<(), Box<dyn std::error::Error>> {
    let env = json!({"ok": true, "data": {"0": "zero", "1": "one", "99": "ninety-nine"}});
    let data = extract_data(env)?;
    assert_eq!(data["0"], "zero");
    assert_eq!(data["99"], "ninety-nine");
    Ok(())
}

#[test]
fn w61_extract_data_very_large_integer() -> Result<(), Box<dyn std::error::Error>> {
    let env = json!({"ok": true, "data": {"big": 9_007_199_254_740_992_i64}});
    let data = extract_data(env)?;
    assert_eq!(data["big"], 9_007_199_254_740_992_i64);
    Ok(())
}

#[test]
fn w61_extract_data_negative_float() -> Result<(), Box<dyn std::error::Error>> {
    let env = json!({"ok": true, "data": {"val": -0.001}});
    let data = extract_data(env)?;
    assert!((data["val"].as_f64().ok_or("expected f64")? - (-0.001)).abs() < 1e-10);
    Ok(())
}

#[test]
fn w61_extract_data_many_keys_preserves_all() -> Result<(), Box<dyn std::error::Error>> {
    let mut obj = serde_json::Map::new();
    for i in 0..100 {
        obj.insert(format!("key_{i}"), json!(i));
    }
    let env = json!({"ok": true, "data": Value::Object(obj)});
    let data = extract_data(env)?;
    let map = data.as_object().ok_or("expected JSON object")?;
    assert_eq!(map.len(), 100);
    assert_eq!(data["key_0"], 0);
    assert_eq!(data["key_99"], 99);
    Ok(())
}

#[test]
fn w61_extract_data_deeply_nested_10_levels() -> Result<(), Box<dyn std::error::Error>> {
    let mut val = json!("leaf");
    for i in (0..10).rev() {
        val = json!({ format!("l{i}"): val });
    }
    let env = json!({"ok": true, "data": val});
    let data = extract_data(env)?;
    let mut cursor = &data;
    for i in 0..10 {
        cursor = cursor
            .get(format!("l{i}"))
            .ok_or("expected nested level key")?;
    }
    assert_eq!(cursor, "leaf");
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 3. Extract data — error envelope formatting
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_error_envelope_error_field_is_array() {
    let env = json!({"ok": false, "error": [1, 2, 3]});
    let err = extract_data(env).unwrap_err();
    assert_eq!(err, EnvelopeExtractError::Upstream("Unknown error".into()));
}

#[test]
fn w61_error_envelope_error_field_is_string() {
    let env = json!({"ok": false, "error": "plain string"});
    let err = extract_data(env).unwrap_err();
    assert_eq!(err, EnvelopeExtractError::Upstream("Unknown error".into()));
}

#[test]
fn w61_error_envelope_error_field_is_number() {
    let env = json!({"ok": false, "error": 404});
    let err = extract_data(env).unwrap_err();
    assert_eq!(err, EnvelopeExtractError::Upstream("Unknown error".into()));
}

#[test]
fn w61_error_envelope_error_field_is_bool() {
    let env = json!({"ok": false, "error": true});
    let err = extract_data(env).unwrap_err();
    assert_eq!(err, EnvelopeExtractError::Upstream("Unknown error".into()));
}

// ═══════════════════════════════════════════════════════════════════
// 4. format_error_message — boundary conditions
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_format_error_empty_code_empty_message() {
    let obj = json!({"code": "", "message": ""});
    assert_eq!(format_error_message(Some(&obj)), "[] ");
}

#[test]
fn w61_format_error_code_with_brackets() {
    let obj = json!({"code": "[nested]", "message": "msg"});
    assert_eq!(format_error_message(Some(&obj)), "[[nested]] msg");
}

#[test]
fn w61_format_error_message_with_newlines() {
    let obj = json!({"code": "e", "message": "line1\nline2\nline3"});
    let msg = format_error_message(Some(&obj));
    assert_eq!(msg, "[e] line1\nline2\nline3");
}

#[test]
fn w61_format_error_code_is_null() {
    let obj = json!({"code": null, "message": "msg"});
    assert_eq!(format_error_message(Some(&obj)), "[unknown] msg");
}

#[test]
fn w61_format_error_message_is_null() {
    let obj = json!({"code": "c", "message": null});
    assert_eq!(format_error_message(Some(&obj)), "[c] Unknown error");
}

#[test]
fn w61_format_error_code_is_array() {
    let obj = json!({"code": ["a", "b"], "message": "msg"});
    assert_eq!(format_error_message(Some(&obj)), "[unknown] msg");
}

#[test]
fn w61_format_error_message_is_object() {
    let obj = json!({"code": "c", "message": {"nested": true}});
    assert_eq!(format_error_message(Some(&obj)), "[c] Unknown error");
}

// ═══════════════════════════════════════════════════════════════════
// 5. parse_envelope — edge cases
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_parse_single_char_invalid() {
    assert!(parse_envelope("x").is_err());
}

#[test]
fn w61_parse_just_colon() {
    assert!(parse_envelope(":").is_err());
}

#[test]
fn w61_parse_duplicate_keys_last_wins() -> Result<(), Box<dyn std::error::Error>> {
    let val = parse_envelope(r#"{"a": 1, "a": 2}"#)?;
    assert_eq!(val["a"], 2);
    Ok(())
}

#[test]
fn w61_parse_deeply_nested_object() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"a":{"b":{"c":{"d":{"e":{"f":{"g":42}}}}}}}"#;
    let val = parse_envelope(input)?;
    assert_eq!(val["a"]["b"]["c"]["d"]["e"]["f"]["g"], 42);
    Ok(())
}

#[test]
fn w61_parse_large_array() -> Result<(), Box<dyn std::error::Error>> {
    let items: Vec<i32> = (0..10_000).collect();
    let input = serde_json::to_string(&items)?;
    let val = parse_envelope(&input)?;
    assert_eq!(val.as_array().ok_or("expected JSON array")?.len(), 10_000);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════════
// 6. extract_data_from_json — combined pipeline
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_from_json_ok_true_no_data_returns_full_envelope() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"ok":true,"extra":"field"}"#;
    let data = extract_data_from_json(input)?;
    assert_eq!(data["ok"], true);
    assert_eq!(data["extra"], "field");
    Ok(())
}

#[test]
fn w61_from_json_error_propagates_code_and_message() {
    let input = r#"{"ok":false,"error":{"code":"rate_limit","message":"Too many requests"}}"#;
    let err = extract_data_from_json(input).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("rate_limit"));
    assert!(msg.contains("Too many requests"));
}

#[test]
fn w61_from_json_non_object_number() {
    let err = extract_data_from_json("3.14").unwrap_err();
    assert_eq!(err, EnvelopeExtractError::InvalidResponseFormat);
}

#[test]
fn w61_from_json_non_object_bool() {
    let err = extract_data_from_json("false").unwrap_err();
    assert_eq!(err, EnvelopeExtractError::InvalidResponseFormat);
}

#[test]
fn w61_from_json_non_object_null() {
    let err = extract_data_from_json("null").unwrap_err();
    assert_eq!(err, EnvelopeExtractError::InvalidResponseFormat);
}

// ═══════════════════════════════════════════════════════════════════
// 7. extract_data_json — serialization round-trip fidelity
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_data_json_preserves_empty_object() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"ok":true,"data":{}}"#;
    let output = extract_data_json(input)?;
    assert_eq!(output, "{}");
    Ok(())
}

#[test]
fn w61_data_json_preserves_empty_array() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"ok":true,"data":[]}"#;
    let output = extract_data_json(input)?;
    assert_eq!(output, "[]");
    Ok(())
}

#[test]
fn w61_data_json_preserves_null() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"ok":true,"data":null}"#;
    let output = extract_data_json(input)?;
    assert_eq!(output, "null");
    Ok(())
}

#[test]
fn w61_data_json_preserves_boolean_true() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"ok":true,"data":true}"#;
    let output = extract_data_json(input)?;
    assert_eq!(output, "true");
    Ok(())
}

#[test]
fn w61_data_json_preserves_boolean_false() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"ok":true,"data":false}"#;
    let output = extract_data_json(input)?;
    assert_eq!(output, "false");
    Ok(())
}

#[test]
fn w61_data_json_error_returns_upstream() {
    let input = r#"{"ok":false,"error":{"code":"c","message":"m"}}"#;
    let err = extract_data_json(input).unwrap_err();
    assert!(matches!(err, EnvelopeExtractError::Upstream(_)));
}

// ═══════════════════════════════════════════════════════════════════
// 8. Determinism — repeated extraction yields identical results
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_determinism_extract_data_100_iterations() -> Result<(), Box<dyn std::error::Error>> {
    let env = json!({"ok": true, "data": {"k": "v", "n": [1, 2, 3]}});
    let first = extract_data(env.clone())?;
    for _ in 0..100 {
        assert_eq!(extract_data(env.clone())?, first);
    }
    Ok(())
}

#[test]
fn w61_determinism_extract_data_json_string_stable() -> Result<(), Box<dyn std::error::Error>> {
    let input = r#"{"ok":true,"data":{"z":1,"a":2,"m":3}}"#;
    let first = extract_data_json(input)?;
    for _ in 0..50 {
        assert_eq!(extract_data_json(input)?, first);
    }
    Ok(())
}

#[test]
fn w61_determinism_error_message_stable() {
    let obj = json!({"code": "err", "message": "msg"});
    let first = format_error_message(Some(&obj));
    for _ in 0..50 {
        assert_eq!(format_error_message(Some(&obj)), first);
    }
}

// ═══════════════════════════════════════════════════════════════════
// 9. Error type traits — Clone, PartialEq, Debug, Display
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_error_clone_preserves_inner_message() {
    let err = EnvelopeExtractError::JsonParse("details".into());
    let cloned = err.clone();
    assert_eq!(err, cloned);
    assert_eq!(err.to_string(), cloned.to_string());
}

#[test]
fn w61_error_ne_across_all_variant_pairs() {
    let variants = [
        EnvelopeExtractError::JsonParse("a".into()),
        EnvelopeExtractError::JsonSerialize("a".into()),
        EnvelopeExtractError::InvalidResponseFormat,
        EnvelopeExtractError::Upstream("a".into()),
    ];
    for (i, a) in variants.iter().enumerate() {
        for (j, b) in variants.iter().enumerate() {
            if i != j {
                assert_ne!(a, b, "variants at {i} and {j} should differ");
            }
        }
    }
}

#[test]
fn w61_error_debug_contains_variant_and_payload() {
    let err = EnvelopeExtractError::JsonParse("unexpected token".into());
    let debug = format!("{err:?}");
    assert!(debug.contains("JsonParse"));
    assert!(debug.contains("unexpected token"));
}

#[test]
fn w61_error_display_json_serialize() {
    let err = EnvelopeExtractError::JsonSerialize("recursion limit".into());
    assert_eq!(err.to_string(), "JSON serialize error: recursion limit");
}

// ═══════════════════════════════════════════════════════════════════
// 10. Stress — large and complex payloads
// ═══════════════════════════════════════════════════════════════════

#[test]
fn w61_stress_1000_key_object_extraction() -> Result<(), Box<dyn std::error::Error>> {
    let mut obj = serde_json::Map::new();
    for i in 0..1_000 {
        obj.insert(format!("field_{i:04}"), json!(i));
    }
    let env = json!({"ok": true, "data": Value::Object(obj)});
    let data = extract_data(env)?;
    assert_eq!(data.as_object().ok_or("expected JSON object")?.len(), 1_000);
    Ok(())
}

#[test]
fn w61_stress_nested_arrays_50_deep() -> Result<(), Box<dyn std::error::Error>> {
    let mut val = json!(42);
    for _ in 0..50 {
        val = json!([val]);
    }
    let env = json!({"ok": true, "data": val});
    let data = extract_data(env)?;
    let mut cursor = &data;
    for _ in 0..50 {
        cursor = cursor.get(0).ok_or("expected nested array element")?;
    }
    assert_eq!(cursor, &json!(42));
    Ok(())
}

#[test]
fn w61_stress_extract_data_json_large_string_payload() -> Result<(), Box<dyn std::error::Error>> {
    let big = "x".repeat(50_000);
    let env = json!({"ok": true, "data": big});
    let output = extract_data_json(&env.to_string())?;
    let parsed: Value = serde_json::from_str(&output)?;
    assert_eq!(parsed.as_str().ok_or("expected JSON string")?.len(), 50_000);
    Ok(())
}
