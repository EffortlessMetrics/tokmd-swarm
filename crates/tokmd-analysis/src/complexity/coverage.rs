//! Reconcile measurement outcomes before truncating the displayed top files.

use super::DEFAULT_MAX_FILE_BYTES;
use tokmd_analysis_types::{
    AnalysisLimits, ComplexityCoverage, ComplexityCoverageStatus, ComplexityFileObservation,
    ComplexityFileOutcome, ComplexityTruncation,
};

pub(super) fn summarize(outcomes: Vec<ComplexityFileObservation>) -> ComplexityCoverage {
    let mut eligible_files = 0;
    let mut analyzed_files = 0;
    let mut analyzed_lines = 0;
    let mut clipped = false;
    for entry in &outcomes {
        if entry.outcome == ComplexityFileOutcome::UnsupportedLanguage {
            continue;
        }
        eligible_files += 1;
        if entry.outcome == ComplexityFileOutcome::Analyzed {
            analyzed_files += 1;
            analyzed_lines += entry.analyzed_lines;
            clipped |= entry.truncated_by.is_some();
        }
    }

    // An empty file is measured even though it supplies no lines for scoring.
    let status = if analyzed_files == 0 {
        ComplexityCoverageStatus::Unavailable
    } else if analyzed_files < eligible_files || clipped {
        ComplexityCoverageStatus::Partial
    } else {
        ComplexityCoverageStatus::Complete
    };
    ComplexityCoverage {
        status,
        eligible_files,
        analyzed_files,
        analyzed_lines,
        outcomes,
    }
}

pub(crate) fn complexity_warnings(
    coverage: &ComplexityCoverage,
    limits: &AnalysisLimits,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let partial = if coverage.status == ComplexityCoverageStatus::Partial {
        "; complexity metrics are partial"
    } else {
        ""
    };
    let file_clipped = coverage
        .outcomes
        .iter()
        .filter(|entry| entry.truncated_by == Some(ComplexityTruncation::FileByteLimit))
        .count();
    if file_clipped > 0 {
        let limit_label = limits.max_file_bytes.map_or_else(
            || format!("default max_file_bytes={DEFAULT_MAX_FILE_BYTES}"),
            |limit| format!("max_file_bytes={limit}"),
        );
        let eligible = coverage.eligible_files;
        warnings.push(format!(
            "complexity scan bounded: {file_clipped} of {eligible} eligible file(s) exceed {limit_label}{partial}"
        ));
    }
    if let Some(max_bytes) = limits.max_bytes
        && coverage.outcomes.iter().any(|entry| {
            entry.outcome == ComplexityFileOutcome::ByteLimit
                || entry.truncated_by == Some(ComplexityTruncation::TotalByteLimit)
        })
    {
        warnings.push(format!(
            "complexity scan bounded: max_bytes={max_bytes} clipped or skipped eligible source{partial}"
        ));
    }
    let omitted_bytes = coverage.outcomes.iter().fold(0u64, |total, entry| {
        total.saturating_add(entry.omitted_bytes)
    });
    if omitted_bytes > 0 {
        warnings.push(format!(
            "complexity scan bounded: at least {omitted_bytes} byte(s) of eligible source were outside the scanned content window"
        ));
    }
    if let Some(max_files) = limits.max_files
        && coverage
            .outcomes
            .iter()
            .any(|entry| entry.outcome == ComplexityFileOutcome::NotSelected)
    {
        warnings.push(format!(
            "complexity scan bounded: eligible files were outside the selected inventory (max_files={max_files})"
        ));
    }
    match coverage.status {
        ComplexityCoverageStatus::Complete => {}
        ComplexityCoverageStatus::Partial => warnings.push(format!(
            "complexity measurement is partial ({} of {} eligible files analyzed); see complexity.coverage for file outcomes",
            coverage.analyzed_files, coverage.eligible_files
        )),
        ComplexityCoverageStatus::Unavailable => {
            warnings.push("complexity measurement is unavailable; see complexity.coverage for file outcomes".into());
        }
    }
    warnings
}
