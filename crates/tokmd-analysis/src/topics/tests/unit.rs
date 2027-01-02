//! Focused unit tests for topic-cloud extraction.

use crate::topics::build_topic_clouds;
use anyhow::Context as _;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── helpers ──────────────────────────────────────────────────────────

fn row(path: &str, module: &str, tokens: usize) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: module.to_string(),
        lang: "Rust".to_string(),
        kind: FileKind::Parent,
        code: 10,
        comments: 0,
        blanks: 0,
        lines: 10,
        bytes: 100,
        tokens,
    }
}

fn export(rows: Vec<FileRow>, roots: &[&str]) -> ExportData {
    ExportData {
        rows,
        module_roots: roots.iter().map(|s| s.to_string()).collect(),
        module_depth: 2,
        children: ChildIncludeMode::Separate,
    }
}

fn overall_terms(data: &ExportData) -> Vec<String> {
    build_topic_clouds(data)
        .overall
        .iter()
        .map(|t| t.term.clone())
        .collect()
}

// ── 1. deeply nested paths yield all non-stopword segments ───────────

#[test]
fn deeply_nested_path_extracts_all_segments() {
    let data = export(
        vec![row(
            "alpha/bravo/charlie/delta/feature.rs",
            "alpha/bravo",
            50,
        )],
        &[],
    );
    let terms = overall_terms(&data);
    // "rs" is an extension stopword, rest should appear
    for expected in ["alpha", "bravo", "charlie", "delta", "feature"] {
        assert!(
            terms.contains(&expected.to_string()),
            "missing '{expected}'"
        );
    }
}

// ── 2. duplicate paths in same module accumulate tf ──────────────────

#[test]
fn duplicate_paths_accumulate_tf() -> anyhow::Result<()> {
    let data = export(
        vec![
            row("mod_a/widget.rs", "mod_a", 100),
            row("mod_a/widget.rs", "mod_a", 100),
        ],
        &[],
    );
    let clouds = build_topic_clouds(&data);
    let widget = clouds
        .overall
        .iter()
        .find(|t| t.term == "widget")
        .context("widget should exist")?;
    // Two rows contribute, so tf should be 2 * weight(100)
    assert_eq!(widget.tf, 200, "tf should accumulate across duplicate rows");
    Ok(())
}

// ── 3. per_module keys exactly match input modules ───────────────────

#[test]
fn per_module_keys_match_input_modules() {
    let data = export(
        vec![
            row("alpha/foo.rs", "alpha", 50),
            row("beta/bar.rs", "beta", 50),
            row("beta/baz.rs", "beta", 50),
        ],
        &[],
    );
    let clouds = build_topic_clouds(&data);
    let keys: Vec<&String> = clouds.per_module.keys().collect();
    assert_eq!(keys, vec!["alpha", "beta"]);
}

// ── 4. mixed parent and child rows only use parents ──────────────────

#[test]
fn mixed_parent_child_rows_only_parents_contribute() {
    let mut parent = row("mod/parent_term.rs", "mod", 50);
    let mut child = row("mod/child_term.rs", "mod", 50);
    child.kind = FileKind::Child;
    parent.kind = FileKind::Parent;
    let data = export(vec![parent, child], &[]);
    let terms = overall_terms(&data);
    assert!(
        terms.contains(&"parent".to_string()),
        "parent term should be present"
    );
    // "child" could match as a term from "child_term", but the child row is filtered
    assert!(
        !terms.iter().any(|t| t == "child"),
        "child row terms should not appear: {terms:?}"
    );
}

// ── 5. many modules each get their own per_module entry ──────────────

#[test]
fn many_modules_each_get_per_module_entry() {
    let rows: Vec<FileRow> = (0..15)
        .map(|i| row(&format!("mod_{i}/file_{i}.rs"), &format!("mod_{i}"), 50))
        .collect();
    let data = export(rows, &[]);
    let clouds = build_topic_clouds(&data);
    assert_eq!(clouds.per_module.len(), 15);
}

// ── 6. overall tf sums across modules ────────────────────────────────

#[test]
fn overall_tf_sums_across_modules() -> anyhow::Result<()> {
    let data = export(
        vec![
            row("mod_a/shared.rs", "mod_a", 30),
            row("mod_b/shared.rs", "mod_b", 70),
        ],
        &[],
    );
    let clouds = build_topic_clouds(&data);
    let shared = clouds
        .overall
        .iter()
        .find(|t| t.term == "shared")
        .context("shared should exist")?;
    // tf should be sum of weights: 30 + 70 = 100
    assert_eq!(shared.tf, 100, "overall tf should sum across modules");
    Ok(())
}

// ── 7. module roots are case-insensitive stopwords ───────────────────

#[test]
fn module_roots_case_insensitive_stopword() {
    // Module root "Packages" should filter "packages" (lowercased)
    let data = export(
        vec![row("Packages/core/util.rs", "Packages/core", 50)],
        &["Packages"],
    );
    let terms = overall_terms(&data);
    assert!(
        !terms.contains(&"packages".to_string()),
        "'packages' (from root 'Packages') should be stopped"
    );
}

