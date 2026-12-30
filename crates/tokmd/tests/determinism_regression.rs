#![cfg(feature = "analysis")]

//! Determinism regression tests v2.
//!
//! This module is the definitive regression suite for output determinism.
//! It verifies byte-stability, path normalization, timestamp isolation,
//! and sorting invariants across all receipt-producing commands including
//! `analyze`.
//!
//! Run with: `cargo test -p tokmd --test determinism_regression`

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

/// Assert a completed command exited successfully, surfacing stderr on failure.
///
/// A command that fails (for example an unsupported `--format` value) prints
/// nothing to stdout and exits non-zero, so comparing two empty outputs passes
/// trivially and masks regressions. `assert!` is not a tracked panic-family
/// construct, so this helper adds no no-panic debt.
fn assert_cmd_ok(o: &std::process::Output) {
    assert!(
        o.status.success(),
        "command exited with {:?}: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
}

/// Recursively zero out `generated_at_ms` in a JSON value tree so that
/// structural equality comparison ignores only the timestamp.
fn zero_timestamps(v: &mut Value) {
    match v {
        Value::Object(map) => {
            if let Some(ts) = map.get_mut("generated_at_ms") {
                *ts = Value::Number(0.into());
            }
            if let Some(ts) = map.get_mut("export_generated_at_ms") {
                *ts = Value::Number(0.into());
            }
            for val in map.values_mut() {
                zero_timestamps(val);
            }
        }
        Value::Array(arr) => arr.iter_mut().for_each(zero_timestamps),
        _ => {}
    }
}

// ===========================================================================
// 1. Ordering determinism: byte-identical output across runs
// ===========================================================================

#[test]
fn lang_json_byte_identical_across_runs() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["lang", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(
        a, b,
        "lang --format json must be byte-identical across runs"
    );

    Ok(())
}

#[test]
fn module_json_byte_identical_across_runs() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["module", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(
        a, b,
        "module --format json must be byte-identical across runs"
    );

    Ok(())
}

#[test]
fn export_jsonl_byte_identical_across_runs() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["export", "--format", "jsonl"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(
        a, b,
        "export --format jsonl must be byte-identical across runs"
    );

    Ok(())
}

#[test]
fn analyze_receipt_json_byte_identical_across_runs() -> anyhow::Result<()> {
    let run = || {
        stability::run(
            common::fixture_root(),
            &["analyze", ".", "--preset", "receipt", "--format", "json"],
        )
    };
    let a = run()?;
    let b = run()?;
    assert_eq!(
        a, b,
        "analyze --preset receipt must be byte-identical across runs"
    );

    Ok(())
}

#[test]
fn analyze_integrity_is_stable_across_export_row_orders() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let rows = [
        r#"{"type":"row","path":"a.rs","module":"(root)","lang":"Rust","kind":"parent","code":1,"comments":0,"blanks":0,"lines":1,"bytes":40,"tokens":10}"#,
        r#"{"type":"row","path":"a.rs:x.rs","module":"(root)","lang":"Rust","kind":"parent","code":2,"comments":0,"blanks":0,"lines":2,"bytes":80,"tokens":20}"#,
    ];
    // The complete records sort in this literal order, with no final newline.
    // Derive the oracle from those bytes, independently of the production sort.
    let expected_hash = blake3::hash(b"a.rs:40:1\na.rs:x.rs:80:2")
        .to_hex()
        .to_string();

    for (name, contents) in [
        ("forward.jsonl", format!("{}\n{}\n", rows[0], rows[1])),
        ("reverse.jsonl", format!("{}\n{}\n", rows[1], rows[0])),
    ] {
        let path = dir.path().join(name);
        std::fs::write(&path, contents)?;
        for _ in 0..2 {
            let output = tokmd_cmd()
                .arg("analyze")
                .arg(&path)
                .args(["--preset", "receipt", "--format", "json"])
                .output()?;
            assert_cmd_ok(&output);
            let receipt: Value = serde_json::from_slice(&output.stdout)?;
            assert_eq!(
                receipt["derived"]["integrity"],
                serde_json::json!({"algo": "blake3", "hash": expected_hash, "entries": 2}),
                "integrity must match the canonical bytes for {name}"
            );
        }
    }
    Ok(())
}

