//! Keep run analysis on the same disclosure boundary as the exported rows.

use std::path::Path;

use anyhow::{Context, Result, bail};
use tokmd_analysis::{AnalysisContext, AnalysisRequest};
use tokmd_analysis_types::{AnalysisReceipt, DerivedReport, FileStatRow};
use tokmd_format::{redact_path, short_hash};
use tokmd_types::{RedactMode, ScanStatus};

const PATHS: &str = "Redacted analysis uses the scan inventory only. File paths are hashed. Module names remain visible. File contents, Git history and name-based enrichment are omitted.";
const ALL: &str = "Redacted analysis uses the scan inventory only. File paths and module names are hashed. File contents, Git history and name-based enrichment are omitted.";

/// A new redacted scan must not appear to have refreshed an older analysis.
pub(super) fn check_retained_analysis(dir: &Path) -> Result<()> {
    for name in ["analysis.json", "analysis.md"] {
        let path = dir.join(name);
        match path.symlink_metadata() {
            Ok(_) => bail!(
                "The output directory contains an existing {name}. Use a fresh output directory or include --analysis to replace both analysis reports."
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("Failed to inspect {}", path.display()));
            }
        }
    }
    Ok(())
}

pub(super) fn analyze(
    mut ctx: AnalysisContext,
    request: AnalysisRequest,
    mode: RedactMode,
) -> Result<(AnalysisReceipt, Option<&'static str>)> {
    if mode == RedactMode::None {
        return Ok((tokmd_analysis::analyze(ctx, request)?, None));
    }

    // An empty host root is the analysis engine's in-memory mode. A real
    // checkout could add unrelated filenames through the walker or Git.
    ctx.root.clear();
    let notice = if mode == RedactMode::All {
        for row in &mut ctx.export.rows {
            row.module = short_hash(&row.module);
        }
        for root in &mut ctx.export.module_roots {
            *root = short_hash(root);
        }
        ctx.source.module_roots.clone_from(&ctx.export.module_roots);
        ALL
    } else {
        PATHS
    };

    // Compute test density and depth before replacing paths. Only the
    // inventory statistics need to cross the output boundary.
    let mut receipt = tokmd_analysis::analyze(ctx, request)?;
    receipt.archetype = None;
    receipt.topics = None;
    if let Some(derived) = &mut receipt.derived {
        redact_files(derived);
    }
    receipt.status = ScanStatus::Partial;
    receipt.warnings.insert(0, notice.to_owned());
    Ok((receipt, Some(notice)))
}

fn redact_stat(row: &mut FileStatRow) {
    // Preserve the empty-inventory sentinel.
    if !row.path.is_empty() {
        row.path = redact_path(&row.path);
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
