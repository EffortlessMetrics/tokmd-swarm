#![cfg(feature = "analysis")]

//! Wave 69 — deep end-to-end CLI integration tests.
//!
//! ~40 tests covering all major subcommands, output formats, flag combinations,
//! error paths, JSON structure validation, and edge cases.
//! Each test invokes the real `tokmd` binary via `assert_cmd` against hermetic
//! fixture directories.

mod common;
#[path = "support/inventory.rs"]
mod inventory;

use anyhow::Context;
#[path = "support/export_jsonl.rs"]
mod export_jsonl;
#[path = "support/lang_exclusion.rs"]
mod lang_exclusion;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

fn tokmd_bare() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
}

/// Run a command and return stdout as String.
fn stdout_of(cmd: &mut Command) -> anyhow::Result<String> {
    let output = cmd.output().context("failed to run tokmd")?;
    assert!(output.status.success(), "command failed: {:?}", cmd);
    String::from_utf8(output.stdout).context("stdout is not UTF-8")
}

/// Run a command and parse stdout as JSON.
fn json_of(cmd: &mut Command) -> anyhow::Result<Value> {
    let raw = stdout_of(cmd)?;
    serde_json::from_str(&raw).context("stdout is not valid JSON")
}

/// Create a temp dir with mixed-language fixture files and a .git marker.
fn create_mixed_lang_tempdir() -> anyhow::Result<TempDir> {
    let dir = tempfile::tempdir().context("create tempdir")?;

    std::fs::write(
        dir.path().join("main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )?;

    std::fs::write(
        dir.path().join("app.js"),
        "function greet() {\n  console.log('hi');\n}\ngreet();\n",
    )?;

    std::fs::write(
        dir.path().join("lib.py"),
        "def hello():\n    print('hello')\n\nhello()\n",
    )?;

    std::fs::write(
        dir.path().join("README.md"),
        "# Project\n\nA sample project.\n",
    )?;

    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(
        dir.path().join("src").join("util.rs"),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )?;

    std::fs::create_dir_all(dir.path().join("lib"))?;
    std::fs::write(
        dir.path().join("lib").join("helper.js"),
        "module.exports = { help: () => 'ok' };\n",
    )?;

    // .git marker so ignore crate works
    std::fs::create_dir_all(dir.path().join(".git"))?;

    Ok(dir)
}

/// Create a minimal temp dir with a single Rust file.
fn create_minimal_tempdir() -> anyhow::Result<TempDir> {
    let dir = tempfile::tempdir().context("create tempdir")?;
    std::fs::write(dir.path().join("main.rs"), "fn main() {}\n")?;
    std::fs::create_dir_all(dir.path().join(".git"))?;
    Ok(dir)
}

// ===========================================================================
// 1. tokmd lang — mixed language files
// ===========================================================================

#[test]
fn w69_lang_mixed_dir_detects_rust() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    tokmd_bare()
        .arg("lang")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Rust"));

    Ok(())
}

#[test]
fn w69_lang_mixed_dir_detects_javascript() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    tokmd_bare()
        .arg("lang")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("JavaScript"));

    Ok(())
}

#[test]
fn w69_lang_mixed_dir_detects_python() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    tokmd_bare()
        .arg("lang")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Python"));

    Ok(())
}

#[test]
fn w69_lang_mixed_dir_detects_at_least_three_languages() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(tokmd_bare().arg("lang").current_dir(dir.path()))?;
    // Markdown has 0 code lines so it may be omitted; verify we get >= 3 rows
    let data_lines = out
        .lines()
        .filter(|l| l.starts_with('|') && !l.contains("---"))
        .count();
    // Header + total + at least 3 language rows = at least 5
    assert!(
        data_lines >= 5,
        "should detect at least 3 languages, got output:\n{}",
        out
    );

    Ok(())
}

// ===========================================================================
// 2. tokmd lang --format json — valid JSON with schema_version
// ===========================================================================

#[test]
fn w69_lang_json_valid_with_schema_version() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert!(json["schema_version"].is_number());
    assert_eq!(json["mode"], "lang");

    Ok(())
}

