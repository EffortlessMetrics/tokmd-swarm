//! The map is the unbudgeted set of parent rows. The code payload is ordered by selection.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn check(text: &str, expected: &[&str]) -> Result<()> {
    let mut seen = BTreeSet::new();
    for (line, raw) in text.lines().enumerate() {
        let row: Value =
            serde_json::from_str(raw).with_context(|| format!("invalid map line {}", line + 1))?;
        let path = row
            .get("path")
            .and_then(Value::as_str)
            .context("missing map path")?;
        ensure!(
            row.get("kind").and_then(Value::as_str) == Some("parent"),
            "unexpected map row {row}"
        );
        ensure!(
            row.get("lang")
                .and_then(Value::as_str)
                .is_some_and(|v| !v.is_empty())
                && row.get("code").and_then(Value::as_u64).is_some(),
            "missing language or code for {path}"
        );
        ensure!(
            expected.contains(&path) && seen.insert(path.to_owned()),
            "unexpected or duplicate map parent {path}"
        );
    }
    ensure!(
        seen.len() == expected.len(),
        "incomplete map {seen:?}, expected {expected:?}"
    );
    Ok(())
}
