//! Expected path, language and row kind for tests/data with local ignores.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn check(rows: &[Value], excluded_path: Option<&str>) -> Result<usize> {
    // Compare identities independently of the order in which rows are emitted.
    let expected: BTreeSet<_> = [
        ("Cargo.toml", "TOML", "parent"),
        ("README.md", "Markdown", "parent"),
        ("large.rs", "Rust", "parent"),
        ("mixed.md", "Markdown", "parent"),
        ("mixed.md", "Rust", "child"),
        ("mixed.md", "JavaScript", "child"),
        ("script.js", "JavaScript", "parent"),
        ("space file.rs", "Rust", "parent"),
        ("src/main.rs", "Rust", "parent"),
    ]
    .into_iter()
    .filter(|(path, _, _)| Some(*path) != excluded_path)
    .collect();
    let mut actual = BTreeSet::new();
    for row in rows {
        let field = |key| {
            row.get(key)
                .and_then(Value::as_str)
                .with_context(|| format!("missing {key} in {row}"))
        };
        let key = (field("path")?, field("lang")?, field("kind")?);
        ensure!(
            row.get("code").and_then(Value::as_u64).is_some(),
            "missing code for {key:?}"
        );
        ensure!(actual.insert(key), "duplicate row {key:?}");
    }
    ensure!(actual == expected, "expected {expected:?}, got {actual:?}");
    Ok(actual
        .iter()
        .filter(|(_, _, kind)| *kind == "parent")
        .count())
}
