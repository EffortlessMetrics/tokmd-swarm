//! A source reached through several roots contributes once to inventory and packing.

use std::{fs, path::Path, time::Duration};

use anyhow::{Context, Result, bail};
use assert_cmd::Command;
use serde_json::{Value, json};
use tempfile::TempDir;

fn source() -> Result<TempDir> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("empty-config"), "")?;
    fs::create_dir_all(dir.path().join("source/src"))?;
    fs::write(dir.path().join("source/src/one.rs"), "fn one() {}\n")?;
    Ok(dir)
}

fn scan(root: &Path, command: &str) -> Command {
    let mut cli = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    for (name, _) in std::env::vars_os() {
        let key = name.to_string_lossy();
        if key.starts_with("TOKMD_") || key.starts_with("GIT_") {
            cli.env_remove(name);
        }
    }
    let config = root.join("empty-config");
    cli.current_dir(root.join("source"))
        .env("TOKMD_CONFIG", &config)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", &config)
        .timeout(Duration::from_secs(30))
        .args(["--no-progress", "--config", "none", command])
        .args([".", "src", "src/one.rs", "src"]);
    cli
}

fn only_row<'a>(receipt: &'a Value, key: &str) -> Result<&'a Value> {
    let Some([row]) = receipt
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
    else {
        bail!("expected exactly one {key} entry in {receipt}");
    };
    Ok(row)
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
        let row = only_row(&receipt, "rows")?;
        assert_one_source(row);
        if command == "export" {
            assert_eq!(row["path"], "src/one.rs");
        } else {
            assert_eq!(receipt["total"]["files"], 1);
            assert_one_source(receipt.get("total").context("missing total")?);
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
        let row = only_row(&saved, files)?;
        assert_eq!(row["path"], "src/one.rs");
        assert_one_source(row);
        assert_eq!(saved["used_tokens"], 10);
    }
    Ok(())
}
