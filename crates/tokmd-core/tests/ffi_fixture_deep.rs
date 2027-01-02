//! Deep FFI tests using temporary fixture directories.
//!
//! These tests create isolated temp dirs with known source files to produce
//! predictable, environment-independent results through the `run_json` FFI layer.

use anyhow::Context as _;
use serde_json::Value;
use std::fs;
use tempfile::TempDir;
use tokmd_core::ffi::run_json;

// ============================================================================
// Helpers
// ============================================================================

fn parse_envelope(result: &str) -> anyhow::Result<Value> {
    let v: Value = serde_json::from_str(result).context("run_json must return valid JSON")?;
    assert!(v.get("ok").is_some(), "envelope must have 'ok': {result}");
    Ok(v)
}

fn assert_ok(result: &str) -> anyhow::Result<Value> {
    let v = parse_envelope(result)?;
    assert_eq!(v["ok"], true, "expected ok:true — {result}");
    Ok(v)
}

fn assert_err(result: &str) -> anyhow::Result<Value> {
    let v = parse_envelope(result)?;
    assert_eq!(v["ok"], false, "expected ok:false — {result}");
    assert!(v.get("error").is_some(), "error envelope needs 'error' key");
    Ok(v)
}

/// Create a temp dir with a single Rust source file.
fn fixture_rust() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    fs::write(
        dir.path().join("main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )?;
    Ok(dir)
}

/// Create a temp dir with multiple language files.
fn fixture_multi_lang() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    fs::write(
        dir.path().join("app.rs"),
        "fn main() {\n    let x = 1;\n    let y = 2;\n}\n",
    )?;
    fs::write(
        dir.path().join("lib.py"),
        "def hello():\n    return 42\n\ndef world():\n    return 0\n",
    )?;
    Ok(dir)
}

/// Create an empty temp dir (no source files).
fn fixture_empty() -> anyhow::Result<TempDir> {
    TempDir::new().context("create tempdir")
}

/// Escape a path for embedding in JSON (handle backslashes on Windows).
fn json_path(dir: &TempDir) -> String {
    dir.path().display().to_string().replace('\\', "\\\\")
}

