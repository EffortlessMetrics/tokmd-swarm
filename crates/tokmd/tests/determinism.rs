//! End-to-end determinism hardening tests.
//!
//! These tests verify the core invariant: same input yields byte-identical output
//! across repeated runs for every output format.

mod common;

use assert_cmd::Command;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

/// Assert a completed command exited successfully, surfacing stderr on failure.
///
/// Without this guard a failing command (for example an unsupported `--format`
/// value) prints nothing to stdout and exits non-zero, so comparing two empty
/// outputs passes trivially and masks regressions. `assert!` is not a tracked
/// panic-family construct, so this helper adds no no-panic debt.
fn assert_cmd_ok(o: &std::process::Output) {
    assert!(
        o.status.success(),
        "command exited with {:?}: {}",
        o.status.code(),
        String::from_utf8_lossy(&o.stderr)
    );
}

/// Normalize non-deterministic fields (timestamps, tool version) so we can
/// compare outputs byte-for-byte.
fn normalize_envelope(output: &str) -> String {
    let re_ts = regex::Regex::new(r#""generated_at_ms":\s*\d+"#).expect("valid regex");
    let s = re_ts
        .replace_all(output, r#""generated_at_ms":0"#)
        .to_string();
    let re_ver = regex::Regex::new(r#"("tool":\s*\{\s*"name":\s*"tokmd",\s*"version":\s*")[^"]+"#)
        .expect("valid regex");
    re_ver.replace_all(&s, r#"${1}0.0.0"#).to_string()
}

// ---------------------------------------------------------------------------
// 1. Format stability: repeated runs produce identical bytes
// ---------------------------------------------------------------------------

#[test]
fn lang_json_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "json"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        Ok(normalize_envelope(&stdout))
    };
    let a = run()?;
    let b = run()?;
    let c = run()?;
    assert_eq!(a, b, "lang JSON must be byte-stable across runs (1 vs 2)");
    assert_eq!(b, c, "lang JSON must be byte-stable across runs (2 vs 3)");

    Ok(())
}

#[test]
fn lang_md_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "md"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        Ok(stdout)
    };
    assert_eq!(
        run()?,
        run()?,
        "lang Markdown must be byte-stable across runs"
    );

    Ok(())
}

#[test]
fn lang_tsv_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "tsv"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        Ok(stdout)
    };
    assert_eq!(run()?, run()?, "lang TSV must be byte-stable across runs");

    Ok(())
}

#[test]
fn module_json_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["module", "--format", "json"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        Ok(normalize_envelope(&stdout))
    };
    let a = run()?;
    let b = run()?;
    let c = run()?;
    assert_eq!(a, b, "module JSON must be byte-stable across runs (1 vs 2)");
    assert_eq!(b, c, "module JSON must be byte-stable across runs (2 vs 3)");

    Ok(())
}

#[test]
fn module_md_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["module", "--format", "md"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        Ok(stdout)
    };
    assert_eq!(
        run()?,
        run()?,
        "module Markdown must be byte-stable across runs"
    );

    Ok(())
}

#[test]
fn module_tsv_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["module", "--format", "tsv"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        Ok(stdout)
    };
    assert_eq!(run()?, run()?, "module TSV must be byte-stable across runs");

    Ok(())
}

#[test]
fn export_jsonl_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "jsonl"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(stdout.lines().count() >= 2, "expected metadata and rows");
        for line in stdout.lines() {
            assert!(serde_json::from_str::<serde_json::Value>(line)?.is_object());
        }
        Ok(normalize_envelope(&stdout))
    };
    assert_eq!(
        run()?,
        run()?,
        "export JSONL must be byte-stable across runs"
    );

    Ok(())
}

#[test]
fn export_csv_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "csv"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        Ok(stdout)
    };
    assert_eq!(run()?, run()?, "export CSV must be byte-stable across runs");

    Ok(())
}

#[test]
fn export_json_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "json"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        Ok(normalize_envelope(&stdout))
    };
    assert_eq!(
        run()?,
        run()?,
        "export JSON must be byte-stable across runs"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// 2. BTreeMap ordering: JSON keys are always sorted
// ---------------------------------------------------------------------------

#[test]
fn lang_json_keys_are_sorted() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

    let rows = json
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("rows array")?;
    assert!(!rows.is_empty());
    // Check the exact keys in serde_json's canonical map order.
    // Struct fields on the wire may be in declaration order.
    for row in rows {
        let map = row.as_object().context("row must be an object")?;
        let keys = map.keys().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(
            keys,
            [
                "avg_lines",
                "bytes",
                "code",
                "files",
                "lang",
                "lines",
                "tokens"
            ]
        );
    }
    Ok(())
}

