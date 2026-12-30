//! Check the entire default export stream from a nonempty fixture.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn rows(stdout: &str) -> Result<Vec<Value>> {
    let mut lines = stdout.lines();
    let meta: Value = serde_json::from_str(lines.next().context("missing JSONL metadata")?)
        .context("invalid JSONL metadata")?;
    ensure!(
        meta.get("type").and_then(Value::as_str) == Some("meta")
            && meta.get("status").and_then(Value::as_str) == Some("complete")
            && meta.pointer("/args/children").and_then(Value::as_str) == Some("separate")
            && meta.get("mode").and_then(Value::as_str) == Some("export")
            && meta
                .get("schema_version")
                .and_then(Value::as_u64)
                .is_some_and(|v| v > 0),
        "first record must be export metadata with a schema version"
    );
    let mut rows = Vec::new();
    let mut parents = BTreeSet::new();
    let mut children = BTreeSet::new();
    for (i, line) in lines.enumerate() {
        let number = i + 2;
        let row: Value =
            serde_json::from_str(line).with_context(|| format!("invalid JSONL line {number}"))?;
        ensure!(
            row.get("type").and_then(Value::as_str) == Some("row"),
            "expected a row on line {number}"
        );
        let path = row
            .get("path")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .with_context(|| format!("missing path on line {number}"))?;
        let lang = row
            .get("lang")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .with_context(|| format!("missing language on line {number}"))?;
        ensure!(
            row.get("code").and_then(Value::as_u64).is_some(),
            "missing code on line {number}"
        );
        match row.get("kind").and_then(Value::as_str) {
            Some("parent") => ensure!(parents.insert(path.to_owned()), "duplicate parent {path}"),
            Some("child") => ensure!(
                children.insert((path.to_owned(), lang.to_owned())),
                "duplicate {lang} child in {path}"
            ),
            _ => anyhow::bail!("missing or invalid kind on line {number}"),
        }
        rows.push(row);
    }
    ensure!(!parents.is_empty(), "missing export data rows");
    // Export sorts by code, so a child may precede its parent.
    for (path, lang) in children {
        ensure!(parents.contains(&path), "orphan {lang} child in {path}");
    }
    Ok(rows)
}
