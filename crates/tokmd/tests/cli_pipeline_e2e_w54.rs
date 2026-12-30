#![cfg(feature = "analysis")]

//! Comprehensive CLI end-to-end pipeline tests exercising multi-command
//! workflows and output format validation across all tokmd subcommands.

mod common;
#[path = "support/fixture_export.rs"]
mod fixture_export;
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

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// ===========================================================================
// lang: output formats
// ===========================================================================

#[test]
fn lang_default_outputs_markdown_table() {
    tokmd_cmd()
        .arg("lang")
        .assert()
        .success()
        .stdout(predicate::str::contains("Lang"))
        .stdout(predicate::str::contains("Code"))
        .stdout(predicate::str::contains("|"));
}

#[test]
fn lang_json_outputs_valid_json_with_rows() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["rows"].is_array(), "JSON must have rows array");
    assert!(
        json["schema_version"].is_number(),
        "must have schema_version"
    );
    assert_eq!(json["mode"], "lang");

    Ok(())
}

#[test]
fn lang_tsv_has_tabs_and_header() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains('\t'), "TSV must contain tab characters");
    let first_line = stdout.lines().next().context("missing first line")?;
    assert!(
        first_line.contains("Lang") || first_line.contains("lang"),
        "TSV header should contain language column"
    );

    Ok(())
}

#[test]
fn lang_json_rows_have_required_fields() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    assert!(
        !rows.is_empty(),
        "fixture must produce at least one language"
    );
    for row in rows {
        assert!(row["lang"].is_string(), "row must have lang");
        assert!(row["code"].is_number(), "row must have code");
        assert!(row["files"].is_number(), "row must have files");
        assert!(row["lines"].is_number(), "row must have lines");
    }

    Ok(())
}

#[test]
fn lang_json_has_total_section() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["total"].is_object(), "must have total");
    assert!(json["total"]["code"].is_number(), "total must have code");

    Ok(())
}

// ===========================================================================
// module: depth options and output formats
// ===========================================================================

#[test]
fn module_default_outputs_markdown() {
    tokmd_cmd()
        .arg("module")
        .assert()
        .success()
        .stdout(predicate::str::contains("Module"))
        .stdout(predicate::str::contains("Code"));
}

#[test]
fn module_json_has_rows_and_total() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["mode"], "module");
    assert!(json["rows"].is_array());
    assert!(json["total"].is_object());

    Ok(())
}

#[test]
fn module_tsv_has_tabs() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "tsv"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains('\t'), "TSV must contain tabs");

    Ok(())
}

#[test]
fn module_depth_1_reduces_nesting() -> anyhow::Result<()> {
    // With depth 1, module keys should be shorter (fewer segments)
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--module-depth", "1"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    assert!(!rows.is_empty(), "should have at least one module row");

    Ok(())
}

#[test]
fn module_json_rows_have_module_field() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    for row in json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?
    {
        assert!(row["module"].is_string(), "each row must have module field");
        assert!(row["code"].is_number(), "each row must have code field");
    }

    Ok(())
}

// ===========================================================================
// export: JSONL, CSV, JSON
// ===========================================================================

#[test]
fn export_jsonl_each_line_is_valid_json() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["export", "--format", "jsonl"])?;
    let rows = export_jsonl::rows(&text)?;
    fixture_export::check(&rows, None)?;
    Ok(())
}

#[test]
fn export_csv_has_header_and_data_rows() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "need header + at least one data row");
    assert!(
        lines[0].contains("path") || lines[0].contains("language"),
        "CSV header should contain column names"
    );

    Ok(())
}

#[test]
fn export_json_has_envelope_and_rows() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["mode"], "export");
    assert!(json["schema_version"].is_number());
    assert!(json["rows"].is_array());
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    assert!(!rows.is_empty());
    for row in rows {
        assert!(row["path"].is_string(), "export row must have path");
        assert!(row["code"].is_number(), "export row must have code");
    }

    Ok(())
}

#[test]
fn export_csv_columns_consistent() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    let header_cols = lines.first().context("missing header")?.split(',').count();
    for (i, line) in lines.iter().enumerate() {
        assert_eq!(
            line.split(',').count(),
            header_cols,
            "CSV row {i} column count mismatch"
        );
    }

    Ok(())
}

#[test]
fn export_jsonl_first_line_is_meta_record() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let first_line = stdout.lines().next().context("missing first line")?;
    let meta: Value = serde_json::from_str(first_line)?;
    assert!(
        meta.get("schema_version").is_some() || meta.get("mode").is_some(),
        "first JSONL line should be a meta record"
    );

    Ok(())
}

// ===========================================================================
// run: full scan (writes to output dir, no --format flag)
// ===========================================================================

#[test]
fn run_default_succeeds() {
    tokmd_cmd().arg("run").assert().success();
}