// ===========================================================================
// 2. Path normalization: no backslashes in any path field
// ===========================================================================

#[test]
fn export_json_no_backslash_in_path_or_module() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert_cmd_ok(&o);
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;

    for (i, row) in rows.iter().enumerate() {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(!path.contains('\\'), "row[{i}].path has backslash: {path}");
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(
            !module.contains('\\'),
            "row[{i}].module has backslash: {module}"
        );
    }

    Ok(())
}

#[test]
fn module_json_no_backslash_in_module_keys() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert_cmd_ok(&o);
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;

    for (i, row) in rows.iter().enumerate() {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(
            !module.contains('\\'),
            "row[{i}].module has backslash: {module}"
        );
    }

    Ok(())
}

/// Collect all string values from a JSON tree with their key paths.
fn collect_path_like_strings(v: &Value, out: &mut Vec<(String, String)>, prefix: &str) {
    match v {
        Value::String(s) => out.push((prefix.to_string(), s.clone())),
        Value::Object(map) => {
            for (k, val) in map {
                collect_path_like_strings(val, out, &format!("{prefix}.{k}"));
            }
        }
        Value::Array(arr) => {
            for (i, val) in arr.iter().enumerate() {
                collect_path_like_strings(val, out, &format!("{prefix}[{i}]"));
            }
        }
        _ => {}
    }
}

#[test]
fn analyze_json_no_backslash_in_path_fields() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

    let mut strings = Vec::new();
    collect_path_like_strings(&json, &mut strings, "");
    for (key, val) in &strings {
        if key.contains("path") || key.contains("root") || key.contains("dir") {
            assert!(
                !val.contains('\\'),
                "path-like field {key} contains backslash: {val}"
            );
        }
    }

    Ok(())
}

#[test]
fn lang_json_no_backslash_in_path_fields() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert_cmd_ok(&o);
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

    let mut strings = Vec::new();
    collect_path_like_strings(&json, &mut strings, "");
    for (key, val) in &strings {
        if key.contains("path") || key.contains("root") || key.contains("dir") {
            assert!(
                !val.contains('\\'),
                "path-like field {key} contains backslash: {val}"
            );
        }
    }

    Ok(())
}

// ===========================================================================
// 3. Timestamp stability: generated_at_ms is the ONLY varying field
// ===========================================================================

#[test]
fn lang_timestamp_is_only_nondeterministic_field() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<Value> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        serde_json::from_slice::<Value>(&o.stdout).context("valid JSON")
    };
    let mut a = run()?;
    let mut b = run()?;

    assert!(
        a["generated_at_ms"].is_number(),
        "generated_at_ms must exist"
    );
    assert!(
        b["generated_at_ms"].is_number(),
        "generated_at_ms must exist"
    );

    zero_timestamps(&mut a);
    zero_timestamps(&mut b);
    assert_eq!(a, b, "only generated_at_ms should differ between lang runs");

    Ok(())
}

