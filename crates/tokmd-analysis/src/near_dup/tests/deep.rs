//! Deep invariant tests for near-duplicate detection.
//!
//! Focuses on mathematical properties (Jaccard similarity degradation,
//! combinatorial pair counts), scope isolation, cluster representative
//! selection, and boundary conditions.

use crate::near_dup::{NearDupLimits, build_near_dup_report};
use anyhow::{Context, Result};
use tempfile::TempDir;
use tokmd_analysis_types::NearDupScope;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── Helpers ─────────────────────────────────────────────────────

fn source_text(n: usize, seed: usize) -> String {
    (0..n)
        .map(|i| format!("tok_{seed}_{i}"))
        .collect::<Vec<_>>()
        .join(" + ")
}

fn content_with_overlap(shared: usize, unique: usize, seed: usize) -> String {
    let shared_part: Vec<String> = (0..shared).map(|i| format!("shared_{i}")).collect();
    let unique_part: Vec<String> = (0..unique).map(|i| format!("unique_{seed}_{i}")).collect();
    let mut all = shared_part;
    all.extend(unique_part);
    all.join(" + ")
}

fn make_row(path: &str, module: &str, lang: &str, code: usize, bytes: usize) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: module.to_string(),
        lang: lang.to_string(),
        kind: FileKind::Parent,
        code,
        comments: 0,
        blanks: 0,
        lines: code,
        bytes,
        tokens: code * 5,
    }
}

fn write_file(dir: &TempDir, rel: &str, content: &str) -> Result<()> {
    let path = dir.path().join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    std::fs::write(&path, content).with_context(|| format!("write {}", path.display()))
}

fn make_export(rows: Vec<FileRow>) -> ExportData {
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

// ── 1. Similarity degrades with increasing divergence ───────────

#[test]
fn similarity_degrades_with_increasing_divergence() -> Result<()> {
    let dir = TempDir::new()?;
    let base = content_with_overlap(100, 0, 0);

    // File A is the base
    write_file(&dir, "a.rs", &base)?;

    // Files with increasing divergence: 10%, 30%, 60% unique tokens
    let b = content_with_overlap(90, 10, 1);
    let c = content_with_overlap(70, 30, 2);
    let d = content_with_overlap(40, 60, 3);
    write_file(&dir, "b.rs", &b)?;
    write_file(&dir, "c.rs", &c)?;
    write_file(&dir, "d.rs", &d)?;

    let rows = vec![
        make_row("a.rs", "(root)", "Rust", 100, 5000),
        make_row("b.rs", "(root)", "Rust", 100, 5000),
        make_row("c.rs", "(root)", "Rust", 100, 5000),
        make_row("d.rs", "(root)", "Rust", 100, 5000),
    ];
    let export = make_export(rows);
    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.0,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    // All four files share at least 40 tokens, so each comparison must exist.
    let similarity = |other: &str| {
        report
            .pairs
            .iter()
            .find(|pair| {
                (pair.left == "a.rs" && pair.right == other)
                    || (pair.right == "a.rs" && pair.left == other)
            })
            .map(|pair| pair.similarity)
            .with_context(|| format!("missing a.rs comparison with {other}"))
    };
    let ab = similarity("b.rs")?;
    let ac = similarity("c.rs")?;
    let ad = similarity("d.rs")?;
    assert!(
        ab > ac && ac > ad && ad > 0.0,
        "expected decreasing similarities: {ab}, {ac}, {ad}"
    );
    Ok(())
}

// ── 2. Four identical files produce C(4,2)=6 pairs ─────────────

#[test]
fn four_identical_files_produce_six_pairs() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 42);

    for name in &["w.rs", "x.rs", "y.rs", "z.rs"] {
        write_file(&dir, name, &content)?;
    }
    let rows: Vec<FileRow> = ["w.rs", "x.rs", "y.rs", "z.rs"]
        .iter()
        .map(|n| make_row(n, "(root)", "Rust", 100, 5000))
        .collect();
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.5,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(
        report.pairs.len(),
        6,
        "C(4,2)=6 pairs expected from 4 identical files"
    );

    Ok(())
}

// ── 3. Threshold boundary: similarity == threshold is included ──

#[test]
fn threshold_boundary_includes_equal_similarity() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 99);

    write_file(&dir, "a.rs", &content)?;
    write_file(&dir, "b.rs", &content)?;
    let rows = vec![
        make_row("a.rs", "(root)", "Rust", 100, 5000),
        make_row("b.rs", "(root)", "Rust", 100, 5000),
    ];
    let export = make_export(rows);

    // Identical files have similarity 1.0; threshold at 1.0 should include them
    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        1.0,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(
        report.pairs.len(),
        1,
        "identical files at threshold=1.0 should yield exactly one pair"
    );

    Ok(())
}

