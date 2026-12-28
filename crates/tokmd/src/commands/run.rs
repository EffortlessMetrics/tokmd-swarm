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

mod destination;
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

    // Scan before creating output directories.
    progress.set_message("Scanning codebase...");
    let scan_opts = ScanOptions::from(global);
    let redact_mode = args
        .redact
        .map(Into::into)
        .unwrap_or(tokmd_types::RedactMode::None);
    let max_files = match args.analysis {
        Some(preset) if redact_mode == tokmd_types::RedactMode::None => {
            analysis::__cli::file_limit(analysis_utils::map_preset(preset), None)
        }
        _ => Some(0),
    };
    let (
        scan::__cli::AnalysisScan {
            languages,
            root,
            selection,
        },
        output_dir,
    ) = destination::prepare(&args, &scan_opts, max_files)?;
    // Reserve before inspecting retained reports. A second run must not be
    // able to publish plaintext between this check and a redacted switch.
    let generation = crate::bundle_generation::Generation::begin(&output_dir, true)?;
    if redact_mode != tokmd_types::RedactMode::None && args.analysis.is_none() {
        redaction::check_retained_analysis(&output_dir)?;
    }
    progress.finish_and_clear();
    crate::stdout::line(
        "run destination",
        format_args!("Writing run artifacts to: {}", output_dir.display()),
    )?;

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
        write_analysis(&generation, ctx, &selection, redact_mode, preset, global)?;
    }

    generation.publish_run(args.analysis.is_some())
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
    ctx: analysis::AnalysisContext,
    selection: &scan::__cli::AnalysisSelection,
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
        analysis::__cli::analyze_redacted_selection(
            ctx.export,
            ctx.source,
            args_meta,
            redact_mode,
            notice,
            Some(selection),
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
            effort: analysis_utils::requests_effort(preset).then(analysis::EffortRequest::default),
        };
        analysis::__scan::analyze_scanned(ctx, request, selection, None)?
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

fn now_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
