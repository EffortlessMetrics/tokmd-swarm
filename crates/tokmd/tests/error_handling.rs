#![cfg(feature = "analysis")]

//! E2E tests for CLI error handling scenarios.
//!
//! Validates that tokmd returns non-zero exit codes and helpful error messages
//! when invoked with invalid arguments, nonexistent paths, or other error
//! conditions.  Where the CLI intentionally succeeds gracefully (e.g. empty
//! directories yielding zero-row output) we verify the shape of that output.

mod common;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;

use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// Invalid --format values (caught by clap value_enum)
// ---------------------------------------------------------------------------

#[test]
fn lang_invalid_format_fails() {
    tokmd_cmd()
        .arg("lang")
        .arg("--format")
        .arg("invalid_format")
        .arg(".")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value 'invalid_format'"));
}

#[test]
fn module_invalid_format_fails() {
    tokmd_cmd()
        .arg("module")
        .arg("--format")
        .arg("invalid_format")
        .arg(".")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value 'invalid_format'"));
}

#[test]
fn export_invalid_format_fails() {
    tokmd_cmd()
        .arg("export")
        .arg("--format")
        .arg("invalid_format")
        .arg(".")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value 'invalid_format'"));
}

#[test]
fn analyze_invalid_format_fails() {
    tokmd_cmd()
        .arg("analyze")
        .arg("--format")
        .arg("invalid_format")
        .arg(".")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value 'invalid_format'"));
}

// ---------------------------------------------------------------------------
// Invalid --preset value for analyze / badge
// ---------------------------------------------------------------------------

#[test]
fn analyze_invalid_preset_fails() {
    tokmd_cmd()
        .arg("analyze")
        .arg("--preset")
        .arg("nonexistent")
        .arg(".")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value 'nonexistent'"));
}

#[test]
fn badge_invalid_preset_fails() {
    tokmd_cmd()
        .arg("badge")
        .arg("--preset")
        .arg("nonexistent")
        .arg(".")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value 'nonexistent'"));
}

// ---------------------------------------------------------------------------
// Unknown subcommand
// ---------------------------------------------------------------------------

#[test]
fn unknown_subcommand_fails() {
    tokmd_cmd()
        .arg("this-subcommand-does-not-exist")
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

// ---------------------------------------------------------------------------
// Empty directory — CLI succeeds gracefully with zero totals
// ---------------------------------------------------------------------------

#[test]
fn lang_empty_directory_succeeds_with_zero_totals() -> anyhow::Result<()> {
    let dir = tempdir()?;
    std::fs::create_dir_all(dir.path().join(".git"))?;

    tokmd_cmd()
        .arg("lang")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("|**Total**|0|0|0|0|"));

    Ok(())
}

#[test]
fn module_empty_directory_succeeds_with_zero_totals() -> anyhow::Result<()> {
    let dir = tempdir()?;
    std::fs::create_dir_all(dir.path().join(".git"))?;

    tokmd_cmd()
        .arg("module")
        .current_dir(dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("|**Total**|0|0|0|0|0|0|"));

    Ok(())
}

#[test]
fn export_empty_directory_succeeds_with_meta_only() -> anyhow::Result<()> {
    let dir = tempdir()?;
    std::fs::create_dir_all(dir.path().join(".git"))?;

    // JSONL export should emit only the meta record and no data rows
    let output = tokmd_cmd()
        .arg("export")
        .current_dir(dir.path())
        .output()
        .context("execute tokmd export")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("valid UTF-8")?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "expected only the meta record");
    assert!(lines[0].contains(r#""type":"meta""#));

    Ok(())
}

// ---------------------------------------------------------------------------
// Gate command: missing required arguments
// ---------------------------------------------------------------------------

#[test]
fn gate_missing_receipt_arg_fails() {
    tokmd_cmd()
        .arg("gate")
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

// ---------------------------------------------------------------------------
// Diff command: missing required arguments
// ---------------------------------------------------------------------------

#[test]
fn diff_missing_args_fails() {
    tokmd_cmd()
        .arg("diff")
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

// ---------------------------------------------------------------------------
// Conflicting / unrecognised flags
// ---------------------------------------------------------------------------

#[test]
fn unknown_flag_fails() {
    tokmd_cmd()
        .arg("lang")
        .arg("--this-flag-does-not-exist")
        .assert()
        .failure()
        .stderr(predicate::str::contains("unexpected argument"));
}

// ---------------------------------------------------------------------------
// Gate: nonexistent receipt file
// ---------------------------------------------------------------------------

#[test]
fn gate_nonexistent_receipt_file_fails() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let policy = dir.path().join("policy.toml");
    std::fs::write(
        &policy,
        r#"
[[rules]]
name = "schema-version-exists"
pointer = "/schema_version"
op = "exists"
level = "error"
"#,
    )?;

    tokmd_cmd()
        .arg("gate")
        .arg(dir.path().join("does_not_exist.json"))
        .arg("--policy")
        .arg(&policy)
        .assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("Path not found:"))
        .stderr(predicate::str::contains("does_not_exist.json"));

    Ok(())
}

// ---------------------------------------------------------------------------
// Diff: nonexistent input files
// ---------------------------------------------------------------------------

#[test]
fn diff_nonexistent_files_fails() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run = || Command::from_std(receipt_cmd::command(dir.path()));
    run()
        .args(["diff", "--before", "old.json", "--after", "new.json"])
        .assert()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("unexpected argument '--before'"));

    // Keep the other operand valid so either missing side must be reached.
    let lang = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .assert()
        .success();
    let valid = "current lang.json";
    std::fs::write(dir.path().join(valid), &lang.get_output().stdout)?;
    run()
        .args(["diff", "--from", valid, "--to", valid])
        .assert()
        .success();
    for (from, to, missing) in [
        ("missing old.json", valid, "missing old.json"),
        (valid, "missing new.json", "missing new.json"),
    ] {
        run()
            .args(["diff", "--from", from, "--to", to])
            .assert()
            .code(1)
            .stdout(predicate::str::is_empty())
            .stderr(predicate::str::contains(format!(
                "Failed to load diff source '{missing}'"
            )))
            .stderr(predicate::str::contains("path does not exist"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Lang: invalid --children value
// ---------------------------------------------------------------------------

#[test]
fn lang_invalid_children_mode_fails() {
    tokmd_cmd()
        .arg("lang")
        .arg("--children")
        .arg("invalid_mode")
        .arg(".")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value 'invalid_mode'"));
}
