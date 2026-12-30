#![cfg(feature = "analysis")]

//! Error handling edge-case tests (w70).
//!
//! Validates that tokmd CLI produces correct exit codes, helpful error messages
//! on stderr, and handles invalid inputs gracefully across all subcommands.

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

fn missing_path(command: &str) -> anyhow::Result<()> {
    let root = tempdir()?;
    let missing = "never created.rs";
    // Reject the unsupported spelling separately. A parser error does not
    // prove that the command looked up the missing input.
    let run = || Command::from_std(receipt_cmd::command(root.path()));
    run()
        .args([command, "--path", missing])
        .assert()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("unexpected argument '--path'"));
    run()
        .args([command, missing])
        .assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(format!(
            "Path not found: {missing}"
        )));
    Ok(())
}

// ===========================================================================
// 1. Nonexistent path handling
// ===========================================================================

#[test]
fn lang_nonexistent_path_fails_with_nonzero_exit() -> anyhow::Result<()> {
    missing_path("lang")
}

#[test]
fn module_nonexistent_path_fails_with_nonzero_exit() -> anyhow::Result<()> {
    missing_path("module")
}

#[test]
fn export_nonexistent_path_fails_with_nonzero_exit() -> anyhow::Result<()> {
    missing_path("export")
}

#[test]
fn analyze_nonexistent_path_fails_with_nonzero_exit() -> anyhow::Result<()> {
    missing_path("analyze")
}

#[test]
fn run_nonexistent_path_fails_with_nonzero_exit() -> anyhow::Result<()> {
    missing_path("run")
}

// ===========================================================================
// 2. Invalid format options
// ===========================================================================

#[test]
fn lang_invalid_format_yaml_produces_stderr_error() {
    tokmd_cmd()
        .args(["lang", "--format", "yaml"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value").or(predicate::str::contains("error")));
}

#[test]
fn module_invalid_format_xml_produces_stderr_error() {
    tokmd_cmd()
        .args(["module", "--format", "xml"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value").or(predicate::str::contains("error")));
}

#[test]
fn export_invalid_format_parquet_produces_stderr_error() {
    tokmd_cmd()
        .args(["export", "--format", "parquet"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value").or(predicate::str::contains("error")));
}

// ===========================================================================
// 3. Invalid presets for analyze
// ===========================================================================

#[test]
fn analyze_invalid_preset_bogus_produces_stderr_error() {
    tokmd_cmd()
        .args(["analyze", "--preset", "nonexistent_preset_w70"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

// ===========================================================================
// 4. Non-numeric / invalid flag values
// ===========================================================================

#[test]
fn lang_top_flag_with_non_numeric_value_fails() {
    tokmd_cmd()
        .args(["lang", "--top", "not_a_number"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn module_depth_flag_with_non_numeric_value_fails() {
    tokmd_cmd()
        .args(["module", "--depth", "abc"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn lang_top_flag_with_negative_value_fails() {
    tokmd_cmd()
        .args(["lang", "--top", "-3"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("unexpected argument"));
}

// ===========================================================================
// 5. Unknown subcommand
// ===========================================================================

#[test]
fn unknown_subcommand_fails_with_stderr() {
    tokmd_cmd()
        .arg("nonexistent_subcommand_w70")
        .assert()
        .failure()
        .stderr(predicate::str::contains("Unrecognized subcommand"));
}

// ===========================================================================
// 6. Stderr contains error output (not stdout)
// ===========================================================================

#[test]
fn error_messages_go_to_stderr_not_stdout_for_invalid_format() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "yaml"])
        .output()
        .context("failed to execute")?;

    assert!(!output.status.success());
    assert!(output.stdout.is_empty(), "diagnostics must stay on stderr");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.is_empty(),
        "stderr should contain error message for invalid format"
    );

    Ok(())
}

#[test]
fn error_messages_go_to_stderr_for_unknown_subcommand() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("bogus_cmd_w70")
        .output()
        .context("failed to execute")?;

    assert!(!output.status.success());
    assert!(output.stdout.is_empty(), "diagnostics must stay on stderr");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.is_empty(),
        "stderr should contain error for unknown subcommand"
    );

    Ok(())
}

#[test]
fn error_messages_go_to_stderr_for_nonexistent_path() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let output = Command::from_std(receipt_cmd::command(dir.path()))
        .args(["lang", "not found.rs"])
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        output.stdout.is_empty(),
        "unexpected receipt after an error"
    );
    let stderr = std::str::from_utf8(&output.stderr)?;
    assert!(stderr.contains("Path not found: not found.rs"), "{stderr}");
    assert!(stderr.contains("Verify the input path exists"), "{stderr}");
    Ok(())
}

// ===========================================================================
// 7. Gate CLI error paths
// ===========================================================================

#[test]
fn gate_with_nonexistent_policy_file_fails() {
    tokmd_cmd()
        .args(["gate", "--policy", "nonexistent_policy_w70.toml"])
        .assert()
        .code(2)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "Failed to load policy from nonexistent_policy_w70.toml",
        ));
}

#[test]
fn gate_with_nonexistent_receipt_file_fails() -> anyhow::Result<()> {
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
        .args(["gate", "nonexistent_receipt_w70.json", "--policy"])
        .arg(policy)
        .assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "Path not found: nonexistent_receipt_w70.json",
        ));

    Ok(())
}

// ===========================================================================
// 8. Diff CLI error paths
// ===========================================================================

#[test]
fn diff_missing_required_args_fails() {
    // diff requires at least two receipts/paths to compare
    tokmd_cmd()
        .arg("diff")
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Provide either two positional refs",
        ))
        // The error stays actionable by showing both valid invocation shapes.
        .stderr(predicate::str::contains(
            "tokmd diff --from <old> --to <new>",
        ));
}

// ===========================================================================
// 9. Context CLI error paths
// ===========================================================================

#[test]
fn context_nonexistent_path_fails() -> anyhow::Result<()> {
    missing_path("context")
}

// ===========================================================================
// 10. Badge CLI error paths
// ===========================================================================

#[test]
fn badge_with_invalid_metric_fails() {
    tokmd_cmd()
        .args(["badge", "--metric", "nonexistent_metric_w70"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

// ===========================================================================
// 11. Malformed --exclude patterns (still succeed but produce different results)
// ===========================================================================

#[test]
fn lang_with_empty_exclude_flag_does_not_crash() {
    // Empty exclude should not crash; the command should still work
    tokmd_cmd()
        .args(["lang", "--exclude", ""])
        .assert()
        .success();
}

// ===========================================================================
// 12. Multiple invalid args combined
// ===========================================================================

#[test]
fn multiple_invalid_flags_still_produces_error() {
    tokmd_cmd()
        .args(["lang", "--format", "yaml", "--top", "abc"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn export_with_conflicting_invalid_format_fails() {
    tokmd_cmd()
        .args(["export", "--format", "binary"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

// ===========================================================================
// 13. Exit code is non-zero for all error scenarios
// ===========================================================================

#[test]
fn exit_code_is_nonzero_for_invalid_subcommand() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("invalid_sub_w70")
        .output()
        .context("failed to execute")?;
    assert!(!output.status.success(), "exit code must be non-zero");

    Ok(())
}
