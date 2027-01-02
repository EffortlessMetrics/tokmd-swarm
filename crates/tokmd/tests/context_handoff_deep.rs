#![cfg(feature = "git")]
//! Deep integration tests for context and handoff CLI pipelines.
//!
//! Covers: context JSON receipt structure, bundle assembly, handoff manifest
//! validation, determinism (same input → identical file selection), budget
//! enforcement, and edge cases.

mod common;

#[path = "support/bundle_checks.rs"]
mod bundle_checks;
#[path = "support/handoff_map.rs"]
mod handoff_map;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/selection.rs"]
mod selection;
use anyhow::Context as _;
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ===========================================================================
// 1. Context JSON receipt: structure validation
// ===========================================================================

#[test]
fn context_json_receipt_has_all_required_fields() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json"])
        .output()
        .context("context json should succeed")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;

    // Top-level fields
    assert_eq!(parsed["schema_version"].as_u64(), Some(4));
    assert!(parsed["generated_at_ms"].is_number());
    assert_eq!(parsed["tool"]["name"].as_str(), Some("tokmd"));
    assert_eq!(parsed["mode"].as_str(), Some("context"));
    assert!(parsed["budget_tokens"].is_number());
    assert!(parsed["used_tokens"].is_number());
    assert!(parsed["utilization_pct"].is_number());
    assert!(parsed["strategy"].is_string());
    assert!(parsed["rank_by"].is_string());
    assert!(parsed["file_count"].is_number());
    assert!(parsed["files"].is_array());

    Ok(())
}

#[test]
fn context_json_file_rows_have_complete_fields() -> anyhow::Result<()> {
    let output = tokmd_cmd().args(["context", "--mode", "json"]).output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let files = parsed
        .get("files")
        .context("missing files")?
        .as_array()
        .context("expected an array")?;
    assert!(!files.is_empty());

    for file in files {
        assert!(file["path"].is_string(), "file should have path");
        assert!(file["module"].is_string(), "file should have module");
        assert!(file["lang"].is_string(), "file should have lang");
        assert!(file["tokens"].is_number(), "file should have tokens");
        assert!(file["code"].is_number(), "file should have code");
        assert!(file["lines"].is_number(), "file should have lines");
        assert!(file["bytes"].is_number(), "file should have bytes");
        assert!(file["value"].is_number(), "file should have value");
    }

    Ok(())
}

#[test]
fn context_json_file_paths_use_forward_slashes() -> anyhow::Result<()> {
    let output = tokmd_cmd().args(["context", "--mode", "json"]).output()?;
    assert!(output.status.success(), "command failed: {output:?}");

    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let files = parsed
        .get("files")
        .context("missing files")?
        .as_array()
        .context("expected an array")?;
    for file in files {
        let path = file
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(
            !path.contains('\\'),
            "path should use forward slashes: {path}"
        );
    }

    Ok(())
}

// ===========================================================================
// 2. Budget enforcement: used_tokens ≤ budget_tokens
// ===========================================================================

#[test]
fn context_budget_is_respected_with_small_budget() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "500"])
        .output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;

    assert_eq!(budget, 500);
    assert!(
        used <= budget,
        "used ({used}) must not exceed budget ({budget})"
    );

    Ok(())
}

#[test]
fn context_budget_is_respected_with_large_budget() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "1m"])
        .output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;

    assert_eq!(budget, 1_000_000);
    assert!(used <= budget);

    Ok(())
}

#[test]
fn context_utilization_pct_is_consistent() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "10000"])
        .output()?;
    assert!(output.status.success(), "command failed: {output:?}");

    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_f64()
        .context("expected a number")?;
    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_f64()
        .context("expected a number")?;
    let pct = parsed
        .get("utilization_pct")
        .context("missing utilization_pct")?
        .as_f64()
        .context("expected a number")?;

    if budget > 0.0 {
        let expected_pct = (used / budget) * 100.0;
        assert!(
            (pct - expected_pct).abs() < 0.1,
            "utilization_pct ({pct}) should be ~{expected_pct}"
        );
    }

    Ok(())
}

// ===========================================================================
// 3. Context bundle assembly
// ===========================================================================

