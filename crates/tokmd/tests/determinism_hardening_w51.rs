#![cfg(feature = "analysis")]

//! Comprehensive determinism verification tests (wave 51).
//!
//! These tests ensure byte-stable output across runs, correct path
//! normalization, deterministic sort ordering, schema version stability,
//! and metadata consistency for every major output format.
//!
//! Run with: `cargo test -p tokmd --test determinism_hardening_w51`

mod common;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;

use assert_cmd::Command;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

/// Normalize non-deterministic envelope fields (timestamps, tool version)
/// so byte-level comparison is meaningful.
fn normalize_envelope(output: &str) -> anyhow::Result<String> {
    let re_ts = regex::Regex::new(r#""generated_at_ms":\s*\d+"#)?;
    let s = re_ts
        .replace_all(output, r#""generated_at_ms":0"#)
        .to_string();
    let re_export_ts = regex::Regex::new(r#""export_generated_at_ms":\s*\d+"#)?;
    let s = re_export_ts
        .replace_all(&s, r#""export_generated_at_ms":0"#)
        .to_string();
    let re_ver = regex::Regex::new(r#"("tool":\s*\{\s*"name":\s*"tokmd",\s*"version":\s*")[^"]+"#)?;
    let s = re_ver.replace_all(&s, r#"${1}0.0.0"#).to_string();
    let re_elapsed = regex::Regex::new(r#""elapsed_ms":\s*\d+"#)?;
    Ok(re_elapsed.replace_all(&s, r#""elapsed_ms":0"#).to_string())
}

/// Normalize Markdown/TSV non-deterministic lines (timestamps, versions).
fn normalize_text(output: &str) -> anyhow::Result<String> {
    let re_ts = regex::Regex::new(r"(?m)^.*generated.*$")?;
    let s = re_ts.replace_all(output, "TIMESTAMP_LINE").to_string();
    let re_ver = regex::Regex::new(r"tokmd\s+\d+\.\d+\.\d+[^\s]*")?;
    Ok(re_ver.replace_all(&s, "tokmd 0.0.0").to_string())
}

// ===========================================================================
// 1. Output stability tests — repeated runs produce identical bytes
// ===========================================================================

#[test]
fn w51_lang_json_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "json"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "lang --format json failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        normalize_envelope(&stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "lang JSON must be byte-stable across runs");

    Ok(())
}

#[test]
fn w51_module_json_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["module", "--format", "json"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "module --format json failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        normalize_envelope(&stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "module JSON must be byte-stable across runs");

    Ok(())
}

#[test]
fn w51_export_json_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "json"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "export --format json failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        normalize_envelope(&stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "export JSON must be byte-stable across runs");

    Ok(())
}

#[test]
fn w51_analyze_receipt_json_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "analyze --preset receipt failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        normalize_envelope(&stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "analyze receipt JSON must be byte-stable across runs");

    Ok(())
}

#[test]
fn w51_lang_md_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "md"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "lang --format md failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        normalize_text(&stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "lang Markdown must be byte-stable across runs");

    Ok(())
}

#[test]
fn w51_lang_tsv_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "tsv"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "lang --format tsv failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        Ok(stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "lang TSV must be byte-stable across runs");

    Ok(())
}

#[test]
fn w51_export_csv_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "csv"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "export --format csv failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        Ok(stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "export CSV must be byte-stable across runs");

    Ok(())
}

#[test]
fn w51_export_jsonl_output_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "jsonl"])
            .output()
            .context("run")?;
        assert!(o.status.success(), "export --format jsonl failed");
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(stdout.lines().count() >= 2, "expected metadata and rows");
        for line in stdout.lines() {
            assert!(serde_json::from_str::<serde_json::Value>(line)?.is_object());
        }
        normalize_envelope(&stdout)
    };
    let a = run()?;
    let b = run()?;
    assert!(!a.is_empty(), "output must not be empty");
    assert_eq!(a, b, "export JSONL must be byte-stable across runs");

    Ok(())
}

// ===========================================================================
// 2. Path normalization tests — no backslashes anywhere in output
// ===========================================================================

