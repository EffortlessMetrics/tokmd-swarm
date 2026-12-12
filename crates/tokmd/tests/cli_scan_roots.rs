//! A source reached through several roots contributes once to inventory and packing.

use std::{fs, path::Path, time::Duration};

use anyhow::Result;
use assert_cmd::Command;
use serde_json::{Value, json};
use tempfile::TempDir;

fn source() -> Result<TempDir> {
    let dir = tempfile::tempdir()?;
    fs::create_dir(dir.path().join("src"))?;
    fs::write(dir.path().join("src/one.rs"), "fn one() {}\n")?;
    Ok(dir)
}

fn scan(root: &Path, command: &str) -> Command {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cli.current_dir(root)
        .env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .timeout(Duration::from_secs(30))
        .args(["--no-progress", "--config", "none", command])
        .args([".", "src", "src/one.rs", "src"]);
    cli
}

fn assert_one_source(row: &Value) {
    assert_eq!(row["code"], json!(1));
    assert_eq!(row["lines"], json!(1));
    assert_eq!(row["bytes"], json!(40));
    assert_eq!(row["tokens"], json!(10));
}

#[test]
fn overlapping_roots_do_not_inflate_inventory() -> Result<()> {
    let dir = source()?;
    for command in ["export", "lang", "module"] {
        let output = scan(dir.path(), command)
            .args(["--format", "json"])
            .assert()
            .success();
        let receipt: Value = serde_json::from_slice(&output.get_output().stdout)?;
        assert_eq!(receipt["status"], "complete");
        assert_eq!(receipt["rows"].as_array().map(Vec::len), Some(1));
        assert_one_source(&receipt["rows"][0]);
        if command == "export" {
            assert_eq!(receipt["rows"][0]["path"], "src/one.rs");
        } else {
            assert_eq!(receipt["total"]["files"], 1);
            assert_one_source(&receipt["total"]);
        }
    }
    Ok(())
}

#[test]
fn overlapping_roots_charge_the_rendered_file_once() -> Result<()> {
    let dir = source()?;
    for (command, receipt, files, code) in [
        ("context", "receipt.json", "files", "bundle.txt"),
        ("handoff", "manifest.json", "included_files", "code.txt"),
    ] {
        let output = tempfile::tempdir()?;
        scan(dir.path(), command)
            .args([
                "--no-git",
                "--max-file-pct",
                "1.0",
                "--budget",
                "1000",
                "--output-dir",
            ])
            .arg(output.path())
            .assert()
            .success();
        let saved: Value = serde_json::from_slice(&fs::read(output.path().join(receipt))?)?;
        let bundle = fs::read_to_string(output.path().join(code))?;
        assert_eq!(bundle.matches("fn one() {}").count(), 1);
        assert_eq!(saved[files].as_array().map(Vec::len), Some(1));
        assert_eq!(saved[files][0]["path"], "src/one.rs");
        assert_one_source(&saved[files][0]);
        assert_eq!(saved["used_tokens"], 10);
    }
    Ok(())
}
