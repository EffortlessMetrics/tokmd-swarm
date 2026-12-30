//! FFI parity tests for `run_json` entrypoint (w53).
//!
//! Verifies that every documented mode returns the correct envelope shape,
//! required fields are present, and error handling is robust.

use anyhow::Context as _;
use serde_json::Value;
use std::fs;
use std::path::Path;
use tokmd_core::ffi::run_json;

// ============================================================================
// Helpers
// ============================================================================

fn parse_envelope(json: &str) -> anyhow::Result<Value> {
    serde_json::from_str(json).context("run_json must return valid JSON")
}

fn assert_ok(json: &str) -> anyhow::Result<Value> {
    let v = parse_envelope(json)?;
    assert_eq!(v["ok"], true, "expected ok:true — got: {json}");
    Ok(v)
}

fn assert_err(json: &str) -> anyhow::Result<Value> {
    let v = parse_envelope(json)?;
    assert_eq!(v["ok"], false, "expected ok:false — got: {json}");
    assert!(v.get("error").is_some(), "error envelope needs 'error'");
    Ok(v)
}

fn write_file(root: &Path, rel: &str, contents: &str) -> anyhow::Result<()> {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().context("fixture parent directory")?)?;
    fs::write(p, contents)?;
    Ok(())
}

fn make_repo(code: &str) -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir().context("tempdir")?;
    write_file(dir.path(), "src/lib.rs", code)?;
    Ok(dir)
}

// ============================================================================
// lang mode
// ============================================================================

#[test]
fn lang_mode_has_ok_true() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"]}"#);
    assert_ok(&r)?;
    Ok(())
}

#[test]
fn lang_mode_data_has_rows() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    assert!(v["data"]["rows"].is_array(), "data must have rows array");
    assert!(
        !v["data"]["rows"].as_array().unwrap().is_empty(),
        "rows should not be empty for src/"
    );
    Ok(())
}

#[test]
fn lang_mode_data_has_total() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    assert!(
        v["data"]["total"].is_object(),
        "data must have total object"
    );
    Ok(())
}

#[test]
fn lang_mode_data_has_tool_info() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    assert!(v["data"]["tool"].is_object(), "data must have tool object");
    assert!(
        v["data"]["tool"]["name"].is_string(),
        "tool.name must be a string"
    );
    assert!(
        v["data"]["tool"]["version"].is_string(),
        "tool.version must be a string"
    );
    Ok(())
}

#[test]
fn lang_mode_data_has_schema_version() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    assert!(
        v["data"]["schema_version"].is_number(),
        "must have schema_version"
    );
    Ok(())
}

#[test]
fn lang_mode_respects_top_parameter() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"],"top":1}"#);
    let v = assert_ok(&r)?;
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    // top=1 means at most 2 rows (1 real + possible "Other")
    assert!(
        rows.len() <= 2,
        "top=1 should limit rows, got {}",
        rows.len()
    );
    Ok(())
}

#[test]
fn lang_mode_with_files_flag() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"],"files":true}"#);
    let v = assert_ok(&r)?;
    assert_eq!(v["data"]["args"]["with_files"], true);
    Ok(())
}

