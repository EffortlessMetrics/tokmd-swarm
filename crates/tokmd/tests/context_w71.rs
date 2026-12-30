//! W71 deep context CLI integration tests.
//!
//! Tests cover: rank-by variants, no-git fallback, compress flag, max-file-pct,
//! max-file-tokens, no-smart-exclude, module-depth, log flag, empty directory,
//! file ordering, and JSON receipt completeness.

mod common;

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

/// Helper: run context --mode json and return parsed receipt.
fn run_context_json(extra: &[&str]) -> anyhow::Result<serde_json::Value> {
    let mut cmd = tokmd_cmd();
    cmd.arg("context").arg("--mode").arg("json");
    for a in extra {
        cmd.arg(a);
    }
    let output = cmd.output().context("context json should succeed")?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).context("parse context receipt")
}

// ===========================================================================
// 1. Rank-by variants
// ===========================================================================

#[test]
fn context_rank_by_code() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--rank-by", "code", "--budget", "10k"])?;
    assert_eq!(parsed["rank_by"].as_str(), Some("code"));

    Ok(())
}

#[test]
fn context_rank_by_tokens() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--rank-by", "tokens", "--budget", "10k"])?;
    assert_eq!(parsed["rank_by"].as_str(), Some("tokens"));

    Ok(())
}

#[test]
fn context_rank_by_hotspot_no_git_fallback() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--rank-by", "hotspot", "--no-git", "--budget", "10k"])?;
    // Should succeed even without git
    let code = run_context_json(&["--rank-by", "code", "--no-git", "--budget", "10k"])?;
    assert_eq!(parsed["budget_tokens"], 10000);
    assert_eq!(parsed["rank_by"], "hotspot");
    assert_eq!(parsed["rank_by_effective"], "code");
    assert!(
        parsed
            .get("fallback_reason")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|s| s.contains("hotspot") && s.contains("git"))
    );
    assert_eq!(
        selection::selected(&parsed, false)?,
        selection::selected(&code, false)?
    );
    assert_eq!(parsed["files"], code["files"]);
    Ok(())
}

#[test]
fn context_rank_by_churn_no_git_fallback() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--rank-by", "churn", "--no-git", "--budget", "10k"])?;
    let code = run_context_json(&["--rank-by", "code", "--no-git", "--budget", "10k"])?;
    assert_eq!(parsed["budget_tokens"], 10000);
    assert_eq!(parsed["rank_by"], "churn");
    assert_eq!(parsed["rank_by_effective"], "code");
    assert!(
        parsed
            .get("fallback_reason")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|s| s.contains("churn") && s.contains("git"))
    );
    assert_eq!(
        selection::selected(&parsed, false)?,
        selection::selected(&code, false)?
    );
    assert_eq!(parsed["files"], code["files"]);
    Ok(())
}

// ===========================================================================
// 2. No-git flag
// ===========================================================================

#[test]
fn context_no_git_flag_succeeds() {
    tokmd_cmd()
        .args(["context", "--mode", "json", "--no-git", "--budget", "10k"])
        .assert()
        .success();
}

#[test]
fn context_no_git_json_still_has_required_fields() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--no-git", "--budget", "10k"])?;
    assert_eq!(parsed["schema_version"].as_u64(), Some(4));
    assert_eq!(parsed["mode"].as_str(), Some("context"));
    assert!(parsed["files"].is_array());

    Ok(())
}

// ===========================================================================
// 3. Compress flag
// ===========================================================================

#[test]
fn context_compress_bundle_mode() -> anyhow::Result<()> {
    let normal = tokmd_cmd()
        .args(["context", "--mode", "bundle", "--budget", "50k"])
        .output()?;

    let compressed = tokmd_cmd()
        .args([
            "context",
            "--mode",
            "bundle",
            "--budget",
            "50k",
            "--compress",
        ])
        .output()?;

    assert!(normal.status.success());
    assert!(compressed.status.success());
    for buffer in [&normal.stdout, &compressed.stdout] {
        let text = std::str::from_utf8(buffer)?;
        assert!(text.contains("// === src/main.rs ==="));
        assert!(text.contains("Hello, world!"));
    }

    // Compressed should be same or smaller
    assert!(
        compressed.stdout.len() <= normal.stdout.len(),
        "compressed ({}) should be <= normal ({})",
        compressed.stdout.len(),
        normal.stdout.len()
    );

    Ok(())
}

// ===========================================================================
// 4. Max-file-pct / max-file-tokens
// ===========================================================================

#[test]
fn context_max_file_pct_accepted() {
    tokmd_cmd()
        .args([
            "context",
            "--mode",
            "json",
            "--budget",
            "10k",
            "--max-file-pct",
            "0.05",
        ])
        .assert()
        .success();
}

#[test]
fn context_max_file_tokens_accepted() {
    tokmd_cmd()
        .args([
            "context",
            "--mode",
            "json",
            "--budget",
            "10k",
            "--max-file-tokens",
            "50",
        ])
        .assert()
        .success();
}

