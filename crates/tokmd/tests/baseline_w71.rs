#![cfg(feature = "analysis")]

//! W71 deep baseline CLI integration tests.
//!
//! Tests cover: metrics field validation, custom output paths, error cases,
//! determinism, commit field, empty project, and force-overwrite semantics.

mod common;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;

use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

/// Helper: run baseline and return parsed JSON.
fn run_baseline(extra: &[&str]) -> anyhow::Result<serde_json::Value> {
    let dir = tempdir().context("should create temp dir")?;
    let out_file = dir.path().join("baseline.json");

    let mut cmd = tokmd_cmd();
    cmd.arg("baseline")
        .arg("--output")
        .arg(&out_file)
        .arg("--force");
    for a in extra {
        cmd.arg(a);
    }
    cmd.assert().success();

    let content = fs::read_to_string(&out_file).context("should read output file")?;
    serde_json::from_str(&content).context("should parse output JSON")
}

// ===========================================================================
// 1. Metrics field validation
// ===========================================================================

#[test]
fn baseline_metrics_has_total_files() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    let total = parsed
        .get("metrics")
        .context("missing metrics")?
        .get("total_files")
        .context("missing total_files")?
        .as_u64();
    assert!(total.is_some(), "metrics should have total_files");
    // When directory walking is disabled under --no-default-features, empty metrics are valid.
    #[cfg(feature = "walk")]
    assert!(
        total.context("should have total files")? > 0,
        "fixture should have at least one file"
    );

    Ok(())
}

#[test]
fn baseline_metrics_has_function_count() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    assert!(
        parsed["metrics"]["function_count"].is_number(),
        "metrics should have function_count"
    );

    Ok(())
}

#[test]
fn baseline_metrics_has_avg_cyclomatic() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    assert!(
        parsed["metrics"]["avg_cyclomatic"].is_number(),
        "metrics should have avg_cyclomatic"
    );

    Ok(())
}

#[test]
fn baseline_metrics_has_max_cyclomatic() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    assert!(
        parsed["metrics"]["max_cyclomatic"].is_number(),
        "metrics should have max_cyclomatic"
    );

    Ok(())
}

#[test]
fn baseline_metrics_avg_le_max_cyclomatic() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    let avg = parsed
        .get("metrics")
        .context("missing metrics")?
        .get("avg_cyclomatic")
        .context("missing avg_cyclomatic")?
        .as_f64()
        .context("expected a cyclomatic metric")?;
    let max = parsed
        .get("metrics")
        .context("missing metrics")?
        .get("max_cyclomatic")
        .context("missing max_cyclomatic")?
        .as_f64()
        .context("expected a cyclomatic metric")?;
    assert!(
        avg <= max,
        "avg_cyclomatic ({avg}) should be <= max_cyclomatic ({max})"
    );

    Ok(())
}

// ===========================================================================
// 2. Custom output path
// ===========================================================================

#[test]
fn baseline_custom_output_path() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let custom_path = dir.path().join("subdir").join("my_baseline.json");

    // Parent dir must exist for the command to write
    fs::create_dir_all(
        custom_path
            .parent()
            .context("should have parent directory")?,
    )?;

    tokmd_cmd()
        .arg("baseline")
        .arg("--output")
        .arg(&custom_path)
        .arg("--force")
        .assert()
        .success();

    assert!(
        custom_path.exists(),
        "baseline should be written to custom path"
    );

    let content = fs::read_to_string(&custom_path)?;
    let parsed: serde_json::Value = serde_json::from_str(&content)?;
    assert_eq!(parsed["baseline_version"].as_u64(), Some(1));
    Ok(())
}

// ===========================================================================
// 3. Force overwrite semantics
// ===========================================================================

#[test]
fn baseline_without_force_on_existing_file_fails() -> anyhow::Result<()> {
    let dir = tempdir().context("should create temp dir")?;
    let out_file = dir.path().join("baseline.json");

    // First run with --force
    tokmd_cmd()
        .arg("baseline")
        .arg("--output")
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    assert!(out_file.exists());

    // Second run without --force should fail
    tokmd_cmd()
        .arg("baseline")
        .arg("--output")
        .arg(&out_file)
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("exists")
                .or(predicate::str::contains("--force"))
                .or(predicate::str::contains("overwrite")),
        );

    Ok(())
}

