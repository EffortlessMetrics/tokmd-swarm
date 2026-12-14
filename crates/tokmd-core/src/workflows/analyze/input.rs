//! Prepare explicit SDK inputs without discovering a host checkout.

use std::path::PathBuf;

use anyhow::Result;
use tokmd_analysis as analysis;
use tokmd_analysis_types::AnalysisReceipt;
use tokmd_settings::ScanOptions;

use crate::InMemoryFile;
use crate::settings::ExportSettings;

pub(super) fn analyze_inputs(
    inputs: &[InMemoryFile],
    options: &ScanOptions,
    request: analysis::AnalysisRequest,
) -> Result<AnalysisReceipt> {
    let (mut receipt, files) =
        super::super::export::in_memory_export(inputs, options, &ExportSettings::default())?;
    let labels = std::mem::take(&mut receipt.scan.paths);
    let ctx = super::analysis_context(receipt, labels, PathBuf::new());
    // Receipt and estimate deliberately stay filesystem-free, even when
    // their native counterparts would request file-backed metrics.
    if super::supports_rootless_in_memory_analyze_preset(request.preset.as_str())
        || !analysis::preset_plan_for(request.preset).needs_files()
    {
        return analysis::analyze(ctx, request);
    }

    let selected = files.materialize(request.limits.max_files)?;
    analysis::__scan::analyze_materialized(ctx, request, &selected)
}
