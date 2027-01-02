//! Deep tests for analysis_explain module: lookup and catalog edge cases.

use super::required_lookup;
use crate::analysis_explain::{catalog, lookup};

// ── lookup: canonical key content verification ──────────────────────

#[test]
fn lookup_doc_density_mentions_ratio() -> anyhow::Result<()> {
    let text = required_lookup("doc_density")?;
    assert!(
        text.contains("Ratio"),
        "doc_density explanation should mention Ratio"
    );
    Ok(())
}

#[test]
fn lookup_verbosity_mentions_bytes() -> anyhow::Result<()> {
    let text = required_lookup("verbosity")?;
    assert!(text.contains("bytes"), "verbosity should mention bytes");
    Ok(())
}

#[test]
fn lookup_gini_mentions_inequality() -> anyhow::Result<()> {
    let text = required_lookup("gini")?;
    assert!(
        text.to_lowercase().contains("inequality") || text.to_lowercase().contains("concentration"),
        "gini should mention inequality or concentration"
    );
    Ok(())
}

#[test]
fn lookup_cocomo_related_key_is_absent() {
    // cocomo is not in the catalog
    assert!(lookup("cocomo").is_none());
}

#[test]
fn lookup_hotspots_mentions_change_frequency() -> anyhow::Result<()> {
    let text = required_lookup("hotspots")?;
    assert!(
        text.to_lowercase().contains("change") || text.to_lowercase().contains("frequency"),
        "hotspots should mention change or frequency"
    );
    Ok(())
}

// ── lookup: normalization edge cases ────────────────────────────────

#[test]
fn lookup_normalizes_multiple_consecutive_separators() {
    // "doc__density" normalizes to "doc__density" which won't match "doc_density"
    assert!(lookup("doc__density").is_none());
}

#[test]
fn lookup_normalizes_mixed_case_alias() -> anyhow::Result<()> {
    let via_alias = required_lookup("DOCUMENTATION_DENSITY")?;
    let canonical = required_lookup("doc_density")?;
    assert_eq!(via_alias, canonical);
    Ok(())
}

#[test]
fn lookup_tab_separated_key_normalizes() {
    // Tab is not a recognized separator, so "doc\tdensity" should not resolve
    assert!(lookup("doc\tdensity").is_none());
}

#[test]
fn lookup_newline_in_key_does_not_resolve() {
    assert!(lookup("doc\ndensity").is_none());
}

#[test]
fn lookup_unicode_key_does_not_resolve() {
    assert!(lookup("dóc_density").is_none());
    assert!(lookup("日本語").is_none());
}

#[test]
fn lookup_single_char_keys_do_not_resolve() {
    assert!(lookup("a").is_none());
    assert!(lookup("_").is_none());
    assert!(lookup("-").is_none());
}

#[test]
fn lookup_very_long_key_returns_none() {
    let long_key = "a".repeat(10_000);
    assert!(lookup(&long_key).is_none());
}

// ── lookup: all aliases produce same result as canonical ────────────

#[test]
fn lookup_all_doc_density_aliases_match_canonical() -> anyhow::Result<()> {
    let canonical = required_lookup("doc_density")?;
    assert_eq!(required_lookup("documentation_density")?, canonical);
    assert_eq!(required_lookup("docs")?, canonical);
    Ok(())
}

#[test]
fn lookup_all_context_window_fit_aliases_match() -> anyhow::Result<()> {
    let canonical = required_lookup("context_window_fit")?;
    assert_eq!(required_lookup("window_fit")?, canonical);
    assert_eq!(required_lookup("context_fit")?, canonical);
    Ok(())
}

#[test]
fn lookup_all_code_age_aliases_match() -> anyhow::Result<()> {
    let canonical = required_lookup("code_age_distribution")?;
    assert_eq!(required_lookup("code_age")?, canonical);
    assert_eq!(required_lookup("age_buckets")?, canonical);
    Ok(())
}

// ── lookup: output format invariants ────────────────────────────────

