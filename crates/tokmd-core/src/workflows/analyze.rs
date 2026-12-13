//! Analysis workflow facade.

use std::path::PathBuf;

use anyhow::Result;
use tokmd_analysis as analysis;
use tokmd_analysis_types::{AnalysisReceipt, AnalysisSource};
use tokmd_settings::ScanOptions;
use tokmd_types::{ChildIncludeMode, ExportReceipt};

use crate::InMemoryFile;
use crate::settings::{AnalyzeSettings, ExportSettings, ScanSettings};

use super::deterministic_in_memory_scan_options;

mod input;
mod request;

use input::{
    PreparedAnalysisInput, prepare_materialized_in_memory_export, prepare_rootless_in_memory_export,
};
use request::build_analysis_request;
#[cfg(test)]
pub(crate) use request::{parse_analysis_preset, parse_effort_request};

/// Analyze workflow (requires `analysis` feature).
///
/// Runs export + analysis workflows and returns an `AnalysisReceipt`.
///
/// # Example
///
/// ```rust
/// use tokmd_core::{analyze_workflow, settings::{ScanSettings, AnalyzeSettings}};
///
/// let scan = ScanSettings::current_dir();
/// let analyze = AnalyzeSettings {
///     preset: "receipt".to_string(),
///     ..Default::default()
/// };
///
/// let receipt = analyze_workflow(&scan, &analyze).expect("Analyze scan failed");
/// assert!(receipt.derived.is_some());
/// ```
pub fn analyze_workflow(scan: &ScanSettings, analyze: &AnalyzeSettings) -> Result<AnalysisReceipt> {
    let paths = super::scan_paths_or_current_dir(scan);
    let scan_opts = super::settings_to_scan_options(scan);
    let request = build_analysis_request(analyze)?;
    let max_files = analysis::__cli::file_limit(request.preset, request.limits.max_files);
    let inventory = tokmd_scan::__cli::scan_for_analysis(&paths, &scan_opts, max_files, &[])?;
    let export = ExportSettings::default();
    let data = tokmd_model::try_create_export_data(
        &inventory.languages,
        &export.module_roots,
        export.module_depth,
        export.children,
        None,
        export.min_code,
        export.max_rows,
    )?;
    let receipt = crate::build_export_receipt(&paths, &scan_opts, &export, data);
    analyze_with_export_receipt(
        receipt,
        scan.paths.clone(),
        inventory.root,
        request,
        Some(&inventory.selection),
    )
}

/// Analyze workflow for ordered in-memory inputs (requires `analysis` feature).
///
/// Runs the in-memory export + analysis pipeline and returns an `AnalysisReceipt`.
///
/// `preset = "receipt"` and `preset = "estimate"` stay on the pure row path
/// and do not borrow the host repository as a fake root. Richer presets still
/// materialize a temporary scan root until the remaining analysis seams are
/// moved off the filesystem.
///
/// # Example
///
/// ```rust
/// use tokmd_core::{analyze_workflow_from_inputs, settings::{AnalyzeSettings, ScanOptions}, InMemoryFile};
///
/// let inputs = vec![
///     InMemoryFile {
///         path: "src/main.rs".into(),
///         bytes: b"fn main() { println!(\"hello world\"); }".to_vec(),
///     }
/// ];
///
/// let scan_opts = ScanOptions::default();
/// let analyze_opts = AnalyzeSettings {
///     preset: "receipt".to_string(),
///     ..Default::default()
/// };
///
/// let receipt = analyze_workflow_from_inputs(&inputs, &scan_opts, &analyze_opts)
///     .expect("analyze_workflow_from_inputs failed");
/// assert!(receipt.derived.is_some());
/// ```
pub fn analyze_workflow_from_inputs(
    inputs: &[InMemoryFile],
    scan_opts: &ScanOptions,
    analyze: &AnalyzeSettings,
) -> Result<AnalysisReceipt> {
    let export = ExportSettings::default();
    let scan_opts = deterministic_in_memory_scan_options(scan_opts);
    if supports_rootless_in_memory_analyze_preset(&analyze.preset) {
        let prepared = prepare_rootless_in_memory_export(inputs, &scan_opts, &export)?;
        return analyze_prepared_input(prepared, analyze);
    }

    let prepared = prepare_materialized_in_memory_export(inputs, &scan_opts, &export)?;
    analyze_prepared_input(prepared, analyze)
}

#[doc(hidden)]
pub fn supports_rootless_in_memory_analyze_preset(preset: &str) -> bool {
    let preset = preset.trim();
    preset.eq_ignore_ascii_case("receipt") || preset.eq_ignore_ascii_case("estimate")
}

fn analyze_with_export_receipt(
    export_receipt: ExportReceipt,
    inputs: Vec<String>,
    root: PathBuf,
    request: analysis::AnalysisRequest,
    selection: Option<&tokmd_scan::__cli::AnalysisSelection>,
) -> Result<AnalysisReceipt> {
    let source = AnalysisSource {
        inputs,
        export_path: None,
        base_receipt_path: None,
        export_schema_version: Some(export_receipt.schema_version),
        export_generated_at_ms: Some(export_receipt.generated_at_ms),
        base_signature: None,
        module_roots: export_receipt.data.module_roots.clone(),
        module_depth: export_receipt.data.module_depth,
        children: child_include_mode_to_string(export_receipt.data.children),
    };

    let ctx = analysis::AnalysisContext {
        export: export_receipt.data,
        root,
        source,
    };

    if let Some(selection) = selection {
        analysis::__scan::analyze_scanned(ctx, request, selection)
    } else {
        analysis::analyze(ctx, request)
    }
}

fn analyze_prepared_input(
    prepared: PreparedAnalysisInput,
    analyze: &AnalyzeSettings,
) -> Result<AnalysisReceipt> {
    let PreparedAnalysisInput {
        export_receipt,
        logical_inputs,
        root,
        materialized_scan: _materialized_scan,
    } = prepared;
    analyze_with_export_receipt(
        export_receipt,
        logical_inputs,
        root,
        build_analysis_request(analyze)?,
        None,
    )
}

fn child_include_mode_to_string(mode: ChildIncludeMode) -> String {
    match mode {
        ChildIncludeMode::Separate => "separate".to_string(),
        ChildIncludeMode::ParentsOnly => "parents-only".to_string(),
    }
}