#[test]
fn w51_json_output_contains_no_backslashes_in_paths() -> anyhow::Result<()> {
    use anyhow::Context as _;

    let o = receipt_cmd::command(common::fixture_root())
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    // Decode first so a JSON-escaped backslash cannot hide a Windows separator.
    let json: Value = serde_json::from_slice(&o.stdout)?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("rows array")?;
    let mut saw_nested_path = false;
    for row in rows {
        for field in ["path", "module"] {
            let value = row
                .get(field)
                .and_then(Value::as_str)
                .with_context(|| format!("missing {field}"))?;
            assert!(!value.trim().is_empty());
            assert!(!value.contains('\\'), "{field} has a backslash in {value}");
            saw_nested_path |= field == "path" && value == "src/main.rs";
        }
    }
    assert!(saw_nested_path, "missing src/main.rs");
    Ok(())
}

#[test]
fn w51_module_keys_use_forward_slashes() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;

    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module field")?;
        assert!(
            !module.contains('\\'),
            "module key contains backslash: {module}"
        );
    }

    Ok(())
}

#[test]
fn w51_export_file_paths_use_forward_slashes() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;

    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("path field")?;
        assert!(
            !path.contains('\\'),
            "export path contains backslash: {path}"
        );
    }

    Ok(())
}

#[test]
fn w51_analyze_paths_use_forward_slashes() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = receipt_cmd::command(common::fixture_root())
        .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

    let receipt: tokmd_analysis_types::AnalysisReceipt = serde_json::from_value(json.clone())?;
    assert_eq!(receipt.source.inputs, ["."]);
    let derived = receipt.derived.context("missing derived report")?;
    let path = derived.max_file.overall.path;
    assert!(!path.trim().is_empty() && !path.contains('\\'));

    // Recursively check all string values for backslash path separators
    fn check_no_backslash_paths(v: &Value, path: &str) -> anyhow::Result<()> {
        match v {
            Value::String(s) if s.contains('\\') => {
                // Explicit path fields include extensionless files. Keep
                // checking path-like strings outside version and hash data.
                let metadata = ["version", "hash", "blake3", "integrity"]
                    .iter()
                    .any(|key| path.contains(key));
                let looks_like_source = [".rs", ".js", ".md"]
                    .iter()
                    .any(|suffix| s.contains(suffix));
                if path.ends_with(".path") || (!metadata && looks_like_source) {
                    anyhow::bail!("backslash in path-like string at {path}: {s}");
                }
            }
            Value::Object(map) => {
                for (k, val) in map {
                    check_no_backslash_paths(val, &format!("{path}.{k}"))?;
                }
            }
            Value::Array(arr) => {
                for (i, val) in arr.iter().enumerate() {
                    check_no_backslash_paths(val, &format!("{path}[{i}]"))?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    check_no_backslash_paths(&json, "$")?;

    // The largest file is at the root. Check a nested file independently.
    let (index, row) = derived
        .max_file
        .by_module
        .iter()
        .enumerate()
        .find(|(_, row)| row.key == "src")
        .context("missing src module")?;
    assert_eq!(row.file.path, "src/main.rs");

    // Corrupt just the nested path in the actual CLI receipt.
    let mut altered = json;
    let pointer = format!("/derived/max_file/by_module/{index}/file/path");
    for bad in [r"src\main.rs", r"src\Dockerfile"] {
        *altered.pointer_mut(&pointer).context("missing file path")? = Value::from(bad);
        let Err(err) = check_no_backslash_paths(&altered, "$") else {
            anyhow::bail!("accepted a backslash in {pointer}: {bad}");
        };
        assert_eq!(
            err.to_string(),
            format!(
                "backslash in path-like string at $.derived.max_file.by_module[{index}].file.path: {bad}"
            )
        );
    }

    Ok(())
}

#[test]
fn w51_export_paths_sorted_lexicographically_on_forward_slash() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;

    // Within same code-line bucket, paths must be in ascending lex order
    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let a_path = pair
            .first()
            .context("missing pair entry")?
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected string")?;
        let b_path = pair
            .get(1)
            .context("missing pair entry")?
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected string")?;

        if a_code == b_code {
            assert!(
                a_path <= b_path,
                "within same code bucket, paths must be lex-sorted: \
                 {a_path} should come before {b_path}"
            );
        }
        // All paths should use forward slashes for this comparison to work
        assert!(!a_path.contains('\\'), "path has backslash: {a_path}");
    }

    Ok(())
}

// ===========================================================================
// 3. Sort order verification
// ===========================================================================

#[test]
fn w51_lang_rows_sorted_by_code_desc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(!rows.is_empty(), "lang must produce at least one row");

    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        assert!(
            a_code >= b_code,
            "lang rows not sorted by code descending: {} < {}",
            a_code,
            b_code
        );
    }

    Ok(())
}