#[test]
fn export_json_keys_are_sorted() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("rows array")?;
    assert!(!rows.is_empty());
    // Check the exact keys in serde_json's canonical map order.
    // Struct fields on the wire may be in declaration order.
    for row in rows {
        let map = row.as_object().context("row must be an object")?;
        let keys = map.keys().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(
            keys,
            [
                "blanks", "bytes", "code", "comments", "kind", "lang", "lines", "module", "path",
                "tokens"
            ]
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Sorting invariants: descending by code, then by name
// ---------------------------------------------------------------------------

#[test]
fn lang_rows_sorted_by_code_desc_then_name_asc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(|v| v.as_array())
        .context("rows array")?;

    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("code must be u64")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("code must be u64")?;
        let a_lang = pair
            .first()
            .context("missing pair entry")?
            .get("lang")
            .context("missing lang")?
            .as_str()
            .context("lang must be a string")?;
        let b_lang = pair
            .get(1)
            .context("missing pair entry")?
            .get("lang")
            .context("missing lang")?
            .as_str()
            .context("lang must be a string")?;

        assert!(
            a_code > b_code || (a_code == b_code && a_lang <= b_lang),
            "lang rows must be sorted desc by code, asc by name: \
             {a_lang}({a_code}) should come before {b_lang}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn module_rows_sorted_by_code_desc_then_name_asc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(|v| v.as_array())
        .context("rows array")?;

    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("code must be u64")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("code must be u64")?;
        let a_mod = pair
            .first()
            .context("missing pair entry")?
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module must be a string")?;
        let b_mod = pair
            .get(1)
            .context("missing pair entry")?
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module must be a string")?;

        assert!(
            a_code > b_code || (a_code == b_code && a_mod <= b_mod),
            "module rows must be sorted desc by code, asc by name: \
             {a_mod}({a_code}) should come before {b_mod}({b_code})"
        );
    }

    Ok(())
}

#[test]
fn export_rows_sorted_by_code_desc_then_path_asc() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(|v| v.as_array())
        .context("rows array")?;

    for pair in rows.windows(2) {
        let a_code = pair
            .first()
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("code must be u64")?;
        let b_code = pair
            .get(1)
            .context("missing pair entry")?
            .get("code")
            .context("missing code")?
            .as_u64()
            .context("code must be u64")?;
        let a_path = pair
            .first()
            .context("missing pair entry")?
            .get("path")
            .context("missing path")?
            .as_str()
            .context("path must be a string")?;
        let b_path = pair
            .get(1)
            .context("missing pair entry")?
            .get("path")
            .context("missing path")?
            .as_str()
            .context("path must be a string")?;

        assert!(
            a_code > b_code || (a_code == b_code && a_path <= b_path),
            "export rows must be sorted desc by code, asc by path: \
             {a_path}({a_code}) should come before {b_path}({b_code})"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 4. Receipt envelope determinism
// ---------------------------------------------------------------------------

#[test]
fn lang_receipt_has_required_envelope_fields() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    assert!(
        json.get("schema_version").is_some(),
        "missing schema_version"
    );
    assert!(
        json.get("generated_at_ms").is_some(),
        "missing generated_at_ms"
    );
    assert!(json.get("tool").is_some(), "missing tool");
    assert!(json.get("mode").is_some(), "missing mode");
    assert_eq!(json["mode"], "lang");
    assert_eq!(json["schema_version"], 2);

    Ok(())
}

#[test]
fn module_receipt_has_required_envelope_fields() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    assert!(
        json.get("schema_version").is_some(),
        "missing schema_version"
    );
    assert_eq!(json["mode"], "module");
    assert_eq!(json["schema_version"], 2);

    Ok(())
}

#[test]
fn export_json_receipt_has_required_envelope_fields() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    assert!(
        json.get("schema_version").is_some(),
        "missing schema_version"
    );
    assert_eq!(json["mode"], "export");
    assert_eq!(json["schema_version"], 2);

    Ok(())
}

// ---------------------------------------------------------------------------
// 5. Path normalization in output: no backslashes
// ---------------------------------------------------------------------------

#[test]
fn export_paths_use_forward_slashes() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(|v| v.as_array())
        .context("rows array")?;

    for row in rows {
        let path = row
            .get("path")
            .context("missing path")?
            .as_str()
            .context("path field must be a string")?;
        assert!(!path.contains('\\'), "path contains backslash: {path}");
    }

    Ok(())
}

