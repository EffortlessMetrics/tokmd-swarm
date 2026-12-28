use std::path::{Path, PathBuf};

use crate::cli;
use anyhow::Result;
use tokmd_analysis::__cli::ScanRoots;
use tokmd_model as model;
use tokmd_scan::__cli as scan;
use tokmd_scan::add_exclude_pattern;
use tokmd_types::ContextExcludedPath;

use crate::context_pack;
use crate::progress::Progress;

pub(crate) fn handle(args: cli::CliContextArgs, global: &cli::GlobalArgs) -> Result<()> {
    handle_with_selection(args, global, |_| Ok(()))
}

/// Packet context is a list using the same default ranking, budget, and
/// file policies as the standalone command, over the already scanned rows.
#[cfg(feature = "analysis")]
pub(super) fn write_packet_context(
    args: &cli::CliContextArgs,
    export: &tokmd_types::ExportData,
    sources: &context_pack::SourcePaths<'_>,
) -> Result<()> {
    let budget = context_pack::parse_budget(&args.budget)?;
    let selection = select_context(args, sources, &export.rows, budget, None)?;
    let selected = &selection.selected;
    context_pack::check_destinations(args, selected, sources)?;
    warn_budget(&selection);
    let (used, utilization) = context_pack::budget_usage(selected, budget);
    let list = context_pack::format_list_output(selected, budget, used, utilization, args.strategy);
    let path = args
        .output
        .as_deref()
        .ok_or_else(|| anyhow::anyhow!("Missing context stage"))?;
    crate::bundle_generation::write_file(path, list)?;
    Ok(())
}

fn handle_with_selection(
    args: cli::CliContextArgs,
    global: &cli::GlobalArgs,
    after_selection: impl FnOnce(&[tokmd_types::ContextFileRow]) -> Result<()>,
) -> Result<()> {
    let progress = Progress::new(!global.no_progress);

    let paths = args
        .paths
        .clone()
        .unwrap_or_else(|| vec![PathBuf::from(".")]);

    // Parse budget
    let budget = context_pack::parse_budget(&args.budget)?;

    let root = paths.first().cloned().unwrap_or_else(|| PathBuf::from("."));

    // Scan and create export data
    progress.set_message("Scanning codebase...");
    let bundle_paths = args
        .bundle_dir
        .iter()
        .flat_map(|dir| {
            context_pack::bundle_scan_paths(dir, &paths, &crate::bundle_generation::CONTEXT_MEMBERS)
                .unwrap_or_else(|| vec![dir.clone()])
        })
        .collect::<Vec<_>>();
    let destinations = plan_outputs(&args, global, &root, &bundle_paths)?;
    let scan_opts = tokmd_settings::ScanOptions::from(global);
    let languages = scan::scan_excluding_outputs(&paths, &scan_opts, &destinations.paths)?;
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

    // Compute git scores if using churn/hotspot ranking
    progress.set_message("Computing scores...");
    let git_scores = ranking_scores(&args, &sources, &paths, &export.rows);

    // Select files based on strategy
    progress.set_message("Selecting files for context...");
    let select_result = select_context(&args, &sources, &export.rows, budget, git_scores.as_ref())?;
    let selected = &select_result.selected;
    context_pack::check_destinations(&args, selected, &sources)?;
    after_selection(selected)?;

    progress.finish_and_clear();

    warn_budget(&select_result);
    write_selection(&args, &sources, budget, &destinations, &select_result)
}

fn select_context(
    args: &cli::CliContextArgs,
    sources: &context_pack::SourcePaths<'_>,
    rows: &[tokmd_types::FileRow],
    budget: usize,
    git_scores: Option<&tokmd_core::context_git::GitScores>,
) -> Result<context_pack::SelectResult> {
    let select_result = context_pack::select_files_with_options(
        rows,
        budget,
        args.strategy,
        args.rank_by,
        git_scores,
        &context_pack::SelectOptions {
            sources,
            roots: ScanRoots::new(
                args.paths.as_deref().unwrap_or_default(),
                Some(Path::new(".")),
            )
            .with_sources(sources),
            no_smart_exclude: args.no_smart_exclude,
            max_file_pct: args.max_file_pct,
            max_file_tokens: args.max_file_tokens,
            require_git_scores: args.require_git_scores,
            ..Default::default()
        },
    );

    // Error if require_git_scores is set and a fallback occurred
    if args.require_git_scores && select_result.fallback_reason.is_some() {
        anyhow::bail!(
            "Git scores required but unavailable: {}",
            select_result
                .fallback_reason
                .as_deref()
                .unwrap_or("unknown")
        );
    }

    Ok(select_result)
}

fn warn_budget(select_result: &context_pack::SelectResult) {
    // Keep the opt-in machine progress stream parseable as JSON lines.
    if std::env::var_os("TOKMD_PROGRESS_EVENTS").is_none()
        && let Some(warning) = &select_result.budget_warning
    {
        // Optional guidance must not turn a successful payload into a failure.
        crate::diagnostic(format_args!("{warning}"));
    }
}

struct OutputPlan<'a> {
    paths: Vec<&'a Path>,
    excluded_paths: Vec<ContextExcludedPath>,
    excluded_patterns: Vec<String>,
}

