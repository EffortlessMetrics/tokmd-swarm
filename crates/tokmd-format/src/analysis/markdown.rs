//! Markdown renderer for tokmd analysis receipts.
//!
//! This module owns all Markdown formatting logic behind the `tokmd-format`
//! analysis facade.
//!
//! ## Effort rendering
//!
//! Effort sections are rendered in two tiers:
//!
//! 1. `receipt.effort` — preferred path for the newer effort-estimation
//!    receipt surface. Renders size basis, confidence, drivers,
//!    assumptions, and optional delta data.
//! 2. `derived.cocomo` — legacy fallback used when the richer `effort`
//!    section is absent but classic derived COCOMO data is present.
//!
//! The formatter intentionally renders whatever the receipt contains without
//! inferring missing estimate data.

use std::fmt::Write;
use tokmd_analysis_types::AnalysisReceipt;

mod api_surface;
mod archetype;
mod assets;
mod complexity;
mod corporate_fingerprint;
mod dependencies;
mod derived;
mod duplicates;
mod eco_label;
mod effort;
mod entropy;
mod git;
mod imports;
mod inputs;
mod license;
mod predictive_churn;
mod topics;

/// Render an [`AnalysisReceipt`] to a Markdown string.
///
/// This is the sole public entry point. All subsections (derived metrics,
/// effort, duplicates, complexity, etc.) are rendered internally.
pub fn render_md(receipt: &AnalysisReceipt) -> String {
    let mut out = String::new();
    out.push_str("# tokmd analysis\n\n");
    let _ = writeln!(out, "Preset: `{}`\n", receipt.args.preset);

    // The histogram counts files before display truncation. An empty top
    // list or zero functions alone cannot establish an empty measurement.
    let no_complexity_samples = receipt.complexity.as_ref().is_some_and(|cx| {
        cx.files.is_empty()
            && cx.total_functions == 0
            && cx.histogram.as_ref().is_some_and(|h| h.total == 0)
    });

    if receipt.status == tokmd_types::ScanStatus::Partial {
        out.push_str("> **Partial analysis**\n");
        if !receipt.warnings.is_empty() {
            // Diagnostic strings may include repository-controlled text or
            // local paths. Keep the summary bounded and point to the receipt.
            let _ = writeln!(
                out,
                "> Warnings: {}. See `warnings` in the JSON analysis receipt.",
                receipt.warnings.len()
            );
            if !no_complexity_samples
                && receipt
                    .warnings
                    .iter()
                    .any(|w| w.starts_with("complexity scan bounded:"))
            {
                out.push_str("> Complexity metrics cover only part of the eligible source.\n");
            }
        }
        out.push('\n');
    }

    if !receipt.source.inputs.is_empty() {
        inputs::render_inputs(&mut out, &receipt.source.inputs);
    }

    if let Some(archetype) = &receipt.archetype {
        archetype::render_archetype(&mut out, archetype);
    }

    if let Some(topics) = &receipt.topics {
        topics::render_topic_clouds(&mut out, topics);
    }

    if let Some(entropy) = &receipt.entropy {
        entropy::render_entropy_report(&mut out, entropy);
    }

    if let Some(license) = &receipt.license {
        license::render_license_report(&mut out, license);
    }

    if let Some(fingerprint) = &receipt.corporate_fingerprint {
        corporate_fingerprint::render_corporate_fingerprint(&mut out, fingerprint);
    }

    if let Some(churn) = &receipt.predictive_churn {
        predictive_churn::render_predictive_churn(&mut out, churn);
    }

    if let Some(derived) = &receipt.derived {
        derived::render_derived_report(&mut out, derived, receipt.effort.as_ref());
    }

    if let Some(assets) = &receipt.assets {
        assets::render_asset_report(&mut out, assets);
    }

    if let Some(deps) = &receipt.deps {
        dependencies::render_dependency_report(&mut out, deps);
    }

    if let Some(git) = &receipt.git {
        git::render_git_report(&mut out, git);
    }

    if let Some(imports) = &receipt.imports {
        imports::render_import_report(&mut out, imports);
    }

    if let Some(dup) = &receipt.dup {
        duplicates::render_duplicate_report(&mut out, dup);
    }

    if no_complexity_samples {
        out.push_str("## Complexity\n\nNo files were measured for complexity.\n\n");
    } else if let Some(cx) = &receipt.complexity {
        complexity::render_complexity_report(&mut out, cx);
    }

    if let Some(api) = &receipt.api_surface {
        api_surface::render_api_surface_report(&mut out, api);
    }

    if let Some(fun) = &receipt.fun
        && let Some(label) = &fun.eco_label
    {
        eco_label::render_eco_label(&mut out, label);
    }

    out
}

fn fmt_pct(ratio: f64) -> String {
    format!("{:.1}%", ratio * 100.0)
}

