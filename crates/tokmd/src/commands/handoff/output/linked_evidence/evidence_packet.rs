//! Evidence packet manifest summary.

use serde_json::Value;

const EVIDENCE_PACKET_SCHEMA: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/schemas/evidence-packet.schema.json"
));

#[derive(Default)]
pub(in crate::commands::handoff) struct EvidencePacketSummary {
    pub(in crate::commands::handoff) valid_manifest: bool,
    pub(in crate::commands::handoff) status: Option<String>,
    pub(in crate::commands::handoff) preset: Option<String>,
    pub(in crate::commands::handoff) paths: Vec<String>,
    pub(in crate::commands::handoff) review_priority: Vec<EvidencePacketPriorityItemSummary>,
    pub(in crate::commands::handoff) warnings: Vec<String>,
    pub(in crate::commands::handoff) errors: Vec<String>,
    pub(in crate::commands::handoff) reproduce: Vec<String>,
}

pub(in crate::commands::handoff) struct EvidencePacketPriorityItemSummary {
    pub(in crate::commands::handoff) path: String,
    pub(in crate::commands::handoff) category: String,
    pub(in crate::commands::handoff) severity: String,
    pub(in crate::commands::handoff) score: u64,
    pub(in crate::commands::handoff) reason: String,
}

impl EvidencePacketSummary {
    pub(in crate::commands::handoff) fn status_label(&self) -> &str {
        self.status.as_deref().unwrap_or("invalid")
    }

    pub(in crate::commands::handoff) fn is_failed(&self) -> bool {
        self.status.as_deref() == Some("failed")
    }

    pub(in crate::commands::handoff) fn is_partial(&self) -> bool {
        self.status.as_deref() == Some("partial")
    }

    // Only abbreviate the repeated advisory emitted for a missing parser.
    // Other diagnostics (including future reasons for the same status) stay visible.
    pub(in crate::commands::handoff) fn push_warnings(&self, out: &mut String) -> bool {
        const EXAMPLES: usize = 5;
        let mut unsupported = 0;
        for warning in &self.warnings {
            if self.valid_manifest && is_missing_parser(warning) {
                unsupported += 1;
                if unsupported > EXAMPLES {
                    continue;
                }
            }
            out.push_str(&format!("- Evidence packet warning: {warning}\n"));
        }
        if unsupported > EXAMPLES {
            let omitted = unsupported - EXAMPLES;
            let plural = if omitted == 1 { "" } else { "s" };
            out.push_str(&format!(
                "- {omitted} more unsupported-language warning{plural} omitted here (showing {EXAMPLES} of {unsupported} standard messages). Open the external manifest linked by `evidence-packet-links.json` for the full `warnings` list.\n"
            ));
        }
        !self.warnings.is_empty()
    }
}

fn is_missing_parser(warning: &str) -> bool {
    warning
        .strip_prefix("syntax_json warning: ")
        .and_then(|message| {
            message.strip_suffix(
                ": unsupported_language: no locked Tree-sitter parser for file extension",
            )
        })
        .is_some_and(|path| {
            !path.trim().is_empty() && !path.contains(": ") && !path.chars().any(char::is_control)
        })
}

pub(super) fn summarize(value: &Value) -> EvidencePacketSummary {
    // Only use scope, priorities and reproduction commands from a v1 manifest.
    // Shape alone cannot establish freshness or the integrity of linked files.
    let valid_manifest = serde_json::from_str::<Value>(EVIDENCE_PACKET_SCHEMA)
        .ok()
        .and_then(|schema| jsonschema::validator_for(&schema).ok())
        .is_some_and(|validator| validator.is_valid(value));
    if !valid_manifest {
        return EvidencePacketSummary {
            warnings: string_array(value.get("warnings")),
            errors: string_array(value.get("errors")),
            ..Default::default()
        };
    }
    EvidencePacketSummary {
        valid_manifest,
        status: string_field(value, "status"),
        preset: string_field(value, "preset"),
        paths: string_array(value.get("paths")),
        review_priority: review_priority(value.get("review_priority")),
        warnings: string_array(value.get("warnings")),
        errors: string_array(value.get("errors")),
        reproduce: string_array(value.get("reproduce"))
            .into_iter()
            .filter(|command| !command.trim().is_empty())
            .collect(),
    }
}

pub(super) fn render(out: &mut String, packet: &EvidencePacketSummary) {
    out.push_str(&format!(
        "- Evidence packet: status={} preset={} paths={} warning(s)={} error(s)={}\n",
        packet.status_label(),
        packet.preset.as_deref().unwrap_or("unknown"),
        packet.paths.len(),
        packet.warnings.len(),
        packet.errors.len()
    ));
    if !packet.review_priority.is_empty() {
        out.push_str("  - Review priority:\n");
        for item in &packet.review_priority {
            out.push_str(&format!(
                "    - `{}`: {}/{} score {} - {}\n",
                item.path, item.category, item.severity, item.score, item.reason
            ));
        }
    }
}

fn review_priority(value: Option<&Value>) -> Vec<EvidencePacketPriorityItemSummary> {
    let Some(items) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .take(5)
        .filter_map(|item| {
            Some(EvidencePacketPriorityItemSummary {
                path: string_field(item, "path")?,
                category: string_field(item, "category")?,
                severity: string_field(item, "severity")?,
                score: item.get("score").and_then(Value::as_u64).unwrap_or(0),
                reason: string_field(item, "reason")?,
            })
        })
        .collect()
}

fn string_field(value: &Value, field: &str) -> Option<String> {
    value.get(field).and_then(Value::as_str).map(str::to_string)
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}
