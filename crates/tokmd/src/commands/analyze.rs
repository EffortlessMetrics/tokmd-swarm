use std::path::PathBuf;

use crate::cli;
use anyhow::{Context, Result, bail};
use tokmd_analysis as analysis;
use tokmd_analysis_types as analysis_types;

use crate::analysis_explain;
use crate::analysis_utils;
use crate::export_bundle;
use crate::progress::Progress;

pub(crate) fn handle(args: cli::CliAnalyzeArgs, global: &cli::GlobalArgs) -> Result<()> {
    if let Some(key) = args.explain.as_deref() {
        let normalized = key.trim().to_ascii_lowercase();
        if normalized == "list" || normalized == "all" || normalized == "keys" {
            return crate::stdout::bytes("analysis catalog", analysis_explain::catalog());
        }

        if let Some(explanation) = analysis_explain::lookup(key) {
            return crate::stdout::line("analysis explanation", explanation);
        }

        bail!(
            "Unknown metric/finding key '{}'. Use --explain list to see supported keys.",
            key
        );
    }

    let format = args
        .format
        .map(Into::into)
        .unwrap_or(tokmd_types::AnalysisFormat::Md);
    let receipt = build_receipt(&args, global, None)?;

    if let Some(output_dir) = args.output_dir {
        std::fs::create_dir_all(&output_dir)
            .context("Failed to create analysis output directory")?;
        let generation = crate::bundle_generation::Generation::begin(&output_dir, true)?;
        generation.publish_report(analysis_utils::analysis_output_filename(format), |path| {
            analysis_utils::write_analysis_to_path(&receipt, path, format)
        })?;
    } else {
        analysis_utils::write_analysis_stdout(&receipt, format)?;
    }

    Ok(())
}

/// Build an analysis receipt from CLI arguments without emitting it.
///
/// This is the shared analysis core used by `tokmd analyze` and by the
/// `tokmd packet generate` orchestrator, which renders the same receipt to
/// several artifact files.
pub(super) fn build_receipt(
    args: &cli::CliAnalyzeArgs,
    global: &cli::GlobalArgs,
    packet: Option<export_bundle::ExportBundle>,
) -> Result<analysis_types::AnalysisReceipt> {
    let progress = Progress::new(!global.no_progress);

    let preset = args.preset.unwrap_or(cli::AnalysisPreset::Receipt);
    let format = args
        .format
        .map(Into::into)
        .unwrap_or(tokmd_types::AnalysisFormat::Md);
    let git_flag = if args.git {
        Some(true)
    } else if args.no_git {
        Some(false)
    } else {
        None
    };
    let granularity = args.granularity.unwrap_or(cli::ImportGranularity::Module);

    progress.set_message("Loading export data...");
    let input_labels = args
        .inputs
        .iter()
        .map(|path| tokmd_io_port::validate_source_path(path).map(str::to_owned))
        .collect::<Result<Vec<_>, _>>()?;
    let is_packet = packet.is_some();
    let bundle = match packet {
        Some(bundle) => bundle,
        None => {
            let max_files =
                analysis::__cli::file_limit(analysis_utils::map_preset(preset), args.max_files);
            let output = args
                .output_dir
                .as_ref()
                .map(|dir| dir.join(analysis_utils::analysis_output_filename(format)));
            if let (Some(path), Some(dir)) = (&output, &args.output_dir) {
                crate::receipt_input::ensure_available(dir)?;
                crate::context_pack::check_report_file(path)?;
            }
            // An abandoned update beside the report is not source either.
            let stage = args
                .output_dir
                .as_ref()
                .map(|dir| dir.join(crate::bundle_generation::STAGE));
            let outputs = output.iter().chain(&stage).map(PathBuf::as_path);
            export_bundle::load_for_analysis(
                &args.inputs,
                global,
                max_files,
                &outputs.collect::<Vec<_>>(),
            )?
        }
    };
    let export_path = bundle
        .export_path
        .as_deref()
        .map(tokmd_io_port::validate_source_path)
        .transpose()?
        .map(str::to_owned);
    let source = analysis_types::AnalysisSource {
        inputs: input_labels,
        export_path: export_path.clone(),
        base_receipt_path: export_path,
        export_schema_version: bundle.meta.schema_version,
        export_generated_at_ms: bundle.meta.generated_at_ms,
        base_signature: None,
        module_roots: bundle.meta.module_roots.clone(),
        module_depth: bundle.meta.module_depth,
        children: analysis_utils::child_include_to_string(bundle.meta.children),
    };
    let args_meta = analysis_types::AnalysisArgsMeta {
        preset: analysis_utils::preset_to_string(preset),
        format: analysis_utils::format_to_string(format),
        window_tokens: args.window,
        git: git_flag,
        max_files: args.max_files,
        max_bytes: args.max_bytes,
        max_file_bytes: args.max_file_bytes,
        max_commits: args.max_commits,
        max_commit_files: args.max_commit_files,
        import_granularity: analysis_utils::granularity_to_string(granularity),
    };
    let near_dup_scope = match args.near_dup_scope {
        Some(cli::NearDupScope::Module) | None => analysis::NearDupScope::Module,
        Some(cli::NearDupScope::Lang) => analysis::NearDupScope::Lang,
        Some(cli::NearDupScope::Global) => analysis::NearDupScope::Global,
    };
    let effort = parse_effort_request(
        args,
        matches!(
            preset,
            cli::AnalysisPreset::Estimate | cli::AnalysisPreset::BunUb
        ),
    )?;
    // Packet generation already checked the selected worktree for every
    // preset before scanning. Direct analysis validates effort refs here.
    if !is_packet {
        validate_effort_refs(&bundle, &args.inputs, effort.as_ref())?;
    }

    let request = analysis::AnalysisRequest {
        preset: analysis_utils::map_preset(preset),
        args: args_meta,
        limits: analysis::AnalysisLimits {
            max_files: args.max_files,
            max_bytes: args.max_bytes,
            max_file_bytes: args.max_file_bytes,
            max_commits: args.max_commits,
            max_commit_files: args.max_commit_files,
        },
        window_tokens: args.window,
        git: git_flag,
        import_granularity: analysis_utils::map_granularity(granularity),
        detail_functions: args.detail_functions,
        near_dup: args.near_dup,
        near_dup_threshold: args.near_dup_threshold,
        near_dup_max_files: args.near_dup_max_files,
        near_dup_scope,
        near_dup_max_pairs: Some(args.near_dup_max_pairs),
        near_dup_exclude: args.near_dup_exclude.clone(),
        effort,
    };
    progress.set_message("Running analysis...");
    let receipt = bundle.analyze(source, request)?;

    progress.finish_and_clear();

    Ok(receipt)
}

