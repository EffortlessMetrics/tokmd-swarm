use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::cli;
use anyhow::{Context, Result};
use tokmd_analysis as analysis;
use tokmd_analysis_types as analysis_types;
use tokmd_format as format;
use tokmd_model as model;
use tokmd_scan as scan;
use tokmd_settings::ScanOptions;

use crate::analysis_utils;
use crate::progress::Progress;

mod redaction;

const RUN_OUTPUTS: [&str; 7] = [
    "lang.json",
    "module.json",
    "export.jsonl",
    "receipt.json",
    "analysis.md",
    "analysis.json",
    crate::bundle_generation::STAGE,
];

pub(crate) fn handle(args: cli::RunArgs, global: &cli::GlobalArgs) -> Result<()> {
    let progress = Progress::new(!global.no_progress);

    // 1. Scan once
    progress.set_message("Scanning codebase...");
    let scan_opts = ScanOptions::from(global);
    let effective_scan_opts = scan_options(&args, &scan_opts)?;
    let scan::__cli::AnalysisScan {
        languages,
        root,
        scopes,
    } = scan::__cli::scan_for_analysis(&args.paths, &effective_scan_opts)?;

    // 2. Determine output directory
    let output_dir = create_run_directory(args.output_dir, args.name)?;
    let redact_mode = args
        .redact
        .map(Into::into)
        .unwrap_or(tokmd_types::RedactMode::None);
    if redact_mode != tokmd_types::RedactMode::None && args.analysis.is_none() {
        redaction::check_retained_analysis(&output_dir)?;
    }
    progress.finish_and_clear();
    crate::stdout::line(
        "run destination",
        format_args!("Writing run artifacts to: {}", output_dir.display()),
    )?;

    // 3. Generate Reports
    progress.set_message("Generating reports...");
    // Validate identities before writing the first artifact. The three reports
    // use the same unfiltered inventory, including embedded languages.
    let module_roots = ["crates".to_owned(), "packages".to_owned()];
    let export_data = model::try_create_export_data(
        &languages,
        &module_roots,
        2,
        tokmd_types::ChildIncludeMode::Separate,
        None,
        0,
        0,
    )?;
    let scan_args = format::scan_args(&args.paths, &scan_opts, Some(redact_mode));
    // Publish the inventory and requested analysis together, with the receipt last.
    let generation = crate::bundle_generation::Generation::begin(&output_dir, true)?;
    write_inventory(
        generation.path(),
        &export_data,
        &scan_args,
        redact_mode,
        &progress,
    )?;
    progress.finish_and_clear();

    if let Some(preset) = args.analysis {
        let ctx = analysis::AnalysisContext {
            source: analysis_source(&args.paths, &export_data),
            root,
            export: export_data,
        };
        write_analysis(
            &generation,
            &output_dir,
            ctx,
            &scopes,
            redact_mode,
            preset,
            global,
        )?;
    }

    generation.publish_run(args.analysis.is_some())
}

// Keep the caller's exclusions in receipt metadata. Only the scan itself
// needs to omit artifacts left by an earlier run.
fn scan_options<'a>(
    args: &cli::RunArgs,
    scan_opts: &'a ScanOptions,
) -> Result<Cow<'a, ScanOptions>> {
    let mut effective_scan_opts = Cow::Borrowed(scan_opts);
    if let Some(output_dir) = args.output_dir.as_ref().filter(|path| path.is_dir()) {
        let output_dir = output_dir
            .canonicalize()
            .context("Failed to resolve output directory")?;
        let normalized = if cfg!(windows) {
            scan::normalize_slashes(&output_dir.to_string_lossy())
        } else {
            // Unix backslashes are filename characters and need glob escaping.
            output_dir.to_string_lossy().replace('\\', r"\\")
        };
        let escaped = globset::escape(&normalized);
        // Tokei consumes one leading slash as a gitignore anchor.
        let anchored = format!("/{}", escaped.trim_end_matches('/'));
        let output_contains_input = args.paths.iter().any(|path| {
            path.canonicalize()
                .is_ok_and(|root| root.starts_with(&output_dir))
        });
        if output_contains_input {
            for name in RUN_OUTPUTS {
                effective_scan_opts
                    .to_mut()
                    .excluded
                    .push(format!("{anchored}/{name}"));
            }
        } else {
            effective_scan_opts
                .to_mut()
                .excluded
                .push(format!("{anchored}/**"));
        }
    }
    Ok(effective_scan_opts)
}

fn create_run_directory(explicit: Option<PathBuf>, name: Option<String>) -> Result<PathBuf> {
    let output_dir = if let Some(d) = explicit {
        std::fs::create_dir_all(&d).context("Failed to create output directory")?;
        d
    } else {
        let run_id = name.unwrap_or_else(|| format!("run-{}", now_ms()));
        let local_runs = PathBuf::from(".runs/tokmd").join(&run_id);

        // Try repo-local first, fall back to OS state dir if creation fails
        if std::fs::create_dir_all(&local_runs).is_ok() {
            local_runs
        } else {
            let state_dir = dirs::state_dir()
                .or_else(dirs::data_local_dir)
                .unwrap_or_else(std::env::temp_dir);
            let fallback = state_dir.join("tokmd").join("runs").join(run_id);
            std::fs::create_dir_all(&fallback).context("Failed to create output directory")?;
            fallback
        }
    };
    Ok(output_dir)
}