#[test]
fn lang_mode_with_tempdir() -> anyhow::Result<()> {
    let repo = make_repo("fn main() {}\n")?;
    let p = repo.path().to_string_lossy().replace('\\', "/");
    let args = format!(r#"{{"paths":["{p}"]}}"#);
    let r = run_json("lang", &args);
    let v = assert_ok(&r)?;
    assert!(v["data"]["rows"].is_array());
    Ok(())
}

// ============================================================================
// module mode
// ============================================================================

#[test]
fn module_mode_has_ok_true() -> anyhow::Result<()> {
    let r = run_json("module", r#"{"paths":["src"]}"#);
    assert_ok(&r)?;
    Ok(())
}

#[test]
fn module_mode_data_has_rows() -> anyhow::Result<()> {
    let r = run_json("module", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    assert!(v["data"]["rows"].is_array(), "module data must have rows");
    Ok(())
}

#[test]
fn module_mode_has_correct_mode_field() -> anyhow::Result<()> {
    let r = run_json("module", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    assert_eq!(v["data"]["mode"], "module");
    Ok(())
}

#[test]
fn module_mode_with_depth() -> anyhow::Result<()> {
    let r = run_json("module", r#"{"paths":["src"],"module_depth":1}"#);
    let v = assert_ok(&r)?;
    assert_eq!(v["data"]["args"]["module_depth"], 1);
    Ok(())
}

// ============================================================================
// export mode
// ============================================================================

#[test]
fn export_mode_has_ok_true() -> anyhow::Result<()> {
    let r = run_json("export", r#"{"paths":["src"]}"#);
    assert_ok(&r)?;
    Ok(())
}

#[test]
fn export_mode_data_has_file_level_rows() -> anyhow::Result<()> {
    let r = run_json("export", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("rows must be array")?;
    assert!(!rows.is_empty(), "export should have file-level rows");
    // Each row should have a path field
    for row in rows {
        assert!(row["path"].is_string(), "each export row needs a path");
    }
    Ok(())
}

#[test]
fn export_mode_has_correct_mode_field() -> anyhow::Result<()> {
    let r = run_json("export", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    assert_eq!(v["data"]["mode"], "export");
    Ok(())
}

#[test]
fn export_mode_rows_have_lang_field() -> anyhow::Result<()> {
    let r = run_json("export", r#"{"paths":["src"]}"#);
    let v = assert_ok(&r)?;
    let rows = v
        .pointer("/data/rows")
        .and_then(serde_json::Value::as_array)
        .context("expected array for data/rows")?;
    for row in rows {
        assert!(row["lang"].is_string(), "each export row needs a lang");
    }
    Ok(())
}

// ============================================================================
// version mode
// ============================================================================

#[test]
fn version_mode_has_ok_true() -> anyhow::Result<()> {
    let r = run_json("version", "{}");
    assert_ok(&r)?;
    Ok(())
}

#[test]
fn version_mode_returns_semver_string() -> anyhow::Result<()> {
    let r = run_json("version", "{}");
    let v = assert_ok(&r)?;
    let ver = v
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("version must be string")?;
    let parts: Vec<&str> = ver.split('.').collect();
    assert!(parts.len() >= 2, "version should be semver: {ver}");
    Ok(())
}

#[test]
fn version_mode_matches_cargo_pkg_version() -> anyhow::Result<()> {
    let r = run_json("version", "{}");
    let v = assert_ok(&r)?;
    let ver = v
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("expected string for data/version")?;
    assert_eq!(ver, tokmd_core::version());
    Ok(())
}

#[test]
fn version_mode_schema_version_matches_constant() -> anyhow::Result<()> {
    let r = run_json("version", "{}");
    let v = assert_ok(&r)?;
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;
    assert_eq!(sv as u32, tokmd_types::SCHEMA_VERSION);
    Ok(())
}

// ============================================================================
// diff mode
// ============================================================================

#[test]
fn diff_mode_nonexistent_from_returns_error() -> anyhow::Result<()> {
    let r = run_json("diff", r#"{"from":"/nonexistent/path/abc123","to":"src"}"#);
    assert_err(&r)?;
    Ok(())
}

#[test]
fn diff_mode_nonexistent_to_returns_error() -> anyhow::Result<()> {
    let r = run_json("diff", r#"{"from":"src","to":"/nonexistent/path/xyz789"}"#);
    assert_err(&r)?;
    Ok(())
}

#[test]
fn diff_mode_self_diff_succeeds() -> anyhow::Result<()> {
    let r = run_json("diff", r#"{"from":"src","to":"src"}"#);
    let v = assert_ok(&r)?;
    assert_eq!(v["data"]["mode"], "diff");
    Ok(())
}

// ============================================================================
// Invalid mode
// ============================================================================

#[test]
fn invalid_mode_returns_ok_false() -> anyhow::Result<()> {
    let r = run_json("nonexistent", "{}");
    let v = assert_err(&r)?;
    assert_eq!(v["ok"], false);
    Ok(())
}

#[test]
fn invalid_mode_has_unknown_mode_code() -> anyhow::Result<()> {
    let r = run_json("nonexistent", "{}");
    let v = assert_err(&r)?;
    assert_eq!(v["error"]["code"], "unknown_mode");
    Ok(())
}

#[test]
fn invalid_mode_has_error_message() -> anyhow::Result<()> {
    let r = run_json("nonexistent", "{}");
    let v = assert_err(&r)?;
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(!msg.is_empty());
    assert!(
        msg.contains("nonexistent"),
        "message should mention the mode"
    );
    Ok(())
}

// ============================================================================
// Empty and invalid args
// ============================================================================

#[test]
fn empty_object_args_defaults_to_cwd() -> anyhow::Result<()> {
    // With empty args, lang should default to scanning "."
    let r = run_json("lang", "{}");
    // Should succeed (defaults to current dir)
    assert_ok(&r)?;
    Ok(())
}

#[test]
fn invalid_json_args_returns_error() -> anyhow::Result<()> {
    let r = run_json("lang", "this is not json");
    let v = assert_err(&r)?;
    assert_eq!(v["error"]["code"], "invalid_json");
    Ok(())
}

#[test]
fn truncated_json_returns_error() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"]"#);
    assert_err(&r)?;
    Ok(())
}

#[test]
fn wrong_type_for_top_returns_error() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"],"top":"not_a_number"}"#);
    let v = assert_err(&r)?;
    assert_eq!(v["error"]["code"], "invalid_settings");
    Ok(())
}

#[test]
fn wrong_type_for_files_returns_error() -> anyhow::Result<()> {
    let r = run_json("lang", r#"{"paths":["src"],"files":"yes"}"#);
    let v = assert_err(&r)?;
    assert_eq!(v["error"]["code"], "invalid_settings");
    Ok(())
}
