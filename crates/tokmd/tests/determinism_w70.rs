//! Determinism regression tests (wave 70).
//!
//! These tests verify the critical invariant: same input → identical output
//! (byte-stable receipts). They use isolated temp directories with controlled
//! fixture files to exercise Unicode paths, nested directories, mixed-case
//! language names, and every output format.
//!
//! Run with: `cargo test -p tokmd --test determinism_w70`

mod common;

use anyhow::Context;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/stability.rs"]
mod stability;
use assert_cmd::Command;
use serde_json::Value;
use std::path::Path;

fn tokmd_cmd_at(dir: &Path) -> Command {
    Command::from_std(receipt_cmd::command(dir))
}

fn tokmd_cmd() -> Command {
    tokmd_cmd_at(common::fixture_root())
}

/// Create a temp dir with `.git` marker and controlled fixture files.
fn make_fixture(files: &[(&str, &str)]) -> anyhow::Result<tempfile::TempDir> {
    let tmp = tempfile::tempdir().context("create temp dir")?;
    std::fs::create_dir_all(tmp.path().join(".git")).context("create .git marker")?;
    for (rel_path, content) in files {
        let full = tmp.path().join(rel_path);
        if let Some(parent) = full.parent() {
            std::fs::create_dir_all(parent).context("create parent dirs")?;
        }
        std::fs::write(&full, content).context("write fixture file")?;
    }
    Ok(tmp)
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
// 1. lang --format json: 10 identical runs
// ===========================================================================

#[test]
fn w70_lang_json_10_runs_identical() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["lang", "--format", "json"]);
    let results: Vec<String> = (0..10).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for (i, r) in results.iter().enumerate().skip(1) {
        assert_eq!(&results[0], r, "lang JSON run 0 vs run {i} differ");
    }

    Ok(())
}

// ===========================================================================
// 2. module --format json: twice identical
// ===========================================================================

#[test]
fn w70_module_json_twice_identical() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["module", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "module JSON must be byte-stable across 2 runs");

    Ok(())
}

// ===========================================================================
// 3. export --format jsonl: twice identical line count and content
// ===========================================================================

#[test]
fn w70_export_jsonl_twice_identical() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["export", "--format", "jsonl"]);
    let a = run()?;
    let b = run()?;
    let a_lines: Vec<&str> = a.lines().filter(|l| !l.trim().is_empty()).collect();
    let b_lines: Vec<&str> = b.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        a_lines.len(),
        b_lines.len(),
        "JSONL line count differs: {} vs {}",
        a_lines.len(),
        b_lines.len()
    );
    assert_eq!(a, b, "export JSONL must be byte-stable across 2 runs");

    Ok(())
}

// ===========================================================================
// 4. export --format csv: twice identical
// ===========================================================================

#[test]
fn w70_export_csv_twice_identical() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "csv"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success(), "export csv failed");
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "export CSV must be byte-stable across 2 runs");

    Ok(())
}

// ===========================================================================
// 5. JSON keys always alphabetically ordered (BTreeMap invariant)
// ===========================================================================

#[test]
fn w70_lang_json_keys_alphabetically_ordered() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse JSON")?;
    assert_keys_sorted(&v, "$");

    Ok(())
}

#[test]
fn w70_module_json_keys_alphabetically_ordered() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse JSON")?;
    assert_keys_sorted(&v, "$");

    Ok(())
}

#[test]
fn w70_export_json_keys_alphabetically_ordered() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse JSON")?;
    assert_keys_sorted(&v, "$");

    Ok(())
}

// ===========================================================================
// 6. Language rows sorted desc by code, then by name
// ===========================================================================

#[test]
fn w70_lang_rows_sorted_desc_code_then_name() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(rows.len() >= 2, "need at least 2 lang rows for sort check");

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

// ===========================================================================
// 7. Module rows sorted desc by code, then by name
// ===========================================================================

#[test]
fn w70_module_rows_sorted_desc_code_then_name() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(
        rows.len() >= 2,
        "need at least 2 module rows for sort check"
    );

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