fn write_inventory(
    output_dir: &Path,
    export_data: &tokmd_types::ExportData,
    scan_args: &tokmd_types::ScanArgs,
    redact_mode: tokmd_types::RedactMode,
    progress: &Progress,
) -> Result<()> {
    let lang_report = model::create_lang_report_from_rows(
        &export_data.rows,
        0,
        false,
        tokmd_types::ChildrenMode::Collapse,
    );
    let module_report = model::create_module_report_from_rows(
        &export_data.rows,
        &export_data.module_roots,
        export_data.module_depth,
        export_data.children,
        0,
    );

    // 4. Write artifacts using tokmd-format for consistency
    progress.set_message("Writing artifacts...");

    // Write lang.json
    let lang_path = output_dir.join("lang.json");
    let lang_args_meta = tokmd_types::LangArgsMeta {
        format: "json".to_string(),
        top: 0,
        with_files: false,
        children: tokmd_types::ChildrenMode::Collapse,
    };
    format::write_lang_json_to_file(&lang_path, &lang_report, scan_args, &lang_args_meta)
        .context("Failed to write lang.json")?;

    // Write module.json
    let module_path = output_dir.join("module.json");
    let module_args_meta = tokmd_types::ModuleArgsMeta {
        format: "json".to_string(),
        top: 0,
        module_roots: export_data.module_roots.clone(),
        module_depth: export_data.module_depth,
        children: export_data.children,
    };
    format::write_module_json_to_file(
        &module_path,
        &module_report,
        scan_args,
        &module_args_meta,
        redact_mode,
    )
    .context("Failed to write module.json")?;

    // Write export.jsonl (with redaction support)
    let export_path = output_dir.join("export.jsonl");
    let export_args_meta = tokmd_types::ExportArgsMeta {
        format: tokmd_types::ExportFormat::Jsonl,
        module_roots: export_data.module_roots.clone(),
        module_depth: export_data.module_depth,
        children: export_data.children,
        min_code: 0,
        max_rows: 0,
        redact: redact_mode,
        strip_prefix: None,
        strip_prefix_redacted: false,
    };
    format::write_export_jsonl_to_file(&export_path, export_data, scan_args, &export_args_meta)
        .context("Failed to write export.jsonl")?;

    // 5. Write receipt.json
    let receipt = tokmd_types::RunReceipt {
        schema_version: tokmd_types::SCHEMA_VERSION,
        generated_at_ms: now_ms(),
        lang_file: "lang.json".to_string(),
        module_file: "module.json".to_string(),
        export_file: "export.jsonl".to_string(),
    };
    let receipt_path = output_dir.join("receipt.json");
    let f = std::fs::File::create(&receipt_path)?;
    serde_json::to_writer(f, &receipt)?;

    Ok(())
}

fn analysis_source(
    paths: &[PathBuf],
    export_data: &tokmd_types::ExportData,
) -> analysis_types::AnalysisSource {
    analysis_types::AnalysisSource {
        inputs: paths
            .iter()
            .map(|p| format::normalize_scan_input(p))
            .collect(),
        export_path: Some("export.jsonl".to_string()),
        base_receipt_path: Some("export.jsonl".to_string()),
        export_schema_version: Some(tokmd_types::SCHEMA_VERSION),
        export_generated_at_ms: None,
        base_signature: None,
        module_roots: export_data.module_roots.clone(),
        module_depth: export_data.module_depth,
        children: analysis_utils::child_include_to_string(export_data.children),
    }
}

fn write_analysis(
    generation: &crate::bundle_generation::Generation,
    output_dir: &Path,
    ctx: analysis::AnalysisContext,
    scopes: &[PathBuf],
    redact_mode: tokmd_types::RedactMode,
    preset: cli::AnalysisPreset,
    global: &cli::GlobalArgs,
) -> Result<()> {
    let progress = Progress::new(!global.no_progress);
    progress.set_message("Running analysis...");
    let args_meta = analysis_types::AnalysisArgsMeta {
        preset: analysis_utils::preset_to_string(preset),
        format: "md+json".to_string(),
        window_tokens: None,
        git: None,
        max_files: None,
        max_bytes: None,
        max_file_bytes: None,
        max_commits: None,
        max_commit_files: None,
        import_granularity: "module".to_string(),
    };
    let notice = redaction::notice(redact_mode);
    let receipt = if let Some(notice) = notice {
        analysis::__cli::analyze_redacted_inventory(
            ctx.export,
            ctx.source,
            args_meta,
            redact_mode,
            notice,
        )?
    } else {
        let request = analysis::AnalysisRequest {
            preset: analysis_utils::map_preset(preset),
            args: args_meta,
            limits: analysis::AnalysisLimits::default(),
            window_tokens: None,
            git: None,
            import_granularity: analysis::ImportGranularity::Module,
            detail_functions: false,
            near_dup: false,
            near_dup_threshold: 0.80,
            near_dup_max_files: 2000,
            near_dup_scope: analysis::NearDupScope::Module,
            near_dup_max_pairs: None,
            near_dup_exclude: Vec::new(),
            effort: None,
        };
        let excluded = generated_outputs(output_dir, scopes)?;
        analysis::__cli::analyze_scan(ctx, request, scopes, &excluded)?
    };
    progress.finish_and_clear();
    analysis_utils::write_run_markdown(&receipt, generation.path(), notice)?;
    analysis_utils::write_analysis_output(
        &receipt,
        generation.path(),
        tokmd_types::AnalysisFormat::Json,
    )?;
    Ok(())
}

// Match the inventory exclusions when this run writes inside the inputs.
// When an output directory also contains a root, keep all user sources.
fn generated_outputs(output: &Path, inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    let dest = output.canonicalize()?;
    for path in inputs {
        if path.starts_with(&dest) {
            return Ok(RUN_OUTPUTS
                .into_iter()
                .map(|name| dest.join(name))
                .collect());
        }
    }
    Ok(vec![dest])
}

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