// ── 8. per_module sorted descending by score then by term ────────────

#[test]
fn per_module_sorted_descending_by_score_then_term() -> anyhow::Result<()> {
    let rows: Vec<FileRow> = (0..10)
        .map(|i| row(&format!("m/term_{i}.rs"), "m", (i + 1) * 10))
        .collect();
    let data = export(rows, &[]);
    let clouds = build_topic_clouds(&data);
    let m_terms = clouds
        .per_module
        .get("m")
        .context("module 'm' should exist")?;
    for [prev, next] in m_terms.array_windows() {
        let ordering = prev
            .score
            .partial_cmp(&next.score)
            .unwrap_or(std::cmp::Ordering::Equal);
        assert!(
            ordering != std::cmp::Ordering::Less,
            "per_module not sorted: {} ({}) < {} ({})",
            prev.term,
            prev.score,
            next.term,
            next.score,
        );
        if (prev.score - next.score).abs() < f64::EPSILON {
            assert!(
                prev.term <= next.term,
                "tie-break should be alphabetical: '{}' > '{}'",
                prev.term,
                next.term,
            );
        }
    }
    Ok(())
}

// ── 9. equally frequent terms share the same IDF ─────────────────

#[test]
fn single_module_idf_is_constant() -> anyhow::Result<()> {
    let data = export(
        vec![row("m/alpha.rs", "m", 100), row("m/beta.rs", "m", 100)],
        &[],
    );
    let clouds = build_topic_clouds(&data);
    // Both names occur in exactly one of the two files.
    let m_terms = clouds
        .per_module
        .get("m")
        .context("expected m module topics")?;
    let alpha = m_terms
        .iter()
        .find(|t| t.term == "alpha")
        .context("expected alpha entry")?;
    let beta = m_terms
        .iter()
        .find(|t| t.term == "beta")
        .context("expected beta entry")?;
    assert_eq!(alpha.tf, beta.tf);
    assert_eq!((alpha.df, beta.df), (1, 1));
    assert!((alpha.score - 100.0 * (1.0 + 1.5_f64.ln())).abs() < 1e-10);
    assert!((alpha.score - beta.score).abs() < f64::EPSILON);
    Ok(())
}

// ── 10. high-token file dominates tf ─────────────────────────────────

#[test]
fn high_token_file_dominates_tf_in_module() -> anyhow::Result<()> {
    let data = export(
        vec![row("m/small.rs", "m", 1), row("m/huge.rs", "m", 10_000)],
        &[],
    );
    let clouds = build_topic_clouds(&data);
    let m_terms = clouds
        .per_module
        .get("m")
        .context("expected m module topics")?;
    let huge = m_terms
        .iter()
        .find(|t| t.term == "huge")
        .context("expected huge entry")?;
    let small = m_terms
        .iter()
        .find(|t| t.term == "small")
        .context("expected small entry")?;
    assert!(
        huge.tf > small.tf,
        "huge.tf ({}) should exceed small.tf ({})",
        huge.tf,
        small.tf
    );
    Ok(())
}

// ── 11. empty path segments are skipped ──────────────────────────────

#[test]
fn empty_path_segments_are_skipped() {
    // Double slashes create empty segments
    let data = export(vec![row("a//b///c.rs", "a", 50)], &[]);
    let terms = overall_terms(&data);
    // Should only have real tokens, no empty strings
    for t in &terms {
        assert!(!t.is_empty(), "empty term found in {terms:?}");
    }
}

// ── 12. all-stopword path yields no terms ────────────────────────────

#[test]
fn path_with_only_stopwords_yields_no_contribution() {
    let data = export(vec![row("src/lib/mod/test/index.rs", "src/lib", 50)], &[]);
    let clouds = build_topic_clouds(&data);
    // Every segment is a stopword → no terms extracted
    assert!(clouds.overall.is_empty());
}

// ── 13. unique term in one module scores higher than shared term ──────

#[test]
fn unique_term_has_higher_idf_than_ubiquitous_term() -> anyhow::Result<()> {
    // "common" appears in both modules; "unique" only in mod_a
    let data = export(
        vec![
            row("mod_a/common.rs", "mod_a", 50),
            row("mod_a/unique.rs", "mod_a", 50),
            row("mod_b/common.rs", "mod_b", 50),
            row("mod_b/other.rs", "mod_b", 50),
        ],
        &[],
    );
    let clouds = build_topic_clouds(&data);
    let mod_a = clouds
        .per_module
        .get("mod_a")
        .context("expected mod_a module topics")?;
    let common = mod_a
        .iter()
        .find(|t| t.term == "common")
        .context("expected common entry")?;
    let unique = mod_a
        .iter()
        .find(|t| t.term == "unique")
        .context("expected unique entry")?;
    // same tf weight, but "unique" has df=1 vs "common" df=2 → higher score
    assert!(
        unique.score > common.score,
        "unique ({}) should score higher than common ({})",
        unique.score,
        common.score
    );
    Ok(())
}

// ── 14. u64::MAX tokens clamp to u32::MAX weight ─────────────────────

