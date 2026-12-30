//! Bind each declared bundle payload to its fixture path and actual bytes.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::Path};

pub(super) fn verify(root: &Path, manifest: &Value, expected: &[(&str, &str)]) -> Result<()> {
    let artifacts = manifest
        .get("artifacts")
        .and_then(Value::as_array)
        .context("missing artifacts")?;
    let mut seen = BTreeSet::new();
    for item in artifacts {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .context("missing artifact name")?;
        let path = item
            .get("path")
            .and_then(Value::as_str)
            .context("missing artifact path")?;
        ensure!(
            expected.contains(&(name, path)) && seen.insert(name),
            "unexpected or duplicate artifact {item}"
        );
        let count = item
            .get("bytes")
            .and_then(Value::as_u64)
            .context("missing artifact bytes")?;
        if name == "manifest" {
            ensure!(
                count == 0 && item.get("hash").is_none(),
                "manifest cannot hash itself"
            );
            continue;
        }
        let contents = fs::read(root.join(path)).with_context(|| format!("opening {path}"))?;
        ensure!(
            !contents.is_empty() && count == contents.len() as u64,
            "incorrect byte count for {name}"
        );
        ensure!(
            item.pointer("/hash/algo").and_then(Value::as_str) == Some("blake3"),
            "wrong digest type for {name}"
        );
        let digest = blake3::hash(&contents).to_hex();
        ensure!(
            item.pointer("/hash/hash").and_then(Value::as_str) == Some(digest.as_str()),
            "incorrect hash of {path}"
        );
    }
    ensure!(seen.len() == expected.len(), "incomplete bundle {seen:?}");
    Ok(())
}

/// Check the text under each marker, including its position in the full selection.
pub(super) fn verify_text(text: &str, paths: &[String], root: &Path) -> Result<()> {
    let normalized = text.replace("\r\n", "\n");
    let mut sections = normalized.split("// === ");
    ensure!(
        sections.next() == Some(""),
        "expected code to start at a file marker"
    );
    for path in paths {
        let (name, content) = sections
            .next()
            .and_then(|part| part.split_once(" ===\n"))
            .with_context(|| format!("missing code section for {path}"))?;
        ensure!(name == path, "expected {path}, got {name}");
        let source = fs::read_to_string(root.join(path))?.replace("\r\n", "\n");
        ensure!(
            !source.trim().is_empty() && content.trim() == source.trim(),
            "wrong text for {path}"
        );
    }
    ensure!(sections.next().is_none(), "extra code section");
    Ok(())
}