#[test]
fn module_timestamp_is_only_nondeterministic_field() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<Value> {
        let o = tokmd_cmd()
            .args(["module", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        serde_json::from_slice::<Value>(&o.stdout).context("valid JSON")
    };
    let mut a = run()?;
    let mut b = run()?;

    assert!(a["generated_at_ms"].is_number());
    assert!(b["generated_at_ms"].is_number());

    zero_timestamps(&mut a);
    zero_timestamps(&mut b);
    assert_eq!(
        a, b,
        "only generated_at_ms should differ between module runs"
    );

    Ok(())
}

#[test]
fn export_timestamp_is_only_nondeterministic_field() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<Value> {
        let o = tokmd_cmd()
            .args(["export", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        serde_json::from_slice::<Value>(&o.stdout).context("valid JSON")
    };
    let mut a = run()?;
    let mut b = run()?;

    assert!(a["generated_at_ms"].is_number());
    assert!(b["generated_at_ms"].is_number());

    zero_timestamps(&mut a);
    zero_timestamps(&mut b);
    assert_eq!(
        a, b,
        "only generated_at_ms should differ between export runs"
    );

    Ok(())
}

#[test]
fn analyze_timestamp_is_only_nondeterministic_field() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<Value> {
        let o = tokmd_cmd()
            .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        serde_json::from_slice::<Value>(&o.stdout).context("valid JSON")
    };
    let mut a = run()?;
    let mut b = run()?;

    assert!(a["generated_at_ms"].is_number());
    assert!(b["generated_at_ms"].is_number());

    zero_timestamps(&mut a);
    zero_timestamps(&mut b);
    assert_eq!(
        a, b,
        "only generated_at_ms should differ between analyze runs"
    );

    Ok(())
}

// ===========================================================================
// 4. Sorting order invariants
// ===========================================================================

#[test]
fn lang_rows_descending_code_ascending_name() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert_cmd_ok(&o);
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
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
fn module_rows_descending_code_ascending_module() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert_cmd_ok(&o);
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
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
fn export_rows_descending_code_ascending_path() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert_cmd_ok(&o);
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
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

#[test]
fn analyze_derived_keys_stable_and_sorted() -> anyhow::Result<()> {
    let get_keys = || -> anyhow::Result<Vec<String>> {
        let o = tokmd_cmd()
            .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        let derived = json
            .get("derived")
            .and_then(|v| v.as_object())
            .context("derived section")?;
        Ok(derived.keys().cloned().collect::<Vec<_>>())
    };

    let keys1 = get_keys()?;
    let keys2 = get_keys()?;
    assert_eq!(
        keys1, keys2,
        "analyze derived keys must be stable across runs"
    );

    // BTreeMap guarantee: keys are alphabetically sorted
    let mut sorted = keys1.clone();
    sorted.sort();
    assert_eq!(keys1, sorted, "derived keys must be alphabetically sorted");

    Ok(())
}

// ===========================================================================
// 5. Multi-format byte stability
// ===========================================================================

#[test]
fn analyze_receipt_markdown_deterministic() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["analyze", ".", "--preset", "receipt", "--format", "md"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    assert_eq!(run()?, run()?, "analyze markdown must be deterministic");

    Ok(())
}

#[test]
fn module_tsv_byte_identical() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["module", "--format", "tsv"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    assert_eq!(run()?, run()?, "module TSV must be byte-identical");

    Ok(())
}

#[test]
fn export_csv_byte_identical() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "csv"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    assert_eq!(run()?, run()?, "export CSV must be byte-identical");

    Ok(())
}

// ===========================================================================
// 6. Structural stability across runs
// ===========================================================================

#[test]
fn row_counts_stable_across_all_commands() -> anyhow::Result<()> {
    let count = |args: &[&str]| -> anyhow::Result<usize> {
        let o = tokmd_cmd().args(args).output().context("run tokmd")?;
        assert_cmd_ok(&o);
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        Ok(json
            .get("rows")
            .and_then(Value::as_array)
            .context("missing rows")?
            .len())
    };

    let lang1 = count(&["lang", "--format", "json"])?;
    let lang2 = count(&["lang", "--format", "json"])?;
    assert_eq!(lang1, lang2, "lang row count unstable");
    assert!(lang1 > 0, "lang should have at least one row");

    let mod1 = count(&["module", "--format", "json"])?;
    let mod2 = count(&["module", "--format", "json"])?;
    assert_eq!(mod1, mod2, "module row count unstable");
    assert!(mod1 > 0, "module should have at least one row");

    let exp1 = count(&["export", "--format", "json"])?;
    let exp2 = count(&["export", "--format", "json"])?;
    assert_eq!(exp1, exp2, "export row count unstable");
    assert!(exp1 > 0, "export should have at least one row");

    Ok(())
}