#[test]
fn w51_lang_rows_tiebreak_by_name_asc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;

    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        if a_code == b_code {
            let a_name = pair
                .first()
                .context("missing pair entry")?
                .get("lang")
                .context("missing lang")?
                .as_str()
                .context("expected string")?;
            let b_name = pair
                .get(1)
                .context("missing pair entry")?
                .get("lang")
                .context("missing lang")?
                .as_str()
                .context("expected string")?;
            assert!(
                a_name <= b_name,
                "lang tie-break must be ascending by name: {a_name} > {b_name}"
            );
        }
    }

    Ok(())
}

#[test]
fn w51_module_rows_sorted_by_code_desc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(!rows.is_empty(), "module must produce at least one row");

    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        assert!(
            a_code >= b_code,
            "module rows not sorted by code descending: {} < {}",
            a_code,
            b_code
        );
    }

    Ok(())
}

#[test]
fn w51_export_rows_deterministic_order() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    assert!(!rows.is_empty(), "export must produce at least one row");

    // Export rows must be sorted by code desc, then path asc
    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let a_path = pair
            .first()
            .context("missing pair entry")?
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected string")?;
        let b_path = pair
            .get(1)
            .context("missing pair entry")?
            .get("path")
            .context("missing path")?
            .as_str()
            .context("expected string")?;

        assert!(
            a_code > b_code || (a_code == b_code && a_path <= b_path),
            "export rows must be sorted desc by code, asc by path: \
             {a_path}({a_code}) vs {b_path}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn w51_lang_totals_equal_row_sums() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;
    let total = json.get("total").context("missing total")?;

    let sum_code: u64 = rows
        .iter()
        .map(|r| r.get("code").and_then(serde_json::Value::as_u64))
        .sum::<Option<u64>>()
        .context("missing or invalid row code")?;
    let sum_lines: u64 = rows
        .iter()
        .map(|r| r.get("lines").and_then(serde_json::Value::as_u64))
        .sum::<Option<u64>>()
        .context("missing or invalid row lines")?;
    let sum_files: u64 = rows
        .iter()
        .map(|r| r.get("files").and_then(serde_json::Value::as_u64))
        .sum::<Option<u64>>()
        .context("missing or invalid row files")?;

    assert_eq!(
        sum_code,
        total["code"]
            .as_u64()
            .context("expected unsigned integer")?,
        "code total mismatch"
    );
    assert_eq!(
        sum_lines,
        total["lines"]
            .as_u64()
            .context("expected unsigned integer")?,
        "lines total mismatch"
    );
    assert_eq!(
        sum_files,
        total["files"]
            .as_u64()
            .context("expected unsigned integer")?,
        "files total mismatch"
    );

    Ok(())
}

// ===========================================================================
// 4. Schema version stability
// ===========================================================================

#[test]
fn w51_core_receipts_schema_version_is_2() -> anyhow::Result<()> {
    use anyhow::Context as _;
    for (cmd, mode_label) in [
        (vec!["lang", "--format", "json"], "lang"),
        (vec!["module", "--format", "json"], "module"),
        (vec!["export", "--format", "json"], "export"),
    ] {
        let o = tokmd_cmd().args(&cmd).output().context("run")?;
        assert!(o.status.success(), "{mode_label} command failed");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        assert_eq!(
            json["schema_version"], 2,
            "{mode_label} schema_version must be 2"
        );
    }

    Ok(())
}

