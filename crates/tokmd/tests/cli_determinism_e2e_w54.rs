#![cfg(feature = "analysis")]

//! Determinism end-to-end tests verifying that repeated CLI invocations
//! produce identical output.  Timestamps and tool versions are normalized
//! before comparison so that only true non-determinism triggers failures.

mod common;
#[path = "support/inventory.rs"]
mod inventory;

use anyhow::Context;
#[path = "support/row_totals.rs"]
mod row_totals;
use assert_cmd::Command;
use row_totals::check_total;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

/// Normalize non-deterministic envelope fields (timestamps, tool version).
fn normalize_envelope(output: &str) -> anyhow::Result<String> {
    let re_ts = regex::Regex::new(r#""generated_at_ms":\s*\d+"#).context("valid regex")?;
    let s = re_ts
        .replace_all(output, r#""generated_at_ms":0"#)
        .to_string();
    let re_ver = regex::Regex::new(r#"("tool":\s*\{"name":\s*"tokmd",\s*"version":\s*")[^"]+"#)
        .context("valid regex")?;
    Ok(re_ver.replace_all(&s, r#"${1}0.0.0"#).to_string())
}

/// Run a command twice and assert outputs are identical (after normalization).
fn assert_deterministic(args: &[&str], label: &str) -> anyhow::Result<()> {
    let run = || {
        let text = inventory::run(common::fixture_root(), args)
            .with_context(|| format!("{label} failed"))?;
        normalize_envelope(&text)
    };
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "{label} must be byte-stable across runs");

    Ok(())
}

/// Run a command three times and assert all outputs are identical.
fn assert_deterministic_triple(args: &[&str], label: &str) -> anyhow::Result<()> {
    let run = || {
        let text = inventory::run(common::fixture_root(), args)
            .with_context(|| format!("{label} failed"))?;
        normalize_envelope(&text)
    };
    let a = run()?;
    let b = run()?;
    let c = run()?;
    assert_eq!(a, b, "{label} must be stable (run 1 vs 2)");
    assert_eq!(b, c, "{label} must be stable (run 2 vs 3)");

    Ok(())
}

// ===========================================================================
// 1. Format stability: repeated runs produce identical bytes
// ===========================================================================

#[test]
fn lang_json_deterministic() -> anyhow::Result<()> {
    assert_deterministic_triple(&["lang", "--format", "json"], "lang JSON")?;

    Ok(())
}

#[test]
fn lang_md_deterministic() -> anyhow::Result<()> {
    assert_deterministic(&["lang", "--format", "md"], "lang Markdown")?;

    Ok(())
}

#[test]
fn lang_tsv_deterministic() -> anyhow::Result<()> {
    assert_deterministic(&["lang", "--format", "tsv"], "lang TSV")?;

    Ok(())
}

#[test]
fn module_json_deterministic() -> anyhow::Result<()> {
    assert_deterministic_triple(&["module", "--format", "json"], "module JSON")?;

    Ok(())
}

#[test]
fn module_md_deterministic() -> anyhow::Result<()> {
    assert_deterministic(&["module", "--format", "md"], "module Markdown")?;

    Ok(())
}

#[test]
fn module_tsv_deterministic() -> anyhow::Result<()> {
    assert_deterministic(&["module", "--format", "tsv"], "module TSV")?;

    Ok(())
}

#[test]
fn export_jsonl_deterministic() -> anyhow::Result<()> {
    assert_deterministic(&["export", "--format", "jsonl"], "export JSONL")?;

    Ok(())
}

#[test]
fn export_csv_deterministic() -> anyhow::Result<()> {
    assert_deterministic(&["export", "--format", "csv"], "export CSV")?;

    Ok(())
}

#[test]
fn export_json_deterministic() -> anyhow::Result<()> {
    assert_deterministic_triple(&["export", "--format", "json"], "export JSON")?;

    Ok(())
}

#[test]
fn analyze_receipt_json_deterministic() -> anyhow::Result<()> {
    let run = || {
        let text = inventory::run(
            common::fixture_root(),
            &["analyze", "--preset", "receipt", "--format", "json"],
        )?;
        normalize_envelope(&text)
    };
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "analyze receipt JSON must be byte-stable across runs");

    Ok(())
}

#[test]
fn run_default_deterministic() -> anyhow::Result<()> {
    // `run` writes artifacts to a directory; verify it always succeeds
    let run = || -> anyhow::Result<bool> {
        let o = tokmd_cmd().arg("run").output().context("execute run")?;
        Ok(o.status.success())
    };
    assert!(run()?, "run must succeed (first)");
    assert!(run()?, "run must succeed (second)");
    Ok(())
}

// ===========================================================================
// 2. Parsed JSON keys are sorted. Separate byte comparisons above cover wire stability.
// ===========================================================================

#[test]
fn analyze_json_all_keys_recursively_sorted() -> anyhow::Result<()> {
    let text = inventory::run(
        common::fixture_root(),
        &["analyze", "--preset", "receipt", "--format", "json"],
    )?;
    let json: Value = serde_json::from_str(&text)?;
    assert!(
        json.as_object().is_some_and(|m| m.len() >= 2),
        "expected multiple keys in the analysis receipt"
    );
    assert_json_keys_sorted(&json, "root");

    Ok(())
}

fn assert_json_keys_sorted(json: &Value, context: &str) {
    if let Some(obj) = json.as_object() {
        let keys: Vec<&String> = obj.keys().collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "keys not sorted in {context}");
        for (k, v) in obj {
            assert_json_keys_sorted(v, &format!("{context}.{k}"));
        }
    } else if let Some(arr) = json.as_array() {
        for (i, v) in arr.iter().enumerate() {
            assert_json_keys_sorted(v, &format!("{context}[{i}]"));
        }
    }
}

#[test]
fn lang_json_keys_are_sorted() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["lang", "--format", "json"])?;
    let json: Value = serde_json::from_str(&text)?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing rows")?;
    assert!(!rows.is_empty(), "fixture should contain lang rows");
    for row in rows {
        let map = row.as_object().context("missing lang row object")?;
        for key in ["lang", "code", "files"] {
            assert!(map.contains_key(key), "missing {key} in {row}");
        }
        let keys: Vec<&String> = map.keys().collect();
        assert!(keys.len() >= 2, "expected multiple keys in {row}");
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "lang row keys must be sorted");
    }
    Ok(())
}

