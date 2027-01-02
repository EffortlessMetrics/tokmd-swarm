//! Determinism hardening integration tests (wave 45).
//!
//! Complements `determinism.rs` and `determinism_regression.rs` with focused
//! hardening scenarios: multi-run byte stability across 5 consecutive runs,
//! cross-format row-count consistency, recursive JSON key ordering, silent
//! truncation detection, sort-order validation, path normalization in every
//! format, and redaction determinism through the CLI.
//!
//! Run with: `cargo test -p tokmd --test determinism_hardening`

mod common;

use anyhow::Context;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/stability.rs"]
mod stability;
use assert_cmd::Command;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

/// Recursively verify all JSON object keys are in alphabetical order.
fn assert_keys_sorted(v: &Value, path: &str) {
    match v {
        Value::Object(map) => {
            let keys: Vec<&String> = map.keys().collect();
            for [a, b] in keys.array_windows::<2>() {
                assert!(a <= b, "JSON keys not sorted at {path}: {:?} > {:?}", a, b);
            }
            for (k, val) in map {
                assert_keys_sorted(val, &format!("{path}.{k}"));
            }
        }
        Value::Array(arr) => {
            for (i, val) in arr.iter().enumerate() {
                assert_keys_sorted(val, &format!("{path}[{i}]"));
            }
        }
        _ => {}
    }
}

// ===========================================================================
// 1. Five-run byte stability — every JSON-producing command must be identical
// ===========================================================================

#[test]
fn hardening_five_run_lang_json_byte_stable() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["lang", "--format", "json"]);
    let results: Vec<String> = (0..5).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for (i, r) in results.iter().enumerate().skip(1) {
        assert_eq!(&results[0], r, "lang JSON run 0 vs run {i} differ");
    }

    Ok(())
}

#[test]
fn hardening_five_run_module_json_byte_stable() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["module", "--format", "json"]);
    let results: Vec<String> = (0..5).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for (i, r) in results.iter().enumerate().skip(1) {
        assert_eq!(&results[0], r, "module JSON run 0 vs run {i} differ");
    }

    Ok(())
}

#[test]
fn hardening_five_run_export_json_byte_stable() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["export", "--format", "json"]);
    let results: Vec<String> = (0..5).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for (i, r) in results.iter().enumerate().skip(1) {
        assert_eq!(&results[0], r, "export JSON run 0 vs run {i} differ");
    }

    Ok(())
}

// ===========================================================================
// 2. Cross-format row-count consistency (JSON vs JSONL vs CSV)
// ===========================================================================

#[test]
fn hardening_export_row_counts_agree_across_formats() -> anyhow::Result<()> {
    // JSON
    let json_out = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(json_out.status.success(), "command failed: {json_out:?}");
    let json: Value = serde_json::from_slice(&json_out.stdout).context("parse JSON")?;
    let json_rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?
        .len();

    // JSONL — first line is meta envelope, remaining lines are data rows
    let jsonl_out = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run tokmd")?;
    assert!(jsonl_out.status.success(), "command failed: {jsonl_out:?}");
    let jsonl_text = String::from_utf8_lossy(&jsonl_out.stdout);
    let jsonl_rows = jsonl_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter(|l| !l.contains(r#""type":"meta""#))
        .count();

    // CSV — first line is header
    let csv_out = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;
    assert!(csv_out.status.success(), "command failed: {csv_out:?}");
    let csv_text = String::from_utf8_lossy(&csv_out.stdout);
    let csv_rows = csv_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count()
        .saturating_sub(1);

    assert!(json_rows > 0, "expected at least one export row");
    assert_eq!(
        json_rows, jsonl_rows,
        "JSON row count ({json_rows}) != JSONL row count ({jsonl_rows})"
    );
    assert_eq!(
        json_rows, csv_rows,
        "JSON row count ({json_rows}) != CSV row count ({csv_rows})"
    );

    Ok(())
}

// ===========================================================================
// 3. Recursive JSON key ordering (BTreeMap invariant)
// ===========================================================================

#[test]
fn hardening_lang_json_keys_recursively_sorted() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    assert_keys_sorted(&v, "$");

    Ok(())
}

#[test]
fn hardening_module_json_keys_recursively_sorted() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    assert_keys_sorted(&v, "$");

    Ok(())
}

#[test]
fn hardening_export_json_keys_recursively_sorted() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    assert_keys_sorted(&v, "$");

    Ok(())
}

// ===========================================================================
// 4. No silent truncation — row count stable across runs
// ===========================================================================

#[test]
fn hardening_export_no_silent_truncation() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<usize> {
        let o = tokmd_cmd()
            .args(["export", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success(), "command failed: {o:?}");
        let v: Value = serde_json::from_slice(&o.stdout).context("parse")?;
        Ok(v.get("rows")
            .context("missing rows")?
            .as_array()
            .context("rows")?
            .len())
    };
    let counts: Vec<usize> = (0..3).map(|_| run()).collect::<anyhow::Result<_>>()?;
    assert!(counts[0] > 0, "expected at least one row");
    assert_eq!(
        counts[0], counts[1],
        "row count drifted between run 0 and 1"
    );
    assert_eq!(
        counts[1], counts[2],
        "row count drifted between run 1 and 2"
    );

    Ok(())
}

// ===========================================================================
// 5. Sort ordering validation
// ===========================================================================

