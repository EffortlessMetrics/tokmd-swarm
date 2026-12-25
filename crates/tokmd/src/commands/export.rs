use crate::cli;
use anyhow::{Context, Error, Result};
use clap::ValueEnum;
use tokmd_format as format;
use tokmd_model as model;
use tokmd_scan as scan;
use tokmd_settings::ScanOptions;

use crate::config::{self, ResolvedConfig};
use crate::progress::Progress;

/// Reject an unusable redaction request, which would otherwise export real paths.
/// Only the winning value matters, and `--redact` supersedes it.
fn validate_configured_redact(
    cli_redact: Option<cli::RedactMode>,
    resolved: &ResolvedConfig,
    profile_name: Option<&str>,
    toml_path: Option<&std::path::Path>,
) -> Result<()> {
    if cli_redact.is_none()
        && let Some(value) = resolved.redact()
        && cli::RedactMode::from_str(value, true).is_err()
    {
        let view_sets_redact = resolved.toml_view.is_some_and(|view| view.redact.is_some());
        let key = match profile_name {
            Some(name) if view_sets_redact => format!("view.{name}.redact"),
            _ => "export.redact".to_string(),
        };
        let source = toml_path.map_or_else(
            || "the TOML config".to_string(),
            |path| path.display().to_string(),
        );
        return Err(Error::new(crate::error_hints::InvalidConfigValue(format!(
            "Invalid {key} value {value:?} in {source}; expected none, paths, all. Fix the configuration or pass --redact."
        ))));
    }
    Ok(())
}

pub(crate) fn handle(
    cli_args: cli::CliExportArgs,
    global: &cli::GlobalArgs,
    resolved: &ResolvedConfig,
    profile_name: Option<&str>,
    toml_path: Option<&std::path::Path>,
) -> Result<()> {
    validate_configured_redact(cli_args.redact, resolved, profile_name, toml_path)?;
    let args = config::resolve_export_with_config(&cli_args, resolved);
    let scan_opts = ScanOptions::from(global);

    let progress = Progress::new(!global.no_progress);
    progress.set_message("Scanning codebase...");
    let languages = scan::scan(&args.paths, &scan_opts)?;

    progress.set_message("Building file inventory...");
    let strip_prefix = args.strip_prefix.as_deref();
    let export = model::try_create_export_data(
        &languages,
        &args.module_roots,
        args.module_depth,
        args.children,
        strip_prefix,
        args.min_code,
        args.max_rows,
    )?;
    // Clear the stderr spinner before machine-readable output is written so the
    // inventory on stdout stays clean.
    progress.finish_and_clear();

    let result = format::write_export(&export, &scan_opts, &args);
    if args.output.is_some() {
        result
    } else {
        result.context(crate::stdout::writing("export"))
    }
}