fn parse_effort_request(
    args: &cli::CliAnalyzeArgs,
    estimate_preset: bool,
) -> Result<Option<analysis::EffortRequest>> {
    let base_ref = args.effort_base_ref.clone();
    let head_ref = args.effort_head_ref.clone();
    if (base_ref.is_some() && head_ref.is_none()) || (base_ref.is_none() && head_ref.is_some()) {
        bail!("both --effort-base-ref and --effort-head-ref are required together");
    }

    let requested = estimate_preset
        || args.effort_model.is_some()
        || args.effort_layer.is_some()
        || base_ref.is_some()
        || head_ref.is_some()
        || args.monte_carlo
        || args.mc_iterations.is_some()
        || args.mc_seed.is_some();
    if !requested {
        return Ok(None);
    }

    let default = analysis::EffortRequest::default();
    let model = args
        .effort_model
        .map(map_effort_model)
        .transpose()?
        .unwrap_or(default.model);
    let layer = args
        .effort_layer
        .map(map_effort_layer)
        .unwrap_or(default.layer);
    let monte_carlo = args.monte_carlo;
    let mc_iterations = args.mc_iterations.unwrap_or(default.mc_iterations);
    if mc_iterations == 0 {
        bail!("--mc-iterations must be greater than 0");
    }

    Ok(Some(analysis::EffortRequest {
        model,
        layer,
        base_ref,
        head_ref,
        monte_carlo,
        mc_iterations,
        mc_seed: args.mc_seed,
    }))
}

#[cfg(feature = "git")]
fn validate_effort_refs(
    bundle: &export_bundle::ExportBundle,
    inputs: &[PathBuf],
    effort: Option<&analysis::EffortRequest>,
) -> Result<()> {
    let Some(effort) = effort else {
        return Ok(());
    };
    let (Some(base_ref), Some(head_ref)) = (&effort.base_ref, &effort.head_ref) else {
        return Ok(());
    };

    // Only a live scan knows which checkout to validate. For saved
    // inventories the analysis layer must establish a worktree binding
    // before it can resolve revisions or issue a partial receipt.
    if bundle.export_path.is_some() {
        return Ok(());
    }
    let root = &bundle.root;
    if root.as_os_str().is_empty() {
        bail!("effort delta skipped: host root unavailable for base/head references");
    }
    // A live scan may name a file or directory in another checkout.
    let repo_root = if !inputs.is_empty() {
        tokmd_git::__scan::Worktree::from_roots(root, inputs)
            .map(|worktree| worktree.repo().to_owned())
    } else {
        tokmd_git::repo_root(root)
    }
    .with_context(|| {
        format!(
            "effort delta skipped: failed to locate git repository from {}",
            root.display()
        )
    })?;
    for rev in [base_ref, head_ref] {
        if !tokmd_git::rev_exists(&repo_root, rev) {
            bail!("effort delta skipped: could not resolve ref '{}'", rev);
        }
    }
    Ok(())
}

#[cfg(not(feature = "git"))]
fn validate_effort_refs(
    _bundle: &export_bundle::ExportBundle,
    _inputs: &[PathBuf],
    effort: Option<&analysis::EffortRequest>,
) -> Result<()> {
    let Some(effort) = effort else {
        return Ok(());
    };
    if effort.base_ref.is_some() || effort.head_ref.is_some() {
        bail!("effort delta skipped: delta estimation requires the tokmd-git feature");
    }
    Ok(())
}

fn map_effort_model(model: cli::EffortModelKind) -> Result<analysis::EffortModelKind> {
    match model {
        cli::EffortModelKind::Cocomo81Basic => Ok(analysis::EffortModelKind::Cocomo81Basic),
        cli::EffortModelKind::Cocomo2Early | cli::EffortModelKind::Ensemble => {
            bail!("only 'cocomo81-basic' is currently supported")
        }
    }
}

fn map_effort_layer(layer: cli::EffortLayer) -> analysis::EffortLayer {
    match layer {
        cli::EffortLayer::Headline => analysis::EffortLayer::Headline,
        cli::EffortLayer::Why => analysis::EffortLayer::Why,
        cli::EffortLayer::Full => analysis::EffortLayer::Full,
    }
}