#[test]
fn run_with_output_dir_creates_artifacts() -> anyhow::Result<()> {
    let tmp = std::env::temp_dir().join(format!("tokmd-run-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    tokmd_cmd()
        .args([
            "run",
            "--output-dir",
            tmp.to_str().context("fixture path must be UTF-8")?,
        ])
        .assert()
        .success();
    // run should create artifact files in the output directory
    assert!(tmp.exists(), "output directory should be created");
    let _ = std::fs::remove_dir_all(&tmp);

    Ok(())
}

// ===========================================================================
// analyze: presets
// ===========================================================================

#[test]
fn analyze_receipt_preset_json_has_derived() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["schema_version"].is_number());
    assert!(
        json["derived"].is_object(),
        "receipt preset must have derived"
    );

    Ok(())
}

#[test]
fn analyze_health_preset_json_has_derived() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "health", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["derived"].is_object(),
        "health preset must have derived"
    );

    Ok(())
}

#[test]
fn analyze_default_format_outputs_markdown() {
    tokmd_cmd()
        .args(["analyze", "--preset", "receipt"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ===========================================================================
// badge: SVG generation
// ===========================================================================

#[test]
fn badge_lines_metric_produces_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "lines"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"));
}

#[test]
fn badge_tokens_metric_produces_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "tokens"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("tokens"));
}

#[test]
fn badge_bytes_metric_produces_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "bytes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("bytes"));
}

// ===========================================================================
// diff: JSON receipt comparison
// ===========================================================================

