// Snapshot tests for analysis_explain module using insta

use super::required_lookup;
use crate::analysis_explain::catalog;

fn assert_lookup_snapshot(metric: &str) -> anyhow::Result<()> {
    let snapshot_name = format!("lookup_{metric}");
    let text = required_lookup(metric)?;
    insta::assert_snapshot!(snapshot_name, text);
    Ok(())
}

#[test]
fn snapshot_catalog_full() {
    let text = catalog();
    insta::assert_snapshot!("catalog_full", text);
}

#[test]
fn snapshot_lookup_metrics() -> anyhow::Result<()> {
    let metrics = [
        "doc_density",
        "whitespace_ratio",
        "verbosity",
        "test_density",
        "todo_density",
        "polyglot_entropy",
        "gini",
        "avg_cyclomatic",
        "max_cyclomatic",
        "avg_cognitive",
        "max_nesting_depth",
        "maintainability_index",
        "technical_debt_ratio",
        "halstead",
        "complexity_histogram",
        "hotspots",
        "bus_factor",
        "freshness",
        "code_age_distribution",
        "coupling",
        "predictive_churn",
        "duplicate_waste",
        "duplication_density",
        "imports",
        "entropy_suspects",
        "license_radar",
        "archetype",
        "context_window_fit",
    ];

    for metric in metrics {
        assert_lookup_snapshot(metric)?;
    }
    Ok(())
}

// Alias lookups should produce identical output to canonical lookups
#[test]
fn snapshot_alias_mi_matches_maintainability_index() -> anyhow::Result<()> {
    let canonical = required_lookup("maintainability_index")?;
    let via_alias = required_lookup("mi")?;
    assert_eq!(canonical, via_alias);
    Ok(())
}

#[test]
fn snapshot_alias_churn_matches_predictive_churn() -> anyhow::Result<()> {
    let canonical = required_lookup("predictive_churn")?;
    let via_alias = required_lookup("churn")?;
    assert_eq!(canonical, via_alias);
    Ok(())
}

#[test]
fn snapshot_alias_entropy_matches_entropy_suspects() -> anyhow::Result<()> {
    let canonical = required_lookup("entropy_suspects")?;
    let via_alias = required_lookup("entropy")?;
    assert_eq!(canonical, via_alias);
    Ok(())
}
