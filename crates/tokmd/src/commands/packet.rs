//! `tokmd packet generate` — thin evidence packet orchestrator.
//!
//! This command owns no new analysis model. It coordinates the existing
//! `analyze`, `context`, `syntax`, and `evidence-packet` surfaces so a complete
//! `sensors/tokmd/` packet can be produced from one command, keeping the same
//! base/head refs and path scope across every generated artifact.

use std::path::Path;

use anyhow::{Context, Result};

use crate::analysis_utils;
use crate::bundle_generation::{self, Generation, MANIFEST, STAGE, SYNTAX};
use crate::cli;
use crate::commands::{analyze, context, evidence_packet};
use crate::{export_bundle, progress};

pub(crate) fn handle(
    args: cli::PacketArgs,
    global: &cli::GlobalArgs,
    profile: Option<&str>,
) -> Result<()> {
    match args.command {
        cli::PacketCommand::Generate(generate) => generate_packet(generate, global, profile),
    }
}

fn generate_packet(
    args: cli::PacketGenerateArgs,
    global: &cli::GlobalArgs,
    profile: Option<&str>,
) -> Result<()> {
    let dir = &args.out;
    tokmd_io_port::validate_source_path(dir)
        .context("packet output directory must be valid UTF-8")?;
    evidence_packet::check_generation_refs(&args)?;
    crate::receipt_input::ensure_available(dir)?;
    let mut members = Vec::new();
    for name in bundle_generation::packet_members() {
        let path = dir.join(name);
        crate::context_pack::check_report_file(&path)?;
        members.push(path);
    }
    // Exclude exact member paths from all three selectors. The output
    // directory itself can be an input and contain unrelated source files.
    members.push(dir.join(STAGE));
    let outputs = members.iter().map(|p| p.as_path()).collect::<Vec<_>>();

    progress::emit_stage("Generating analysis receipt...");
    // Discover a saved run before reserving its directory. Readers correctly
    // reject a directory with a generation in progress.
    let inputs = export_bundle::load_for_packet(&args, global, &outputs)?;
    let receipt = analyze::build_receipt(&analyze_args(&args), global, Some(inputs.analysis))
        .context("failed to build analysis receipt for packet")?;
    let generation = Generation::begin(dir, true)?;
    let stage = generation.path();
    for (name, format) in [
        ("analyze.json", tokmd_types::AnalysisFormat::Json),
        ("analyze.md", tokmd_types::AnalysisFormat::Md),
    ] {
        analysis_utils::write_analysis_to_path(&receipt, &stage.join(name), format)
            .with_context(|| format!("failed to write {}", dir.join(name).display()))?;
    }

    progress::emit_stage("Generating context artifact...");
    context::write_packet_context(
        &context_args(&args, &stage.join("context.md")),
        &inputs.context,
        inputs.selection.sources(),
    )
    .context("failed to generate packet context artifact")?;

    let with_syntax = if args.want_syntax() {
        progress::emit_stage("Generating syntax evidence...");
        stage_syntax(
            &args,
            inputs.selection.selected_files(),
            &stage.join(SYNTAX),
        )
        .context("failed to stage packet syntax")?
    } else {
        false
    };

    progress::emit_stage("Indexing evidence packet...");
    let packet_args = cli::EvidencePacketArgs {
        preset: args.preset,
        base: args.base.clone(),
        head: args.head.clone(),
        output: dir.join(MANIFEST),
        analyze_md: Some(dir.join("analyze.md")),
        analyze_json: Some(dir.join("analyze.json")),
        context_md: Some(dir.join("context.md")),
        // A requested but unavailable artifact is named in the partial manifest.
        syntax_json: args.want_syntax().then(|| dir.join(SYNTAX)),
        context_budget: args.context_budget.clone(),
        paths: args.paths.clone(),
    };
    let manifest = evidence_packet::stage_manifest(&packet_args, stage, global, profile)?;
    generation.publish_packet(with_syntax)?;
    // Announce the final path only after the whole generation has been installed.
    progress::stage_notice(format_args!("Wrote {}", dir.join("context.md").display()));
    progress::emit_stage_finish();
    evidence_packet::emit(&manifest)
}