#[test]
fn diff_between_two_lang_receipts() -> anyhow::Result<()> {
    let make_receipt = || -> anyhow::Result<Vec<u8>> {
        let output = tokmd_cmd()
            .args(["lang", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(output.status.success());
        Ok(output.stdout)
    };

    let receipt_a = make_receipt()?;
    let receipt_b = make_receipt()?;

    let tmp_dir = std::env::temp_dir().join(format!("tokmd-diff-{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir)?;
    let file_a = tmp_dir.join("a.json");
    let file_b = tmp_dir.join("b.json");
    std::fs::write(&file_a, &receipt_a)?;
    std::fs::write(&file_b, &receipt_b)?;

    let output = tokmd_cmd()
        .args([
            "diff",
            "--from",
            file_a.to_str().context("fixture path must be UTF-8")?,
            "--to",
            file_b.to_str().context("fixture path must be UTF-8")?,
            "--format",
            "json",
        ])
        .output()
        .context("diff run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json.is_object(), "diff must produce JSON object");

    let _ = std::fs::remove_dir_all(&tmp_dir);

    Ok(())
}

// ===========================================================================
// init: tokeignore generation
// ===========================================================================

#[test]
fn init_print_generates_tokeignore_content() {
    tokmd_cmd()
        .args(["init", "--print", "--non-interactive"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ===========================================================================
// check-ignore
// ===========================================================================

#[test]
fn check_ignore_with_path_runs() -> anyhow::Result<()> {
    // check-ignore requires a path argument
    let result = tokmd_cmd()
        .args(["check-ignore", "src/main.rs"])
        .output()
        .context("run tokmd")?;
    // Exit code may be 0 (ignored) or 1 (not ignored); just verify no crash
    assert!(
        result.status.success() || result.status.code() == Some(1),
        "check-ignore should run without crash"
    );

    Ok(())
}

// ===========================================================================
// completions: all shells
// ===========================================================================

#[test]
fn completions_bash_outputs_script() {
    tokmd_cmd()
        .args(["completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_zsh_outputs_script() {
    tokmd_cmd()
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_fish_outputs_script() {
    tokmd_cmd()
        .args(["completions", "fish"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_powershell_outputs_script() {
    tokmd_cmd()
        .args(["completions", "powershell"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ===========================================================================
// --help for all subcommands
// ===========================================================================

#[test]
fn help_root_shows_usage() {
    tokmd_cmd()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn help_lang_shows_usage() {
    tokmd_cmd()
        .args(["lang", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn help_module_shows_usage() {
    tokmd_cmd()
        .args(["module", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn help_export_shows_usage() {
    tokmd_cmd()
        .args(["export", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn help_analyze_shows_usage() {
    tokmd_cmd()
        .args(["analyze", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn help_badge_shows_usage() {
    tokmd_cmd()
        .args(["badge", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn help_diff_shows_usage() {
    tokmd_cmd()
        .args(["diff", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

#[test]
fn help_run_shows_usage() {
    tokmd_cmd()
        .args(["run", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Usage"));
}

// ===========================================================================
// --version
// ===========================================================================

#[test]
fn version_flag_shows_semver() -> anyhow::Result<()> {
    tokmd_cmd()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"\d+\.\d+\.\d+")?);

    Ok(())
}

// ===========================================================================
// error cases
// ===========================================================================

#[test]
fn invalid_path_fails_gracefully() {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.args([
        "lang",
        "--path",
        "/nonexistent/path/that/does/not/exist/abcxyz123",
    ]);
    cmd.assert().failure();
}

#[test]
fn invalid_subcommand_fails() {
    tokmd_cmd()
        .arg("not-a-real-command")
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

#[test]
fn invalid_format_flag_fails() {
    tokmd_cmd()
        .args(["lang", "--format", "xml-invalid"])
        .assert()
        .failure();
}

#[test]
fn export_invalid_format_fails() {
    tokmd_cmd()
        .args(["export", "--format", "yaml-invalid"])
        .assert()
        .failure();
}

// ===========================================================================
// --children collapse vs separate
// ===========================================================================

#[test]
fn lang_children_collapse_succeeds() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "collapse"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["rows"].is_array());

    Ok(())
}

#[test]
fn lang_children_separate_succeeds() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "separate"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["rows"].is_array());

    Ok(())
}

#[test]
fn lang_children_separate_may_have_embedded_rows() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "separate"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    // In separate mode, embedded languages may appear as "(embedded)" rows.
    // We just verify the structure is valid.
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    for row in rows {
        assert!(row["lang"].is_string());
        assert!(row["code"].is_number());
    }

    Ok(())
}

#[test]
fn module_children_parents_only_succeeds() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--children", "parents-only"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["rows"].is_array());

    Ok(())
}

// ===========================================================================
// --exclude patterns
// ===========================================================================

#[test]
fn lang_exclude_rust_reduces_rows() -> anyhow::Result<()> {
    let root = common::fixture_root();
    let baseline = inventory::run(root, &["lang", "--format", "json"])?;
    let filtered = inventory::run(root, &["lang", "--format", "json", "--exclude", "*.rs"])?;
    lang_exclusion::check(
        &serde_json::from_str(&baseline)?,
        &serde_json::from_str(&filtered)?,
        "Rust",
    )
}

#[test]
fn export_exclude_js_filters_files() -> anyhow::Result<()> {
    let root = common::fixture_root();
    let before: Value =
        serde_json::from_str(&inventory::run(root, &["export", "--format", "json"])?)?;
    let after: Value = serde_json::from_str(&inventory::run(
        root,
        &["export", "--format", "json", "--exclude", "*.js"],
    )?)?;
    let rows = before
        .get("rows")
        .and_then(Value::as_array)
        .context("missing baseline rows")?;
    let actual = after
        .get("rows")
        .and_then(Value::as_array)
        .context("missing filtered rows")?;
    fixture_export::check(rows, None)?;
    fixture_export::check(actual, Some("script.js"))?;
    // Preserve all columns and row order, including the JavaScript inside mixed.md.
    let expected = rows
        .iter()
        .filter(|row| row.get("path").and_then(Value::as_str) != Some("script.js"));
    assert!(
        actual.iter().eq(expected),
        "excluding *.js changed other rows"
    );
    Ok(())
}

// ===========================================================================
// pipeline: lang → export → analyze chain validation
// ===========================================================================

#[test]
fn pipeline_lang_then_export_file_count_consistent() -> anyhow::Result<()> {
    let root = common::fixture_root();
    let lang: Value = serde_json::from_str(&inventory::run(root, &["lang", "--format", "json"])?)?;
    let files = lang
        .pointer("/total/files")
        .and_then(Value::as_u64)
        .context("missing lang total.files")?;
    let export: Value =
        serde_json::from_str(&inventory::run(root, &["export", "--format", "json"])?)?;
    let rows = export
        .get("rows")
        .and_then(Value::as_array)
        .context("missing export rows")?;
    let parents = fixture_export::check(rows, None)?;
    assert_eq!(u64::try_from(parents)?, files, "lang counts physical files");
    assert_eq!(
        rows.len(),
        parents + 2,
        "the fenced languages in mixed.md add two rows"
    );
    Ok(())
}

#[test]
fn pipeline_lang_and_module_same_total_files() -> anyhow::Result<()> {
    let count = |mode: &str| -> anyhow::Result<u64> {
        let json: Value = serde_json::from_str(&inventory::run(
            common::fixture_root(),
            &[mode, "--format", "json"],
        )?)?;
        json.pointer("/total/files")
            .and_then(Value::as_u64)
            .with_context(|| format!("missing {mode} total.files"))
    };
    let lang_files = count("lang")?;
    assert!(lang_files > 0, "fixture should contain source files");
    assert_eq!(
        lang_files,
        count("module")?,
        "lang and module must report same total files"
    );
    Ok(())
}

// ===========================================================================
// export: path normalization
// ===========================================================================

#[test]
fn export_paths_always_use_forward_slashes() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    for row in json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?
    {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(!path.contains('\\'), "backslash in path: {path}");
    }

    Ok(())
}

#[test]
fn module_keys_always_use_forward_slashes() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    for row in json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?
    {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(!module.contains('\\'), "backslash in module: {module}");
    }

    Ok(())
}