#[test]
fn w69_lang_json_rows_have_required_fields() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(rows.len() >= 3, "should detect at least 3 languages");
    for row in rows {
        assert!(row["lang"].is_string(), "each row needs lang");
        assert!(row["code"].is_number(), "each row needs code");
        assert!(row["files"].is_number(), "each row needs files");
    }

    Ok(())
}

#[test]
fn w69_lang_json_has_total() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert!(json["total"].is_object(), "should have total");
    assert!(json["total"]["code"].is_number());

    Ok(())
}

#[test]
fn w69_lang_json_has_args() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert!(json["args"].is_object(), "should have args envelope");

    Ok(())
}

// ===========================================================================
// 3. tokmd lang --format tsv — tab-separated output
// ===========================================================================

#[test]
fn w69_lang_tsv_contains_tabs() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["lang", "--format", "tsv"])
            .current_dir(dir.path()),
    )?;
    assert!(out.contains('\t'), "TSV should contain tab characters");

    Ok(())
}

#[test]
fn w69_lang_tsv_has_header_row() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["lang", "--format", "tsv"])
            .current_dir(dir.path()),
    )?;
    let first_line = out.lines().next().context("at least one line")?;
    assert!(
        first_line.contains("Lang") || first_line.contains("lang"),
        "TSV header should contain language column name"
    );

    Ok(())
}

#[test]
fn w69_lang_tsv_multiple_rows() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["lang", "--format", "tsv"])
            .current_dir(dir.path()),
    )?;
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines.len() >= 4, "should have header + 3+ language rows");

    Ok(())
}

// ===========================================================================
// 4. tokmd module — module breakdown output
// ===========================================================================

#[test]
fn w69_module_default_has_module_column() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    tokmd_bare()
        .arg("module")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Module"))
        .stdout(predicate::str::contains("Code"));

    Ok(())
}

#[test]
fn w69_module_json_has_rows() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["module", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert!(json["rows"].is_array());
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    assert!(!rows.is_empty(), "should have at least one module row");

    Ok(())
}

#[test]
fn w69_module_json_rows_have_module_field() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["module", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    for row in rows {
        assert!(row["module"].is_string(), "each row needs module field");
        assert!(row["code"].is_number(), "each row needs code field");
    }

    Ok(())
}

// ===========================================================================
// 5. tokmd module --module-depth 1 — depth limiting
// ===========================================================================

#[test]
fn w69_module_depth_1_limits_output() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["module", "--format", "json", "--module-depth", "1"])
            .current_dir(dir.path()),
    )?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .filter(|s| !s.is_empty())
            .context("missing or empty row label")?;
        let depth = module.split('/').count();
        assert!(
            depth <= 1,
            "depth-1 module '{}' has {} segments",
            module,
            depth
        );
    }

    Ok(())
}

#[test]
fn w69_module_depth_1_json_valid() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["module", "--format", "json", "--module-depth", "1"])
            .current_dir(dir.path()),
    )?;
    assert!(json["schema_version"].is_number());
    assert_eq!(json["mode"], "module");

    Ok(())
}

// ===========================================================================
// 6. tokmd export --format jsonl — one JSON per line
// ===========================================================================

#[test]
fn w69_export_jsonl_each_line_valid_json() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let text = inventory::run(dir.path(), &["export", "--format", "jsonl"])?;
    let rows = export_jsonl::rows(&text)?;
    let mut actual = Vec::new();
    for row in &rows {
        assert_eq!(row.get("kind").and_then(Value::as_str), Some("parent"));
        let path = row
            .get("path")
            .and_then(Value::as_str)
            .context("missing path")?;
        let lang = row
            .get("lang")
            .and_then(Value::as_str)
            .context("missing language")?;
        actual.push((path, lang));
    }
    actual.sort_unstable();
    assert_eq!(
        actual,
        [
            ("README.md", "Markdown"),
            ("app.js", "JavaScript"),
            ("lib.py", "Python"),
            ("lib/helper.js", "JavaScript"),
            ("main.rs", "Rust"),
            ("src/util.rs", "Rust"),
        ]
    );
    Ok(())
}