#[test]
fn export_modules_use_forward_slashes() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(|v| v.as_array())
        .context("rows array")?;

    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module field must be a string")?;
        assert!(
            !module.contains('\\'),
            "module key contains backslash: {module}"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 6. Schema version stability
// ---------------------------------------------------------------------------

#[test]
fn schema_version_constants_match_expected() {
    assert_eq!(tokmd_types::SCHEMA_VERSION, 2, "core schema version");
    assert_eq!(
        tokmd_types::HANDOFF_SCHEMA_VERSION,
        5,
        "handoff schema version"
    );
    assert_eq!(
        tokmd_types::CONTEXT_BUNDLE_SCHEMA_VERSION,
        2,
        "context bundle schema version"
    );
    assert_eq!(
        tokmd_types::CONTEXT_SCHEMA_VERSION,
        4,
        "context schema version"
    );
    assert_eq!(
        tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION,
        3,
        "cockpit schema version"
    );
    assert_eq!(
        tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION,
        9,
        "analysis schema version"
    );
}

// ---------------------------------------------------------------------------
// 7. Multiple runs produce same row count
// ---------------------------------------------------------------------------

#[test]
fn lang_row_count_is_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let count = || -> anyhow::Result<usize> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "json"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        let rows = json
            .get("rows")
            .and_then(serde_json::Value::as_array)
            .context("missing rows array")?;
        assert!(!rows.is_empty(), "the fixture must have rows");
        Ok(rows.len())
    };
    assert_eq!(count()?, count()?, "lang row count must be stable");

    Ok(())
}

#[test]
fn export_row_count_is_stable() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let count = || -> anyhow::Result<usize> {
        let o = tokmd_cmd()
            .args(["export", "--format", "json"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        let rows = json
            .get("rows")
            .and_then(serde_json::Value::as_array)
            .context("missing rows array")?;
        assert!(!rows.is_empty(), "the fixture must have rows");
        Ok(rows.len())
    };
    assert_eq!(count()?, count()?, "export row count must be stable");

    Ok(())
}

// ---------------------------------------------------------------------------
// 8. Redaction determinism via CLI
// ---------------------------------------------------------------------------

#[test]
fn redacted_export_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "json", "--redact", "paths"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        assert!(!stdout.trim().is_empty());
        assert!(serde_json::from_str::<serde_json::Value>(&stdout)?.is_object());
        Ok(normalize_envelope(&stdout))
    };
    assert_eq!(
        run()?,
        run()?,
        "redacted export JSON must be byte-stable across runs"
    );

    Ok(())
}

