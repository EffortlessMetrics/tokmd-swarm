#![cfg(feature = "analysis")]

use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, ensure};
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

const EXPORT: &str = r#"{"type":"meta","schema_version":2,"generated_at_ms":321}
{"path":"src/x.rs","module":"src","lang":"Rust","kind":"parent","code":3,"comments":1,"blanks":0,"lines":4,"bytes":50,"tokens":13}
"#;

fn manifest(path: &Path, target: &str) -> Result<()> {
    let receipt = tokmd_types::RunReceipt {
        schema_version: 2,
        generated_at_ms: 123,
        lang_file: "lang.json".into(),
        module_file: "module.json".into(),
        export_file: target.into(),
    };
    fs::write(path, serde_json::to_vec(&receipt)?)?;
    Ok(())
}

fn analyze(input: &Path, format: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .timeout(Duration::from_secs(15))
        .args(["--no-progress", "--config", "none", "analyze"])
        .arg(input)
        .args(["--preset", "receipt", "--no-git", "--format", format]);
    cmd
}

fn check_cycle_then_repair(root: &Path, bad_link: &Path) -> Result<()> {
    let entry = root.join("receipt.json");
    let mut json = analyze(&entry, "json");
    let mut markdown = analyze(root, "md");
    for cmd in [&mut json, &mut markdown] {
        cmd.assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains(bad_link.display().to_string()))
            .stderr(predicate::str::contains("cycle"))
            .stderr(predicate::str::contains("Set export_file"))
            .stderr(predicate::str::contains("network").not())
            .stderr(predicate::str::contains("panicked").not());
    }

    manifest(bad_link, "export.jsonl")?;
    let result = json.assert().success();
    let receipt: Value = serde_json::from_slice(&result.get_output().stdout)?;
    ensure!(receipt["source"]["export_generated_at_ms"] == 321);
    ensure!(receipt["source"]["export_schema_version"] == 2);
    ensure!(
        receipt["source"]["export_path"] == root.join("export.jsonl").to_string_lossy().as_ref()
    );
    ensure!(receipt["derived"]["totals"]["code"] == 3);
    markdown
        .assert()
        .success()
        .stdout(predicate::str::contains("|1|3|1|0|4|50|13|"));
    Ok(())
}

#[test]
fn self_reference_takes_precedence_over_the_sibling_export() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("timeout rate_limit");
    fs::create_dir(&root)?;
    fs::write(root.join("export.jsonl"), EXPORT)?;
    let entry = root.join("receipt.json");
    manifest(&entry, "./receipt.json")?;
    check_cycle_then_repair(&root, &entry)
}

#[test]
fn nested_manifest_resolves_against_the_original_run_directory() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("nested"))?;
    fs::write(root.join("export.jsonl"), EXPORT)?;
    fs::write(root.join("nested/export.jsonl"), "wrong payload")?;
    manifest(&root.join("receipt.json"), "nested/second.JSON")?;
    let second = root.join("nested/second.JSON");
    manifest(&second, "nested/../receipt.json")?;
    check_cycle_then_repair(root, &second)
}

#[cfg(unix)]
#[test]
fn symlink_to_the_manifest_cannot_escape_into_the_source_scanner() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("export.jsonl"), EXPORT)?;
    let entry = root.join("receipt.json");
    for alias in ["alias.json", "alias.rs"] {
        std::os::unix::fs::symlink("receipt.json", root.join(alias))?;
        manifest(&entry, alias)?;
        check_cycle_then_repair(root, &entry)?;
    }
    Ok(())
}

#[test]
fn invalid_manifest_and_payload_errors_are_distinct_from_cycles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let entry = root.join("receipt.json");
    let mut cmd = analyze(root, "json");
    // A direct export is valid, but a run directory requires a real manifest.
    fs::write(&entry, "[]")?;
    cmd.assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("Failed to parse run receipt"));
    analyze(&entry, "json").assert().success();
    manifest(&entry, "payload.json")?;
    cmd.assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("Failed to read"))
        .stderr(predicate::str::contains("payload.json"));
    fs::write(root.join("payload.json"), "{")?;
    cmd.assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("Failed to parse export rows"));
    fs::write(root.join("payload.json"), "[]")?;
    cmd.assert().success();
    Ok(())
}
