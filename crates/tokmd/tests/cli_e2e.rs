#![cfg(feature = "analysis")]

//! End-to-end CLI integration tests exercising core commands and flag
//! combinations.  Each test invokes the real `tokmd` binary against a
//! hermetic fixture directory.

mod common;
#[path = "support/fixture_export.rs"]
mod fixture_export;
#[path = "support/inventory.rs"]
mod inventory;

use anyhow::Context;
#[path = "support/export_jsonl.rs"]
mod export_jsonl;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// ---------------------------------------------------------------------------
// badge
// ---------------------------------------------------------------------------

#[test]
fn given_repo_when_badge_then_outputs_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "lines"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"));
}

#[test]
fn given_repo_when_badge_tokens_metric_then_svg_contains_tokens() {
    tokmd_cmd()
        .args(["badge", "--metric", "tokens"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("tokens"));
}

#[test]
fn given_repo_when_badge_bytes_metric_then_svg_contains_bytes() {
    tokmd_cmd()
        .args(["badge", "--metric", "bytes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("bytes"));
}

// ---------------------------------------------------------------------------
// completions
// ---------------------------------------------------------------------------

#[test]
fn given_bash_when_completions_then_outputs_script() {
    tokmd_cmd()
        .args(["completions", "bash"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn given_powershell_when_completions_then_outputs_script() {
    tokmd_cmd()
        .args(["completions", "powershell"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ---------------------------------------------------------------------------
// lang --format json
// ---------------------------------------------------------------------------

#[test]
fn given_repo_when_lang_json_then_valid_json_with_schema() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["schema_version"].is_number());
    assert_eq!(json["mode"], "lang");

    Ok(())
}

#[test]
fn given_repo_when_lang_json_then_rows_have_code_field() -> anyhow::Result<()> {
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
        .context("rows should be an array")?;
    assert!(!rows.is_empty(), "should detect at least one language");
    for row in rows {
        assert!(row["code"].is_number(), "each row should have a code count");
    }

    Ok(())
}

#[test]
fn given_repo_when_lang_tsv_then_tab_separated() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "tsv"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains('\t'),
        "TSV output should contain tab characters"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// module --format json
// ---------------------------------------------------------------------------

#[test]
fn given_repo_when_module_json_then_has_rows() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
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
fn given_repo_when_module_json_then_total_present() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["total"].is_object(), "total should be present");
    assert!(
        json["total"]["code"].is_number(),
        "total should have code count"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// export --format jsonl
// ---------------------------------------------------------------------------

#[test]
fn given_repo_when_export_jsonl_then_each_line_valid() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["export", "--format", "jsonl"])?;
    let rows = export_jsonl::rows(&text)?;
    fixture_export::check(&rows, None)?;
    Ok(())
}

#[test]
fn given_repo_when_export_csv_then_has_header_and_rows() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "should have header + at least one row");
    let header = lines.first().context("missing header")?;
    assert!(
        header.contains("path") || header.contains("language"),
        "CSV header should contain column names"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// init
// ---------------------------------------------------------------------------

#[test]
fn given_when_init_print_then_generates_tokeignore() {
    tokmd_cmd()
        .args(["init", "--print", "--non-interactive"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ---------------------------------------------------------------------------
// tools
// ---------------------------------------------------------------------------

#[test]
fn given_openai_when_tools_then_valid_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "openai"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("functions").is_some(),
        "OpenAI format should have 'functions' key"
    );

    Ok(())
}

#[test]
fn given_anthropic_when_tools_then_valid_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "anthropic"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("tools").is_some(),
        "Anthropic format should have 'tools' key"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// --version
// ---------------------------------------------------------------------------

#[test]
fn given_version_flag_then_shows_semver() -> anyhow::Result<()> {
    tokmd_cmd()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::is_match(r"\d+\.\d+\.\d+")?);

    Ok(())
}

// ---------------------------------------------------------------------------
// analyze
// ---------------------------------------------------------------------------

#[test]
fn given_repo_when_analyze_receipt_json_then_has_derived() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()
        .context("run tokmd")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["schema_version"].is_number());
    assert!(json["derived"].is_object(), "should have derived metrics");

    Ok(())
}

// ---------------------------------------------------------------------------
// lang markdown (default format)
// ---------------------------------------------------------------------------

#[test]
fn given_repo_when_lang_default_then_markdown_table() {
    tokmd_cmd()
        .arg("lang")
        .assert()
        .success()
        .stdout(predicate::str::contains("Lang"))
        .stdout(predicate::str::contains("Code"));
}

// ---------------------------------------------------------------------------
// module markdown (default format)
// ---------------------------------------------------------------------------

#[test]
fn given_repo_when_module_default_then_markdown_table() {
    tokmd_cmd()
        .arg("module")
        .assert()
        .success()
        .stdout(predicate::str::contains("Module"))
        .stdout(predicate::str::contains("Code"));
}