#[test]
fn module_json_keys_are_sorted() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["module", "--format", "json"])?;
    let json: Value = serde_json::from_str(&text)?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing rows")?;
    assert!(!rows.is_empty(), "fixture should contain module rows");
    for row in rows {
        let map = row.as_object().context("missing module row object")?;
        for key in ["module", "code", "files"] {
            assert!(map.contains_key(key), "missing {key} in {row}");
        }
        let keys: Vec<&String> = map.keys().collect();
        assert!(keys.len() >= 2, "expected multiple keys in {row}");
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "module row keys must be sorted");
    }
    Ok(())
}

#[test]
fn export_json_keys_are_sorted() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["export", "--format", "json"])?;
    let json: Value = serde_json::from_str(&text)?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing rows")?;
    assert!(!rows.is_empty(), "fixture should contain export rows");
    for row in rows {
        let map = row.as_object().context("missing export row object")?;
        for key in ["path", "lang", "kind", "code"] {
            assert!(map.contains_key(key), "missing {key} in {row}");
        }
        let keys: Vec<&String> = map.keys().collect();
        assert!(keys.len() >= 2, "expected multiple keys in {row}");
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "export row keys must be sorted");
    }
    Ok(())
}

#[test]
fn analyze_json_top_level_keys_sorted() -> anyhow::Result<()> {
    let text = inventory::run(
        common::fixture_root(),
        &["analyze", "--preset", "receipt", "--format", "json"],
    )?;
    let json: Value = serde_json::from_str(&text)?;
    {
        let obj = json.as_object().context("missing root object")?;
        assert!(
            obj.len() >= 2,
            "expected multiple keys in the analysis receipt"
        );
        let keys: Vec<&String> = obj.keys().collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted, "analyze top-level keys must be sorted");
    }

    Ok(())
}

// ===========================================================================
// 3. Ordering invariants: descending by code, then by name
// ===========================================================================