// ===========================================================================
// 8. File paths use forward slashes in all output formats
// ===========================================================================

#[test]
fn w70_export_json_paths_use_forward_slashes() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    for row in v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?
    {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(
            !path.contains('\\'),
            "backslash in export JSON path: {path}"
        );
    }

    Ok(())
}

#[test]
fn w70_export_jsonl_paths_use_forward_slashes() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let rows = stability::fixture_rows(std::str::from_utf8(&out.stdout)?)?;
    for row in &rows {
        let path = row
            .get("path")
            .and_then(Value::as_str)
            .context("missing path")?;
        assert!(!path.contains('\\'), "backslash in JSONL path: {path}");
    }
    Ok(())
}

#[test]
fn w70_export_csv_paths_use_forward_slashes() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    for (i, line) in text.lines().enumerate().skip(1) {
        if let Some(path) = line.split(',').next() {
            let path = path.trim_matches('"');
            assert!(
                !path.contains('\\'),
                "backslash in CSV path at line {i}: {path}"
            );
        }
    }

    Ok(())
}

#[test]
fn w70_module_json_paths_use_forward_slashes() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    for row in v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?
    {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(!module.contains('\\'), "backslash in module path: {module}");
    }

    Ok(())
}

// ===========================================================================
// 9. No timestamps or random values leak into deterministic output
// ===========================================================================

#[test]
fn w70_lang_json_no_random_values() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    let v: Value = serde_json::from_str(&text).context("parse")?;

    // Only `generated_at_ms` and `tool.version` should vary between runs.
    // Check that no `uuid`, `random`, or `nonce` keys exist.
    fn check_no_random_keys(v: &Value, path: &str) {
        if let Value::Object(map) = v {
            for key in map.keys() {
                let lower = key.to_lowercase();
                assert!(
                    !lower.contains("uuid")
                        && !lower.contains("random")
                        && !lower.contains("nonce"),
                    "suspicious non-deterministic key at {path}: {key}"
                );
            }
            for (k, val) in map {
                check_no_random_keys(val, &format!("{path}.{k}"));
            }
        } else if let Value::Array(arr) = v {
            for (i, val) in arr.iter().enumerate() {
                check_no_random_keys(val, &format!("{path}[{i}]"));
            }
        }
    }
    check_no_random_keys(&v, "$");

    Ok(())
}

#[test]
fn w70_module_md_no_timestamp_leakage() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["module", "--format", "md"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    let a = run()?;
    let b = run()?;
    // Markdown has no envelope, so it should be perfectly byte-identical
    assert_eq!(
        a, b,
        "module Markdown must be byte-stable (no timestamp leakage)"
    );

    Ok(())
}

#[test]
fn w70_lang_tsv_no_timestamp_leakage() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "tsv"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "lang TSV must be byte-stable (no timestamp leakage)");

    Ok(())
}

// ===========================================================================
// 10. Unicode filenames: stable path normalization
// ===========================================================================

#[test]
fn w70_unicode_filenames_stable_export() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("src/main.rs", "fn main() {}\n"),
        ("src/héllo.rs", "fn hello() {}\n"),
        ("src/日本語.rs", "fn jp() {}\n"),
        ("docs/café.md", "# Café\n"),
    ])?;
    let run = || stability::run(tmp.path(), &["export", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "Unicode filename export must be byte-stable");

    Ok(())
}

#[test]
fn w70_unicode_filenames_forward_slashes() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("src/main.rs", "fn main() {}\n"),
        ("data/résumé.py", "print('hi')\n"),
    ])?;
    let out = tokmd_cmd_at(tmp.path())
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    for row in v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?
    {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected text")?;
        assert!(!path.contains('\\'), "backslash in Unicode path: {path}");
    }

    Ok(())
}