#[test]
fn w51_analyze_schema_version_is_9() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success(), "analyze command failed");
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    assert_eq!(
        json["schema_version"], 9,
        "analysis schema_version must be 9"
    );
    Ok(())
}

#[test]
fn w51_schema_version_is_number_not_string() -> anyhow::Result<()> {
    use anyhow::Context as _;
    for (cmd, label) in [
        (vec!["lang", "--format", "json"], "lang"),
        (vec!["module", "--format", "json"], "module"),
        (vec!["export", "--format", "json"], "export"),
        (
            vec!["analyze", ".", "--preset", "receipt", "--format", "json"],
            "analyze",
        ),
    ] {
        let o = tokmd_cmd().args(&cmd).output().context("run")?;
        assert!(o.status.success(), "{label} command failed");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        assert!(
            json["schema_version"].is_number(),
            "{label} schema_version must be a number, got: {}",
            json["schema_version"]
        );
        assert!(
            !json["schema_version"].is_string(),
            "{label} schema_version must not be a string"
        );
    }

    Ok(())
}

// ===========================================================================
// 5. Metadata stability
// ===========================================================================

#[test]
fn w51_json_output_has_args_metadata() -> anyhow::Result<()> {
    use anyhow::Context as _;
    for (cmd, label) in [
        (vec!["lang", "--format", "json"], "lang"),
        (vec!["module", "--format", "json"], "module"),
        (vec!["export", "--format", "json"], "export"),
    ] {
        let o = tokmd_cmd().args(&cmd).output().context("run")?;
        assert!(o.status.success(), "{label} command failed");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        assert!(
            json.get("args").is_some(),
            "{label} must have args metadata"
        );
        assert!(json["args"].is_object(), "{label} args must be an object");
    }

    Ok(())
}

#[test]
fn w51_timestamp_is_consistent_format() -> anyhow::Result<()> {
    use anyhow::Context as _;
    for (cmd, label) in [
        (vec!["lang", "--format", "json"], "lang"),
        (vec!["module", "--format", "json"], "module"),
        (vec!["export", "--format", "json"], "export"),
    ] {
        let o = tokmd_cmd().args(&cmd).output().context("run")?;
        assert!(o.status.success(), "{label} command failed");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

        let ts = json
            .get("generated_at_ms")
            .with_context(|| format!("{label} missing generated_at_ms"))?;
        assert!(
            ts.is_number(),
            "{label} generated_at_ms must be a number, got: {ts}"
        );
        let ms = ts.as_u64().context("timestamp as u64")?;
        // Sanity: timestamp should be after 2020-01-01 in ms
        assert!(
            ms > 1_577_836_800_000,
            "{label} generated_at_ms looks invalid: {ms}"
        );
    }

    Ok(())
}

#[test]
fn w51_tool_version_present_and_nonempty() -> anyhow::Result<()> {
    use anyhow::Context as _;
    for (cmd, label) in [
        (vec!["lang", "--format", "json"], "lang"),
        (vec!["module", "--format", "json"], "module"),
        (vec!["export", "--format", "json"], "export"),
    ] {
        let o = tokmd_cmd().args(&cmd).output().context("run")?;
        assert!(o.status.success(), "{label} command failed");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

        let tool = json
            .get("tool")
            .with_context(|| format!("{label} missing tool"))?;
        assert!(tool.is_object(), "{label} tool must be an object");

        let name = tool
            .get("name")
            .and_then(|v| v.as_str())
            .with_context(|| format!("{label} missing tool.name"))?;
        assert_eq!(name, "tokmd", "{label} tool.name must be 'tokmd'");

        let version = tool
            .get("version")
            .and_then(|v| v.as_str())
            .with_context(|| format!("{label} missing tool.version"))?;
        assert!(
            !version.is_empty(),
            "{label} tool.version must not be empty"
        );
        // Version should look like semver (N.N.N)
        assert!(
            version.contains('.'),
            "{label} tool.version doesn't look like semver: {version}"
        );
    }

    Ok(())
}

// ===========================================================================
// 6. Additional determinism hardening
// ===========================================================================

