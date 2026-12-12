use std::path::PathBuf;

use crate::cli;
use anyhow::Result;
use tokmd_model as model;
use tokmd_scan as scan;
use tokmd_scan::{add_exclude_pattern, exclude::output_exclusion};
use tokmd_types::ContextExcludedPath;

use crate::context_pack;
use crate::progress::Progress;

pub(crate) fn handle(args: cli::CliContextArgs, global: &cli::GlobalArgs) -> Result<()> {
    handle_with_selection(args, global, |_| Ok(()))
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
    let mut excluded_patterns = global.excluded.clone();
    let mut excluded_paths: Vec<ContextExcludedPath> = Vec::new();
    // A dedicated bundle directory is excluded as a whole. When it contains
    // any scan root, exclude and report only the three generated files.
    let overlapping = args.bundle_dir.as_deref().filter(|dir| {
        dir.canonicalize().is_ok_and(|out| {
            paths
                .iter()
                .any(|root| root.canonicalize().is_ok_and(|p| p.starts_with(&out)))
        })
    });
    let artifacts = overlapping.map(context_pack::bundle_artifacts);
    let bundle_paths = artifacts
        .as_ref()
        .map_or(args.bundle_dir.as_slice(), |files| files.as_slice());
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
        let (display, pattern) = output_exclusion(&root, path)?;
        if !pattern.is_empty() && !excluded_paths.iter().any(|p| p.path == display) {
            add_exclude_pattern(&mut excluded_patterns, pattern);
            excluded_paths.push(ContextExcludedPath {
                path: display,
                reason: reason.to_owned(),
            });
        }
    }
    let scan_opts = tokmd_settings::ScanOptions::from(global);
    let languages = scan::scan_excluding_outputs(&paths, &scan_opts, &outputs)?;
    let sources = context_pack::SourcePaths::from_reports(
        languages
            .values()
            .flat_map(|lang| lang.reports.iter().map(|report| report.name.as_path())),
    )?;
    let module_roots = args.module_roots.clone().unwrap_or_default();
    let module_depth = args.module_depth.unwrap_or(2);

    progress.set_message("Building export data...");
    let export = model::create_export_data(
        &languages,
        &module_roots,
        module_depth,
        tokmd_types::ChildIncludeMode::ParentsOnly,
        None,
        0, // no min_code filter
        0, // no max_rows limit
    );

    // Compute git scores if using churn/hotspot ranking
    progress.set_message("Computing scores...");
    let needs_git = matches!(
        args.rank_by,
        cli::ValueMetric::Churn | cli::ValueMetric::Hotspot
    );
    let git_scores = if needs_git && !args.no_git {
        let root = paths.first().cloned().unwrap_or_else(|| PathBuf::from("."));
        match tokmd_core::context_git::compute_git_scores(
            &root,
            &export.rows,
            args.max_commits,
            args.max_commit_files,
        ) {
            Some(scores) => {
                if scores.hotspots.is_empty() && args.git {
                    crate::diagnostic(format_args!(
                        "Warning: no git history found for scanned files"
                    ));
                }
                Some(scores)
            }
            None => {
                if args.git {
                    crate::diagnostic(format_args!(
                        "Warning: git data unavailable, falling back to code lines"
                    ));
                }
                None
            }
        }
    } else {
        None
    };

    // Select files based on strategy
    progress.set_message("Selecting files for context...");
    let select_result = context_pack::select_files_with_options(
        &export.rows,
        budget,
        args.strategy,
        args.rank_by,
        git_scores.as_ref(),
        &context_pack::SelectOptions {
            sources: &sources,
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

    let selected = &select_result.selected;
    context_pack::check_destinations(&args, selected, &sources)?;
    after_selection(selected)?;

    let used_tokens: usize = selected
        .iter()
        .map(|f| f.effective_tokens.unwrap_or(f.tokens))
        .sum();
    let utilization = if budget > 0 {
        (used_tokens as f64 / budget as f64) * 100.0
    } else {
        0.0
    };

    progress.finish_and_clear();

    // Keep the opt-in machine progress stream parseable as JSON lines.
    if std::env::var_os("TOKMD_PROGRESS_EVENTS").is_none()
        && let Some(warning) = &select_result.budget_warning
    {
        // Optional guidance must not turn a successful payload into a failure.
        crate::diagnostic(format_args!("{warning}"));
    }

    // Determine output destination for logging
    let output_destination = context_pack::determine_output_destination(&args);

    // Write output and get total bytes written
    let total_bytes = if let Some(ref bundle_dir) = args.bundle_dir {
        // Handle bundle directory mode - streams directly to files
        context_pack::write_bundle_directory(
            bundle_dir,
            &args,
            &sources,
            budget,
            used_tokens,
            utilization,
            args.force,
            &excluded_paths,
            &excluded_patterns,
            &select_result,
        )?
    } else {
        // For bundle output mode, stream directly to destination
        // For list/json output modes, build string (small outputs)
        context_pack::write_to_destination(
            &args,
            &sources,
            budget,
            used_tokens,
            utilization,
            &select_result,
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
            &args,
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
                .downcast_ref::<tokmd_scan::exclude::DestinationError>()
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
