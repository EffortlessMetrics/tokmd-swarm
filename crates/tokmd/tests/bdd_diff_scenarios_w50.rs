#![cfg(feature = "analysis")]

//! BDD-style scenario tests for the `diff` command.
//!
//! Each test follows the Given/When/Then pattern to verify key user-facing
//! workflows of the diff command.

mod common;
#[path = "support/export_jsonl.rs"]
mod export_jsonl;

use anyhow::Context;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

/// Helper: run `tokmd run --output-dir <dir> .` against the fixture root.
fn run_receipt(output_dir: &std::path::Path) {
    tokmd_cmd()
        .args(["run", "--output-dir"])
        .arg(output_dir)
        .arg(".")
        .assert()
        .success();
}

// ---------------------------------------------------------------------------
// Scenario 1: Diff two receipts produces diff output
// ---------------------------------------------------------------------------

#[test]
fn given_two_receipts_when_diff_then_diff_output_produced() -> anyhow::Result<()> {
    // Given: two JSON receipt files from separate runs
    let dir = tempdir().context("should create temp dir")?;
    let run1 = dir.path().join("run1");
    let run2 = dir.path().join("run2");
    run_receipt(&run1);
    run_receipt(&run2);

    // When: I diff them
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.arg("diff")
        .arg("--from")
        .arg(run1.join("receipt.json"))
        .arg("--to")
        .arg(run2.join("receipt.json"))
        .assert()
        // Then: I get a diff receipt with headers
        .success()
        .stdout(predicate::str::contains("## Diff:"));

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 2: Identical receipts show no meaningful changes
// ---------------------------------------------------------------------------

#[test]
fn given_identical_receipts_when_diff_then_no_changes() -> anyhow::Result<()> {
    // Given: two identical receipt files (same run)
    let dir = tempdir().context("should create temp dir")?;
    let run_dir = dir.path().join("run_same");
    run_receipt(&run_dir);

    let receipt = run_dir.join("receipt.json");

    // When: I diff the same receipt against itself
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    let output = cmd
        .args(["diff", "--format", "json", "--from"])
        .arg(&receipt)
        .arg("--to")
        .arg(&receipt)
        .output()
        .context("diff should execute")?;

    // Then: diff shows no changes (all deltas are zero)
    assert!(output.status.success());
    let json: Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))
        .context("diff output should be valid JSON")?;

    check_unchanged(&json)
}

