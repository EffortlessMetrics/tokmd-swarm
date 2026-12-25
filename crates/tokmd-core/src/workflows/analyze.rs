//! Analysis workflow facade.

use std::path::PathBuf;

use anyhow::Result;
use tokmd_analysis as analysis;
use tokmd_analysis_types::{AnalysisReceipt, AnalysisSource};
use tokmd_settings::ScanOptions;
use tokmd_types::{ChildIncludeMode, ExportReceipt};

use crate::InMemoryFile;
use crate::settings::{AnalyzeSettings, ExportSettings, ScanSettings};

mod input;
mod request;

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
    // An embedding process need not run inside the repository it scans.
    let mut attributes_root = inventory.root.clone();
    attributes_root.extend(paths.first());
    if !attributes_root.is_dir() {
        attributes_root.pop();
    }
    let ctx = analysis_context(receipt, scan.paths.clone(), inventory.root);
    analysis::__scan::analyze_scanned(ctx, request, &inventory.selection, Some(&attributes_root))
}

/// Analyze workflow for ordered in-memory inputs (requires `analysis` feature).
///
/// Runs the in-memory export + analysis pipeline and returns an `AnalysisReceipt`.
///
/// `preset = "receipt"` and `preset = "estimate"` stay on the pure row path
/// and never borrow a host repository. Presets that need file contents
/// materialize the selected inputs in a temporary directory. Embedded ignore
/// files cannot remove explicitly supplied files from the analysis.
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
    input::analyze_inputs(inputs, scan_opts, build_analysis_request(analyze)?)
}

#[doc(hidden)]
pub fn supports_rootless_in_memory_analyze_preset(preset: &str) -> bool {
    let preset = preset.trim();
    preset.eq_ignore_ascii_case("receipt") || preset.eq_ignore_ascii_case("estimate")
}

fn analysis_context(
    export_receipt: ExportReceipt,
    inputs: Vec<String>,
    root: PathBuf,
) -> analysis::AnalysisContext {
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

    analysis::AnalysisContext {
        export: export_receipt.data,
        root,
        source,
    }
}

fn child_include_mode_to_string(mode: ChildIncludeMode) -> String {
    match mode {
        ChildIncludeMode::Separate => "separate".to_string(),
        ChildIncludeMode::ParentsOnly => "parents-only".to_string(),
    }
}
