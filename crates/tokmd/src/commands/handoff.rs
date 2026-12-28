//! Handoff command: Bundle codebase for LLM handoff.
//!
//! Creates a handoff directory with a manifest, payloads and optional links:
//! - `manifest.json`: Bundle metadata, budgets, capabilities
//! - `map.jsonl`: Complete file inventory (streaming)
//! - `intelligence.json`: Tree + hotspots + complexity + derived
//! - `code.txt`: Token-budgeted code bundle
//! - work-order.md and optional link inventories

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cli;
use anyhow::{Context, Result, ensure};
use tokmd_analysis::__cli::ScanRoots;
use tokmd_model as model;
use tokmd_scan::__cli::{self as scan, DestinationError};
use tokmd_types::{FileKind, HANDOFF_SCHEMA_VERSION, HandoffManifest, ToolInfo};

use crate::context_pack;
use crate::progress::Progress;

mod capabilities;
mod intelligence;
mod output;

use capabilities::{detect_capabilities, should_compute_git};
use intelligence::build_intelligence;
use output::{
    HandoffLinkInputs, HandoffWorkOrderInputs, write_link_artifacts, write_payloads,
    write_work_order,
};

const DEFAULT_TREE_DEPTH: usize = 4;

/// Handle the handoff command.
pub(crate) fn handle(args: cli::HandoffArgs, global: &cli::GlobalArgs) -> Result<()> {
    handle_with_selection(args, global, |_| Ok(()))
}

fn handle_with_selection(
    args: cli::HandoffArgs,
    global: &cli::GlobalArgs,
    after_selection: impl FnOnce(&[tokmd_types::ContextFileRow]) -> Result<()>,
) -> Result<()> {
    let progress = Progress::new(!global.no_progress);

    let paths = args
        .paths
        .clone()
        .unwrap_or_else(|| vec![PathBuf::from(".")]);

    check_output_directory(&args)?;

    // Parse budget
    let budget = context_pack::parse_budget(&args.budget)?;

    let root = paths.first().cloned().unwrap_or_else(|| PathBuf::from("."));

    let packet_local_proof_route = discover_packet_local_proof_route(
        args.proof_route.as_deref(),
        args.review_packet_dir.as_deref(),
    );
    let proof_route = args
        .proof_route
        .as_deref()
        .or(packet_local_proof_route.as_deref());
    let link_inputs = HandoffLinkInputs {
        review_packet_dir: args.review_packet_dir.as_deref(),
        review_packet_check: args.review_packet_check.as_deref(),
        affected: args.affected.as_deref(),
        proof_plan: args.proof_plan.as_deref(),
        proof_route,
        evidence_packet: args.evidence_packet.as_deref(),
    };

    // Scan and create export data
    progress.set_message("Scanning codebase...");
    let destinations = context_pack::handoff_destinations::Plan::prepare(
        &paths,
        &root,
        &args.out_dir,
        global.excluded.clone(),
        link_inputs.linked_paths(),
        link_inputs.output_names(),
        link_inputs.previous_receipts(&args.out_dir, &paths),
    )?;
    let outputs: Vec<_> = destinations.paths.iter().map(PathBuf::as_path).collect();
    let scan_opts = tokmd_settings::ScanOptions::from(global);
    let languages = scan::scan_excluding_outputs(&paths, &scan_opts, &outputs)?;
    let sources = context_pack::SourcePaths::from_languages(&languages)?;
    let module_roots = args.module_roots.as_deref().unwrap_or_default();
    let module_depth = args.module_depth.unwrap_or(2);

    progress.set_message("Building export data...");
    let export = model::try_create_export_data(
        &languages,
        module_roots,
        module_depth,
        tokmd_types::ChildIncludeMode::ParentsOnly,
        None,
        0, // no min_code filter
        0, // no max_rows limit
    )?;

    // Detect capabilities
    progress.set_message("Detecting capabilities...");
    let capabilities = detect_capabilities(&root, &args);

    // Compute git scores if needed
    progress.set_message("Computing git scores...");
    let git_scores = if should_compute_git(&capabilities) {
        context_pack::git_scores(
            &sources,
            &paths,
            &export.rows,
            args.max_commits,
            args.max_commit_files,
        )
    } else {
        None
    };

    // Select files for code bundle
    progress.set_message("Selecting files for code bundle...");
    let select_result = context_pack::select_files_with_options(
        &export.rows,
        budget,
        args.strategy,
        args.rank_by,
        git_scores.as_ref(),
        &context_pack::SelectOptions {
            sources: &sources,
            roots: ScanRoots::new(&paths, Some(Path::new("."))).with_sources(&sources),
            no_smart_exclude: args.no_smart_exclude,
            max_file_pct: args.max_file_pct,
            max_file_tokens: args.max_file_tokens,
            ..Default::default()
        },
    );
    let selected = &select_result.selected;
    after_selection(selected)?;
    context_pack::handoff_destinations::check_selected(
        &args.out_dir,
        &destinations.paths,
        &sources,
        selected,
    )?;
    // Build intelligence
    progress.set_message("Building intelligence...");
    let intelligence =
        build_intelligence(&export, &args, &capabilities, git_scores.as_ref(), &sources);

    let bundle = PreparedBundle {
        paths,
        budget,
        capabilities,
        destinations,
        selection: select_result,
        intelligence,
        links: link_inputs,
    };
    bundle.publish(&args, &export, &sources, &progress)
}