#[test]
fn w51_export_csv_column_count_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
    assert!(!stdout.trim().is_empty());
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 2, "CSV must have header + at least one row");

    let header_cols = lines
        .first()
        .context("missing lines entry")?
        .split(',')
        .count();
    for (i, line) in lines.iter().enumerate().skip(1) {
        let cols = line.split(',').count();
        assert_eq!(
            cols, header_cols,
            "CSV row {i} has {cols} columns, expected {header_cols}"
        );
    }

    Ok(())
}

#[test]
fn w51_export_jsonl_every_line_is_valid_json() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 export")?;
    assert!(stdout.lines().count() >= 2, "expected metadata and data");
    for (i, line) in stdout.lines().enumerate() {
        let record: serde_json::Value =
            serde_json::from_str(line).with_context(|| format!("invalid JSONL line {i}"))?;
        let kind = if i == 0 { "meta" } else { "row" };
        assert_eq!(
            record.get("type").and_then(serde_json::Value::as_str),
            Some(kind)
        );
    }
    Ok(())
}

#[test]
fn w51_module_tiebreak_by_name_asc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?;

    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("expected unsigned integer")?;
        if a_code == b_code {
            let a_mod = pair
                .first()
                .context("missing pair entry")?
                .get("module")
                .context("missing module")?
                .as_str()
                .context("expected string")?;
            let b_mod = pair
                .get(1)
                .context("missing pair entry")?
                .get("module")
                .context("missing module")?
                .as_str()
                .context("expected string")?;
            assert!(
                a_mod <= b_mod,
                "module tie-break must be ascending by name: {a_mod} > {b_mod}"
            );
        }
    }

    Ok(())
}

#[test]
fn w51_json_keys_are_sorted_in_all_commands() -> anyhow::Result<()> {
    use anyhow::Context as _;
    fn assert_keys_sorted(v: &Value, path: &str) {
        match v {
            Value::Object(map) => {
                let keys: Vec<&String> = map.keys().collect();
                for pair in keys.windows(2) {
                    assert!(
                        pair[0] <= pair[1],
                        "JSON keys not sorted at {path}: {:?} > {:?}",
                        pair[0],
                        pair[1]
                    );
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

    for (cmd, label) in [
        (vec!["lang", "--format", "json"], "lang"),
        (vec!["module", "--format", "json"], "module"),
        (vec!["export", "--format", "json"], "export"),
    ] {
        let o = tokmd_cmd().args(&cmd).output().context("run")?;
        assert!(o.status.success(), "{label} command failed");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        let rows = json
            .get("rows")
            .and_then(Value::as_array)
            .context("rows array")?;
        assert!(!rows.is_empty(), "{label} returned no rows");
        let identity = if label == "export" { "path" } else { label };
        for row in rows {
            let key = row
                .get(identity)
                .and_then(Value::as_str)
                .context("row name")?;
            assert!(!key.trim().is_empty());
            assert!(row.get("code").and_then(Value::as_u64).is_some());
        }
        // Validate canonicalized map order recursively.
        assert_keys_sorted(&json, &format!("${label}"));
    }

    Ok(())
}

#[test]
fn w51_analyze_mode_field_is_analysis() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
        .output()
        .context("run")?;
    assert!(o.status.success());
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    assert_eq!(
        json["mode"], "analysis",
        "analyze mode field must be 'analysis'"
    );

    Ok(())
}

#[test]
fn w51_export_row_count_matches_across_formats() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // JSON
    let json_out = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert!(json_out.status.success());
    let json: Value = serde_json::from_slice(&json_out.stdout).context("parse JSON")?;
    let json_rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows array")?
        .len();

    // CSV (minus header)
    let csv_out = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run")?;
    assert!(csv_out.status.success());
    let csv_text = String::from_utf8(csv_out.stdout).context("invalid UTF-8 CSV")?;
    assert!(json_rows > 0, "fixture has no JSON rows");
    let csv_rows = csv_text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count()
        .saturating_sub(1);

    assert_eq!(
        json_rows, csv_rows,
        "JSON rows ({json_rows}) must match CSV rows ({csv_rows})"
    );

    Ok(())
}