#[test]
fn context_bundle_dir_creates_manifest_and_bundle() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let bundle_dir = dir.path().join("ctx_bundle");

    tokmd_cmd()
        .args(["context", "--bundle-dir"])
        .arg(&bundle_dir)
        .assert()
        .success();

    assert!(bundle_dir.join("manifest.json").exists());
    assert!(bundle_dir.join("bundle.txt").exists());

    Ok(())
}

#[test]
fn context_bundle_manifest_has_valid_schema() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let bundle_dir = dir.path().join("ctx_schema");

    tokmd_cmd()
        .args(["context", "--bundle-dir"])
        .arg(&bundle_dir)
        .assert()
        .success();

    let manifest = fs::read_to_string(bundle_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    assert_eq!(parsed["schema_version"].as_u64(), Some(2));
    assert!(parsed["generated_at_ms"].is_number());
    assert!(parsed["budget_tokens"].is_number());
    assert!(parsed["used_tokens"].is_number());
    assert!(parsed["utilization_pct"].is_number());
    assert!(parsed["file_count"].is_number());
    assert!(parsed["bundle_bytes"].is_number());
    assert!(parsed["included_files"].is_array());

    bundle_checks::verify(
        &bundle_dir,
        &parsed,
        &[
            ("manifest", "manifest.json"),
            ("receipt", "receipt.json"),
            ("bundle", "bundle.txt"),
        ],
    )?;
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(bundle_dir.join("receipt.json"))?)?;
    assert_eq!(receipt["schema_version"], 4);
    let paths = selection::selected(&receipt, false)?;
    assert_eq!(receipt["files"], parsed["included_files"]);
    for key in [
        "file_count",
        "budget_tokens",
        "used_tokens",
        "strategy",
        "rank_by",
        "bundle_audit",
    ] {
        assert_eq!(
            receipt.get(key).with_context(|| format!("missing {key}"))?,
            &parsed[key]
        );
    }
    let text = fs::read_to_string(bundle_dir.join("bundle.txt"))?;
    assert_eq!(parsed["bundle_bytes"], text.len() as u64);
    assert_eq!(parsed["bundle_audit"]["output_bytes"], text.len() as u64);
    bundle_checks::verify_text(&text, &paths, common::fixture_root())?;
    Ok(())
}

#[test]
fn context_bundle_included_files_match_file_count() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let bundle_dir = dir.path().join("ctx_count");

    tokmd_cmd()
        .args(["context", "--bundle-dir"])
        .arg(&bundle_dir)
        .assert()
        .success();

    let manifest = fs::read_to_string(bundle_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    let file_count = parsed
        .get("file_count")
        .context("missing file_count")?
        .as_u64()
        .context("expected an unsigned count")?;
    let included_files = parsed
        .get("included_files")
        .context("missing included_files")?
        .as_array()
        .context("expected an array")?;
    assert_eq!(
        file_count,
        included_files.len() as u64,
        "file_count should match included_files length"
    );

    Ok(())
}

#[test]
fn context_bundle_budget_respected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let bundle_dir = dir.path().join("ctx_budget");

    tokmd_cmd()
        .args(["context", "--bundle-dir"])
        .arg(&bundle_dir)
        .args(["--budget", "1000"])
        .assert()
        .success();

    let manifest = fs::read_to_string(bundle_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    assert!(used <= budget);

    Ok(())
}

// ===========================================================================
// 4. Handoff manifest structure validation
// ===========================================================================

#[test]
fn handoff_manifest_has_all_required_fields() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_fields");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    assert_eq!(parsed["schema_version"].as_u64(), Some(5));
    assert!(parsed["generated_at_ms"].is_number());
    assert_eq!(parsed["tool"]["name"].as_str(), Some("tokmd"));
    assert_eq!(parsed["mode"].as_str(), Some("handoff"));
    assert!(parsed["inputs"].is_array());
    assert!(parsed["output_dir"].is_string());
    assert!(parsed["budget_tokens"].is_number());
    assert!(parsed["used_tokens"].is_number());
    assert!(parsed["utilization_pct"].is_number());
    assert!(parsed["strategy"].is_string());
    assert!(parsed["rank_by"].is_string());
    assert!(parsed["capabilities"].is_array());
    assert!(parsed["artifacts"].is_array());
    assert!(parsed["included_files"].is_array());
    assert!(parsed["excluded_paths"].is_array());
    assert!(parsed["excluded_patterns"].is_array());

    Ok(())
}

