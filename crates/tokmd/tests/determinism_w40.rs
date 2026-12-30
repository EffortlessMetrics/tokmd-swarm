//! Determinism regression suite – wave 40.
//!
//! Verifies byte-stable output across repeated runs, sort invariants,
//! path normalization, and structural stability for all receipt-producing
//! commands.
//!
//! Run with: `cargo test -p tokmd --test determinism_w40`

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

// ===========================================================================
// 1. Five-run byte-stability tests
// ===========================================================================

#[test]
fn lang_json_five_runs_identical() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["lang", "--format", "json"]);
    let runs: Vec<String> = (0..5).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for i in 1..5 {
        assert_eq!(
            runs[0], runs[i],
            "lang JSON run 0 vs {i} must be byte-identical"
        );
    }

    Ok(())
}

#[test]
fn module_json_five_runs_identical() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["module", "--format", "json"]);
    let runs: Vec<String> = (0..5).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for i in 1..5 {
        assert_eq!(
            runs[0], runs[i],
            "module JSON run 0 vs {i} must be byte-identical"
        );
    }

    Ok(())
}

#[test]
fn export_json_five_runs_identical() -> anyhow::Result<()> {
    let run = || stability::run(common::fixture_root(), &["export", "--format", "json"]);
    let runs: Vec<String> = (0..5).map(|_| run()).collect::<anyhow::Result<_>>()?;
    for i in 1..5 {
        assert_eq!(
            runs[0], runs[i],
            "export JSON run 0 vs {i} must be byte-identical"
        );
    }

    Ok(())
}

// ===========================================================================
// 2. JSON key sorting (BTreeMap guarantee) – top-level envelope
// ===========================================================================

#[test]
fn lang_json_top_level_keys_sorted() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let map = json.as_object().context("top-level object")?;
    let keys: Vec<&String> = map.keys().collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(
        keys, sorted,
        "lang receipt top-level keys must be alphabetically sorted"
    );

    Ok(())
}

#[test]
fn module_json_top_level_keys_sorted() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let map = json.as_object().context("top-level object")?;
    let keys: Vec<&String> = map.keys().collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(
        keys, sorted,
        "module receipt top-level keys must be alphabetically sorted"
    );

    Ok(())
}

#[test]
fn export_json_top_level_keys_sorted() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let map = json.as_object().context("top-level object")?;
    let keys: Vec<&String> = map.keys().collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(
        keys, sorted,
        "export receipt top-level keys must be alphabetically sorted"
    );

    Ok(())
}

// ===========================================================================
// 3. Row sort invariants
// ===========================================================================

#[test]
fn lang_rows_sorted_desc_code_asc_name() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert!(!rows.is_empty(), "must have at least one row");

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
fn module_rows_sorted_consistently() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert!(!rows.is_empty(), "must have at least one row");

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
fn file_rows_sorted_consistently() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert!(!rows.is_empty(), "must have at least one row");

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
            "file sort violated: {a_path}({a_code}) before {b_path}({b_code})"
        );
    }

    Ok(())
}

// ===========================================================================
// 4. Path normalization – forward slashes everywhere
// ===========================================================================

#[test]
fn all_paths_use_forward_slashes_in_export() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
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
        assert!(
            !path.contains('\\'),
            "row[{i}].path contains backslash: {path}"
        );
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        assert!(
            !module.contains('\\'),
            "row[{i}].module contains backslash: {module}"
        );
    }

    Ok(())
}

#[test]
fn no_os_path_separators_in_markdown_output() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["module", "--format", "md"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let stdout = String::from_utf8_lossy(&o.stdout);

    // On Windows the OS separator is backslash; module keys must use forward slashes.
    for line in stdout.lines() {
        if line.starts_with('|') && !line.contains("---") {
            assert!(
                !line.contains('\\'),
                "Markdown output contains backslash: {line}"
            );
        }
    }

    Ok(())
}

#[test]
fn no_os_path_separators_in_tsv_output() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["module", "--format", "tsv"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let stdout = String::from_utf8_lossy(&o.stdout);

    for line in stdout.lines() {
        let first_col = line.split('\t').next().context("missing first column")?;
        assert!(
            !first_col.contains('\\'),
            "TSV module column contains backslash: {first_col}"
        );
    }

    Ok(())
}