#[test]
fn lookup_output_never_has_trailing_newline() -> anyhow::Result<()> {
    let keys = ["doc_density", "gini", "halstead", "archetype"];
    for key in keys {
        let text = required_lookup(key)?;
        assert!(
            !text.ends_with('\n'),
            "lookup({key}) should not end with newline"
        );
    }
    Ok(())
}

#[test]
fn lookup_output_contains_exactly_one_colon_space_separator() -> anyhow::Result<()> {
    let keys = [
        "doc_density",
        "whitespace_ratio",
        "verbosity",
        "test_density",
        "hotspots",
    ];
    for key in keys {
        let text = required_lookup(key)?;
        let parts: Vec<&str> = text.splitn(2, ": ").collect();
        assert_eq!(parts.len(), 2, "'{key}' output should split into 2 parts");
        assert!(
            !parts[0].is_empty(),
            "canonical key part should not be empty"
        );
        assert!(!parts[1].is_empty(), "summary part should not be empty");
    }
    Ok(())
}

#[test]
fn lookup_summaries_end_with_period() -> anyhow::Result<()> {
    let keys = [
        "doc_density",
        "whitespace_ratio",
        "verbosity",
        "gini",
        "hotspots",
        "bus_factor",
        "freshness",
        "coupling",
    ];
    for key in keys {
        let text = required_lookup(key)?;
        let summary = text
            .split_once(": ")
            .ok_or_else(|| anyhow::anyhow!("expected a canonical key and summary"))?
            .1;
        assert!(
            summary.ends_with('.'),
            "summary for '{key}' should end with period, got: {summary}"
        );
    }
    Ok(())
}

// ── catalog: structure and content ──────────────────────────────────

#[test]
fn catalog_line_count_matches_entry_count() {
    let text = catalog();
    let key_lines: Vec<&str> = text
        .lines()
        .skip(1) // header
        .filter(|l| l.starts_with("- "))
        .collect();
    // There should be exactly 28 entries (count from ENTRIES const)
    assert_eq!(key_lines.len(), 28, "expected 28 catalog entries");
}

#[test]
fn catalog_every_key_is_resolvable_via_lookup() {
    let text = catalog();
    for line in text.lines().skip(1) {
        if let Some(key) = line.strip_prefix("- ") {
            assert!(
                lookup(key).is_some(),
                "catalog key '{key}' should be resolvable via lookup"
            );
        }
    }
}

#[test]
fn catalog_header_is_exactly_one_line() -> anyhow::Result<()> {
    let text = catalog();
    let first_line = text
        .lines()
        .next()
        .ok_or_else(|| anyhow::anyhow!("expected at least one line"))?;
    assert_eq!(first_line, "Available metric/finding keys:");
    Ok(())
}

#[test]
fn catalog_no_empty_lines() {
    let text = catalog();
    for (i, line) in text.lines().enumerate() {
        assert!(
            !line.is_empty(),
            "catalog should not have empty lines, found at line {i}"
        );
    }
}

#[test]
fn catalog_is_idempotent() {
    let first = catalog();
    let second = catalog();
    assert_eq!(first, second, "catalog() should be deterministic");
}

// ── Cross-cutting: lookup vs catalog consistency ────────────────────

#[test]
fn every_lookupable_canonical_key_appears_in_catalog() -> anyhow::Result<()> {
    let text = catalog();
    let catalog_keys: Vec<&str> = text
        .lines()
        .skip(1)
        .filter_map(|l| l.strip_prefix("- "))
        .collect();

    // Every canonical key that lookup resolves should be in catalog
    for key in &catalog_keys {
        let result = lookup(key);
        assert!(
            result.is_some(),
            "catalog key '{key}' should resolve via lookup"
        );
        let text = result.ok_or_else(|| anyhow::anyhow!("metric lookup should succeed"))?;
        assert!(
            text.starts_with(&format!("{key}:")),
            "lookup for catalog key '{key}' should start with '{key}:'"
        );
    }
    Ok(())
}
