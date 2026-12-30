//! Deep tests for analysis_explain module (W69).
//!
//! Covers: lookup by canonical key, lookup by alias, normalization,
//! catalog determinism, unknown keys, edge cases.

use super::required_lookup;
use crate::analysis_explain::{catalog, lookup};

// ===================================================================
// 1. Canonical key lookups
// ===================================================================

#[test]
fn lookup_doc_density() -> anyhow::Result<()> {
    let result = required_lookup("doc_density")?;
    assert!(result.starts_with("doc_density:"));
    assert!(result.contains("comment"));
    Ok(())
}

#[test]
fn lookup_whitespace_ratio() -> anyhow::Result<()> {
    let result = required_lookup("whitespace_ratio")?;
    assert!(result.starts_with("whitespace_ratio:"));
    assert!(result.contains("blank"));
    Ok(())
}

#[test]
fn lookup_verbosity() -> anyhow::Result<()> {
    let result = required_lookup("verbosity")?;
    assert!(result.starts_with("verbosity:"));
    Ok(())
}

#[test]
fn lookup_test_density() -> anyhow::Result<()> {
    let result = required_lookup("test_density")?;
    assert!(result.starts_with("test_density:"));
    assert!(result.contains("test"));
    Ok(())
}

#[test]
fn lookup_todo_density() -> anyhow::Result<()> {
    let result = required_lookup("todo_density")?;
    assert!(result.starts_with("todo_density:"));
    Ok(())
}

#[test]
fn lookup_gini() -> anyhow::Result<()> {
    let result = required_lookup("gini")?;
    assert!(result.starts_with("gini:"));
    assert!(result.contains("file"));
    Ok(())
}

#[test]
fn lookup_hotspots() -> anyhow::Result<()> {
    let result = required_lookup("hotspots")?;
    assert!(result.starts_with("hotspots:"));
    Ok(())
}

#[test]
fn lookup_bus_factor() -> anyhow::Result<()> {
    let result = required_lookup("bus_factor")?;
    assert!(result.starts_with("bus_factor:"));
    assert!(result.contains("author"));
    Ok(())
}

#[test]
fn lookup_coupling() -> anyhow::Result<()> {
    let result = required_lookup("coupling")?;
    assert!(result.starts_with("coupling:"));
    Ok(())
}

#[test]
fn lookup_imports() -> anyhow::Result<()> {
    let result = required_lookup("imports")?;
    assert!(result.starts_with("imports:"));
    Ok(())
}

// ===================================================================
// 2. Alias lookups
// ===================================================================

#[test]
fn lookup_alias_docs() -> anyhow::Result<()> {
    let result = required_lookup("docs")?;
    assert!(result.starts_with("doc_density:"));
    Ok(())
}

#[test]
fn lookup_alias_todo() -> anyhow::Result<()> {
    let result = required_lookup("todo")?;
    assert!(result.starts_with("todo_density:"));
    Ok(())
}

#[test]
fn lookup_alias_churn() -> anyhow::Result<()> {
    let result = required_lookup("churn")?;
    assert!(result.starts_with("predictive_churn:"));
    Ok(())
}

// ===================================================================
// 3. Normalization
// ===================================================================

#[test]
fn lookup_normalizes_dashes() -> anyhow::Result<()> {
    let result = required_lookup("doc-density")?;
    assert!(result.starts_with("doc_density:"));
    Ok(())
}

#[test]
fn lookup_normalizes_spaces() -> anyhow::Result<()> {
    let result = required_lookup("doc density")?;
    assert!(result.starts_with("doc_density:"));
    Ok(())
}

#[test]
fn lookup_normalizes_case() -> anyhow::Result<()> {
    let result = required_lookup("DOC_DENSITY")?;
    assert!(result.starts_with("doc_density:"));
    Ok(())
}

#[test]
fn lookup_normalizes_dots() -> anyhow::Result<()> {
    let result = required_lookup("doc.density")?;
    assert!(result.starts_with("doc_density:"));
    Ok(())
}

#[test]
fn lookup_normalizes_leading_trailing_whitespace() -> anyhow::Result<()> {
    let result = required_lookup("  doc_density  ")?;
    assert!(result.starts_with("doc_density:"));
    Ok(())
}

// ===================================================================
// 4. Unknown keys
// ===================================================================

#[test]
fn lookup_unknown_key_returns_none() {
    assert!(lookup("nonexistent_metric").is_none());
}

#[test]
fn lookup_empty_string_returns_none() {
    assert!(lookup("").is_none());
}

// ===================================================================
// 5. Catalog
// ===================================================================

#[test]
fn catalog_starts_with_header() {
    let cat = catalog();
    assert!(cat.starts_with("Available metric/finding keys:"));
}

#[test]
fn catalog_contains_known_keys() {
    let cat = catalog();
    assert!(cat.contains("doc_density"));
    assert!(cat.contains("gini"));
    assert!(cat.contains("hotspots"));
    assert!(cat.contains("imports"));
}

#[test]
fn catalog_is_sorted() {
    let cat = catalog();
    let keys: Vec<&str> = cat
        .lines()
        .skip(1)
        .filter_map(|l| l.strip_prefix("- "))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted);
}

#[test]
fn catalog_has_no_duplicates() {
    let cat = catalog();
    let keys: Vec<&str> = cat
        .lines()
        .skip(1)
        .filter_map(|l| l.strip_prefix("- "))
        .collect();
    let mut deduped = keys.clone();
    deduped.dedup();
    assert_eq!(keys, deduped);
}

#[test]
fn catalog_is_deterministic() {
    let a = catalog();
    let b = catalog();
    assert_eq!(a, b, "catalog() must be deterministic");
}
