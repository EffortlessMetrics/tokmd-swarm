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
pub(crate) use manifest::write_bundle_directory;
pub(crate) use output::{
    append_context_log_record, determine_output_destination, write_to_destination,
};
pub(crate) use render::{
    CountingWriter, format_list_output, write_context_bundle_output as write_bundle_output,
    write_handoff_bundle_output,
};
pub(crate) use select::{SelectOptions, SelectResult, select_files_with_options};
pub(crate) use sources::{AmbiguousSource, SourcePaths};

#[cfg(test)]
pub(crate) mod required_reads;