#[test]
fn w69_export_jsonl_has_meta_record() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "jsonl"])
            .current_dir(dir.path()),
    )?;
    let first = out.lines().next().context("at least one line")?;
    let v: Value = serde_json::from_str(first).context("meta is JSON")?;
    assert!(
        v.get("schema_version").is_some() || v.get("tool").is_some(),
        "first line should be a meta record"
    );

    Ok(())
}

#[test]
fn w69_export_jsonl_data_rows_have_path() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "jsonl"])
            .current_dir(dir.path()),
    )?;
    let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
    // Skip meta record (first line), check data rows
    for line in lines.iter().skip(1) {
        let v: Value = serde_json::from_str(line)?;
        assert!(
            v.get("path").is_some() || v.get("lang").is_some(),
            "data rows should have path or lang"
        );
    }

    Ok(())
}

// ===========================================================================
// 7. tokmd export --format csv — CSV with header
// ===========================================================================

#[test]
fn w69_export_csv_has_header_and_rows() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "csv"])
            .current_dir(dir.path()),
    )?;
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines.len() >= 2, "should have header + at least one row");

    Ok(())
}

#[test]
fn w69_export_csv_header_has_columns() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "csv"])
            .current_dir(dir.path()),
    )?;
    let header = out.lines().next().context("missing first line")?;
    assert!(
        header.contains("path") || header.contains("lang"),
        "CSV header should contain column names"
    );

    Ok(())
}

#[test]
fn w69_export_csv_rows_are_comma_separated() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "csv"])
            .current_dir(dir.path()),
    )?;
    for line in out.lines() {
        assert!(line.contains(','), "CSV lines should contain commas");
    }

    Ok(())
}

// ===========================================================================
// 8. tokmd --help — expected subcommands
// ===========================================================================

#[test]
fn w69_help_lists_all_subcommands() {
    tokmd_bare()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("lang"))
        .stdout(predicate::str::contains("module"))
        .stdout(predicate::str::contains("export"))
        .stdout(predicate::str::contains("analyze"))
        .stdout(predicate::str::contains("badge"))
        .stdout(predicate::str::contains("run"))
        .stdout(predicate::str::contains("diff"))
        .stdout(predicate::str::contains("context"))
        .stdout(predicate::str::contains("init"))
        .stdout(predicate::str::contains("tools"))
        .stdout(predicate::str::contains("gate"))
        .stdout(predicate::str::contains("completions"))
        .stdout(predicate::str::contains("check-ignore"));
}

