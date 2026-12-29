#![cfg(feature = "analysis")]

//! Wave-40 CLI integration tests.
//!
//! End-to-end tests that invoke the real `tokmd` binary and verify
//! stdout output for all major commands and flag combinations.

mod common;

use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// ============================================================================
// 1. tokmd . produces valid markdown to stdout
// ============================================================================

#[test]
fn lang_default_produces_markdown_table() {
    tokmd_cmd()
        .assert()
        .success()
        .stdout(predicate::str::contains("Lang"))
        .stdout(predicate::str::contains("Code"))
        .stdout(predicate::str::contains("|"));
}

#[test]
fn lang_explicit_produces_markdown_table() {
    tokmd_cmd()
        .arg("lang")
        .assert()
        .success()
        .stdout(predicate::str::contains("Lang"))
        .stdout(predicate::str::contains("Code"));
}

// ============================================================================
// 2. tokmd --json produces valid JSON (via lang --format json)
// ============================================================================

#[test]
fn lang_json_is_valid() {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    assert_eq!(json["mode"], "lang");
    assert!(json["schema_version"].is_number());
}

#[test]
fn lang_json_rows_have_required_fields() {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let rows = json["rows"].as_array().expect("rows array");
    assert!(!rows.is_empty());
    for row in rows {
        assert!(row["lang"].is_string());
        assert!(row["code"].is_number());
        assert!(row["files"].is_number());
        assert!(row["lines"].is_number());
    }
}

#[test]
fn lang_json_total_present() {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["total"].is_object());
    assert!(json["total"]["code"].is_number());
    assert!(json["total"]["files"].is_number());
}

// ============================================================================
// 3. tokmd module --depth 2 produces correct depth
// ============================================================================

#[test]
fn module_json_has_correct_depth() {
    let output = tokmd_cmd()
        .args(["module", "--module-depth", "2", "--format", "json"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["mode"], "module");
    assert_eq!(json["module_depth"], 2);
}

#[test]
fn module_depth_1_json() {
    let output = tokmd_cmd()
        .args(["module", "--module-depth", "1", "--format", "json"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["module_depth"], 1);
}

#[test]
fn module_default_markdown() {
    tokmd_cmd()
        .arg("module")
        .assert()
        .success()
        .stdout(predicate::str::contains("Module"))
        .stdout(predicate::str::contains("Code"));
}

// ============================================================================
// 4. tokmd export --format jsonl produces valid JSONL
// ============================================================================

#[test]
fn export_jsonl_each_line_valid_json() {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 2, "need meta + data rows");
    for (i, line) in lines.iter().enumerate() {
        let _: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("line {} invalid JSON: {e}", i + 1));
    }
}

#[test]
fn export_csv_has_header_and_data() {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2);
    assert!(lines[0].contains("path"));
    assert!(lines[0].contains("code"));
}

// ============================================================================
// 5. tokmd analyze --preset receipt produces analysis receipt
// ============================================================================

#[test]
fn analyze_receipt_json_has_derived() {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(json["schema_version"].is_number());
    assert!(json["derived"].is_object());
}

#[test]
fn analyze_receipt_markdown() {
    tokmd_cmd()
        .args(["analyze", "--preset", "receipt"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ============================================================================
// 6. tokmd badge produces valid SVG
// ============================================================================

#[test]
fn badge_lines_outputs_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "lines"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"));
}

#[test]
fn badge_tokens_outputs_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "tokens"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("tokens"));
}

// ============================================================================
// 7. tokmd init produces .tokeignore content
// ============================================================================