// ── 4. Fingerprint counts are consistent for identical files ────

#[test]
fn fingerprint_counts_are_consistent_for_identical_files() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 7);

    write_file(&dir, "a.rs", &content)?;
    write_file(&dir, "b.rs", &content)?;
    let rows = vec![
        make_row("a.rs", "(root)", "Rust", 100, 5000),
        make_row("b.rs", "(root)", "Rust", 100, 5000),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.0,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.pairs.len(), 1);
    let pair = report
        .pairs
        .first()
        .context("expected a fingerprint pair")?;
    assert_eq!(
        pair.left_fingerprints, pair.right_fingerprints,
        "identical files should have equal fingerprint counts"
    );

    Ok(())
}

// ── 5. Different sized files have different fingerprint counts ──

#[test]
fn different_sized_files_have_different_fingerprint_counts() -> Result<()> {
    let dir = TempDir::new()?;
    // Small file: 50 shared tokens, Large file: 50 shared + 200 unique
    let small = content_with_overlap(50, 0, 0);
    let large = content_with_overlap(50, 200, 1);
    write_file(&dir, "small.rs", &small)?;
    write_file(&dir, "large.rs", &large)?;
    let rows = vec![
        make_row("small.rs", "(root)", "Rust", 50, 2000),
        make_row("large.rs", "(root)", "Rust", 250, 10000),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.0,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.pairs.len(), 1);
    let pair = report
        .pairs
        .first()
        .context("expected a fingerprint pair")?;
    // The file with more content should have more fingerprints
    let (small_fp, large_fp) = if pair.left == "large.rs" {
        (pair.right_fingerprints, pair.left_fingerprints)
    } else {
        (pair.left_fingerprints, pair.right_fingerprints)
    };
    assert!(
        large_fp > small_fp,
        "larger file ({large_fp}) should have more fingerprints than smaller ({small_fp})"
    );

    Ok(())
}

// ── 6. Cluster representative with equal connectivity ─────────────

#[test]
fn cluster_representative_with_asymmetric_star_topology() -> Result<()> {
    let dir = TempDir::new().unwrap();
    // All 4 identical files: every node has the same connections,
    // so the representative is the alphabetically-first file.
    let hub_content = source_text(100, 0);
    write_file(&dir, "hub.rs", &hub_content)?;
    write_file(&dir, "a.rs", &hub_content)?;
    write_file(&dir, "b.rs", &hub_content)?;
    write_file(&dir, "c.rs", &hub_content)?;

    let rows = vec![
        make_row("hub.rs", "(root)", "Rust", 100, 5000),
        make_row("a.rs", "(root)", "Rust", 100, 5000),
        make_row("b.rs", "(root)", "Rust", 100, 5000),
        make_row("c.rs", "(root)", "Rust", 100, 5000),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.5,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    let [cluster] = report
        .clusters
        .as_deref()
        .context("missing four-file cluster")?
    else {
        anyhow::bail!("expected a single cluster, got {:?}", report.clusters);
    };
    assert_eq!(cluster.files, ["a.rs", "b.rs", "c.rs", "hub.rs"]);
    assert_eq!(cluster.pair_count, 6);
    assert_eq!(
        cluster.representative, "a.rs",
        "resolve equal connectivity alphabetically"
    );
    Ok(())
}

// ── 7. Global scope finds cross-module pairs ────────────────────

#[test]
fn global_scope_finds_cross_module_and_cross_lang_pairs() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 55);

    std::fs::create_dir_all(dir.path().join("mod_a"))?;
    std::fs::create_dir_all(dir.path().join("mod_b"))?;
    write_file(&dir, "mod_a/file.rs", &content)?;
    write_file(&dir, "mod_b/file.py", &content)?;

    let rows = vec![
        make_row("mod_a/file.rs", "mod_a", "Rust", 100, 5000),
        make_row("mod_b/file.py", "mod_b", "Python", 100, 5000),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.5,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.files_analyzed, 2);
    let [pair] = report.pairs.as_slice() else {
        anyhow::bail!("expected one cross-module, cross-language pair");
    };
    assert_eq!(
        (pair.left.as_str(), pair.right.as_str()),
        ("mod_a/file.rs", "mod_b/file.py")
    );

    Ok(())
}

// ── 8. Module scope isolates files in different modules ─────────

#[test]
fn module_scope_isolates_identical_files_in_different_modules() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 66);

    std::fs::create_dir_all(dir.path().join("mod_a"))?;
    std::fs::create_dir_all(dir.path().join("mod_b"))?;
    write_file(&dir, "mod_a/file.rs", &content)?;
    write_file(&dir, "mod_b/file.rs", &content)?;

    let rows = vec![
        make_row("mod_a/file.rs", "mod_a", "Rust", 100, 5000),
        make_row("mod_b/file.rs", "mod_b", "Rust", 100, 5000),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Module,
        0.5,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.files_analyzed, 2);
    assert!(
        report.pairs.is_empty(),
        "module scope should not pair files from different modules"
    );

    Ok(())
}