#[test]
fn baseline_force_overwrites_existing() -> anyhow::Result<()> {
    let dir = tempdir().context("should create temp dir")?;
    let out_file = dir.path().join("baseline.json");

    // First run
    tokmd_cmd()
        .arg("baseline")
        .arg("--output")
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    // A successful no-op must not pass the overwrite check.
    let first: serde_json::Value = serde_json::from_slice(&fs::read(&out_file)?)?;
    assert_eq!(
        first
            .get("baseline_version")
            .and_then(serde_json::Value::as_u64),
        Some(1)
    );
    fs::write(&out_file, r#"{"sentinel":true}"#)?;

    // Second run with --force should succeed
    tokmd_cmd()
        .arg("baseline")
        .arg("--output")
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let second: serde_json::Value = serde_json::from_slice(&fs::read(&out_file)?)?;
    assert_eq!(
        second
            .get("baseline_version")
            .and_then(serde_json::Value::as_u64),
        Some(1)
    );
    assert!(second.get("sentinel").is_none());
    assert_eq!(
        second
            .pointer("/metrics/total_files")
            .and_then(serde_json::Value::as_u64),
        Some(7)
    );
    Ok(())
}

// ===========================================================================
// 4. Determinism
// ===========================================================================

#[test]
fn baseline_deterministic_metrics() -> anyhow::Result<()> {
    let run1 = run_baseline(&[])?;
    let run2 = run_baseline(&[])?;

    assert_eq!(
        run1["metrics"]["total_files"], run2["metrics"]["total_files"],
        "total_files should be deterministic"
    );
    assert_eq!(
        run1["metrics"]["function_count"], run2["metrics"]["function_count"],
        "function_count should be deterministic"
    );

    Ok(())
}

// ===========================================================================
// 5. Commit field
// ===========================================================================

#[test]
fn baseline_has_commit_field() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    // commit field may be null if fixture has no real git history,
    // but the key should be present
    assert!(
        parsed.get("commit").is_some(),
        "baseline should have commit field"
    );

    Ok(())
}

// ===========================================================================
// 6. Empty project
// ===========================================================================

#[test]
fn baseline_empty_project() -> anyhow::Result<()> {
    let dir = tempdir().context("should create temp dir")?;
    let empty = dir.path().join("empty_proj");
    fs::create_dir_all(&empty).context("should create empty project directory")?;
    fs::create_dir_all(empty.join(".git")).context("should create .git marker")?;

    let out_file = dir.path().join("empty_baseline.json");

    let mut cmd = Command::from_std(receipt_cmd::command(&empty));
    cmd.arg("baseline")
        .arg(&empty)
        .arg("--output")
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let content = fs::read_to_string(&out_file).context("should read output file")?;
    let parsed: serde_json::Value =
        serde_json::from_str(&content).context("should parse output JSON")?;
    assert_eq!(parsed["baseline_version"].as_u64(), Some(1));
    assert_eq!(parsed["metrics"]["total_files"].as_u64(), Some(0));

    Ok(())
}

// ===========================================================================
// 7. Baseline version field
// ===========================================================================

#[test]
fn baseline_version_is_one() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    assert_eq!(parsed["baseline_version"].as_u64(), Some(1));

    Ok(())
}

// ===========================================================================
// 8. Determinism flag (feature-gated)
// ===========================================================================

#[test]
#[cfg(feature = "git")]
fn baseline_determinism_flag_source_hash_format() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let out_file = dir.path().join("det_baseline.json");

    tokmd_cmd()
        .arg("baseline")
        .arg("--determinism")
        .arg("--output")
        .arg(&out_file)
        .arg("--force")
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    let parsed: serde_json::Value = serde_json::from_str(&content)?;

    let det = parsed
        .get("determinism")
        .context("determinism section should be present")?;

    // source_hash should be 64 hex chars (BLAKE3)
    let hash = det
        .get("source_hash")
        .context("missing source_hash")?
        .as_str()
        .context("source hash should be string")?;
    assert_eq!(hash.len(), 64);
    assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));

    // generated_at should be present
    assert!(det["generated_at"].is_string());

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn baseline_determinism_flag_deterministic_hash() -> anyhow::Result<()> {
    let get_hash = || -> anyhow::Result<String> {
        let dir = tempdir().context("should create temp dir")?;
        let out_file = dir.path().join("det.json");

        tokmd_cmd()
            .arg("baseline")
            .arg("--determinism")
            .arg("--output")
            .arg(&out_file)
            .arg("--force")
            .assert()
            .success();

        let content = fs::read_to_string(&out_file).context("should read output file")?;
        let parsed: serde_json::Value =
            serde_json::from_str(&content).context("should parse output JSON")?;
        Ok(parsed
            .get("determinism")
            .context("missing determinism")?
            .get("source_hash")
            .context("missing source_hash")?
            .as_str()
            .context("should succeed")?
            .to_string())
    };

    let hash1 = get_hash()?;
    let hash2 = get_hash()?;
    assert_eq!(hash1, hash2, "source_hash should be deterministic");

    Ok(())
}

// ===========================================================================
// 9. Metrics non-negative
// ===========================================================================

#[test]
fn baseline_metrics_values_non_negative() -> anyhow::Result<()> {
    let parsed = run_baseline(&[])?;
    let m = parsed.get("metrics").context("missing metrics")?;
    assert!(
        m["total_files"].as_u64().is_some(),
        "total_files should be a non-negative integer"
    );
    assert!(
        m["function_count"].as_u64().is_some(),
        "function_count should be a non-negative integer"
    );
    assert!(
        m["avg_cyclomatic"]
            .as_f64()
            .context("expected a cyclomatic metric")?
            >= 0.0
    );
    assert!(
        m["max_cyclomatic"]
            .as_f64()
            .context("expected a cyclomatic metric")?
            >= 0.0
    );

    Ok(())
}