fn check_unchanged(json: &Value) -> anyhow::Result<()> {
    assert_eq!(json.get("mode").and_then(Value::as_str), Some("diff"));
    let rows = json
        .get("diff_rows")
        .and_then(Value::as_array)
        .context("missing diff rows")?;
    assert!(
        rows.is_empty(),
        "identical receipts must have no changed rows: {rows:?}"
    );
    let totals = json.get("totals").context("missing diff totals")?;
    for key in [
        "delta_code",
        "delta_lines",
        "delta_files",
        "delta_bytes",
        "delta_tokens",
    ] {
        assert_eq!(
            totals.get(key).and_then(Value::as_i64),
            Some(0),
            "expected zero for {key}"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 3: Diff JSON format produces valid JSON
// ---------------------------------------------------------------------------

#[test]
fn given_receipts_when_diff_json_then_valid_json() -> anyhow::Result<()> {
    // Given: receipt files
    let dir = tempdir().context("should create temp dir")?;
    let run_dir = dir.path().join("run_json");
    run_receipt(&run_dir);

    let receipt = run_dir.join("receipt.json");

    // When: I diff with --format json
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    let output = cmd
        .args(["diff", "--format", "json", "--from"])
        .arg(&receipt)
        .arg("--to")
        .arg(&receipt)
        .output()
        .context("diff json should execute")?;

    // Then: output is valid JSON
    assert!(output.status.success());
    let _: Value = serde_json::from_str(&String::from_utf8_lossy(&output.stdout))
        .context("diff JSON output should be valid")?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 4: Diff compact mode produces summary table
// ---------------------------------------------------------------------------

#[test]
fn given_receipts_when_diff_compact_then_summary_table() -> anyhow::Result<()> {
    // Given: receipt files
    let dir = tempdir().context("should create temp dir")?;
    let run_dir = dir.path().join("run_compact");
    run_receipt(&run_dir);

    let receipt = run_dir.join("receipt.json");

    // When: I diff with --compact
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.arg("diff")
        .arg("--compact")
        .arg("--from")
        .arg(&receipt)
        .arg("--to")
        .arg(&receipt)
        .assert()
        // Then: output has compact summary table
        .success()
        .stdout(predicate::str::contains("|Metric|Value|"));

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 5: Diff full mode shows summary comparison rows
// ---------------------------------------------------------------------------

#[test]
fn given_receipts_when_diff_full_then_shows_loc_lines_files() -> anyhow::Result<()> {
    // Given: receipt files
    let dir = tempdir().context("should create temp dir")?;
    let run_dir = dir.path().join("run_full");
    run_receipt(&run_dir);

    let receipt = run_dir.join("receipt.json");

    // When: I diff (full mode, default)
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.arg("diff")
        .arg("--from")
        .arg(&receipt)
        .arg("--to")
        .arg(&receipt)
        .assert()
        // Then: output shows LOC, Lines, Files metrics
        .success()
        .stdout(predicate::str::contains("|LOC|"))
        .stdout(predicate::str::contains("|Lines|"))
        .stdout(predicate::str::contains("|Files|"));

    Ok(())
}

#[test]
fn rename_preserves_module_totals_but_moves_the_exported_parent() -> anyhow::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().join("input");
    let src = root.join("src");
    std::fs::create_dir_all(&src)?;
    std::fs::create_dir(root.join(".git"))?;
    std::fs::write(src.join("before.rs"), "fn unchanged() {}\n")?;

    let capture =
        |name: &str, expected: &str, lines: u64| -> anyhow::Result<(std::path::PathBuf, Value)> {
            let dir = tmp.path().join(name);
            let result = receipt_cmd::command(&root)
                .arg("run")
                .arg("--output-dir")
                .arg(&dir)
                .arg(".")
                .output()?;
            assert!(result.status.success(), "run {name} failed: {result:?}");
            let text = std::fs::read_to_string(dir.join("export.jsonl"))?;
            let rows = export_jsonl::rows(&text)?;
            let [parent] = rows.as_slice() else {
                anyhow::bail!("expected one physical file in {name}: {rows:?}")
            };
            assert_eq!(parent.get("kind").and_then(Value::as_str), Some("parent"));
            assert_eq!(parent.get("path").and_then(Value::as_str), Some(expected));
            assert_eq!(parent.get("lang").and_then(Value::as_str), Some("Rust"));
            let contents = std::fs::read(dir.join("module.json"))?;
            let module: Value = serde_json::from_slice(&contents)?;
            let rows = module
                .get("rows")
                .and_then(Value::as_array)
                .context("missing modules")?;
            let [entry] = rows.as_slice() else {
                anyhow::bail!("expected one module in {name}: {rows:?}")
            };
            assert_eq!(entry.get("module").and_then(Value::as_str), Some("src"));
            assert_eq!(entry.get("files").and_then(Value::as_u64), Some(1));
            assert_eq!(parent.get("module").and_then(Value::as_str), Some("src"));
            assert_eq!(entry.get("code").and_then(Value::as_u64), Some(lines));
            assert_eq!(entry.get("lines").and_then(Value::as_u64), Some(lines));
            let total = module.get("total").context("missing module total")?;
            for key in ["code", "lines", "files", "bytes", "tokens"] {
                let n = entry
                    .get(key)
                    .and_then(Value::as_u64)
                    .with_context(|| format!("missing {key} in {name}"))?;
                assert_eq!(
                    total.get(key).and_then(Value::as_u64),
                    Some(n),
                    "{name} module total {key}"
                );
                if key != "files" {
                    assert_eq!(
                        parent.get(key).and_then(Value::as_u64),
                        Some(n),
                        "{name} export {key}"
                    );
                }
            }
            Ok((dir.join("receipt.json"), entry.clone()))
        };
    let (before, original) = capture("original", "src/before.rs", 1)?;
    std::fs::rename(src.join("before.rs"), src.join("after.rs"))?;
    let (after, renamed) = capture("renamed", "src/after.rs", 1)?;
    assert_eq!(original, renamed);
    let compare = |next: &std::path::Path| -> anyhow::Result<Value> {
        let out = receipt_cmd::command(&root)
            .args(["diff", "--format", "json", "--from"])
            .arg(&before)
            .arg("--to")
            .arg(next)
            .output()?;
        assert!(out.status.success(), "diff failed: {out:?}");
        let value: Value = serde_json::from_slice(&out.stdout).context("invalid diff")?;
        assert_eq!(value.get("mode").and_then(Value::as_str), Some("diff"));
        Ok(value)
    };
    let same = compare(&after)?;
    check_unchanged(&same)?;

    std::fs::write(src.join("after.rs"), "fn unchanged() {}\nfn added() {}\n")?;
    let (edited, changed) = capture("edited", "src/after.rs", 2)?;
    assert_eq!(changed.get("code").and_then(Value::as_u64), Some(2));
    let diff = compare(&edited)?;
    let rows = diff
        .get("diff_rows")
        .and_then(Value::as_array)
        .context("missing changed languages")?;
    let [rust] = rows.as_slice() else {
        anyhow::bail!("expected one changed language: {rows:?}")
    };
    assert_eq!(rust.get("lang").and_then(Value::as_str), Some("Rust"));
    assert_eq!(rust.get("delta_code").and_then(Value::as_i64), Some(1));
    for (field, expected) in [
        ("old_code", 1),
        ("new_code", 2),
        ("delta_lines", 1),
        ("delta_files", 0),
    ] {
        assert_eq!(
            rust.get(field).and_then(Value::as_i64),
            Some(expected),
            "{field}"
        );
        assert_eq!(
            diff.get("totals")
                .and_then(|t| t.get(field))
                .and_then(Value::as_i64),
            Some(expected),
            "{field}"
        );
    }
    assert_eq!(
        diff.pointer("/totals/delta_code").and_then(Value::as_i64),
        Some(1)
    );
    Ok(())
}