#[test]
fn handoff_artifacts_have_expected_names() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_artifacts");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    bundle_checks::verify(
        &out_dir,
        &parsed,
        &[
            ("manifest", "manifest.json"),
            ("code", "code.txt"),
            ("map", "map.jsonl"),
            ("work-order", "work-order.md"),
            ("intelligence", "intelligence.json"),
        ],
    )?;
    selection::selected(&parsed, false)?;
    Ok(())
}

#[test]
fn handoff_artifact_map_has_blake3_hash() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_hash");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    let artifacts = parsed
        .get("artifacts")
        .context("missing artifacts")?
        .as_array()
        .context("expected an array")?;
    let map_artifact = artifacts
        .iter()
        .find(|a| a.get("name").and_then(serde_json::Value::as_str) == Some("map"))
        .context("missing expected row")?;

    assert_eq!(map_artifact["hash"]["algo"].as_str(), Some("blake3"));
    let hash = map_artifact
        .get("hash")
        .context("missing hash")?
        .get("hash")
        .context("missing hash")?
        .as_str()
        .context("expected text")?;
    assert!(!hash.is_empty(), "hash should not be empty");
    assert_eq!(hash.len(), 64, "blake3 hex hash should be 64 chars");

    Ok(())
}

#[test]
fn handoff_produces_expected_files() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_files");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    assert!(out_dir.join("map.jsonl").exists());
    assert!(out_dir.join("intelligence.json").exists());
    assert!(out_dir.join("code.txt").exists());
    assert!(out_dir.join("work-order.md").exists());

    Ok(())
}

#[test]
fn handoff_map_jsonl_lines_are_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_jsonl");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let map = fs::read_to_string(out_dir.join("map.jsonl"))?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(out_dir.join("manifest.json"))?)?;
    let paths = selection::selected(&manifest, false)?;
    assert_eq!(manifest["total_files"], paths.len() as u64);
    handoff_map::check(&map, &paths.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(())
}

#[test]
fn handoff_budget_enforcement() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_budget");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .args(["--budget", "1k"])
        .assert()
        .success();

    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    assert!(
        used <= budget,
        "used ({used}) must not exceed budget ({budget})"
    );

    Ok(())
}

#[test]
fn handoff_included_files_paths_use_forward_slashes() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_paths");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    let included = parsed
        .get("included_files")
        .context("missing included_files")?
        .as_array()
        .context("expected an array")?;
    for file in included {
        let path = file
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(
            !path.contains('\\'),
            "path should use forward slashes: {path}"
        );
    }

    Ok(())
}

// ===========================================================================
// 5. Determinism: repeated runs produce identical file selection
// ===========================================================================

#[test]
fn context_json_determinism_same_file_selection() -> anyhow::Result<()> {
    let get_files = || -> anyhow::Result<Vec<String>> {
        let output = tokmd_cmd()
            .args(["context", "--mode", "json", "--budget", "5000"])
            .output()?;
        assert!(output.status.success(), "command failed: {output:?}");

        let parsed: serde_json::Value =
            serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

        selection::selected(&parsed, false)
    };

    let run1 = get_files()?;
    let run2 = get_files()?;
    assert_eq!(run1, run2, "file selection should be deterministic");

    Ok(())
}

#[test]
fn context_json_determinism_same_token_counts() -> anyhow::Result<()> {
    let get_receipt = || -> anyhow::Result<(u64, u64)> {
        let output = tokmd_cmd()
            .args(["context", "--mode", "json", "--budget", "10000"])
            .output()?;
        assert!(output.status.success(), "command failed: {output:?}");

        let parsed: serde_json::Value =
            serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

        selection::selected(&parsed, false)?;
        let used = parsed
            .get("used_tokens")
            .context("missing used_tokens")?
            .as_u64()
            .context("expected an unsigned count")?;
        let file_count = parsed
            .get("file_count")
            .context("missing file_count")?
            .as_u64()
            .context("expected an unsigned count")?;
        Ok((used, file_count))
    };

    let (used1, count1) = get_receipt()?;
    let (used2, count2) = get_receipt()?;
    assert_eq!(used1, used2, "used_tokens should be deterministic");
    assert_eq!(count1, count2, "file_count should be deterministic");

    Ok(())
}

