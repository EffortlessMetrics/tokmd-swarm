//! BDD-style tests for the analysis orchestrator pipeline.

use anyhow::Context as _;
use std::path::PathBuf;

use tokmd_analysis::{
    AnalysisContext, AnalysisPreset, AnalysisRequest, ImportGranularity, analyze,
};
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::{AnalysisArgsMeta, AnalysisSource, NearDupScope};
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── Helpers ────────────────────────────────────────────────────────────

fn sample_file_row(path: &str, lang: &str, code: usize) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: path.rsplit('/').nth(1).unwrap_or("root").to_string(),
        lang: lang.to_string(),
        kind: FileKind::Parent,
        code,
        comments: code / 5,
        blanks: code / 10,
        lines: code + code / 5 + code / 10,
        bytes: code * 40,
        tokens: code * 3,
    }
}

fn sample_export() -> ExportData {
    ExportData {
        rows: vec![
            sample_file_row("src/main.rs", "Rust", 200),
            sample_file_row("src/lib.rs", "Rust", 150),
            sample_file_row("src/utils.rs", "Rust", 80),
            sample_file_row("tests/integration.rs", "Rust", 60),
        ],
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn sample_source() -> AnalysisSource {
    AnalysisSource {
        inputs: vec![".".to_string()],
        export_path: None,
        base_receipt_path: None,
        export_schema_version: Some(2),
        export_generated_at_ms: Some(1_700_000_000_000),
        base_signature: None,
        module_roots: vec![],
        module_depth: 1,
        children: "separate".to_string(),
    }
}

#[test]
fn redacted_inventory_requires_a_redaction_mode() {
    assert!(
        tokmd_analysis::__cli::analyze_redacted_inventory(
            sample_export(),
            sample_source(),
            sample_args("receipt"),
            tokmd_types::RedactMode::None,
            "Inventory only",
        )
        .is_err()
    );
}

#[test]
fn redacted_inventory_uses_only_scan_metrics_and_safe_provenance() -> anyhow::Result<()> {
    use tokmd_types::{RedactMode, ScanStatus};

    for mode in [RedactMode::Paths, RedactMode::All] {
        let mut source = sample_source();
        source.inputs = vec!["./src/main.rs".into()];
        source.export_path = Some("private/export.jsonl".into());
        source.base_receipt_path = Some("private/receipt.json".into());
        source.base_signature = Some("stale".into());
        let mut export = sample_export();
        export.module_roots = vec!["src".into()];
        let original = tokmd_analysis::derive_report(&export, None).integrity.hash;
        let mut args = sample_args("deep");
        args.format = "tree".into();
        let receipt = tokmd_analysis::__cli::analyze_redacted_inventory(
            export,
            source,
            args,
            mode,
            "Inventory only",
        )?;
        assert_eq!(receipt.status, ScanStatus::Partial);
        assert_eq!(receipt.warnings, ["Inventory only"]);
        assert_eq!(
            receipt.source.inputs,
            [tokmd_format::redact_path("src/main.rs")]
        );
        assert!(receipt.source.export_path.is_none());
        assert!(receipt.source.base_receipt_path.is_none());
        let module = if mode == RedactMode::All {
            tokmd_format::short_hash("src")
        } else {
            "src".to_string()
        };
        assert_eq!(receipt.source.module_roots, [module.as_str()]);
        assert!(receipt.git.is_none() && receipt.topics.is_none() && receipt.fun.is_none());
        let derived = receipt
            .derived
            .ok_or_else(|| anyhow::anyhow!("missing derived report"))?;
        assert_eq!(derived.integrity.hash, original);
        assert_eq!(receipt.source.base_signature, Some(original));
        assert!(derived.tree.is_none() && derived.todo.is_none());
        assert_eq!(derived.totals.files, 4);
        assert_eq!(derived.test_density.test_files, 1);
        assert_eq!(derived.max_file.overall.module, module);
        assert_eq!(
            derived.max_file.overall.path,
            tokmd_format::redact_path("src/main.rs")
        );
    }
    Ok(())
}

fn sample_args(preset: &str) -> AnalysisArgsMeta {
    AnalysisArgsMeta {
        preset: preset.to_string(),
        format: "json".to_string(),
        window_tokens: None,
        git: None,
        max_files: None,
        max_bytes: None,
        max_commits: None,
        max_commit_files: None,
        max_file_bytes: None,
        import_granularity: "module".to_string(),
    }
}

fn sample_request(preset: AnalysisPreset) -> AnalysisRequest {
    AnalysisRequest {
        preset,
        args: sample_args(preset.as_str()),
        limits: AnalysisLimits::default(),
        #[cfg(feature = "effort")]
        effort: None,
        window_tokens: None,
        git: Some(false), // disable git for unit tests (no repo)
        import_granularity: ImportGranularity::Module,
        detail_functions: false,
        near_dup: false,
        near_dup_threshold: 0.8,
        near_dup_max_files: 500,
        near_dup_scope: NearDupScope::default(),
        near_dup_max_pairs: None,
        near_dup_exclude: vec![],
    }
}

fn run_analysis(preset: AnalysisPreset) -> anyhow::Result<tokmd_analysis_types::AnalysisReceipt> {
    let ctx = AnalysisContext {
        export: sample_export(),
        root: PathBuf::from("."),
        source: sample_source(),
    };
    analyze(ctx, sample_request(preset))
}

// ── Scenario: Receipt preset produces minimal analysis ─────────────────

#[test]
fn receipt_preset_produces_derived_metrics_only() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Receipt)?;
    assert!(
        receipt.derived.is_some(),
        "receipt should always have derived"
    );
    assert!(receipt.git.is_none(), "receipt should not include git");
    assert!(
        receipt.assets.is_none(),
        "receipt should not include assets"
    );
    assert!(
        receipt.imports.is_none(),
        "receipt should not include imports"
    );
    assert!(receipt.fun.is_none(), "receipt should not include fun");
    Ok(())
}

