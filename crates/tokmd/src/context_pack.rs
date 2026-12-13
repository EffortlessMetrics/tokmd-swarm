//! Context packing helpers for LLM context window optimization.

mod budget;
mod destinations;
mod manifest;
mod output;
mod render;
mod select;
mod sources;

pub(crate) use budget::parse_budget;
pub(crate) use destinations::{
    check as check_destinations, handoff as handoff_destinations, scan_paths as bundle_scan_paths,
};
#[cfg(feature = "analysis")]
pub(crate) use destinations::{check_report_file, file_identity};
pub(crate) use manifest::write_bundle_directory;
pub(crate) use output::{
    append_context_log_record, determine_output_destination, write_to_destination,
};
pub(crate) use render::{
    CountingWriter, format_list_output, write_context_bundle_output as write_bundle_output,
    write_handoff_bundle_output,
};
pub(crate) use select::{SelectOptions, SelectResult, select_files_with_options};
pub(crate) use sources::{AmbiguousSource, SourcePaths, git_scores};

/// Report the charge used to select these files, including partial reads.
pub(crate) fn budget_usage(
    selected: &[tokmd_types::ContextFileRow],
    budget: usize,
) -> (usize, f64) {
    let used_tokens: usize = selected
        .iter()
        .map(|f| f.effective_tokens.unwrap_or(f.tokens))
        .sum();
    let utilization = if budget > 0 {
        (used_tokens as f64 / budget as f64) * 100.0
    } else {
        0.0
    };
    (used_tokens, utilization)
}

#[cfg(test)]
pub(crate) mod required_reads;