#[test]
fn init_print_produces_tokeignore() {
    tokmd_cmd()
        .args(["init", "--print", "--non-interactive"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ============================================================================
// 8. tokmd completions bash produces shell completions
// ============================================================================

#[test]
fn completions_bash_produces_script() {
    tokmd_cmd()
        .args(["completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_powershell_produces_script() {
    tokmd_cmd()
        .args(["completions", "powershell"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_zsh_produces_script() {
    tokmd_cmd()
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ============================================================================
// 9. Idempotent output (run twice, same result)
// ============================================================================

fn receipt_output(mut cmd: Command, mode: &str, format: &str) -> anyhow::Result<Vec<u8>> {
    // Keep the fixture's .gitignore. Neither the user's export settings nor
    // their global or parent ignores should alter the inventory under test.
    let home = tempfile::tempdir()?;
    let config = home.path().join("tokmd.toml");
    std::fs::write(&config, "")?;
    for key in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "APPDATA",
        "LOCALAPPDATA",
    ] {
        cmd.env(key, home.path());
    }
    let output = cmd
        .env("TOKMD_CONFIG", config)
        .env_remove("TOKMD_PROFILE")
        .args([
            "--config",
            "none",
            "--no-ignore-parent",
            mode,
            "--format",
            format,
        ])
        .output()?;
    anyhow::ensure!(
        output.status.success(),
        "{mode} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output.stdout)
}

fn json_receipt(mode: &str) -> anyhow::Result<Value> {
    let mut receipt = serde_json::from_slice(&receipt_output(tokmd_cmd(), mode, "json")?)?;
    strip_volatile(&mut receipt);
    Ok(receipt)
}

#[test]
fn lang_json_idempotent() -> anyhow::Result<()> {
    let first = json_receipt("lang")?;
    assert_eq!(first, json_receipt("lang")?, "language receipt changed");
    assert_eq!(first.get("mode").and_then(Value::as_str), Some("lang"));
    let report: tokmd_types::LangReport = serde_json::from_value(first)?;
    assert_eq!(report.total.files, 7, "expected all seven fixture files");
    let rust = report.rows.iter().find(|row| row.lang == "Rust");
    assert_eq!(rust.map(|row| row.files), Some(3));
    Ok(())
}

#[test]
fn module_json_idempotent() -> anyhow::Result<()> {
    let first = json_receipt("module")?;
    assert_eq!(first, json_receipt("module")?, "module receipt changed");
    assert_eq!(first.get("mode").and_then(Value::as_str), Some("module"));
    let report: tokmd_types::ModuleReport = serde_json::from_value(first)?;
    assert_eq!(report.total.files, 7, "expected all seven fixture files");
    let src = report.rows.iter().find(|row| row.module == "src");
    assert_eq!(src.map(|row| row.files), Some(1));
    Ok(())
}

fn export_jsonl(cmd: Command) -> anyhow::Result<Vec<Value>> {
    let bytes = receipt_output(cmd, "export", "jsonl")?;
    std::str::from_utf8(&bytes)?
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let mut row = serde_json::from_str(line)?;
            strip_volatile(&mut row);
            Ok(row)
        })
        .collect()
}

#[test]
fn receipt_fixture_keeps_only_local_ignore_rules() -> anyhow::Result<()> {
    use std::fs;

    let user = tempfile::tempdir()?;
    let fixture = user.path().join("fixture");
    fs::create_dir_all(fixture.join(".git"))?;
    for name in ["visible.rs", "global.rs", "parent.rs", "ignored.rs"] {
        fs::write(fixture.join(name), "fn example() {}\n")?;
    }
    fs::write(fixture.join(".gitignore"), "ignored.rs\n")?;
    fs::write(user.path().join(".ignore"), "parent.rs\n")?;
    fs::create_dir(user.path().join("git"))?;
    fs::write(user.path().join("git/ignore"), "global.rs\n")?;
    let config = user.path().join("tokmd.toml");
    fs::write(&config, "[view.review]\nmax_rows = 1\nredact = \"paths\"\n")?;

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(fixture)
        .env("TOKMD_CONFIG", config)
        .env("TOKMD_PROFILE", "review")
        .env("XDG_CONFIG_HOME", user.path());
    let receipt = export_jsonl(cmd)?;
    let (meta, rows) = receipt.split_first().context("missing export metadata")?;
    assert_eq!(meta.get("type").and_then(Value::as_str), Some("meta"));
    let mut paths = rows
        .iter()
        .map(|row| {
            row.get("path")
                .and_then(Value::as_str)
                .context("missing row path")
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    paths.sort_unstable();
    assert_eq!(paths, ["global.rs", "parent.rs", "visible.rs"]);
    Ok(())
}

#[test]
fn export_jsonl_idempotent() -> anyhow::Result<()> {
    use tokmd_types::{FileKind, FileRow};

    let first = export_jsonl(tokmd_cmd())?;
    let second = export_jsonl(tokmd_cmd())?;
    assert_eq!(first.len(), second.len());
    for (i, (a, b)) in first.iter().zip(&second).enumerate() {
        assert_eq!(a, b, "JSONL line {i} should be identical");
    }

    // Two metadata-only exports also compare equal. Check the actual inventory.
    let (meta, rows) = first.split_first().context("missing JSONL metadata")?;
    assert_eq!(meta.get("type").and_then(Value::as_str), Some("meta"));
    assert_eq!(meta.get("mode").and_then(Value::as_str), Some("export"));
    let mut parents = Vec::new();
    let mut children = Vec::new();
    for row in rows {
        assert_eq!(row.get("type").and_then(Value::as_str), Some("row"));
        let file: FileRow = serde_json::from_value(row.clone())?;
        match file.kind {
            FileKind::Parent => parents.push(file.path),
            FileKind::Child => children.push((file.path, file.lang)),
        }
    }
    parents.sort();
    children.sort();
    assert_eq!(
        parents,
        [
            "Cargo.toml",
            "README.md",
            "large.rs",
            "mixed.md",
            "script.js",
            "space file.rs",
            "src/main.rs"
        ],
        "expected all seven fixture files"
    );
    assert_eq!(
        children,
        [
            ("mixed.md".to_owned(), "JavaScript".to_owned()),
            ("mixed.md".to_owned(), "Rust".to_owned()),
        ]
    );
    Ok(())
}

// ============================================================================
// 10. Additional coverage
// ============================================================================

#[test]
fn version_flag_shows_semver() {
    tokmd_cmd()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"\d+\.\d+\.\d+").unwrap());
}

#[test]
fn lang_tsv_contains_tabs() {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains('\t'));
}

#[test]
fn export_json_format_valid() {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .expect("run");

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    assert_eq!(json["mode"], "export");
    assert!(json["rows"].is_array());
}

// ============================================================================
// Helpers
// ============================================================================

fn strip_volatile(v: &mut Value) {
    if let Some(obj) = v.as_object_mut() {
        obj.remove("generated_at_ms");
        obj.remove("scan_duration_ms");
        obj.remove("export_generated_at_ms");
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
