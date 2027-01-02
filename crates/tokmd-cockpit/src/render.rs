//! Rendering functions for cockpit receipts.
//!
//! Provides JSON, Markdown, sections, comment, and review packet output formats.

use anyhow::{Context, Result};

use crate::CockpitReceipt;

mod artifacts;
mod bun_ub_sensor;
mod comment;
mod evidence;
mod manifest;
mod markdown;
mod output;
mod proof_summary;
mod review_map;
mod review_map_proof;
mod review_packet;
mod sections;

pub use artifacts::write_artifacts;
#[cfg(feature = "git")]
pub use artifacts::write_sensor_artifacts;
pub use bun_ub_sensor::BunUbSensorEvidence;
pub use comment::render_comment_md;
pub use markdown::render_markdown;
pub use review_packet::{
    write_review_packet, write_review_packet_with_imported_evidence,
    write_review_packet_with_imported_evidence_and_bun_ub_sensor,
    write_review_packet_with_proof_evidence,
};
pub use sections::render_sections;

/// Keep each path on one line in human-readable output. The JSON path
/// stays literal so readers can open the file at HEAD.
#[doc(hidden)]
pub fn path_label(path: &str) -> String {
    let mut label = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}') {
            label.extend(ch.escape_debug());
        } else if ch == '\u{60}' {
            label.push_str("\\u{60}");
        } else {
            label.push(ch);
        }
    }
    label
}

/// Render receipt as JSON.
pub fn render_json(receipt: &CockpitReceipt) -> Result<String> {
    serde_json::to_string_pretty(receipt).context("Failed to serialize receipt to JSON")
}
