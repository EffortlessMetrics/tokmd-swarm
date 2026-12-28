use crate::cli;
use anyhow::Result;
use tokmd_format as format;
use tokmd_model as model;
use tokmd_scan as scan;
use tokmd_settings::ScanOptions;

use crate::config::{self, ResolvedConfig};
use crate::progress::Progress;

pub(crate) fn handle(
    cli_args: cli::CliLangArgs,
    global: &cli::GlobalArgs,
    resolved: &ResolvedConfig,
    toml_path: Option<&std::path::Path>,
) -> Result<()> {
    super::validate_table_profile_format("lang", cli_args.format, resolved, toml_path)?;

    let args = config::resolve_lang_with_config(&cli_args, resolved);
    let scan_opts = ScanOptions::from(global);

    let progress = Progress::new(!global.no_progress);
    progress.set_message("Scanning codebase...");
    let languages = scan::scan(&args.paths, &scan_opts)?;
    let report = model::try_create_lang_report(&languages, args.top, args.files, args.children)?;
    // Clear the stderr spinner before the report is written to stdout.
    progress.finish_and_clear();

    crate::stdout::emit("lang report", |out| {
        format::write_lang_report_to(out, &report, &scan_opts, &args)
    })
}
