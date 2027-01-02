//! Compare serialized receipts without hiding non-time changes or failed runs.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;

#[path = "export_jsonl.rs"]
mod export_jsonl;
#[path = "fixture_export.rs"]
mod fixture_export;
#[path = "inventory.rs"]
mod inventory;

pub(super) fn fixture_rows(text: &str) -> Result<Vec<Value>> {
    let rows = export_jsonl::rows(text)?;
    fixture_export::check(&rows, None)?;
    Ok(rows)
}

pub(super) fn run(root: &Path, args: &[&str]) -> Result<String> {
    let output = inventory::run(root, args)?;
    let command = args.first().context("missing command")?;
    let mode = if *command == "analyze" {
        "analysis"
    } else {
        *command
    };
    let jsonl = args.contains(&"jsonl");
    let metadata = if jsonl {
        fixture_rows(&output)?;
        output.lines().next().context("missing metadata")?
    } else {
        &output
    };
    let value: Value = serde_json::from_str(metadata)?;
    ensure!(
        value.get("mode").and_then(Value::as_str) == Some(mode),
        "unexpected mode in {metadata}"
    );
    ensure!(
        value
            .get("generated_at_ms")
            .and_then(Value::as_u64)
            .is_some(),
        "missing creation time"
    );
    ensure!(
        value.pointer("/tool/name").and_then(Value::as_str) == Some("tokmd"),
        "unexpected tool"
    );
    ensure!(
        value.pointer("/tool/version").and_then(Value::as_str) == Some(env!("CARGO_PKG_VERSION")),
        "unexpected tool version"
    );
    let status = value.get("status").and_then(Value::as_str);
    if mode == "analysis" {
        // tests/data has a marker for local ignores, but no Git history.
        ensure!(
            status == Some("complete")
                || (status == Some("partial")
                    && value
                        .get("warnings")
                        .and_then(Value::as_array)
                        .is_some_and(|w| !w.is_empty()
                            && w.iter().all(|v| v
                                .as_str()
                                .is_some_and(|s| s.starts_with("git scan failed:"))))),
            "unexpected analysis status: {value}"
        );
        ensure!(
            value
                .pointer("/derived/totals/files")
                .and_then(Value::as_u64)
                == Some(7),
            "expected all seven fixture files"
        );
    } else {
        ensure!(
            status == Some("complete"),
            "incomplete {mode} receipt: {value}"
        );
        if !jsonl {
            let rows = value
                .get("rows")
                .and_then(Value::as_array)
                .context("missing rows")?;
            if mode == "lang" {
                // A file containing only a comment can have no language contribution.
                let code = value
                    .pointer("/total/code")
                    .and_then(Value::as_u64)
                    .context("missing code total")?;
                ensure!(
                    rows.is_empty() == (code == 0),
                    "rows disagree with code total: {value}"
                );
                ensure!(
                    value
                        .pointer("/total/files")
                        .and_then(Value::as_u64)
                        .is_some_and(|n| n > 0),
                    "missing physical files"
                );
            } else {
                ensure!(!rows.is_empty(), "empty {mode} rows");
            }
        }
    }

    // Re-serializing Value would sort map keys and erase whitespace changes.
    // Keep the original bytes, including the version and every data record.
    let timestamp =
        regex::Regex::new(r#"("(?:generated_at_ms|export_generated_at_ms)"\s*:\s*)\d+"#)?;
    let expected_times = 1 + usize::from(
        value
            .pointer("/source/export_generated_at_ms")
            .is_some_and(Value::is_u64),
    );
    ensure!(
        timestamp.find_iter(&output).count() == expected_times,
        "unexpected timestamp fields"
    );
    Ok(timestamp.replace_all(&output, "${1}0").into_owned())
}