#[test]
fn w70_unicode_filenames_lang_determinism() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("src/main.rs", "fn main() {\n    println!(\"hello\");\n}\n"),
        ("src/über.rs", "fn uber() {}\n"),
        ("lib/motörhead.js", "console.log('ace');\n"),
    ])?;
    let run = || stability::run(tmp.path(), &["lang", "--format", "json"]);
    let results: Vec<String> = (0..3).map(|_| run()).collect::<anyhow::Result<_>>()?;
    assert_eq!(results[0], results[1], "Unicode lang run 0 vs 1");
    assert_eq!(results[1], results[2], "Unicode lang run 1 vs 2");

    Ok(())
}

// ===========================================================================
// 11. Nested directories at various depths
// ===========================================================================

#[test]
fn w70_nested_dirs_export_determinism() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("a.rs", "fn a() {}\n"),
        ("d1/b.rs", "fn b() {}\n"),
        ("d1/d2/c.rs", "fn c() {}\n"),
        ("d1/d2/d3/d.rs", "fn d() {}\n"),
        ("d1/d2/d3/d4/e.rs", "fn e() {}\n"),
        ("d1/d2/d3/d4/d5/f.rs", "fn f() {}\n"),
    ])?;
    let run = || stability::run(tmp.path(), &["export", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "nested directory export must be byte-stable");

    Ok(())
}

#[test]
fn w70_nested_dirs_module_determinism() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("top.rs", "fn top() {}\n"),
        ("alpha/one.rs", "fn one() {}\n"),
        ("alpha/beta/two.rs", "fn two() {}\n"),
        ("alpha/beta/gamma/three.rs", "fn three() {}\n"),
    ])?;
    let run = || stability::run(tmp.path(), &["module", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "nested directory module must be byte-stable");

    Ok(())
}

#[test]
fn w70_nested_dirs_forward_slashes_in_module_names() -> anyhow::Result<()> {
    let tmp = make_fixture(&[("alpha/beta/gamma/code.rs", "fn deep() {}\n")])?;
    let out = tokmd_cmd_at(tmp.path())
        .args([
            "module",
            "--module-roots",
            "alpha",
            "--module-depth",
            "2",
            "--format",
            "json",
        ])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success(), "module failed: {out:?}");
    let value: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = value
        .get("rows")
        .and_then(Value::as_array)
        .context("missing rows")?;
    let [row] = rows.as_slice() else {
        anyhow::bail!("expected one nested module: {rows:?}")
    };
    assert_eq!(
        row.get("module").and_then(Value::as_str),
        Some("alpha/beta")
    );

    Ok(())
}

#[test]
fn w70_nested_dirs_export_sort_stable() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("x/a.rs", "fn a() { let x = 1; let y = 2; }\n"),
        ("y/b.rs", "fn b() {}\n"),
        ("z/c.rs", "fn c() {}\n"),
    ])?;
    let out = tokmd_cmd_at(tmp.path())
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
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
            "nested export sort violated: {a_path}({a_code}) before {b_path}({b_code})"
        );
    }

    Ok(())
}

// ===========================================================================
// 12. Mixed-case language names
// ===========================================================================

#[test]
fn w70_mixed_languages_determinism() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("main.rs", "fn main() {\n    println!(\"hello\");\n}\n"),
        ("app.js", "console.log('hello');\nconst x = 1;\n"),
        ("style.css", "body { margin: 0; }\n"),
        ("index.html", "<html><body>Hello</body></html>\n"),
        ("script.py", "print('hello')\nx = 1\n"),
        ("data.json", "{\"key\": \"value\"}\n"),
        ("config.toml", "[section]\nkey = \"value\"\n"),
        ("notes.md", "# Notes\n\nSome content here.\n"),
    ])?;
    let run = || stability::run(tmp.path(), &["lang", "--format", "json"]);
    let results: Vec<String> = (0..5).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for (i, r) in results.iter().enumerate().skip(1) {
        assert_eq!(&results[0], r, "mixed languages lang JSON run 0 vs {i}");
    }

    Ok(())
}