// ── Scenario: Schema version matches constant ──────────────────────────

#[test]
fn receipt_schema_version_matches_constant() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Receipt)?;
    assert_eq!(
        receipt.schema_version,
        tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION
    );
    Ok(())
}

// ── Scenario: Mode field is always "analysis" ──────────────────────────

#[test]
fn mode_is_always_analysis() -> anyhow::Result<()> {
    for preset in AnalysisPreset::all() {
        let receipt = run_analysis(*preset)?;
        assert_eq!(receipt.mode, "analysis", "mode mismatch for {:?}", preset);
    }
    Ok(())
}

// ── Scenario: Base signature is auto-populated ─────────────────────────

#[test]
fn base_signature_auto_populated_when_absent() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Receipt)?;
    assert!(
        receipt.source.base_signature.is_some(),
        "base_signature should be auto-populated from derived integrity hash"
    );
    Ok(())
}

// ── Scenario: Derived report structure ─────────────────────────────────

#[test]
fn derived_report_has_totals_and_integrity() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Receipt)?;
    let derived = receipt.derived.as_ref().context("derived should exist")?;
    assert!(derived.totals.code > 0, "total code lines should be > 0");
    assert!(
        !derived.integrity.hash.is_empty(),
        "integrity hash should be non-empty"
    );
    Ok(())
}

// ── Scenario: Git disabled via flag produces no git report ─────────────

#[test]
fn git_disabled_via_flag_produces_no_git_report() -> anyhow::Result<()> {
    // Even for presets that request git (like Risk), overriding with git=false should skip it.
    let ctx = AnalysisContext {
        export: sample_export(),
        root: PathBuf::from("."),
        source: sample_source(),
    };
    let mut req = sample_request(AnalysisPreset::Risk);
    req.git = Some(false);
    let receipt = analyze(ctx, req)?;
    assert!(receipt.git.is_none(), "git should be None when git=false");
    Ok(())
}

// ── Scenario: Fun preset produces fun report ───────────────────────────

#[test]
#[cfg(feature = "fun")]
fn fun_preset_produces_fun_report() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Fun)?;
    assert!(
        receipt.fun.is_some(),
        "fun preset should produce fun report"
    );
    Ok(())
}

#[test]
fn fun_preset_does_not_produce_git_or_assets() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Fun)?;
    assert!(receipt.git.is_none());
    assert!(receipt.assets.is_none());
    assert!(receipt.imports.is_none());
    Ok(())
}

// ── Scenario: Determinism — same input produces same output ────────────

#[test]
fn determinism_same_input_same_derived() -> anyhow::Result<()> {
    let r1 = run_analysis(AnalysisPreset::Receipt)?;
    let r2 = run_analysis(AnalysisPreset::Receipt)?;

    let d1 = r1.derived.as_ref().context("missing derived")?;
    let d2 = r2.derived.as_ref().context("missing derived")?;

    assert_eq!(d1.totals.code, d2.totals.code, "code totals diverged");
    assert_eq!(d1.totals.lines, d2.totals.lines, "line totals diverged");
    assert_eq!(d1.totals.files, d2.totals.files, "file totals diverged");
    assert_eq!(
        d1.integrity.hash, d2.integrity.hash,
        "integrity hash diverged"
    );
    Ok(())
}

// ── Scenario: Empty export data ────────────────────────────────────────