#[test]
fn no_os_path_separators_in_csv_output() -> anyhow::Result<()> {
    let o = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("run tokmd")?;
    assert!(o.status.success(), "command failed: {o:?}");
    let stdout = String::from_utf8_lossy(&o.stdout);

    for (i, line) in stdout.lines().enumerate() {
        if i == 0 {
            continue; // skip header
        }
        assert!(
            !line.contains('\\'),
            "CSV row {i} contains backslash: {line}"
        );
    }

    Ok(())
}

// ===========================================================================
// 5. Timestamp normalization consistency
// ===========================================================================

#[test]
fn timestamps_are_only_nondeterministic_field_lang() -> anyhow::Result<()> {
    let run = || -> anyhow::Result<Value> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success(), "command failed: {o:?}");
        serde_json::from_slice::<Value>(&o.stdout).context("valid JSON")
    };
    let mut a = run()?;
    let mut b = run()?;

    // Timestamps should differ (or at least exist)
    assert!(a["generated_at_ms"].is_number());
    assert!(b["generated_at_ms"].is_number());

    // Zero out timestamps
    if let Some(map) = a.as_object_mut() {
        map.insert("generated_at_ms".to_string(), Value::Number(0.into()));
    }
    if let Some(map) = b.as_object_mut() {
        map.insert("generated_at_ms".to_string(), Value::Number(0.into()));
    }
    assert_eq!(a, b, "only generated_at_ms should differ between lang runs");

    Ok(())
}

// ===========================================================================
// 6. Structural stability – row and field counts
// ===========================================================================

#[test]
fn lang_names_deterministic_across_runs() -> anyhow::Result<()> {
    let get_names = || -> anyhow::Result<Vec<String>> {
        let o = tokmd_cmd()
            .args(["lang", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success(), "command failed: {o:?}");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        json.get("rows")
            .context("missing rows")?
            .as_array()
            .context("rows")?
            .iter()
            .map(|r| {
                r.get("lang")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .context("missing lang")
            })
            .collect::<anyhow::Result<Vec<_>>>()
    };
    let a = get_names()?;
    let b = get_names()?;
    assert_eq!(a, b, "language names must be identical across runs");
    assert!(!a.is_empty(), "should have at least one language");

    Ok(())
}

#[test]
fn export_file_kinds_deterministic() -> anyhow::Result<()> {
    let get_kinds = || -> anyhow::Result<Vec<String>> {
        let o = tokmd_cmd()
            .args(["export", "--format", "json"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success(), "command failed: {o:?}");
        let json: Value = serde_json::from_slice(&o.stdout).context("valid JSON")?;
        json.get("rows")
            .context("missing rows")?
            .as_array()
            .context("rows")?
            .iter()
            .map(|r| {
                r.get("kind")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .context("missing kind")
            })
            .collect::<anyhow::Result<Vec<_>>>()
    };
    let a = get_kinds()?;
    let b = get_kinds()?;
    assert_eq!(a, b, "file kinds must be identical across runs");

    Ok(())
}

#[test]
fn export_csv_header_deterministic() -> anyhow::Result<()> {
    let get_header = || -> anyhow::Result<String> {
        let o = tokmd_cmd()
            .args(["export", "--format", "csv"])
            .output()
            .context("run tokmd")?;
        assert!(o.status.success(), "command failed: {o:?}");
        let stdout = std::str::from_utf8(&o.stdout)?;
        Ok(stdout
            .lines()
            .next()
            .context("missing CSV header")?
            .to_owned())
    };
    let a = get_header()?;
    let b = get_header()?;
    assert_eq!(a, b, "CSV header must be identical across runs");
    assert!(a.contains("path"), "CSV header must contain 'path' column");

    Ok(())
}

#[test]
fn export_jsonl_line_order_deterministic() -> anyhow::Result<()> {
    let get_lines = || -> anyhow::Result<Vec<String>> {
        let text = stability::run(common::fixture_root(), &["export", "--format", "jsonl"])?;
        text.lines()
            .skip(1)
            .map(|line| {
                let row: Value = serde_json::from_str(line)?;
                row.get("path")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .context("missing path")
            })
            .collect()
    };
    let a = get_lines()?;
    let b = get_lines()?;
    assert_eq!(a, b, "JSONL row order must be identical across runs");

    Ok(())
}

#[test]
fn top_truncation_is_deterministic() -> anyhow::Result<()> {
    let run = || {
        stability::run(
            common::fixture_root(),
            &["lang", "--format", "json", "--top", "1"],
        )
    };
    let a = run()?;
    let b = run()?;
    let c = run()?;
    assert_eq!(a, b, "--top 1 must be deterministic (1 vs 2)");
    assert_eq!(b, c, "--top 1 must be deterministic (2 vs 3)");

    Ok(())
}