#[test]
fn w69_help_contains_usage_section() {
    tokmd_bare()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

// ===========================================================================
// 9. tokmd lang --help — subcommand help
// ===========================================================================

#[test]
fn w69_lang_help_shows_options() {
    tokmd_bare()
        .args(["lang", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--format"))
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn w69_module_help_shows_depth_option() {
    tokmd_bare()
        .args(["module", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--module-depth"));
}

#[test]
fn w69_export_help_shows_format_option() {
    tokmd_bare()
        .args(["export", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--format"))
        .stdout(predicate::str::contains("jsonl").or(predicate::str::contains("csv")));
}

// ===========================================================================
// 10. tokmd --version — verify version output
// ===========================================================================

#[test]
fn w69_version_shows_semver() -> anyhow::Result<()> {
    tokmd_bare()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"\d+\.\d+\.\d+")?);

    Ok(())
}

#[test]
fn w69_version_contains_tokmd() {
    tokmd_bare()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("tokmd"));
}

// ===========================================================================
// 11. tokmd lang --exclude — verify exclude patterns work
// ===========================================================================

fn check_mixed_exclusion(pattern: &str, excluded: &str, remaining: u64) -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let scan = |flags: &[&str]| -> anyhow::Result<Value> {
        let mut args = vec!["lang", "--format", "json"];
        args.extend_from_slice(flags);
        Ok(serde_json::from_str(&inventory::run(dir.path(), &args)?)?)
    };

    // README.md contains only prose. It is a physical file even though the
    // zero-code Markdown language is absent from the collapsed language rows.
    let baseline = scan(&[])?;
    let filtered = scan(&["--exclude", pattern])?;
    assert_eq!(
        baseline.pointer("/total/files").and_then(Value::as_u64),
        Some(6)
    );
    assert_eq!(
        filtered.pointer("/total/files").and_then(Value::as_u64),
        Some(remaining)
    );
    let rows = baseline
        .get("rows")
        .and_then(Value::as_array)
        .context("missing baseline rows")?;
    let mut expected = Vec::new();
    for row in rows {
        let lang = row
            .get("lang")
            .and_then(Value::as_str)
            .context("missing language")?;
        assert_ne!(lang, "Markdown");
        if lang != excluded {
            expected.push(row);
        }
    }
    assert!(!expected.is_empty());
    let actual = filtered
        .get("rows")
        .and_then(Value::as_array)
        .context("missing filtered rows")?;
    assert_eq!(actual.iter().collect::<Vec<_>>(), expected);

    // Add fenced code so Markdown is a positive row as well. Filtering *.rs
    // must preserve code embedded in this Markdown file.
    std::fs::write(dir.path().join("mixed.md"), include_str!("data/mixed.md"))?;
    let baseline = scan(&[])?;
    let filtered = scan(&["--exclude", pattern])?;
    lang_exclusion::check(&baseline, &filtered, excluded)
}

#[test]
fn w69_exclude_md_removes_markdown() -> anyhow::Result<()> {
    check_mixed_exclusion("*.md", "Markdown", 5)
}

#[test]
fn w69_exclude_rs_removes_rust() -> anyhow::Result<()> {
    check_mixed_exclusion("*.rs", "Rust", 4)
}

// ===========================================================================
// 12. tokmd lang default sort — descending by code lines
// ===========================================================================

#[test]
fn w69_lang_json_rows_sorted_by_code_descending() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json: Value =
        serde_json::from_str(&inventory::run(dir.path(), &["lang", "--format", "json"])?)?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing language rows")?;
    let mut codes = Vec::new();
    for row in rows {
        let code = row
            .get("code")
            .and_then(Value::as_u64)
            .context("missing row code")?;
        codes.push(code);
    }
    assert!(codes.len() >= 2, "expected at least two languages");
    assert!(
        codes.is_sorted_by(|a, b| a >= b),
        "codes should be descending: {codes:?}"
    );
    Ok(())
}

// ===========================================================================
// 13. Error cases
// ===========================================================================

#[test]
fn w69_error_nonexistent_directory() -> anyhow::Result<()> {
    let bogus = std::env::temp_dir().join("tokmd_w69_nonexistent_does_not_exist");
    // Pass the nonexistent path as a positional argument
    tokmd_bare()
        .args([
            "lang",
            bogus.to_str().context("fixture path must be UTF-8")?,
        ])
        .assert()
        .failure();

    Ok(())
}

#[test]
fn w69_error_invalid_format_for_lang() {
    tokmd_cmd()
        .args(["lang", "--format", "nonexistent_format_xyz"])
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

#[test]
fn w69_error_invalid_format_for_export() {
    tokmd_cmd()
        .args(["export", "--format", "nonexistent_format_xyz"])
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

#[test]
fn w69_error_unknown_subcommand() {
    tokmd_bare()
        .arg("nonexistent_subcommand_xyz")
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

// ===========================================================================
// 14. tokmd completions — verify generation
// ===========================================================================

#[test]
fn w69_completions_bash_produces_output() {
    tokmd_bare()
        .args(["completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn w69_completions_powershell_produces_output() {
    tokmd_bare()
        .args(["completions", "powershell"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn w69_completions_zsh_produces_output() {
    tokmd_bare()
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn w69_completions_fish_produces_output() {
    tokmd_bare()
        .args(["completions", "fish"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ===========================================================================
// 15. tokmd init — .tokeignore generation
// ===========================================================================

#[test]
fn w69_init_print_generates_tokeignore() {
    tokmd_cmd()
        .args(["init", "--print", "--non-interactive"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn w69_init_print_contains_ignore_patterns() -> anyhow::Result<()> {
    let out = stdout_of(tokmd_cmd().args(["init", "--print", "--non-interactive"]))?;
    assert!(
        out.contains('#') || out.contains("node_modules") || out.contains("target"),
        "init output should contain ignore patterns or comments"
    );

    Ok(())
}

// ===========================================================================
// Additional deep tests — determinism, envelope, cross-command consistency
// ===========================================================================

#[test]
fn w69_lang_default_format_is_markdown_table() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    tokmd_bare()
        .arg("lang")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Lang"))
        .stdout(predicate::str::contains("Code"))
        .stdout(predicate::str::contains("|"));

    Ok(())
}

#[test]
fn w69_module_default_format_is_markdown_table() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    tokmd_bare()
        .arg("module")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("|"));

    Ok(())
}

#[test]
fn w69_lang_json_deterministic_across_runs() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json1 = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    let json2 = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert_eq!(json1["rows"], json2["rows"], "rows should be deterministic");
    assert_eq!(
        json1["total"], json2["total"],
        "total should be deterministic"
    );

    Ok(())
}

#[test]
fn w69_export_jsonl_deterministic_across_runs() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out1 = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "jsonl"])
            .current_dir(dir.path()),
    )?;
    let out2 = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "jsonl"])
            .current_dir(dir.path()),
    )?;
    let lines1: Vec<&str> = out1.lines().filter(|l| !l.trim().is_empty()).collect();
    let lines2: Vec<&str> = out2.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines1.len(),
        lines2.len(),
        "line count should be deterministic"
    );
    // Compare data rows (skip meta which may have timestamps)
    for (l1, l2) in lines1.iter().skip(1).zip(lines2.iter().skip(1)) {
        assert_eq!(l1, l2, "data rows should be deterministic");
    }

    Ok(())
}

#[test]
fn w69_lang_minimal_dir_succeeds() -> anyhow::Result<()> {
    let dir = create_minimal_tempdir()?;
    tokmd_bare()
        .arg("lang")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Rust"));

    Ok(())
}

#[test]
fn w69_module_json_total_present() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["module", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert!(json["total"].is_object(), "total should be present");
    assert!(
        json["total"]["code"].is_number(),
        "total should have code count"
    );

    Ok(())
}

#[test]
fn w69_export_csv_consistent_column_count() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "csv"])
            .current_dir(dir.path()),
    )?;
    let lines: Vec<&str> = out.lines().collect();
    if lines.len() >= 2 {
        let header_cols = lines.first().context("missing header")?.split(',').count();
        for (i, line) in lines.iter().skip(1).enumerate() {
            let cols = line.split(',').count();
            assert_eq!(
                cols,
                header_cols,
                "row {} has {} columns but header has {}",
                i + 1,
                cols,
                header_cols
            );
        }
    }

    Ok(())
}

#[test]
fn w69_lang_json_schema_version_is_positive() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    let sv = json
        .get("schema_version")
        .context("missing schema_version")?
        .as_u64()
        .context("schema_version is u64")?;
    assert!(sv > 0, "schema_version should be positive");

    Ok(())
}

#[test]
fn w69_module_json_schema_version_matches_lang() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let lang_json = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    let mod_json = json_of(
        tokmd_bare()
            .args(["module", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert_eq!(
        lang_json["schema_version"], mod_json["schema_version"],
        "core receipts should share schema_version"
    );

    Ok(())
}

#[test]
fn w69_lang_json_generated_at_present() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let json = json_of(
        tokmd_bare()
            .args(["lang", "--format", "json"])
            .current_dir(dir.path()),
    )?;
    assert!(
        json.get("generated_at_ms").is_some() || json.get("generated_at").is_some(),
        "JSON receipt should have a timestamp field"
    );

    Ok(())
}

#[test]
fn w69_export_jsonl_meta_has_tool_info() -> anyhow::Result<()> {
    let dir = create_mixed_lang_tempdir()?;
    let out = stdout_of(
        tokmd_bare()
            .args(["export", "--format", "jsonl"])
            .current_dir(dir.path()),
    )?;
    let first = out.lines().next().context("at least one line")?;
    let v: Value = serde_json::from_str(first).context("meta is JSON")?;
    assert!(
        v.get("tool").is_some() || v.get("schema_version").is_some(),
        "meta record should have tool info or schema_version"
    );

    Ok(())
}
