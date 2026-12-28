//! Derive redacted statistics without running any host or name-based enrichers.

use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use tokmd_analysis_types::{
    AnalysisArgsMeta, AnalysisReceipt, AnalysisSource, DerivedReport, FileStatRow,
};
use tokmd_format::redact::{receipt_path_hash, redact_receipt_path};
use tokmd_types::{ExportData, RedactMode};

use crate::derived::derive_below_roots;

use super::{AnalysisOutputs, ScanRoots, receipt};

/// Analyze an unredacted inventory for a redacted run.
///
/// Supply the original receipt paths, with `/` as the separator. Literal
/// backslashes in Unix names must hash just as they do in the export. Only
/// the sibling `export.jsonl` reference is retained. The signature describes the
/// original inventory. Relative inputs start at the working directory. The caller
/// supplies public argument metadata and the explanation of the reduced
/// reporting scope.
///
/// # Errors
///
/// Rejects [`RedactMode::None`]. Use [`crate::analyze`] for ordinary analysis.
pub fn analyze_redacted_inventory(
    export: ExportData,
    source: AnalysisSource,
    args: AnalysisArgsMeta,
    mode: RedactMode,
    notice: &str,
) -> Result<AnalysisReceipt> {
    analyze_redacted_selection(export, source, args, mode, notice, None)
}

/// Use the live selection to distinguish absolute and relative inputs before redaction.
///
/// # Errors
///
/// Rejects an unredacted mode just like [analyze_redacted_inventory].
pub fn analyze_redacted_selection(
    mut export: ExportData,
    mut source: AnalysisSource,
    args: AnalysisArgsMeta,
    mode: RedactMode,
    notice: &str,
    selection: Option<&tokmd_scan::__cli::AnalysisSelection>,
) -> Result<AnalysisReceipt> {
    ensure!(mode != RedactMode::None, "Expected a redacted inventory");
    // Classification needs the inputs before their labels are hashed.
    let roots = if let Some(live) = selection {
        ScanRoots::new(live.inputs(), Some(Path::new("."))).with_sources(live.sources())
    } else {
        let inputs: Vec<_> = source.inputs.iter().map(PathBuf::from).collect();
        ScanRoots::new(&inputs, Some(Path::new(".")))
    };
    for input in &mut source.inputs {
        *input = redact_receipt_path(input);
    }
    for link in [&mut source.export_path, &mut source.base_receipt_path] {
        if link.as_deref() != Some("export.jsonl") {
            *link = None;
        }
    }
    if mode == RedactMode::All {
        for row in &mut export.rows {
            row.module = receipt_path_hash(&row.module);
        }
        for root in &mut export.module_roots {
            *root = receipt_path_hash(root);
        }
    }
    // Path-based classification needs the original filenames. Never build
    // a rendered tree or invoke an enricher that could reintroduce a name.
    let mut derived = derive_below_roots(&export, args.window_tokens, &roots);
    redact_files(&mut derived);
    source.module_roots = export.module_roots;
    source.base_signature = Some(derived.integrity.hash.clone());
    Ok(receipt(
        source,
        args,
        derived,
        AnalysisOutputs::default(),
        None,
        vec![notice.to_owned()],
    ))
}

fn redact_stat(row: &mut FileStatRow) {
    // Preserve the empty-inventory sentinel.
    if !row.path.is_empty() {
        row.path = redact_receipt_path(&row.path);
    }
}

fn redact_files(report: &mut DerivedReport) {
    report.tree = None;
    let max = &mut report.max_file;
    redact_stat(&mut max.overall);
    for row in max.by_module.iter_mut().chain(&mut max.by_lang) {
        redact_stat(&mut row.file);
    }
    let top = &mut report.top;
    for row in top
        .largest_lines
        .iter_mut()
        .chain(&mut top.largest_tokens)
        .chain(&mut top.largest_bytes)
        .chain(&mut top.least_documented)
        .chain(&mut top.most_dense)
    {
        redact_stat(row);
    }
}