#[test]
fn handoff_determinism_same_manifest_structure() -> anyhow::Result<()> {
    let get_manifest = || -> anyhow::Result<(Vec<String>, u64)> {
        let dir = tempdir()?;
        let out_dir = dir.path().join("hoff_det");

        tokmd_cmd()
            .args(["handoff", "--out-dir"])
            .arg(&out_dir)
            .args(["--budget", "5k"])
            .assert()
            .success();

        let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
        let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

        let files = selection::selected(&parsed, false)?;
        let used = parsed
            .get("used_tokens")
            .and_then(serde_json::Value::as_u64)
            .context("missing used tokens")?;
        Ok((files, used))
    };

    let (files1, used1) = get_manifest()?;
    let (files2, used2) = get_manifest()?;
    assert_eq!(
        files1, files2,
        "handoff file selection should be deterministic"
    );
    assert_eq!(used1, used2, "handoff used_tokens should be deterministic");

    Ok(())
}

// ===========================================================================
// 6. Strategy variations
// ===========================================================================

#[test]
fn context_greedy_strategy_records_strategy_field() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--strategy", "greedy"])
        .output()?;
    assert!(output.status.success(), "command failed: {output:?}");

    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;
    assert_eq!(parsed["strategy"].as_str(), Some("greedy"));

    Ok(())
}

#[test]
fn context_spread_strategy_records_strategy_field() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--strategy", "spread"])
        .output()?;
    assert!(output.status.success(), "command failed: {output:?}");

    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;
    assert_eq!(parsed["strategy"].as_str(), Some("spread"));

    Ok(())
}

#[test]
fn handoff_greedy_strategy_records_strategy_field() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_greedy");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .args(["--strategy", "greedy"])
        .assert()
        .success();

    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;
    assert_eq!(parsed["strategy"].as_str(), Some("greedy"));

    Ok(())
}

// ===========================================================================
// 7. Edge cases
// ===========================================================================

#[test]
fn context_with_very_small_budget_still_succeeds() {
    tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "1"])
        .assert()
        .success();
}

#[test]
fn context_with_very_small_budget_respects_limit() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "1"])
        .output()?;
    assert!(output.status.success(), "command failed: {output:?}");

    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;

    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    assert!(used <= 1, "used_tokens ({used}) should be ≤ 1");

    Ok(())
}

#[test]
fn handoff_with_no_git_flag_succeeds_and_marks_capability() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_nogit");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .arg("--no-git")
        .assert()
        .success();

    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&manifest)?;

    let caps = parsed
        .get("capabilities")
        .context("missing capabilities")?
        .as_array()
        .context("expected an array")?;
    let git_cap = caps
        .iter()
        .find(|c| c.get("name").and_then(serde_json::Value::as_str) == Some("git"))
        .context("missing expected row")?;
    assert_eq!(git_cap["status"].as_str(), Some("skipped"));

    Ok(())
}

#[test]
fn context_output_to_file_writes_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("ctx_out.json");

    tokmd_cmd()
        .args(["context", "--mode", "json", "--output"])
        .arg(&out_file)
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    let parsed: serde_json::Value = serde_json::from_str(&content)?;
    assert_eq!(parsed["schema_version"].as_u64(), Some(4));

    Ok(())
}

#[test]
fn handoff_force_flag_allows_overwrite() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_force");

    // First run
    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    // Second run without --force fails
    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .failure();

    // Third run with --force succeeds
    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .arg("--force")
        .assert()
        .success();

    Ok(())
}

#[test]
fn context_bundle_mode_outputs_to_stdout() {
    tokmd_cmd()
        .args(["context", "--mode", "bundle"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

// ===========================================================================
// 8. Intelligence file structure (handoff)
// ===========================================================================

#[test]
fn handoff_intelligence_json_has_expected_fields() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_intel");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let intel = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&intel)?;

    // Intelligence fields
    assert!(parsed["tree"].is_string());
    assert!(parsed["tree_depth"].is_number());
    assert!(parsed["warnings"].is_array());

    // Should NOT have envelope fields (those belong to manifest)
    assert!(parsed.get("schema_version").is_none());
    assert!(parsed.get("generated_at_ms").is_none());

    Ok(())
}

#[test]
fn handoff_code_txt_contains_file_markers() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("hoff_code");

    tokmd_cmd()
        .args(["handoff", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .success();

    let code = fs::read_to_string(out_dir.join("code.txt"))?;
    assert!(
        code.contains("// ==="),
        "code.txt should contain file separator markers"
    );

    Ok(())
}