fn fmt_f64(value: f64, decimals: usize) -> String {
    format!("{value:.decimals$}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokmd_analysis_types::*;

    #[test]
    fn markdown_marks_partial_analysis_without_reprinting_raw_diagnostics() {
        let mut receipt = minimal_receipt();
        let original = render_md(&receipt);
        assert!(!original.contains("Partial analysis"));
        receipt.status = tokmd_types::ScanStatus::Partial;
        assert!(render_md(&receipt).contains("Partial analysis"));
        receipt.warnings = vec![
            "complexity scan bounded: at least 962223 byte(s) of eligible source were outside the scanned content window".into(),
            "walk failed: /private/path\n## Untrusted heading".into(),
        ];
        let md = render_md(&receipt);
        assert!(md.contains("**Partial analysis**"));
        assert!(md.contains("Warnings: 2"));
        assert!(md.contains("Complexity metrics cover only part of the eligible source"));
        assert!(md.contains("warnings") && md.contains("JSON"));
        assert!(!md.contains("/private/path") && !md.contains("Untrusted heading"));
        assert!(md.find("Partial analysis") < md.find("## Inputs"));
    }

    fn empty_complexity() -> serde_json::Result<ComplexityReport> {
        serde_json::from_value(serde_json::json!({
            "total_functions": 0,
            "avg_function_length": 0.0,
            "max_function_length": 0,
            "avg_cyclomatic": 0.0,
            "max_cyclomatic": 0,
            "high_risk_files": 0,
            "histogram": {"buckets": [0], "counts": [0], "total": 0},
            "files": []
        }))
    }

    #[test]
    fn markdown_distinguishes_no_complexity_samples_from_measured_zero() -> serde_json::Result<()> {
        let mut receipt = minimal_receipt();
        let mut report = empty_complexity()?;
        receipt.complexity = Some(report.clone());
        let empty = render_md(&receipt);
        assert!(empty.contains("## Complexity\n\nNo files were measured for complexity."));
        assert!(!empty.contains("|Total functions|"));
        assert!(!empty.contains("|Avg cyclomatic|"));

        receipt.status = tokmd_types::ScanStatus::Partial;
        receipt.warnings = vec!["complexity scan bounded: /private/path".into()];
        let bounded = render_md(&receipt);
        assert!(bounded.contains("**Partial analysis**"));
        assert!(bounded.contains("Warnings: 1"));
        assert!(!bounded.contains("cover only part"));
        assert!(!bounded.contains("/private/path"));
        assert!(!bounded.contains("|Total functions|"));

        report.files.push(FileComplexity {
            path: "empty.rs".into(),
            module: ".".into(),
            function_count: 0,
            max_function_length: 0,
            cyclomatic_complexity: 0,
            cognitive_complexity: None,
            max_nesting: None,
            risk_level: ComplexityRisk::Low,
            functions: None,
        });
        // A display row is evidence even if an older histogram is empty.
        receipt.complexity = Some(report.clone());
        assert!(render_md(&receipt).contains("empty.rs"));
        report.histogram = Some(ComplexityHistogram {
            buckets: vec![0],
            counts: vec![1],
            total: 1,
        });
        receipt.complexity = Some(report);
        let measured = render_md(&receipt);
        assert!(measured.contains("cover only part"));
        assert!(measured.contains("|Total functions|0|"));
        assert!(measured.contains("empty.rs"));
        Ok(())
    }

    #[test]
    fn markdown_preserves_complexity_summaries_without_display_rows() -> serde_json::Result<()> {
        let mut receipt = minimal_receipt();
        let mut report = empty_complexity()?;
        report.total_functions = 3;
        receipt.complexity = Some(report.clone());
        assert!(render_md(&receipt).contains("|Total functions|3|"));
        report.total_functions = 0;
        report.histogram = None;
        receipt.complexity = Some(report.clone());
        assert!(render_md(&receipt).contains("|Total functions|0|"));
        report.histogram = Some(ComplexityHistogram {
            buckets: vec![0],
            counts: vec![2],
            total: 2,
        });
        receipt.complexity = Some(report);
        assert!(render_md(&receipt).contains("|Total functions|0|"));
        Ok(())
    }

    fn minimal_receipt() -> AnalysisReceipt {
        AnalysisReceipt {
            schema_version: 2,
            generated_at_ms: 0,
            tool: tokmd_types::ToolInfo {
                name: "tokmd".to_string(),
                version: "0.0.0".to_string(),
            },
            mode: "analysis".to_string(),
            status: tokmd_types::ScanStatus::Complete,
            warnings: vec![],
            source: AnalysisSource {
                inputs: vec!["test".to_string()],
                export_path: None,
                base_receipt_path: None,
                export_schema_version: None,
                export_generated_at_ms: None,
                base_signature: None,
                module_roots: vec![],
                module_depth: 1,
                children: "collapse".to_string(),
            },
            args: AnalysisArgsMeta {
                preset: "receipt".to_string(),
                format: "md".to_string(),
                window_tokens: None,
                git: None,
                max_files: None,
                max_bytes: None,
                max_commits: None,
                max_commit_files: None,
                max_file_bytes: None,
                import_granularity: "module".to_string(),
            },
            archetype: None,
            topics: None,
            entropy: None,
            predictive_churn: None,
            corporate_fingerprint: None,
            license: None,
            derived: None,
            assets: None,
            deps: None,
            git: None,
            imports: None,
            dup: None,
            complexity: None,
            api_surface: None,
            fun: None,
            effort: None,
        }
    }

    #[test]
    fn minimal_receipt_renders_without_panic() {
        let receipt = minimal_receipt();
        let md = render_md(&receipt);
        assert!(md.starts_with("# tokmd analysis\n"));
        assert!(md.contains("Preset: `receipt`"));
        assert!(md.contains("## Inputs\n"));
    }

    #[test]
    fn fmt_pct_output_format() {
        assert_eq!(fmt_pct(0.456), "45.6%");
        assert_eq!(fmt_pct(0.0), "0.0%");
        assert_eq!(fmt_pct(1.0), "100.0%");
    }

    #[test]
    fn fmt_f64_output_format() {
        assert_eq!(fmt_f64(std::f64::consts::PI, 2), "3.14");
        assert_eq!(fmt_f64(1.0, 4), "1.0000");
    }
}