#[test]
fn w70_mixed_languages_sorted_correctly() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("main.rs", "fn main() {\n    println!(\"hello\");\n}\n"),
        ("app.js", "console.log('hello');\nconst x = 1;\n"),
        ("style.css", "body { margin: 0; }\n"),
        ("index.html", "<html><body>Hello</body></html>\n"),
        ("script.py", "print('hello')\nx = 1\n"),
    ])?;
    let out = tokmd_cmd_at(tmp.path())
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let v: Value = serde_json::from_slice(&out.stdout).context("parse")?;
    let rows = v
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert!(rows.len() >= 2, "need multiple languages for sort check");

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
            "mixed-case lang sort violated: {a_name}({a_code}) before {b_name}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn w70_mixed_languages_module_determinism() -> anyhow::Result<()> {
    let tmp = make_fixture(&[
        ("src/main.rs", "fn main() {}\n"),
        ("src/lib.rs", "pub fn lib() {}\n"),
        ("web/app.js", "console.log('hello');\n"),
        ("web/style.css", "body { margin: 0; }\n"),
        ("docs/guide.md", "# Guide\n\nContent.\n"),
    ])?;
    let run = || stability::run(tmp.path(), &["module", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "mixed-language module JSON must be byte-stable");

    Ok(())
}

// ===========================================================================
// Additional determinism scenarios
// ===========================================================================

#[test]
fn w70_export_json_determinism() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["export", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "export JSON must be byte-stable across 2 runs");

    Ok(())
}

#[test]
fn w70_lang_md_determinism() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "md"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "lang Markdown must be byte-stable across 2 runs");

    Ok(())
}

#[test]
fn w70_module_tsv_determinism() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["module", "--format", "tsv"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success());
        let text = String::from_utf8(o.stdout)?;
        assert!(!text.trim().is_empty(), "empty successful output");
        Ok(text)
    };
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "module TSV must be byte-stable across 2 runs");

    Ok(())
}

#[test]
fn w70_export_jsonl_keys_sorted() -> anyhow::Result<()> {
    let out = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run tokmd")?;
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    for (i, line) in text.lines().filter(|l| !l.trim().is_empty()).enumerate() {
        let v: Value =
            serde_json::from_str(line).with_context(|| format!("invalid JSONL row {i}"))?;
        assert_keys_sorted(&v, &format!("$line[{i}]"));
    }

    Ok(())
}

#[test]
fn w70_cross_format_row_count_consistency() -> anyhow::Result<()> {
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
        .saturating_sub(1); // header row

    assert!(json_rows > 0, "expected at least one export row");
    assert_eq!(
        json_rows, jsonl_rows,
        "JSON ({json_rows}) vs JSONL ({jsonl_rows}) row count mismatch"
    );
    assert_eq!(
        json_rows, csv_rows,
        "JSON ({json_rows}) vs CSV ({csv_rows}) row count mismatch"
    );

    Ok(())
}

#[test]
fn w70_single_file_determinism() -> anyhow::Result<()> {
    let tmp = make_fixture(&[("only.rs", "fn only() {\n    42\n}\n")])?;
    let run = || stability::run(tmp.path(), &["lang", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "single-file lang JSON must be byte-stable");

    Ok(())
}

#[test]
fn w70_empty_dir_determinism() -> anyhow::Result<()> {
    let tmp = make_fixture(&[])?;
    // Add a single file so tokmd has something to scan
    std::fs::write(tmp.path().join("placeholder.rs"), "// empty\n")?;
    let run = || stability::run(tmp.path(), &["lang", "--format", "json"]);
    let a = run()?;
    let b = run()?;
    assert_eq!(a, b, "minimal-dir lang JSON must be byte-stable");
    let minimal: Value = serde_json::from_str(&a)?;
    assert_eq!(
        minimal.pointer("/total/code").and_then(Value::as_u64),
        Some(0)
    );
    assert_eq!(
        minimal.pointer("/total/files").and_then(Value::as_u64),
        Some(1)
    );
    assert!(
        minimal
            .get("rows")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
    );

    Ok(())
}
