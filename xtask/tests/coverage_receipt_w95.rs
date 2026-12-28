#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

#[test]
fn coverage_receipt_help_mentions_artifact_paths() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["coverage-receipt", "--help"])?;

    assert!(success, "coverage-receipt --help failed. stderr: {stderr}");
    assert!(stdout.contains("--coverage-json"), "stdout: {stdout}");
    assert!(stdout.contains("--coverage-text"), "stdout: {stdout}");
    assert!(stdout.contains("--lcov"), "stdout: {stdout}");
    assert!(stdout.contains("--output"), "stdout: {stdout}");
    Ok(())
}

const REPORTS: [(&str, &str, &str); 3] = [
    ("json", "coverage.json", "{}\n"),
    ("text", "coverage.txt", "coverage\n"),
    ("lcov", "lcov.info", "TN:\nSF:src/lib.rs\nend_of_record\n"),
];

fn generate(dir: &Path, output: &Path) -> Result<(String, String, bool)> {
    Ok(run_xtask(&[
        "coverage-receipt",
        "--coverage-json",
        dir.join("coverage.json")
            .to_str()
            .context("coverage json path")?,
        "--coverage-text",
        dir.join("coverage.txt")
            .to_str()
            .context("coverage text path")?,
        "--lcov",
        dir.join("lcov.info").to_str().context("lcov path")?,
        "--output",
        output.to_str().context("output path")?,
        "--sha",
        "abc123",
    ])?)
}

#[test]
fn coverage_receipt_writes_receipt_for_non_empty_artifacts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let output = dir.join("coverage-receipt.json");
    let mut expected = Vec::new();
    for (kind, name, contents) in REPORTS {
        let path = dir.join(name);
        fs::write(&path, contents)?;
        expected.push(json!({
            "kind": kind,
            "path": path.to_string_lossy().replace('\\', "/"),
            "bytes": contents.len(),
            "non_empty": true,
        }));
    }
    let (stdout, stderr, success) = generate(dir, &output)?;

    assert!(success, "coverage-receipt failed. stderr: {stderr}");
    assert!(
        stdout.contains("coverage receipt written"),
        "stdout: {stdout}"
    );
    let value: Value = serde_json::from_slice(&fs::read(output)?)?;
    assert_eq!(
        value.get("schema"),
        Some(&json!("tokmd.coverage_receipt.v1"))
    );
    assert_eq!(value.get("schema_version"), Some(&json!(1)));
    assert_eq!(value.get("sha"), Some(&json!("abc123")));
    assert_eq!(
        value.get("status"),
        Some(&json!({"ok":true,"missing":[],"empty":[]}))
    );
    assert_eq!(value.get("artifacts"), Some(&Value::Array(expected)));
    Ok(())
}

fn expect_refusal(dir: &Path, output: &Path, invalid: &str, reason: &str) -> Result<()> {
    let (stdout, stderr, success) = generate(dir, output)?;
    assert!(!success, "{invalid} ({reason}) accepted: {stdout}");
    assert!(
        stderr.contains(reason) && stderr.contains(invalid),
        "{stderr}"
    );
    assert!(
        !output.try_exists()?,
        "unexpected receipt for {invalid} ({reason})"
    );
    Ok(())
}

#[test]
fn coverage_receipt_refuses_missing_empty_and_directory_inputs() -> Result<()> {
    for (_, invalid, _) in REPORTS {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let output = dir.join("coverage-receipt.json");
        let path = dir.join(invalid);
        for (_, name, contents) in REPORTS {
            if name != invalid {
                fs::write(dir.join(name), contents)?;
            }
        }
        expect_refusal(dir, &output, invalid, "missing=[\"")?;
        fs::write(&path, "")?;
        expect_refusal(dir, &output, invalid, "empty=[\"")?;
        fs::remove_file(&path)?;
        fs::create_dir(&path)?;
        expect_refusal(dir, &output, invalid, "regular file")?;
    }
    Ok(())
}