#[test]
fn very_large_token_count_does_not_panic() {
    let data = export(vec![row("m/big.rs", "m", usize::MAX)], &[]);
    let clouds = build_topic_clouds(&data);
    // Should not panic; term should exist with clamped weight
    assert!(
        clouds.overall.iter().any(|t| t.term == "big"),
        "should extract term even with MAX tokens"
    );
}

// ── 15. extension stopwords cover many languages ─────────────────────

#[test]
fn common_extensions_are_stopped() {
    // Each file extension should be filtered as a stopword
    let extensions = ["rs", "js", "ts", "py", "go", "java", "cpp", "swift"];
    for ext in extensions {
        let path = format!("mod/feature.{ext}");
        let data = export(vec![row(&path, "mod", 50)], &[]);
        let terms = overall_terms(&data);
        assert!(
            !terms.contains(&ext.to_string()),
            "extension '{ext}' should be a stopword, got {terms:?}"
        );
    }
}

#[test]
fn file_frequency_keeps_shared_terms_first_when_modules_are_regrouped() -> anyhow::Result<()> {
    let mut data = export(
        ["a", "b", "d", "e", "f"]
            .into_iter()
            .map(|name| row(&format!("api/{name}.rs"), "api", 10))
            .collect(),
        &[],
    );
    let grouped = build_topic_clouds(&data);
    let first = grouped.overall.first().context("expected shared topic")?;
    assert_eq!(first.term, "api");
    assert_eq!((first.tf, first.df, first.score), (50, 5, 50.0));
    let rare = grouped
        .overall
        .iter()
        .find(|t| t.term == "a")
        .context("a")?;
    assert!((rare.score - 10.0 * (1.0 + 3.0_f64.ln())).abs() < 1e-10);
    let group = grouped.per_module.get("api").context("api module")?;
    assert_eq!(
        serde_json::to_value(group)?,
        serde_json::to_value(&grouped.overall)?
    );

    for file in &mut data.rows {
        file.module.clone_from(&file.path);
    }
    let split = build_topic_clouds(&data);
    assert_eq!(split.per_module.len(), 5);
    assert_eq!(
        serde_json::to_value(split.overall)?,
        serde_json::to_value(grouped.overall)?
    );
    for terms in split.per_module.values() {
        let shared = terms.iter().find(|t| t.term == "api").context("api")?;
        assert_eq!((shared.tf, shared.df, shared.score), (10, 5, 10.0));
    }
    Ok(())
}

#[test]
fn file_frequency_counts_only_parents_with_terms() -> anyhow::Result<()> {
    let mut child = row("api/child.rs", "embedded", 99);
    child.kind = FileKind::Child;
    let data = export(
        vec![
            row("api/api.rs", "group", 7),
            row("beta.rs", "group", 7),
            row("src/lib.rs", "ignored", 99),
            child,
        ],
        &[],
    );
    let topics = build_topic_clouds(&data);
    assert_eq!(topics.per_module.len(), 1);
    assert_eq!(topics.overall.len(), 2);
    let api = topics.overall.first().context("expected api")?;
    assert_eq!(api.term, "api");
    // The repeated term contributes twice to TF and once to file frequency.
    assert_eq!((api.tf, api.df), (14, 1));
    assert!((api.score - 14.0 * (1.0 + 1.5_f64.ln())).abs() < 1e-10);
    Ok(())
}

#[test]
fn file_frequency_caps_repeated_weights_in_one_path() -> anyhow::Result<()> {
    let topics = build_topic_clouds(&export(vec![row("api/api.rs", "one", usize::MAX)], &[]));
    let api = topics.overall.first().context("expected api")?;
    assert_eq!(
        (api.tf, api.df, api.score),
        (u32::MAX, 1, f64::from(u32::MAX))
    );
    Ok(())
}

#[test]
fn file_frequency_caps_weights_across_files_in_a_module() -> anyhow::Result<()> {
    let data = export(
        vec![
            row("api.rs", "one", usize::MAX),
            row("src/api.rs", "one", 2),
        ],
        &[],
    );
    let topics = build_topic_clouds(&data);
    let api = topics
        .per_module
        .get("one")
        .and_then(|terms| terms.first())
        .context("expected api")?;
    assert_eq!(
        (api.tf, api.df, api.score),
        (u32::MAX, 2, f64::from(u32::MAX))
    );
    Ok(())
}

#[test]
fn file_frequency_caps_overall_weights_across_modules() -> anyhow::Result<()> {
    let data = export(
        vec![
            row("api.rs", "one", usize::MAX),
            row("src/api.rs", "two", 2),
        ],
        &[],
    );
    let topics = build_topic_clouds(&data);
    let api = topics.overall.first().context("expected api")?;
    assert_eq!(
        (api.tf, api.df, api.score),
        (u32::MAX, 2, f64::from(u32::MAX))
    );
    let other = topics
        .per_module
        .get("two")
        .and_then(|terms| terms.first())
        .context("second module")?;
    assert_eq!((other.tf, other.df, other.score), (2, 2, 2.0));
    Ok(())
}