fn check_output_directory(args: &cli::HandoffArgs) -> Result<()> {
    // Check output directory
    if args.out_dir.exists() {
        if args.out_dir.is_file() {
            return Err(crate::error_hints::HandoffOutputFile(args.out_dir.clone()).into());
        }
        if !args.force {
            let inspect = || {
                DestinationError(format!(
                    "Failed to inspect output directory: {}",
                    args.out_dir.display()
                ))
            };
            for entry in args.out_dir.read_dir().with_context(inspect)? {
                ensure!(
                    entry.with_context(inspect)?.file_name() == crate::bundle_generation::STAGE,
                    DestinationError(format!(
                        "Output directory is not empty: {}. Use --force to overwrite.",
                        args.out_dir.display()
                    ))
                );
                // Only an abandoned reservation may be left behind. The
                // publisher checks the contents again under its own lock.
                crate::receipt_input::ensure_available(&args.out_dir)?;
            }
        }
    }

    Ok(())
}

/// All selected rows and destination checks belong to the same scan. Move
/// them into the manifest only after writing and validating every payload.
struct PreparedBundle<'a> {
    paths: Vec<PathBuf>,
    budget: usize,
    capabilities: Vec<tokmd_types::CapabilityStatus>,
    destinations: context_pack::handoff_destinations::Plan,
    selection: context_pack::SelectResult,
    intelligence: tokmd_types::HandoffIntelligence,
    links: HandoffLinkInputs<'a>,
}

impl PreparedBundle<'_> {
    fn publish(
        self,
        args: &cli::HandoffArgs,
        export: &tokmd_types::ExportData,
        sources: &context_pack::SourcePaths<'_>,
        progress: &Progress,
    ) -> Result<()> {
        let Self {
            paths,
            budget,
            capabilities,
            destinations,
            selection,
            intelligence,
            links: link_inputs,
        } = self;
        let selected = selection.selected;
        let bundled_files = selected.len();
        let (used_tokens, utilization) = context_pack::budget_usage(&selected, budget);

        progress.set_message("Writing handoff bundle...");
        let generation = crate::bundle_generation::Generation::begin(&args.out_dir, args.force)?;
        let stage = generation.path();

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();

        let mut payloads = write_payloads(
            stage,
            export,
            &intelligence,
            &selected,
            args.compress,
            sources,
        )?;
        let mut link_artifacts = write_link_artifacts(stage, &link_inputs)?;
        payloads.artifacts.append(&mut link_artifacts);
        let total_files = export
            .rows
            .iter()
            .filter(|r| r.kind == FileKind::Parent)
            .count();
        let input_paths: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        let strategy = format!("{:?}", args.strategy).to_lowercase();
        let rank_by = format!("{:?}", args.rank_by).to_lowercase();
        let intelligence_preset = format!("{:?}", args.preset).to_lowercase();
        let work_order_artifact = write_work_order(
            stage,
            &HandoffWorkOrderInputs {
                inputs: &input_paths,
                budget_tokens: budget,
                used_tokens,
                utilization_pct: round_f64(utilization, 2),
                strategy: &strategy,
                rank_by: &rank_by,
                rank_by_effective: &selection.rank_by_effective,
                fallback_reason: selection.fallback_reason.as_deref(),
                intelligence_preset: &intelligence_preset,
                total_files,
                selected: &selected,
                reads: payloads.reads,
                code_bytes: payloads.code_bytes,
                links: &link_inputs,
            },
        )?;
        payloads.artifacts.push(work_order_artifact);

        // Check the actual inventory one last time before switching generations.
        context_pack::handoff_destinations::check_replacement(
            &args.out_dir,
            payloads.artifacts.iter().map(|entry| entry.path.as_str()),
            &paths,
            link_inputs.linked_paths(),
        )?;

        // Compute token estimation and audit
        let total_file_bytes: usize = selected.iter().map(|f| f.bytes).sum();
        let token_estimation = tokmd_types::TokenEstimationMeta::from_bytes(total_file_bytes, 4.0);
        let code_audit =
            tokmd_types::TokenAudit::from_output(payloads.code_bytes, total_file_bytes as u64);

        // Write manifest.json
        let manifest = HandoffManifest {
            schema_version: HANDOFF_SCHEMA_VERSION,
            generated_at_ms: timestamp,
            tool: ToolInfo::current(),
            mode: "handoff".to_string(),
            inputs: input_paths,
            output_dir: args.out_dir.display().to_string(),
            budget_tokens: budget,
            used_tokens,
            utilization_pct: round_f64(utilization, 2),
            strategy,
            rank_by,
            capabilities,
            artifacts: payloads.artifacts,
            included_files: selected,
            excluded_paths: destinations.excluded,
            excluded_patterns: destinations.patterns,
            smart_excluded_files: selection.smart_excluded,
            total_files,
            bundled_files,
            intelligence_preset,
            rank_by_effective: selection
                .fallback_reason
                .is_some()
                .then_some(selection.rank_by_effective),
            fallback_reason: selection.fallback_reason,
            excluded_by_policy: selection.excluded_by_policy,
            token_estimation: Some(token_estimation),
            code_audit: Some(code_audit),
        };

        let manifest_bytes = generation.publish(&manifest)?;

        progress.finish_and_clear();

        // Print summary
        crate::diagnostic(format_args!(
            "Wrote handoff bundle to {}",
            args.out_dir.display()
        ));
        crate::diagnostic(format_args!("  - manifest.json ({} bytes)", manifest_bytes));
        crate::diagnostic(format_args!("  - map.jsonl ({} bytes)", payloads.map_bytes));
        crate::diagnostic(format_args!(
            "  - intelligence.json ({} bytes)",
            payloads.intelligence_bytes
        ));
        crate::diagnostic(format_args!("  - code.txt ({} bytes)", payloads.code_bytes));
        crate::diagnostic(format_args!(
            "  - Token usage: {}/{} ({:.1}%)",
            used_tokens, budget, utilization
        ));
        crate::diagnostic(format_args!(
            "  - Files: {}/{} bundled",
            bundled_files, manifest.total_files
        ));
        if let Some(summary) = output::omission_summary(payloads.reads) {
            crate::diagnostic(format_args!("  - {summary}"));
        }

        Ok(())
    }
}