#[test]
fn lang_rows_sorted_desc_code_asc_name() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["lang", "--format", "json"])?;
    let json: Value = serde_json::from_str(&text)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(rows.len() >= 2, "expected at least two rows");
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
        let a_lang = left
            .get("lang")
            .context("missing lang")?
            .as_str()
            .context("expected text")?;
        let b_lang = right
            .get("lang")
            .context("missing lang")?
            .as_str()
            .context("expected text")?;
        assert!(
            a_code > b_code || (a_code == b_code && a_lang <= b_lang),
            "lang sort violated: {a_lang}({a_code}) before {b_lang}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn module_rows_sorted_desc_code_asc_name() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["module", "--format", "json"])?;
    let json: Value = serde_json::from_str(&text)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(rows.len() >= 2, "expected at least two rows");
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
        let a_mod = left
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        let b_mod = right
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(
            a_code > b_code || (a_code == b_code && a_mod <= b_mod),
            "module sort violated: {a_mod}({a_code}) before {b_mod}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn export_rows_sorted_desc_code_asc_path() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["export", "--format", "json"])?;
    let json: Value = serde_json::from_str(&text)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(rows.len() >= 2, "expected at least two rows");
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
// 4. Row count stability
// ===========================================================================

#[test]
fn lang_row_count_stable() -> anyhow::Result<()> {
    let count = || -> anyhow::Result<usize> {
        let text = inventory::run(common::fixture_root(), &["lang", "--format", "json"])?;
        let json: Value = serde_json::from_str(&text)?;
        let rows = json
            .get("rows")
            .and_then(Value::as_array)
            .context("missing lang rows")?;
        assert!(!rows.is_empty(), "expected lang rows");
        Ok(rows.len())
    };
    assert_eq!(count()?, count()?, "lang row count must be stable");
    Ok(())
}

#[test]
fn module_row_count_stable() -> anyhow::Result<()> {
    let count = || -> anyhow::Result<usize> {
        let text = inventory::run(common::fixture_root(), &["module", "--format", "json"])?;
        let json: Value = serde_json::from_str(&text)?;
        let rows = json
            .get("rows")
            .and_then(Value::as_array)
            .context("missing module rows")?;
        assert!(!rows.is_empty(), "expected module rows");
        Ok(rows.len())
    };
    assert_eq!(count()?, count()?, "module row count must be stable");
    Ok(())
}

#[test]
fn export_row_count_stable() -> anyhow::Result<()> {
    let count = || -> anyhow::Result<usize> {
        let text = inventory::run(common::fixture_root(), &["export", "--format", "json"])?;
        let json: Value = serde_json::from_str(&text)?;
        let rows = json
            .get("rows")
            .and_then(Value::as_array)
            .context("missing export rows")?;
        assert!(!rows.is_empty(), "expected export rows");
        Ok(rows.len())
    };
    assert_eq!(count()?, count()?, "export row count must be stable");
    Ok(())
}

// ===========================================================================
// 5. Totals consistency
// ===========================================================================

#[test]
fn lang_totals_equal_sum_of_rows() -> anyhow::Result<()> {
    let text = inventory::run(common::fixture_root(), &["lang", "--format", "json"])?;
    let json: Value = serde_json::from_str(&text)?;
    for field in ["code", "lines", "files"] {
        check_total(&json, field)?;
    }
    Ok(())
}

// ===========================================================================
// 6. Timestamp is the only varying field
// ===========================================================================

#[test]
fn lang_json_only_timestamps_vary() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let text = inventory::run(common::fixture_root(), &["lang", "--format", "json"])?;
        let receipt: Value = serde_json::from_str(&text)?;
        assert!(
            receipt
                .get("rows")
                .and_then(Value::as_array)
                .is_some_and(|rows| !rows.is_empty())
        );
        Ok(text)
    };
    let a = run()?;
    let b = run()?;

    // Before normalization they may differ
    let a_norm = normalize_envelope(&a)?;
    let b_norm = normalize_envelope(&b)?;
    assert_eq!(
        a_norm, b_norm,
        "after normalizing timestamps and version, outputs must be identical"
    );
    Ok(())
}

#[test]
fn export_json_only_timestamps_vary() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let text = inventory::run(common::fixture_root(), &["export", "--format", "json"])?;
        let receipt: Value = serde_json::from_str(&text)?;
        assert!(
            receipt
                .get("rows")
                .and_then(Value::as_array)
                .is_some_and(|rows| !rows.is_empty())
        );
        Ok(text)
    };
    let a = run()?;
    let b = run()?;
    let a_norm = normalize_envelope(&a)?;
    let b_norm = normalize_envelope(&b)?;
    assert_eq!(
        a_norm, b_norm,
        "after normalizing timestamps, export outputs must be identical"
    );
    Ok(())
}

#[test]
fn module_json_only_timestamps_vary() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let text = inventory::run(common::fixture_root(), &["module", "--format", "json"])?;
        let receipt: Value = serde_json::from_str(&text)?;
        assert!(
            receipt
                .get("rows")
                .and_then(Value::as_array)
                .is_some_and(|rows| !rows.is_empty())
        );
        Ok(text)
    };
    let a = run()?;
    let b = run()?;
    let a_norm = normalize_envelope(&a)?;
    let b_norm = normalize_envelope(&b)?;
    assert_eq!(
        a_norm, b_norm,
        "after normalizing timestamps, module outputs must be identical"
    );
    Ok(())
}

// ===========================================================================
// 7. Redaction determinism
// ===========================================================================

#[test]
fn redacted_export_deterministic() -> anyhow::Result<()> {
    assert_deterministic(
        &["export", "--format", "json", "--redact", "paths"],
        "redacted export",
    )?;

    Ok(())
}

// ===========================================================================
// 8. Children mode determinism
// ===========================================================================

#[test]
fn children_collapse_deterministic() -> anyhow::Result<()> {
    assert_deterministic(
        &["lang", "--format", "json", "--children", "collapse"],
        "children collapse",
    )?;

    Ok(())
}

#[test]
fn children_separate_deterministic() -> anyhow::Result<()> {
    assert_deterministic(
        &["lang", "--format", "json", "--children", "separate"],
        "children separate",
    )?;

    Ok(())
}