#[test]
fn hardening_lang_rows_sorted_desc_code_then_asc_name() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;

    assert!(rows.len() >= 2, "fixture must exercise row ordering");
    for [left, right] in rows.array_windows::<2>() {
        let a_code = left
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let b_code = right
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let a_name = left
            .get("lang")
            .context("missing lang")?
            .as_str()
            .context("expected text")?;
        let b_name = right
            .get("lang")
            .context("missing lang")?
            .as_str()
            .context("expected text")?;

        assert!(
            a_code > b_code || (a_code == b_code && a_name <= b_name),
            "lang sort violated: {a_name}({a_code}) before {b_name}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn hardening_module_rows_sorted_desc_code_then_asc_name() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;

    assert!(rows.len() >= 2, "fixture must exercise row ordering");
    for [left, right] in rows.array_windows::<2>() {
        let a_code = left
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let b_code = right
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let a_name = left
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        let b_name = right
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;

        assert!(
            a_code > b_code || (a_code == b_code && a_name <= b_name),
            "module sort violated: {a_name}({a_code}) before {b_name}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn hardening_export_rows_sorted_desc_code_then_asc_path() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;

    assert!(rows.len() >= 2, "fixture must exercise row ordering");
    for [left, right] in rows.array_windows::<2>() {
        let a_code = left
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let b_code = right
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected an unsigned count")?;
        let a_path = left
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        let b_path = right
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;

        assert!(
            a_code > b_code || (a_code == b_code && a_path <= b_path),
            "export sort violated: {a_path}({a_code}) before {b_path}({b_code})"
        );
    }

    Ok(())
}

// ===========================================================================
// 6. Path normalization — no backslashes in any output format
// ===========================================================================

#[test]
fn hardening_export_json_no_backslash_in_paths() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;

    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(!path.contains('\\'), "backslash in export path: {path}");

        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(
            !module.contains('\\'),
            "backslash in export module: {module}"
        );
    }

    Ok(())
}

#[test]
fn hardening_module_json_no_backslash_in_modules() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;

    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(!module.contains('\\'), "backslash in module name: {module}");
    }

    Ok(())
}

#[test]
fn hardening_export_tsv_no_backslash_in_paths() -> anyhow::Result<()> {
    // Export has no TSV format. A failed invocation with empty stdout must
    // never stand in for a successful path check.
    let rejected = tokmd_cmd()
        .args(["export", "--format", "tsv"])
        .output()
        .context("run unsupported export")?;
    assert_eq!(rejected.status.code(), Some(2));
    assert!(rejected.stdout.is_empty());
    let diagnostic = std::str::from_utf8(&rejected.stderr)?;
    assert!(
        diagnostic.contains("invalid value 'tsv'") && diagnostic.contains("--format"),
        "{diagnostic}"
    );

    // Module supports TSV. Force a nested name so a native separator on
    // Windows would change the row even if the command still succeeded.
    let root = tempfile::tempdir()?;
    std::fs::create_dir_all(root.path().join("src/nested"))?;
    std::fs::write(root.path().join("src/nested/lib.rs"), "fn nested() {}\n")?;
    let out = receipt_cmd::command(root.path())
        .args([
            "module",
            "--module-roots",
            "src",
            "--module-depth",
            "2",
            "--format",
            "tsv",
        ])
        .output()
        .context("run module TSV")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let text = std::str::from_utf8(&out.stdout)?;
    let names: Vec<_> = text
        .lines()
        .filter_map(|line| line.split_once('\t').map(|(name, _)| name))
        .collect();
    assert_eq!(names, ["Module", "src/nested", "Total"], "{text}");
    assert!(!text.contains('\\'), "backslash in TSV: {text}");

    Ok(())
}

#[test]
fn hardening_export_csv_no_backslash_in_paths() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "command failed: {out:?}");
    let text = std::str::from_utf8(&out.stdout)?;
    let mut rows = text.lines();
    assert!(
        rows.next()
            .is_some_and(|header| header.starts_with("path,"))
    );
    let mut saw_main = false;
    for line in rows {
        let (path, _) = line.split_once(',').context("missing CSV separator")?;
        let path = path.trim_matches('"');
        assert!(
            !path.is_empty() && !path.contains('\\'),
            "bad CSV path: {path}"
        );
        saw_main |= path == "src/main.rs";
    }
    assert!(saw_main, "missing nested path in CSV: {text}");
    Ok(())
}

// ===========================================================================
// 7. Redaction determinism via CLI
// ===========================================================================

#[test]
fn hardening_redact_produces_deterministic_output() -> anyhow::Result<()> {
    let run = || {
        stability::run(
            common::fixture_root(),
            &["export", "--format", "json", "--redact", "paths"],
        )
    };
    let a = run()?;
    let b = run()?;
    let c = run()?;
    assert_eq!(a, b, "redacted export run 1 vs 2 differ");
    assert_eq!(b, c, "redacted export run 2 vs 3 differ");

    // Verify paths are actually redacted (hashed, not plaintext)
    let v: Value = serde_json::from_str(&a).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert!(!rows.is_empty(), "redacted export must have rows");
    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        // Redacted paths are hex hashes, not readable source paths
        assert!(
            !path.starts_with("src/") && !path.starts_with("script"),
            "path appears unredacted: {path}"
        );
    }

    Ok(())
}