/// Build analyze arguments scoped to the packet request.
///
/// The non-`Option` fields mirror the `tokmd analyze` clap defaults so the
/// generated receipts match a direct `analyze` invocation.
fn analyze_args(args: &cli::PacketGenerateArgs) -> cli::CliAnalyzeArgs {
    // Passing refs would force effort and require Git even for other presets.
    let wants_effort = analysis_utils::requests_effort(args.preset);
    cli::CliAnalyzeArgs {
        inputs: args.paths.clone(),
        preset: Some(args.preset),
        // The receipt is rendered to both formats; record JSON in the
        // machine-readable artifact's metadata.
        format: Some(cli::AnalysisFormat::Json),
        window: None,
        git: false,
        no_git: false,
        output_dir: None,
        max_files: None,
        max_bytes: None,
        max_file_bytes: None,
        max_commits: None,
        max_commit_files: None,
        granularity: None,
        effort_model: None,
        effort_layer: None,
        effort_base_ref: wants_effort.then(|| args.base.clone()),
        effort_head_ref: wants_effort.then(|| args.head.clone()),
        monte_carlo: false,
        mc_iterations: None,
        mc_seed: None,
        detail_functions: false,
        near_dup: false,
        near_dup_threshold: 0.80,
        near_dup_max_files: 2000,
        near_dup_scope: None,
        near_dup_max_pairs: 10000,
        near_dup_exclude: Vec::new(),
        explain: None,
    }
}

/// Build context arguments writing to the packet `context.md`.
///
/// The non-`Option` fields mirror the `tokmd context` clap defaults.
fn context_args(args: &cli::PacketGenerateArgs, output: &Path) -> cli::CliContextArgs {
    cli::CliContextArgs {
        paths: Some(args.paths.clone()),
        budget: args.context_budget.clone(),
        strategy: cli::ContextStrategy::default(),
        rank_by: cli::ValueMetric::default(),
        output_mode: cli::ContextOutput::default(),
        compress: false,
        no_smart_exclude: false,
        module_roots: None,
        module_depth: None,
        git: false,
        no_git: false,
        max_commits: 1000,
        max_commit_files: 100,
        output: Some(output.to_path_buf()),
        // Regenerating a packet should overwrite the previous context artifact.
        force: true,
        bundle_dir: None,
        max_output_bytes: 10_485_760,
        log: None,
        max_file_pct: 0.15,
        max_file_tokens: None,
        require_git_scores: false,
    }
}

#[cfg(feature = "ast")]
fn stage_syntax(
    args: &cli::PacketGenerateArgs,
    selection: &tokmd_scan::__cli::SelectedFiles,
    output: &Path,
) -> Result<bool> {
    use crate::commands::syntax;

    let syntax_args = cli::SyntaxArgs {
        max_bytes: tokmd_analysis::ast::DEFAULT_MAX_SYNTAX_BYTES,
        include_generated_vendor: false,
        paths: args.paths.clone(),
    };
    let packet = match syntax::from_selection(&syntax_args, selection) {
        Ok(packet) => packet,
        Err(err) => {
            progress::stage_notice(format_args!("warning: syntax evidence unavailable: {err}"));
            return Ok(false);
        }
    };

    // Unavailable parsers are advisory. A failed write or flush aborts publication.
    packet.write_to(bundle_generation::StagedWriter::create(output)?, false)?;
    Ok(true)
}

#[cfg(not(feature = "ast"))]
fn stage_syntax(
    _args: &cli::PacketGenerateArgs,
    _selection: &tokmd_scan::__cli::SelectedFiles,
    _output: &Path,
) -> Result<bool> {
    progress::stage_notice(format_args!(
        "warning: syntax evidence unavailable: syntax evidence requires the `ast` feature"
    ));
    Ok(false)
}