// ── 9. Lang scope isolates identical files with different languages

#[test]
fn lang_scope_isolates_identical_files_with_different_languages() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 77);

    write_file(&dir, "file.rs", &content)?;
    write_file(&dir, "file.py", &content)?;

    let rows = vec![
        make_row("file.rs", "(root)", "Rust", 100, 5000),
        make_row("file.py", "(root)", "Python", 100, 5000),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Lang,
        0.5,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.files_analyzed, 2);
    assert!(
        report.pairs.is_empty(),
        "lang scope should not pair files with different languages"
    );

    Ok(())
}

// ── 10. Multiple exclude patterns all applied ───────────────────

#[test]
fn multiple_exclude_patterns_all_applied() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 88);

    write_file(&dir, "keep.rs", &content)?;
    write_file(&dir, "gen_file.rs", &content)?;
    write_file(&dir, "vendor_lib.rs", &content)?;
    write_file(&dir, "also_keep.rs", &content)?;

    let rows = vec![
        make_row("keep.rs", "(root)", "Rust", 100, 5000),
        make_row("gen_file.rs", "(root)", "Rust", 100, 5000),
        make_row("vendor_lib.rs", "(root)", "Rust", 100, 5000),
        make_row("also_keep.rs", "(root)", "Rust", 100, 5000),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.5,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &["gen_*".to_string(), "vendor_*".to_string()],
    )?;

    assert_eq!(report.excluded_by_pattern, Some(2));
    let [pair] = report.pairs.as_slice() else {
        anyhow::bail!("expected only the pair of unexcluded files");
    };
    assert_eq!(
        (pair.left.as_str(), pair.right.as_str()),
        ("also_keep.rs", "keep.rs")
    );
    Ok(())
}

// ── 11. Pair paths have left <= right (lexicographic) ───────────

#[test]
fn pair_paths_have_left_less_than_or_equal_to_right() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 99);

    for name in &["z.rs", "a.rs", "m.rs"] {
        write_file(&dir, name, &content)?;
    }
    let rows: Vec<FileRow> = ["z.rs", "a.rs", "m.rs"]
        .iter()
        .map(|n| make_row(n, "(root)", "Rust", 100, 5000))
        .collect();
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.5,
        100,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.pairs.len(), 3);
    for pair in &report.pairs {
        assert!(
            pair.left <= pair.right,
            "pair ordering violated: {} > {}",
            pair.left,
            pair.right
        );
    }

    Ok(())
}

// ── 12. max_files limit produces skip tracking ──────────────────

#[test]
fn ten_files_max_three_yields_seven_skipped() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 5);

    for i in 0..10 {
        let name = format!("f{i:02}.rs");
        write_file(&dir, &name, &content)?;
    }
    let rows: Vec<FileRow> = (0..10)
        .map(|i| {
            make_row(
                &format!("f{i:02}.rs"),
                "(root)",
                "Rust",
                (10 - i) * 10,
                5000,
            )
        })
        .collect();
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.5,
        3,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.files_analyzed, 3);
    assert_eq!(report.files_skipped, 7, "10 files - 3 max = 7 skipped");

    Ok(())
}

// ── 13. File selection prefers highest code lines ───────────────

#[test]
fn file_selection_prefers_highest_code_lines() -> Result<()> {
    let dir = TempDir::new()?;
    let content = source_text(100, 10);

    // The lowest-code file comes first by name and has the most bytes.
    let padded = format!("{content}\n//{}", "x".repeat(4096));
    write_file(&dir, "a-small.rs", &padded)?;
    write_file(&dir, "b-big.rs", &content)?;
    write_file(&dir, "c-medium.rs", &content)?;

    let rows = vec![
        make_row("a-small.rs", "(root)", "Rust", 10, padded.len()),
        make_row("c-medium.rs", "(root)", "Rust", 500, content.len()),
        make_row("b-big.rs", "(root)", "Rust", 1000, content.len()),
    ];
    let export = make_export(rows);

    let report = build_near_dup_report(
        dir.path(),
        &export,
        NearDupScope::Global,
        0.0,
        2,
        Some(1000),
        &NearDupLimits::default(),
        &[],
    )?;

    assert_eq!(report.files_skipped, 1);
    let [pair] = report.pairs.as_slice() else {
        anyhow::bail!("expected the two highest code counts to form a pair");
    };
    assert_eq!(
        (pair.left.as_str(), pair.right.as_str()),
        ("b-big.rs", "c-medium.rs")
    );
    Ok(())
}
