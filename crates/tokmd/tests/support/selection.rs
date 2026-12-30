//! Receipt checks for the seven physical parents in the common fixture.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeSet;

/// Return paths in receipt order. A cap changes the charge, not the original size.
pub(super) fn selected(receipt: &Value, exclude_md: bool) -> Result<Vec<String>> {
    let (list, count) = match receipt.get("mode").and_then(Value::as_str) {
        Some("context") => ("files", "file_count"),
        Some("handoff") => ("included_files", "bundled_files"),
        other => anyhow::bail!("unexpected selection mode {other:?}"),
    };
    let files = receipt
        .get(list)
        .and_then(Value::as_array)
        .with_context(|| format!("missing {list}"))?;
    let expected: BTreeSet<_> = [
        "Cargo.toml",
        "README.md",
        "large.rs",
        "mixed.md",
        "script.js",
        "space file.rs",
        "src/main.rs",
    ]
    .into_iter()
    .filter(|p| !exclude_md || !p.ends_with(".md"))
    .collect();
    let mut seen = BTreeSet::new();
    let mut total = 0_u64;
    let mut paths = Vec::new();
    for file in files {
        let path = file
            .get("path")
            .and_then(Value::as_str)
            .context("missing selection path")?;
        ensure!(seen.insert(path), "duplicate selection {path}");
        let tokens = file
            .get("tokens")
            .and_then(Value::as_u64)
            .with_context(|| format!("missing tokens for {path}"))?;
        let charge = match file.get("effective_tokens") {
            Some(value) => value.as_u64().context("invalid effective charge")?,
            None => tokens,
        };
        ensure!(charge <= tokens && tokens > 0, "invalid charge for {path}");
        total = total.checked_add(charge).context("token total overflow")?;
        paths.push(path.to_owned());
    }
    ensure!(
        seen == expected,
        "unexpected selection {seen:?}, expected {expected:?}"
    );
    ensure!(
        receipt.get(count).and_then(Value::as_u64) == Some(files.len() as u64),
        "incorrect {count}"
    );
    ensure!(
        receipt.get("used_tokens").and_then(Value::as_u64) == Some(total),
        "incorrect token charge, expected {total}"
    );
    ensure!(
        receipt
            .get("budget_tokens")
            .and_then(Value::as_u64)
            .is_some_and(|budget| total <= budget),
        "tokens exceed budget"
    );
    Ok(paths)
}