#[test]
fn export_jsonl_line_count_stable() -> anyhow::Result<()> {
    let count = || -> anyhow::Result<usize> {
        let o = tokmd_cmd()
            .args(["export", "--format", "jsonl"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        Ok(std::str::from_utf8(&o.stdout)?.lines().count())
    };
    let a = count()?;
    let b = count()?;
    assert_eq!(a, b, "export JSONL line count unstable");
    assert!(a > 1, "JSONL should have meta + data lines");

    Ok(())
}

#[test]
fn json_keys_alphabetically_sorted_in_receipt_rows() -> anyhow::Result<()> {
    let commands: &[&[&str]] = &[
        &["lang", "--format", "json"],
        &["module", "--format", "json"],
        &["export", "--format", "json"],
    ];

    for cmd in commands {
        let o = tokmd_cmd().args(*cmd).output().context("run tokmd")?;
        assert_cmd_ok(&o);
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

        if let Some(rows) = json.get("rows").context("missing rows")?.as_array() {
            for (i, row) in rows.iter().enumerate() {
                if let Some(map) = row.as_object() {
                    let keys: Vec<&String> = map.keys().collect();
                    let mut sorted = keys.clone();
                    sorted.sort();
                    assert_eq!(
                        keys, sorted,
                        "{cmd:?} row[{i}] keys not alphabetically sorted: {keys:?}"
                    );
                }
            }
        }
    }

    Ok(())
}

#[test]
fn analyze_receipt_has_stable_top_level_keys() -> anyhow::Result<()> {
    let get_top_keys = || -> anyhow::Result<Vec<String>> {
        let o = tokmd_cmd()
            .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        let map = json.as_object().context("top-level object")?;
        Ok(map.keys().cloned().collect::<Vec<_>>())
    };

    let keys1 = get_top_keys()?;
    let keys2 = get_top_keys()?;
    assert_eq!(keys1, keys2, "analyze top-level keys must be stable");

    // BTreeMap serialization: top-level keys are alphabetically sorted
    let mut sorted = keys1.clone();
    sorted.sort();
    assert_eq!(
        keys1, sorted,
        "analyze top-level keys must be alphabetically sorted"
    );

    Ok(())
}

// ===========================================================================
// 7. Module key determinism
// ===========================================================================

#[test]
fn module_keys_deterministic_across_runs() -> anyhow::Result<()> {
    let get_modules = || -> anyhow::Result<Vec<String>> {
        let o = tokmd_cmd()
            .args(["module", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        json.get("rows")
            .context("missing rows")?
            .as_array()
            .context("rows")?
            .iter()
            .map(|r| {
                r.get("module")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .context("missing module")
            })
            .collect::<anyhow::Result<Vec<_>>>()
    };

    let mods1 = get_modules()?;
    let mods2 = get_modules()?;
    assert_eq!(mods1, mods2, "module keys must be identical across runs");
    assert!(!mods1.is_empty(), "should have at least one module");

    Ok(())
}

#[test]
fn export_module_keys_match_module_command() -> anyhow::Result<()> {
    let module_mods = {
        let o = tokmd_cmd()
            .args(["module", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        let mut mods: Vec<String> = json
            .get("rows")
            .context("missing rows")?
            .as_array()
            .context("rows")?
            .iter()
            .map(|r| {
                r.get("module")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .context("missing module")
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        mods.sort();
        mods.dedup();
        mods
    };

    let export_mods = {
        let o = tokmd_cmd()
            .args(["export", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert_cmd_ok(&o);
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        let mut mods: Vec<String> = json
            .get("rows")
            .context("missing rows")?
            .as_array()
            .context("rows")?
            .iter()
            .map(|r| {
                r.get("module")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .context("missing module")
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        mods.sort();
        mods.dedup();
        mods
    };

    // Every module in export should appear in module command output
    for m in &export_mods {
        assert!(
            module_mods.contains(m),
            "export module key '{m}' not found in module command output"
        );
    }

    Ok(())
}