#[test]
fn context_max_file_tokens_limits_individual_files() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--budget", "50k", "--max-file-tokens", "50"])?;
    selection::selected(&parsed, false)?;
    let files = parsed
        .get("files")
        .and_then(serde_json::Value::as_array)
        .context("missing files")?;
    for row in files {
        let raw = row
            .get("tokens")
            .and_then(serde_json::Value::as_u64)
            .context("missing raw tokens")?;
        let charged = match row.get("effective_tokens") {
            Some(value) => value.as_u64().context("invalid effective tokens")?,
            None => raw,
        };
        assert_eq!(charged, raw.min(50));
    }
    let large = files
        .iter()
        .find(|row| row.get("path").and_then(serde_json::Value::as_str) == Some("large.rs"))
        .context("missing large.rs")?;
    assert_eq!(large["tokens"], 110);
    assert_eq!(large["policy"], "head_tail");
    assert_eq!(large["effective_tokens"], 50);
    Ok(())
}

// ===========================================================================
// 5. No-smart-exclude
// ===========================================================================

#[test]
fn context_no_smart_exclude_accepted() {
    tokmd_cmd()
        .args([
            "context",
            "--mode",
            "json",
            "--budget",
            "10k",
            "--no-smart-exclude",
        ])
        .assert()
        .success();
}

// ===========================================================================
// 6. Module depth
// ===========================================================================

#[test]
fn context_module_depth_accepted() {
    tokmd_cmd()
        .args([
            "context",
            "--mode",
            "json",
            "--budget",
            "10k",
            "--module-depth",
            "1",
        ])
        .assert()
        .success();
}

// ===========================================================================
// 7. Log flag
// ===========================================================================

#[test]
fn context_log_flag_creates_logfile() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let log_file = dir.path().join("context.log");

    tokmd_cmd()
        .args(["context", "--mode", "json", "--budget", "5k", "--log"])
        .arg(&log_file)
        .assert()
        .success();

    assert!(log_file.exists(), "log file should be created");
    let content = fs::read_to_string(&log_file)?;
    assert!(!content.trim().is_empty(), "missing log receipt");
    // Log should contain valid JSONL
    for line in content.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let _: serde_json::Value =
            serde_json::from_str(line).context("invalid context log JSONL")?;
    }

    Ok(())
}

// ===========================================================================
// 8. Empty directory handling
// ===========================================================================

#[test]
fn context_empty_directory_succeeds() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let empty = dir.path().join("empty");
    fs::create_dir_all(&empty)?;
    // Create .git marker so ignore crate is happy
    fs::create_dir_all(empty.join(".git"))?;

    let mut cmd = Command::from_std(receipt_cmd::command(&empty));
    cmd.args(["context", "--mode", "json", "--budget", "1k"])
        .arg(&empty)
        .assert()
        .success();

    Ok(())
}

#[test]
fn context_empty_directory_zero_files() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let empty = dir.path().join("empty2");
    fs::create_dir_all(&empty)?;
    fs::create_dir_all(empty.join(".git"))?;

    let output = Command::from_std(receipt_cmd::command(&empty))
        .args(["context", "--mode", "json", "--budget", "1k"])
        .arg(&empty)
        .output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))?;
    assert_eq!(parsed["file_count"].as_u64(), Some(0));
    assert_eq!(parsed["used_tokens"].as_u64(), Some(0));

    Ok(())
}

// ===========================================================================
// 9. File ordering determinism
// ===========================================================================

#[test]
fn context_file_ordering_deterministic() -> anyhow::Result<()> {
    let get_paths = || -> anyhow::Result<Vec<String>> {
        let parsed = run_context_json(&["--budget", "50k"])?;
        selection::selected(&parsed, false)
    };

    let run1 = get_paths()?;
    let run2 = get_paths()?;
    assert_eq!(run1, run2, "file ordering should be deterministic");

    Ok(())
}

// ===========================================================================
// 10. Budget suffix parsing
// ===========================================================================

#[test]
fn context_budget_m_suffix() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--budget", "1m"])?;
    assert_eq!(parsed["budget_tokens"].as_u64(), Some(1_000_000));

    Ok(())
}

#[test]
fn context_budget_plain_number() -> anyhow::Result<()> {
    let parsed = run_context_json(&["--budget", "5000"])?;
    assert_eq!(parsed["budget_tokens"].as_u64(), Some(5000));

    Ok(())
}

// ===========================================================================
// 11. Output to file
// ===========================================================================

#[test]
fn context_output_bundle_to_file() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("bundle_out.txt");

    tokmd_cmd()
        .args(["context", "--mode", "bundle", "--budget", "10k", "--output"])
        .arg(&out_file)
        .assert()
        .success();

    assert!(out_file.exists());
    let content = fs::read_to_string(&out_file)?;
    assert!(!content.is_empty(), "bundle output should not be empty");

    Ok(())
}

// ===========================================================================
// 12. Invalid rank-by rejected
// ===========================================================================

#[test]
fn context_invalid_rank_by_rejected() {
    tokmd_cmd()
        .args(["context", "--mode", "json", "--rank-by", "nonexistent"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}