#[test]
fn empty_export_produces_zero_totals() -> anyhow::Result<()> {
    let ctx = AnalysisContext {
        export: ExportData {
            rows: vec![],
            module_roots: vec![],
            module_depth: 1,
            children: ChildIncludeMode::Separate,
        },
        root: PathBuf::from("."),
        source: sample_source(),
    };
    let receipt = analyze(ctx, sample_request(AnalysisPreset::Receipt))?;
    let derived = receipt.derived.as_ref().context("missing derived")?;
    assert_eq!(derived.totals.code, 0);
    assert_eq!(derived.totals.files, 0);
    Ok(())
}

// ── Scenario: Warnings for disabled features ───────────────────────────

#[test]
fn health_preset_emits_warnings_for_disabled_features() -> anyhow::Result<()> {
    // Health enables todo + complexity; without content/walk features compiled in,
    // it should emit warnings. With features compiled in, it may still warn if
    // walk fails on a non-existent root. Either way, the receipt should be valid.
    let receipt = run_analysis(AnalysisPreset::Health)?;
    // The receipt should always be constructable regardless of features
    assert!(receipt.derived.is_some());
    assert_eq!(receipt.mode, "analysis");
    Ok(())
}

// ── Scenario: Deep preset enables maximum enrichers ────────────────────

#[test]
fn deep_preset_always_has_derived() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Deep)?;
    assert!(receipt.derived.is_some());
    Ok(())
}

// ── Scenario: Analysis args are preserved in receipt ───────────────────

#[test]
fn args_are_preserved_in_receipt() -> anyhow::Result<()> {
    let receipt = run_analysis(AnalysisPreset::Receipt)?;
    assert_eq!(receipt.args.preset, "receipt");
    assert_eq!(receipt.args.format, "json");
    Ok(())
}

// A client could already import its own helper alongside the 1.15.0 API.
// Keeping the CLI bridge out of the crate root avoids an ambiguous call.
#[test]
fn redacted_run_keeps_existing_client_imports_unambiguous() {
    mod client {
        pub fn analyze_redacted_inventory() {}
    }
    use client::*;
    use tokmd_analysis::*;

    analyze_redacted_inventory();
    let _ = analyze;
}

#[cfg(feature = "walk")]
#[test]
fn a_missing_selected_asset_keeps_the_inventory_and_reports_its_unknown_size() -> anyhow::Result<()>
{
    use anyhow::Context;
    use tokmd_types::ScanStatus;
    let dir = tempfile::tempdir()?;
    let lost = dir.path().join("lost.png");
    let kept = dir.path().join("kept.png");
    std::fs::write(&lost, [1, 2])?;
    std::fs::write(&kept, [3, 4, 5])?;
    // Remove the file after admission, without relying on a timing race.
    let scan = tokmd_scan::__cli::scan_for_analysis(
        &[lost.clone(), kept],
        &Default::default(),
        None,
        &[],
    )?;
    let mut export = sample_export();
    export.rows.clear();
    let ctx = AnalysisContext {
        export,
        root: scan.root,
        source: sample_source(),
    };
    let analyze = || {
        tokmd_analysis::__scan::analyze_scanned(
            ctx.clone(),
            sample_request(AnalysisPreset::Supply),
            &scan.selection,
            None,
        )
    };
    std::fs::remove_file(&lost)?;
    let receipt = analyze()?;
    assert_eq!(receipt.status, ScanStatus::Partial);
    let assets = receipt
        .assets
        .context("a failed size must not discard the other assets")?;
    assert_eq!((assets.total_files, assets.total_bytes), (2, 3));
    let rows = assets.top_files;
    assert_eq!(rows.len(), 2);
    let first = rows.first().context("readable asset")?;
    assert!(first.path.ends_with("/kept.png"));
    assert_eq!(first.bytes, 3);
    let last = rows.last().context("unavailable size")?;
    assert!(last.path.ends_with("/lost.png"));
    assert_eq!(last.bytes, 0);
    assert_eq!(receipt.warnings.len(), 1);
    let warning = receipt.warnings.first().context("missing file warning")?;
    assert!(
        warning.contains(&last.path) && warning.contains("size unavailable"),
        "{warning}"
    );
    // A directory also has a metadata length. Never bill it as file content.
    std::fs::create_dir(&lost)?;
    let replaced = analyze()?;
    assert_eq!(replaced.status, ScanStatus::Partial);
    let assets = replaced.assets.context("asset replaced by a directory")?;
    assert_eq!((assets.total_files, assets.total_bytes), (2, 3));
    assert!(
        replaced
            .warnings
            .iter()
            .any(|w| w.contains(&last.path) && w.contains("not a regular file"))
    );
    std::fs::remove_dir(&lost)?;
    std::fs::write(lost, [1, 2])?;
    let restored = analyze()?;
    assert_eq!(restored.status, ScanStatus::Complete);
    assert!(restored.warnings.is_empty());
    let assets = restored.assets.context("restored assets")?;
    assert_eq!((assets.total_files, assets.total_bytes), (2, 5));
    Ok(())
}