// Keep native destinations for scanning separate from receipt labels.
fn plan_outputs<'a>(
    args: &'a cli::CliContextArgs,
    global: &cli::GlobalArgs,
    root: &Path,
    bundle_paths: &'a [PathBuf],
) -> Result<OutputPlan<'a>> {
    let mut excluded_patterns = global.excluded.clone();
    let mut excluded_paths: Vec<ContextExcludedPath> = Vec::new();
    let destinations = args
        .output
        .iter()
        .map(|path| (path, "out_file"))
        .chain(bundle_paths.iter().map(|path| (path, "bundle_dir")))
        .chain(args.log.iter().map(|path| (path, "log_file")));
    let mut outputs = Vec::new();
    for (path, reason) in destinations {
        outputs.push(path.as_path());
        // Receipt labels are relative to the root. Only exact filesystem
        // destinations should be excluded, never every matching basename.
        let (display, pattern) = scan::output_exclusion(root, path)?;
        if !pattern.is_empty() && !excluded_paths.iter().any(|p| p.path == display) {
            add_exclude_pattern(&mut excluded_patterns, pattern);
            excluded_paths.push(ContextExcludedPath {
                path: display,
                reason: reason.to_owned(),
            });
        }
    }
    Ok(OutputPlan {
        paths: outputs,
        excluded_paths,
        excluded_patterns,
    })
}

fn ranking_scores(
    args: &cli::CliContextArgs,
    sources: &context_pack::SourcePaths<'_>,
    paths: &[PathBuf],
    rows: &[tokmd_types::FileRow],
) -> Option<tokmd_core::context_git::GitScores> {
    if args.no_git
        || !matches!(
            args.rank_by,
            cli::ValueMetric::Churn | cli::ValueMetric::Hotspot
        )
    {
        return None;
    }
    let scores = context_pack::git_scores(
        sources,
        paths,
        rows,
        args.max_commits,
        args.max_commit_files,
    );
    if args.git {
        match &scores {
            Some(scores) if scores.hotspots.is_empty() => crate::diagnostic(format_args!(
                "Warning: no git history found for scanned files"
            )),
            None => crate::diagnostic(format_args!(
                "Warning: git data unavailable, falling back to code lines"
            )),
            _ => {}
        }
    }
    scores
}

fn write_selection(
    args: &cli::CliContextArgs,
    sources: &context_pack::SourcePaths<'_>,
    budget: usize,
    destinations: &OutputPlan<'_>,
    select_result: &context_pack::SelectResult,
) -> Result<()> {
    let selected = &select_result.selected;
    let (used_tokens, utilization) = context_pack::budget_usage(selected, budget);

    // Determine output destination for logging
    let output_destination = context_pack::determine_output_destination(args);

    // Write output and get total bytes written
    let total_bytes = if let Some(ref bundle_dir) = args.bundle_dir {
        // Handle bundle directory mode - streams directly to files
        context_pack::write_bundle_directory(
            bundle_dir,
            args,
            sources,
            budget,
            used_tokens,
            utilization,
            args.force,
            &destinations.excluded_paths,
            &destinations.excluded_patterns,
            select_result,
        )?
    } else {
        // For bundle output mode, stream directly to destination
        // For list/json output modes, build string (small outputs)
        context_pack::write_to_destination(
            args,
            sources,
            budget,
            used_tokens,
            utilization,
            select_result,
        )?
    };

    // Check size threshold and emit warning if exceeded (after writing)
    let max_bytes = args.max_output_bytes;
    if max_bytes > 0 && total_bytes as u64 > max_bytes {
        crate::diagnostic(format_args!(
            "Warning: output size ({} bytes) exceeds threshold ({} bytes). Consider using --bundle-dir for large outputs.",
            total_bytes, max_bytes
        ));
    }

    // Handle log append
    if let Some(ref log_path) = args.log {
        context_pack::append_context_log_record(
            log_path,
            args,
            budget,
            used_tokens,
            utilization,
            selected.len(),
            total_bytes,
            output_destination,
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod required_read_tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn context_pack_late_log_alias_cannot_modify_the_published_manifest() -> Result<()> {
        use clap::Parser;
        use std::fs;

        let root = tempfile::tempdir()?;
        let input = root.path().join("source.rs");
        let bundle = root.path().join("out");
        let manifest = bundle.join("manifest.json");
        let log = root.path().join("usage.log");
        fs::write(&input, "fn main() {}\n")?;
        let cli = cli::Cli::try_parse_from(["tokmd", "--no-progress", "context", "--no-git"])?;
        let Some(cli::Commands::Context(mut args)) = cli.command else {
            anyhow::bail!("wrong fixture command");
        };
        args.paths = Some(vec![input]);
        args.bundle_dir = Some(bundle);
        args.log = Some(log.clone());
        let result = handle_with_selection(args, &cli.global, |_| {
            std::os::unix::fs::symlink(&manifest, &log)?;
            Ok(())
        });
        // An appended log record would leave a second JSON value.
        let document: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        anyhow::ensure!(document.get("artifacts").is_some());
        let Err(error) = result else {
            anyhow::bail!("accepted a log alias");
        };
        anyhow::ensure!(
            error
                .downcast_ref::<tokmd_scan::__cli::DestinationError>()
                .is_some()
        );
        anyhow::ensure!(crate::exit_code(&error) == 1);
        Ok(())
    }

    #[test]
    fn context_pack_command_required_reads_and_completion() -> Result<()> {
        crate::context_pack::required_reads::command_matrix("context", |cli, mutate| {
            let args = match cli.command {
                Some(crate::cli::Commands::Context(args)) => args,
                _ => anyhow::bail!("wrong fixture command"),
            };
            handle_with_selection(args, &cli.global, mutate)
        })
    }
}