#[test]
fn redacted_paths_are_hashed_not_plaintext() -> anyhow::Result<()> {
    #[path = "support/receipt_cmd.rs"]
    mod receipt_cmd;
    use anyhow::Context as _;

    let o = receipt_cmd::command(common::fixture_root())
        .args(["export", "--format", "json", "--redact", "paths"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(|v| v.as_array())
        .context("rows array")?;

    let raw = receipt_cmd::command(common::fixture_root())
        .args(["export", "--format", "json"])
        .output()?;
    assert_cmd_ok(&raw);
    let plain: serde_json::Value = serde_json::from_slice(&raw.stdout)?;
    let original = plain
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("plain rows")?;
    assert!(!original.is_empty());
    let mut expected = Vec::new();
    for row in original {
        let path = row
            .get("path")
            .and_then(serde_json::Value::as_str)
            .context("plain path")?;
        expected.push(tokmd_format::redact::redact_receipt_path(path));
    }
    let mut actual = Vec::new();
    for row in rows {
        let path = row
            .get("path")
            .and_then(serde_json::Value::as_str)
            .context("redacted path")?;
        assert!(!path.contains(['/', '\\']));
        let (hash, extension) = path.split_once('.').context("fixture file extension")?;
        assert!(!extension.is_empty());
        assert_eq!(hash.len(), 16);
        assert!(
            hash.bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        );
        actual.push(path);
    }
    expected.sort();
    actual.sort();
    assert_eq!(actual, expected);
    Ok(())
}

// ---------------------------------------------------------------------------
// 9. JSONL meta record consistency
// ---------------------------------------------------------------------------

#[test]
fn export_jsonl_meta_record_is_deterministic() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let run = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "jsonl"])
            .output()
            .context("run")?;
        assert_cmd_ok(&o);
        let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
        let first_line = stdout.lines().next().context("missing JSONL metadata")?;
        let meta: serde_json::Value = serde_json::from_str(first_line)?;
        assert_eq!(
            meta.get("type").and_then(serde_json::Value::as_str),
            Some("meta")
        );
        Ok(normalize_envelope(first_line))
    };
    assert_eq!(
        run()?,
        run()?,
        "JSONL meta record must be byte-stable across runs"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// 10. Totals consistency: totals match sum of rows
// ---------------------------------------------------------------------------

#[test]
fn lang_totals_match_row_sums() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;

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
        total["code"].as_u64().context("total code must be u64")?,
        "code total"
    );
    assert_eq!(
        sum_lines,
        total["lines"].as_u64().context("total lines must be u64")?,
        "lines total"
    );
    assert_eq!(
        sum_files,
        total["files"].as_u64().context("total files must be u64")?,
        "files total"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// 11. Path normalization: module keys use forward slashes
// ---------------------------------------------------------------------------

#[test]
fn module_json_keys_use_forward_slashes() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .and_then(|v| v.as_array())
        .context("rows array")?;

    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("module field must be a string")?;
        assert!(
            !module.contains('\\'),
            "module key contains backslash: {module}"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 12. Export JSONL: every line is valid JSON
// ---------------------------------------------------------------------------

#[test]
fn export_jsonl_all_lines_valid_json() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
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

// ---------------------------------------------------------------------------
// 13. Export CSV: consistent column count across all rows
// ---------------------------------------------------------------------------

#[test]
fn export_csv_consistent_column_count() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let o = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run")?;
    assert_cmd_ok(&o);
    let stdout = String::from_utf8(o.stdout).context("invalid UTF-8 output")?;
    assert!(!stdout.trim().is_empty());
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(!lines.is_empty(), "CSV output must not be empty");

    let header_cols = lines
        .first()
        .context("missing lines entry")?
        .split(',')
        .count();
    for (i, line) in lines.iter().enumerate() {
        let cols = line.split(',').count();
        assert_eq!(
            cols, header_cols,
            "CSV row {i} has {cols} columns, expected {header_cols}"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// 14. Run and diff receipt determinism
// ---------------------------------------------------------------------------

#[test]
#[cfg(feature = "analysis")]
fn run_receipt_is_deterministic_across_runs() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let temp1 = tempfile::tempdir()?;
    let temp2 = tempfile::tempdir()?;

    let run = |temp: &tempfile::TempDir| -> anyhow::Result<String> {
        let output = tokmd_cmd()
            .arg("run")
            .arg("--output-dir")
            .arg(temp.path())
            .output()
            .context("failed to run tokmd run")?;
        assert!(output.status.success(), "run command failed");

        let receipt_path = temp.path().join("receipt.json");
        let contents = std::fs::read_to_string(&receipt_path)?;
        assert!(serde_json::from_str::<serde_json::Value>(&contents)?.is_object());
        Ok(normalize_envelope(&contents))
    };

    assert_eq!(
        run(&temp1)?,
        run(&temp2)?,
        "run receipt.json must be byte-identical across runs"
    );

    Ok(())
}

#[test]
#[cfg(feature = "analysis")]
fn diff_receipt_is_deterministic_across_runs() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let temp = tempfile::tempdir()?;
    let run1_dir = temp.path().join("run1");
    let run2_dir = temp.path().join("run2");

    for output_dir in [&run1_dir, &run2_dir] {
        let output = tokmd_cmd()
            .arg("run")
            .arg("--output-dir")
            .arg(output_dir)
            .output()
            .context("failed to run tokmd run")?;
        assert!(
            output.status.success(),
            "run command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let run_diff = || -> anyhow::Result<String> {
        let output = tokmd_cmd()
            .arg("diff")
            .arg("--from")
            .arg(run1_dir.join("receipt.json"))
            .arg("--to")
            .arg(run2_dir.join("receipt.json"))
            .arg("--format")
            .arg("json")
            .output()
            .context("failed to run tokmd diff")?;
        assert!(
            output.status.success(),
            "diff command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );

        let contents = String::from_utf8(output.stdout).context("invalid UTF-8 diff")?;
        assert!(serde_json::from_str::<serde_json::Value>(&contents)?.is_object());
        Ok(normalize_envelope(&contents))
    };

    assert_eq!(
        run_diff()?,
        run_diff()?,
        "diff receipt json must be byte-identical across runs"
    );

    Ok(())
}