fn discover_packet_local_proof_route(
    explicit_proof_route: Option<&Path>,
    review_packet_dir: Option<&Path>,
) -> Option<PathBuf> {
    if explicit_proof_route.is_some() {
        return None;
    }

    let proof_route = review_packet_dir?
        .join("proof")
        .join("proof-pack-route.json");
    proof_route.is_file().then_some(proof_route)
}

/// Round a float to N decimal places.
fn round_f64(value: f64, decimals: u32) -> f64 {
    let factor = 10_f64.powi(decimals as i32);
    (value * factor).round() / factor
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokmd_scan::normalize_slashes as normalize_path;
    use tokmd_types::{ExportData, FileRow};

    #[test]
    fn test_normalize_path() {
        assert_eq!(normalize_path("foo/bar"), "foo/bar");
        assert_eq!(normalize_path("foo\\bar"), "foo/bar");
        assert_eq!(normalize_path("foo\\bar\\baz"), "foo/bar/baz");
    }

    #[test]
    fn test_round_f64() {
        assert_eq!(round_f64(1.234567, 2), 1.23);
        assert_eq!(round_f64(1.234567, 4), 1.2346);
        assert_eq!(round_f64(100.0, 2), 100.0);
    }

    #[test]
    fn test_build_tree_empty() {
        let export = ExportData {
            rows: vec![],
            module_roots: vec![],
            module_depth: 2,
            children: tokmd_types::ChildIncludeMode::ParentsOnly,
        };
        let tree = tokmd_format::render_handoff_tree(&export, DEFAULT_TREE_DEPTH);
        assert!(tree.is_empty());
    }

    #[test]
    fn test_build_tree_depth_limit_and_no_file_leaves() {
        let export = ExportData {
            rows: vec![FileRow {
                path: "a/b/c/file.rs".to_string(),
                module: "a".to_string(),
                lang: "Rust".to_string(),
                kind: FileKind::Parent,
                code: 10,
                comments: 0,
                blanks: 0,
                lines: 10,
                bytes: 100,
                tokens: 20,
            }],
            module_roots: vec![],
            module_depth: 2,
            children: tokmd_types::ChildIncludeMode::ParentsOnly,
        };
        let tree = tokmd_format::render_handoff_tree(&export, 1);
        assert!(tree.contains("a/"));
        assert!(!tree.contains("b/"));
        assert!(!tree.contains("file.rs"));
    }
}

#[cfg(test)]
mod required_read_tests {
    use super::*;

    #[test]
    fn context_pack_command_required_reads_and_completion() -> Result<()> {
        crate::context_pack::required_reads::command_matrix("handoff", |cli, mutate| {
            let args = match cli.command {
                Some(crate::cli::Commands::Handoff(args)) => args,
                _ => anyhow::bail!("wrong fixture command"),
            };
            handle_with_selection(args, &cli.global, mutate)
        })
    }
}