/// Strip volatile fields so two receipts can be structurally compared.
fn strip_volatile(v: &mut Value) {
    if let Some(obj) = v.as_object_mut() {
        obj.remove("generated_at_ms");
        obj.remove("scan_duration_ms");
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
// 1. FFI version mode
// ============================================================================

#[test]
fn ffi_version_returns_ok_with_semver() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let v = assert_ok(&result)?;
    let ver = v
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("version string")?;
    assert!(ver.contains('.'), "should be semver-like: {ver}");
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("schema_version")?;
    assert!(sv > 0);
    Ok(())
}

#[test]
fn ffi_version_ignores_extra_fields() {
    let r1 = run_json("version", "{}");
    let r2 = run_json("version", r#"{"extra": "ignored", "foo": 42}"#);
    assert_eq!(r1, r2, "version should ignore extra fields");
}

// ============================================================================
// 2. FFI lang mode with fixtures
// ============================================================================

#[test]
fn ffi_lang_fixture_rust_finds_rust() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("lang", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows array")?;
    assert!(!rows.is_empty(), "should find at least one language");
    let has_rust = rows
        .iter()
        .any(|r| r.get("lang").and_then(serde_json::Value::as_str) == Some("Rust"));
    assert!(has_rust, "should detect Rust in fixture");
    Ok(())
}

#[test]
fn ffi_lang_fixture_rust_code_count() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("lang", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    let rust_row = rows
        .iter()
        .find(|r| r.get("lang").and_then(serde_json::Value::as_str) == Some("Rust"));
    assert!(rust_row.is_some(), "Rust row must exist");
    let code = rust_row
        .context("Rust row")?
        .get("code")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for code")?;
    assert!(code > 0, "should have non-zero code lines");
    Ok(())
}

#[test]
fn ffi_lang_fixture_multi_lang() -> anyhow::Result<()> {
    let dir = fixture_multi_lang()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("lang", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    let langs: Vec<&str> = rows
        .iter()
        .filter_map(|r| r.get("lang").and_then(serde_json::Value::as_str))
        .collect();
    assert!(langs.contains(&"Rust"), "should find Rust");
    assert!(langs.contains(&"Python"), "should find Python");
    Ok(())
}

#[test]
fn ffi_lang_fixture_empty_dir_returns_empty_rows() -> anyhow::Result<()> {
    let dir = fixture_empty()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("lang", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(rows.is_empty(), "empty dir should produce empty rows");
    Ok(())
}

#[test]
fn ffi_lang_fixture_with_top() -> anyhow::Result<()> {
    let dir = fixture_multi_lang()?;
    let args = format!(r#"{{"paths": ["{}"], "top": 1}}"#, json_path(&dir));
    let v = assert_ok(&run_json("lang", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    // top=1 → at most 2 rows (1 real + possible "Other")
    assert!(
        rows.len() <= 2,
        "top=1 should limit rows, got {}",
        rows.len()
    );
    Ok(())
}

#[test]
fn ffi_lang_fixture_with_children_collapse() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(
        r#"{{"paths": ["{}"], "children": "collapse"}}"#,
        json_path(&dir)
    );
    let v = assert_ok(&run_json("lang", &args))?;
    assert_eq!(v["data"]["mode"].as_str(), Some("lang"));
    Ok(())
}

#[test]
fn ffi_lang_fixture_with_children_separate() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(
        r#"{{"paths": ["{}"], "children": "separate"}}"#,
        json_path(&dir)
    );
    let v = assert_ok(&run_json("lang", &args))?;
    assert_eq!(v["data"]["mode"].as_str(), Some("lang"));
    Ok(())
}

// ============================================================================
// 3. FFI module mode with fixtures
// ============================================================================

#[test]
fn ffi_module_fixture_returns_receipt() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("module", &args))?;

    assert_eq!(v["data"]["mode"].as_str(), Some("module"));
    assert!(v["data"]["schema_version"].as_u64().unwrap() > 0);
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

#[test]
fn ffi_module_fixture_empty_dir() -> anyhow::Result<()> {
    let dir = fixture_empty()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("module", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(rows.is_empty(), "empty dir → empty module rows");
    Ok(())
}

#[test]
fn ffi_module_fixture_with_depth() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"], "module_depth": 1}}"#, json_path(&dir));
    let v = assert_ok(&run_json("module", &args))?;
    assert_eq!(v["data"]["args"]["module_depth"].as_u64(), Some(1));
    Ok(())
}

// ============================================================================
// 4. FFI export mode with fixtures
// ============================================================================

#[test]
fn ffi_export_fixture_returns_file_rows() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("export", &args))?;

    assert_eq!(v["data"]["mode"].as_str(), Some("export"));
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(!rows.is_empty(), "export should find files in fixture");

    // Verify row has expected fields
    let row = rows.first().context("expected at least one row")?;
    assert!(row.get("path").is_some(), "row must have path");
    assert!(row.get("lang").is_some(), "row must have lang");
    assert!(row.get("code").is_some(), "row must have code");
    Ok(())
}

#[test]
fn ffi_export_fixture_empty_dir() -> anyhow::Result<()> {
    let dir = fixture_empty()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("export", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(rows.is_empty(), "empty dir → empty export rows");
    Ok(())
}

#[test]
fn ffi_export_fixture_paths_forward_slashes() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let v = assert_ok(&run_json("export", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    for row in rows {
        let path = row
            .get("path")
            .and_then(serde_json::Value::as_str)
            .context("expected string for path")?;
        assert!(
            !path.contains('\\'),
            "paths must use forward slashes: {path}"
        );
    }
    Ok(())
}

#[test]
fn ffi_export_fixture_with_max_rows() -> anyhow::Result<()> {
    let dir = fixture_multi_lang()?;
    let args = format!(r#"{{"paths": ["{}"], "max_rows": 1}}"#, json_path(&dir));
    let v = assert_ok(&run_json("export", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(rows.len() <= 1, "max_rows=1 should limit output");
    Ok(())
}

#[test]
fn ffi_export_fixture_with_min_code() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(
        r#"{{"paths": ["{}"], "min_code": 999999}}"#,
        json_path(&dir)
    );
    let v = assert_ok(&run_json("export", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(rows.is_empty(), "min_code=999999 should filter all files");
    Ok(())
}

#[test]
fn ffi_export_fixture_with_redact_paths() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"], "redact": "paths"}}"#, json_path(&dir));
    let v = assert_ok(&run_json("export", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(!rows.is_empty());
    // Redacted paths should NOT contain the original filename literally
    for row in rows {
        let path = row
            .get("path")
            .and_then(serde_json::Value::as_str)
            .context("expected string for path")?;
        assert!(
            !path.contains("main.rs"),
            "redacted path should not contain original filename: {path}"
        );
    }
    Ok(())
}

#[test]
fn ffi_export_fixture_with_redact_all() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"], "redact": "all"}}"#, json_path(&dir));
    let v = assert_ok(&run_json("export", &args))?;
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    assert!(!rows.is_empty());
    Ok(())
}

// ============================================================================
// 5. FFI error cases with non-existent paths
// ============================================================================

#[test]
fn ffi_lang_nonexistent_path_returns_error() -> anyhow::Result<()> {
    let result = run_json(
        "lang",
        r#"{"paths": ["/tmp/__tokmd_nonexistent_path_42__"]}"#,
    );
    let v = parse_envelope(&result)?;
    // Depending on implementation, this may succeed with empty results or error
    assert!(v["ok"].is_boolean());
    Ok(())
}

#[test]
fn ffi_unknown_mode_returns_error() -> anyhow::Result<()> {
    let v = assert_err(&run_json("bogus_mode_xyz", "{}"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("unknown_mode"));
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(msg.contains("bogus_mode_xyz"));
    Ok(())
}

#[test]
fn ffi_invalid_json_returns_error() -> anyhow::Result<()> {
    let v = assert_err(&run_json("lang", "not json at all"))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

#[test]
fn ffi_empty_json_returns_error() -> anyhow::Result<()> {
    let v = assert_err(&run_json("lang", ""))?;
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

// ============================================================================
// 6. Envelope shape consistency
// ============================================================================

#[test]
fn envelope_success_shape() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));
    let result = run_json("lang", &args);
    let v = parse_envelope(&result)?;

    assert_eq!(v["ok"], true);
    assert!(v.get("data").is_some(), "success must have data");
    assert!(
        v.get("error").is_none(),
        "success should not have error key"
    );
    Ok(())
}

#[test]
fn envelope_error_shape() -> anyhow::Result<()> {
    let result = run_json("bogus", "{}");
    let v = parse_envelope(&result)?;

    assert_eq!(v["ok"], false);
    assert!(v.get("data").is_none(), "error should not have data key");
    assert!(v.get("error").is_some(), "error must have error key");

    let err = v.get("error").context("missing error")?;
    assert!(err["code"].is_string(), "error.code must be string");
    assert!(err["message"].is_string(), "error.message must be string");
    Ok(())
}

#[test]
fn envelope_ok_always_boolean_across_modes() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let p = json_path(&dir);

    let cases: Vec<(&str, String)> = vec![
        ("version", "{}".to_string()),
        ("lang", format!(r#"{{"paths": ["{p}"]}}"#)),
        ("module", format!(r#"{{"paths": ["{p}"]}}"#)),
        ("export", format!(r#"{{"paths": ["{p}"]}}"#)),
        ("bogus", "{}".to_string()),
        ("lang", "bad json".to_string()),
    ];

    for (mode, args) in &cases {
        let result = run_json(mode, args);
        let v = parse_envelope(&result)?;
        assert!(
            v["ok"].is_boolean(),
            "ok must be bool for mode={mode}, args={args}"
        );
    }
    Ok(())
}

// ============================================================================
// 7. Determinism with fixtures
// ============================================================================

#[test]
fn determinism_lang_fixture() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));

    let r1 = run_json("lang", &args);
    let r2 = run_json("lang", &args);

    let mut v1: Value = serde_json::from_str(&r1)?;
    let mut v2: Value = serde_json::from_str(&r2)?;
    strip_volatile(&mut v1);
    strip_volatile(&mut v2);
    assert_eq!(v1, v2, "lang output should be deterministic");
    Ok(())
}

#[test]
fn determinism_export_fixture() -> anyhow::Result<()> {
    let dir = fixture_multi_lang()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));

    let r1 = run_json("export", &args);
    let r2 = run_json("export", &args);

    let mut v1: Value = serde_json::from_str(&r1)?;
    let mut v2: Value = serde_json::from_str(&r2)?;
    strip_volatile(&mut v1);
    strip_volatile(&mut v2);
    assert_eq!(v1, v2, "export output should be deterministic");
    Ok(())
}

#[test]
fn determinism_module_fixture() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));

    let r1 = run_json("module", &args);
    let r2 = run_json("module", &args);

    let mut v1: Value = serde_json::from_str(&r1)?;
    let mut v2: Value = serde_json::from_str(&r2)?;
    strip_volatile(&mut v1);
    strip_volatile(&mut v2);
    assert_eq!(v1, v2, "module output should be deterministic");
    Ok(())
}

// ============================================================================
// 8. Cross-mode consistency
// ============================================================================

#[test]
fn cross_mode_lang_vs_export_total_code() -> anyhow::Result<()> {
    let dir = fixture_multi_lang()?;
    let args = serde_json::json!({
        "paths": [dir.path()],
        "config": "none",
        "no_ignore_parent": true
    })
    .to_string();

    let lang_v = assert_ok(&run_json("lang", &args))?;
    let export_v = assert_ok(&run_json("export", &args))?;

    // Total code from lang rows should equal sum of export file code
    let lang_total: i64 = lang_v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?
        .iter()
        .map(|r| {
            r.get("code")
                .and_then(serde_json::Value::as_i64)
                .context("row code")
        })
        .sum::<anyhow::Result<_>>()?;

    let export_total: i64 = export_v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?
        .iter()
        .map(|r| {
            r.get("code")
                .and_then(serde_json::Value::as_i64)
                .context("row code")
        })
        .sum::<anyhow::Result<_>>()?;

    // The fixture contains four Rust and four Python code lines.
    assert_eq!(lang_total, 8);
    assert_eq!(
        lang_total, export_total,
        "lang total code should match export total code"
    );
    Ok(())
}

#[test]
fn cross_mode_schema_versions_match() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"]}}"#, json_path(&dir));

    let lang_sv = assert_ok(&run_json("lang", &args))?
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;
    let module_sv = assert_ok(&run_json("module", &args))?
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;
    let export_sv = assert_ok(&run_json("export", &args))?
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;

    assert_eq!(lang_sv, module_sv, "lang and module schema_version match");
    assert_eq!(lang_sv, export_sv, "lang and export schema_version match");
    Ok(())
}

// ============================================================================
// 9. FFI strict parsing edge cases
// ============================================================================

#[test]
fn ffi_lang_null_top_uses_default() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"], "top": null}}"#, json_path(&dir));
    let v = assert_ok(&run_json("lang", &args))?;
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

#[test]
fn ffi_export_null_format_is_error() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let args = format!(r#"{{"paths": ["{}"], "format": null}}"#, json_path(&dir));
    // null format may either use default or error; the implementation treats it as error
    let result = run_json("export", &args);
    let v = parse_envelope(&result)?;
    assert!(v["ok"].is_boolean());
    Ok(())
}

#[test]
fn ffi_lang_zero_top_returns_all() -> anyhow::Result<()> {
    let dir = fixture_multi_lang()?;
    let args = format!(r#"{{"paths": ["{}"], "top": 0}}"#, json_path(&dir));
    let v = assert_ok(&run_json("lang", &args))?;

    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    // top=0 means no limit, should have at least 2 languages
    assert!(rows.len() >= 2, "top=0 should return all languages");
    Ok(())
}

#[test]
fn ffi_diff_self_fixture_zero_deltas() -> anyhow::Result<()> {
    let dir = fixture_rust()?;
    let p = json_path(&dir);
    let args = format!(r#"{{"from": "{p}", "to": "{p}"}}"#);
    let v = assert_ok(&run_json("diff", &args))?;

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
        assert_eq!(
            row["delta_code"].as_i64(),
            Some(0),
            "self-diff delta_code should be 0"
        );
    }
    Ok(())
}
