#![cfg(feature = "analysis")]

mod common;

use anyhow::Context;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use assert_cmd::Command;
use predicates::prelude::*;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// tokmd lang (default Markdown output)
// ---------------------------------------------------------------------------

#[test]
fn lang_markdown_has_table_header() {
    tokmd_cmd()
        .arg("lang")
        .arg(".")
        .assert()
        .success()
        .stdout(predicate::str::contains("|Lang|"))
        .stdout(predicate::str::contains("|Code|"))
        .stdout(predicate::str::contains("|Tokens|"));
}

#[test]
fn lang_markdown_has_separator_line() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("lang")
        .arg(".")
        .output()
        .context("failed to run tokmd lang")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;

    // Markdown table separators use |---|
    let has_separator = stdout
        .lines()
        .any(|line| line.contains("|---") || line.contains("|:--"));
    assert!(
        has_separator,
        "expected Markdown table separator line in output:\n{stdout}"
    );

    Ok(())
}

#[test]
fn lang_markdown_has_data_rows() {
    // The fixture contains .rs files so Rust must appear as a data row
    tokmd_cmd()
        .arg("lang")
        .arg(".")
        .assert()
        .success()
        .stdout(predicate::str::contains("|Rust|"));
}

#[test]
fn lang_markdown_has_total_row() {
    tokmd_cmd()
        .arg("lang")
        .arg(".")
        .assert()
        .success()
        .stdout(predicate::str::contains("|**Total**|"));
}

// ---------------------------------------------------------------------------
// tokmd module (default Markdown output)
// ---------------------------------------------------------------------------

#[test]
fn module_markdown_has_table_header() {
    tokmd_cmd()
        .arg("module")
        .arg(".")
        .assert()
        .success()
        .stdout(predicate::str::contains("|Module|"))
        .stdout(predicate::str::contains("|Code|"));
}

#[test]
fn module_markdown_has_separator_line() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("module")
        .arg(".")
        .output()
        .context("failed to run tokmd module")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;

    let has_separator = stdout
        .lines()
        .any(|line| line.contains("|---") || line.contains("|:--"));
    assert!(
        has_separator,
        "expected Markdown table separator line in module output:\n{stdout}"
    );

    Ok(())
}

#[test]
fn module_markdown_has_root_row() {
    tokmd_cmd()
        .arg("module")
        .arg(".")
        .assert()
        .success()
        .stdout(predicate::str::contains("|(root)|"));
}

#[test]
fn module_markdown_has_src_row() {
    tokmd_cmd()
        .arg("module")
        .arg(".")
        .assert()
        .success()
        .stdout(predicate::str::contains("|src|"));
}

// ---------------------------------------------------------------------------
// tokmd analyze --preset receipt (default Markdown output)
// ---------------------------------------------------------------------------

#[test]
fn analyze_receipt_markdown_has_sections() {
    tokmd_cmd()
        .arg("analyze")
        .arg("--preset")
        .arg("receipt")
        .arg(".")
        .assert()
        .success()
        // Markdown sections start with ## or ###
        .stdout(predicate::str::contains("##"));
}

#[test]
fn analyze_receipt_markdown_has_derived_metrics() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("analyze")
        .arg("--preset")
        .arg("receipt")
        .arg(".")
        .output()
        .context("failed to run tokmd analyze")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;

    // Receipt preset produces derived metrics section with density/distribution
    let has_table = stdout
        .lines()
        .any(|line| line.contains("|---") || line.contains("|:--"));
    assert!(
        has_table,
        "expected at least one Markdown table in analyze output:\n{stdout}"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// tokmd badge --metric code (SVG output)
// ---------------------------------------------------------------------------

#[test]
fn badge_code_metric_produces_svg() {
    tokmd_cmd()
        .arg("badge")
        .arg("--metric")
        .arg("lines")
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("</svg>"));
}

#[test]
fn badge_code_metric_svg_has_content() {
    tokmd_cmd()
        .arg("badge")
        .arg("--metric")
        .arg("lines")
        .assert()
        .success()
        .stdout(predicate::str::contains("lines"));
}
