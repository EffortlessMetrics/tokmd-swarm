//! Handoff bundle output writers.

use crate::bundle_generation::{PayloadWriter, boundary, write_file};
use crate::context_pack::{BundleReadStats, SourcePaths};
#[cfg(test)]
use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use tokmd_scan::__cli::DestinationError;
use tokmd_types::{
    ArtifactEntry, ArtifactHash, ContextFileRow, ExportData, FileKind, HandoffIntelligence,
    InclusionPolicy,
};

mod linked_evidence;
mod links;

pub(super) use links::{HandoffLinkInputs, write_link_artifacts};
use links::{path_string, proof_links_present};

use linked_evidence::LinkedEvidenceSummary;

pub(super) struct HandoffPayloads {
    pub(super) map_bytes: u64,
    pub(super) intelligence_bytes: u64,
    pub(super) code_bytes: u64,
    pub(super) reads: BundleReadStats,
    pub(super) artifacts: Vec<ArtifactEntry>,
}

pub(super) struct HandoffWorkOrderInputs<'a> {
    pub(super) inputs: &'a [String],
    pub(super) budget_tokens: usize,
    pub(super) used_tokens: usize,
    pub(super) utilization_pct: f64,
    pub(super) strategy: &'a str,
    pub(super) rank_by: &'a str,
    pub(super) rank_by_effective: &'a str,
    pub(super) fallback_reason: Option<&'a str>,
    pub(super) intelligence_preset: &'a str,
    pub(super) total_files: usize,
    pub(super) code_bytes: u64,
    pub(super) selected: &'a [ContextFileRow],
    pub(super) reads: BundleReadStats,
    pub(super) links: &'a HandoffLinkInputs<'a>,
}

pub(super) fn write_payloads(
    out_dir: &Path,
    export: &ExportData,
    intelligence: &HandoffIntelligence,
    selected: &[ContextFileRow],
    compress: bool,
    sources: &SourcePaths<'_>,
) -> Result<HandoffPayloads> {
    let map_path = out_dir.join("map.jsonl");
    let (map_bytes, map_hash) = write_map_jsonl(&map_path, export)?;

    let intelligence_path = out_dir.join("intelligence.json");
    let intelligence_json = serde_json::to_string_pretty(intelligence)?;
    write_file(&intelligence_path, &intelligence_json).with_context(|| {
        DestinationError(format!("Failed to write {}", intelligence_path.display()))
    })?;
    let intelligence_bytes = intelligence_json.len() as u64;
    let intelligence_hash = hash_bytes(intelligence_json.as_bytes());
    boundary("hash", &intelligence_path)?;

    let code_path = out_dir.join("code.txt");
    let (code_bytes, code_hash, reads) =
        write_code_bundle(&code_path, selected, compress, sources)?;

    let artifacts = vec![
        ArtifactEntry {
            name: "manifest".to_string(),
            path: "manifest.json".to_string(),
            description: "Bundle metadata and capabilities".to_string(),
            bytes: 0,
            hash: None,
        },
        ArtifactEntry {
            name: "map".to_string(),
            path: "map.jsonl".to_string(),
            description: "Complete file inventory".to_string(),
            bytes: map_bytes,
            hash: Some(ArtifactHash {
                algo: "blake3".to_string(),
                hash: map_hash,
            }),
        },
        ArtifactEntry {
            name: "intelligence".to_string(),
            path: "intelligence.json".to_string(),
            description: "Tree, hotspots, complexity, and derived metrics".to_string(),
            bytes: intelligence_bytes,
            hash: Some(ArtifactHash {
                algo: "blake3".to_string(),
                hash: intelligence_hash,
            }),
        },
        ArtifactEntry {
            name: "code".to_string(),
            path: "code.txt".to_string(),
            description: "Token-budgeted code bundle".to_string(),
            bytes: code_bytes,
            hash: Some(ArtifactHash {
                algo: "blake3".to_string(),
                hash: code_hash,
            }),
        },
    ];

    Ok(HandoffPayloads {
        map_bytes,
        intelligence_bytes,
        code_bytes,
        reads,
        artifacts,
    })
}

pub(super) fn write_work_order(
    out_dir: &Path,
    order: &HandoffWorkOrderInputs<'_>,
) -> Result<ArtifactEntry> {
    let linked_evidence = linked_evidence::summarize(order.links);
    write_text_artifact(
        out_dir,
        "work-order",
        "work-order.md",
        "Agent work order and consumption guide",
        &render_work_order(order, &linked_evidence),
    )
}

fn write_text_artifact(
    out_dir: &Path,
    name: &str,
    relative_path: &str,
    description: &str,
    content: &str,
) -> Result<ArtifactEntry> {
    let path = out_dir.join(relative_path);
    write_file(&path, content)
        .with_context(|| DestinationError(format!("Failed to write {}", path.display())))?;

    Ok(ArtifactEntry {
        name: name.to_string(),
        path: relative_path.to_string(),
        description: description.to_string(),
        bytes: content.len() as u64,
        hash: Some(ArtifactHash {
            algo: "blake3".to_string(),
            hash: {
                let hash = hash_bytes(content.as_bytes());
                boundary("hash", &path)?;
                hash
            },
        }),
    })
}

fn render_work_order(
    order: &HandoffWorkOrderInputs<'_>,
    linked_evidence: &LinkedEvidenceSummary,
) -> String {
    let mut out = String::new();
    push_work_order_header(&mut out);
    push_start_here_section(&mut out, order.links);
    push_bundle_summary_section(&mut out, order);
    push_changed_surfaces_section(&mut out, order.links, linked_evidence);
    push_linked_evidence_section(&mut out, order.links);
    linked_evidence::render(&mut out, order.links, linked_evidence);
    push_review_evidence_section(&mut out, order.links, linked_evidence);
    push_proof_expectations_section(&mut out, order.links, linked_evidence);
    push_missing_evidence_section(&mut out, order.links, linked_evidence);
    push_included_files_section(&mut out, order.selected);
    push_agent_stop_conditions_section(&mut out, order.links, linked_evidence);
    push_agent_guardrails_section(&mut out);
    out
}

fn push_work_order_header(out: &mut String) {
    out.push_str("# Agent Work Order\n\n");
    out.push_str("This handoff is a deterministic source/context bundle for coding-agent work.\n");
    out.push_str("Treat linked review and proof receipts as external evidence handles; this file does not verify them.\n\n");
}

fn push_start_here_section(out: &mut String, links: &HandoffLinkInputs<'_>) {
    out.push_str("## Start Here\n\n");
    let mut steps = vec![
        "Read `manifest.json` for the authoritative artifact index, token budget, included files, and exclusions.",
        "Read `code.txt` for the bounded source bundle.",
        "Use `map.jsonl` for full file inventory and path lookup.",
        "Use `intelligence.json` for repository shape, hotspots, complexity, and derived signals.",
    ];
    if links.review_packet_dir.is_some() || links.review_packet_check.is_some() {
        steps.push(
            "Use `review-links.json` for cockpit review packet and verifier receipt pointers.",
        );
    }
    if proof_links_present(links) {
        steps.push(
            "Use `proof-links.json` for proof-route, affected-proof, and proof-plan pointers.",
        );
    }
    if links.evidence_packet.is_some() {
        steps.push(
            "Use `evidence-packet-links.json` for the tokmd evidence packet manifest pointer.",
        );
    }
    for (index, step) in steps.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", index + 1, step));
    }
}

pub(super) fn omission_summary(reads: BundleReadStats) -> Option<String> {
    let bytes = reads.omitted_bytes;
    if bytes == 0 {
        return (reads.source_bytes > 0 && !reads.wrote_source).then(|| {
            "No source text remains in code.txt. Compression removed every source line. Rerun without --compress.".to_owned()
        });
    }
    let files = reads.omitted_files;
    let suffix = if files == 1 { "" } else { "s" };
    let mut summary =
        format!("Head/tail limits omitted {bytes} source bytes across {files} file{suffix}.");
    if !reads.wrote_source {
        summary.push_str(" No source text remains in code.txt. Read the files directly or rerun without --compress if enabled.");
    }
    summary.push_str(" For larger excerpts, check --budget and both per-file limits. The smaller of the --max-file-pct share and --max-file-tokens applies.");
    Some(summary)
}

fn push_bundle_summary_section(out: &mut String, order: &HandoffWorkOrderInputs<'_>) {
    out.push_str("\n## Bundle Summary\n\n");
    out.push_str(&format!("- Inputs: {}\n", order.inputs.join(", ")));
    out.push_str(&format!("- Budget tokens: {}\n", order.budget_tokens));
    out.push_str(&format!("- Used tokens: {}\n", order.used_tokens));
    out.push_str(&format!("- Utilization: {:.2}%\n", order.utilization_pct));
    out.push_str(&format!("- Strategy: `{}`\n", order.strategy));
    out.push_str(&format!("- Rank metric: `{}`\n", order.rank_by_effective));
    if let Some(reason) = order.fallback_reason {
        out.push_str(&format!(
            "- Requested rank metric: `{}` ({reason})\n",
            order.rank_by
        ));
    }
    out.push_str(&format!(
        "- Intelligence preset: `{}`\n",
        order.intelligence_preset
    ));
    out.push_str(&format!("- Bundled files: {}\n", order.selected.len()));
    out.push_str(&format!("- Total scanned files: {}\n", order.total_files));
    let mut full = 0;
    let mut excerpts = 0;
    for file in order.selected {
        match file.policy {
            InclusionPolicy::Full => full += 1,
            InclusionPolicy::HeadTail => excerpts += 1,
            InclusionPolicy::Summary | InclusionPolicy::Skip => {}
        }
    }
    if excerpts > 0 {
        out.push_str(&format!(
            "- Selection policies: {full} `full`, {excerpts} `head_tail`.\n"
        ));
    }
    let BundleReadStats {
        source_files,
        source_bytes,
        ..
    } = order.reads;
    let suffix = if source_files == 1 { "" } else { "s" };
    out.push_str(&format!(
        "- The renderer read {source_bytes} bytes from {source_files} file{suffix} before excerpting or compression.\n"
    ));
    out.push_str(&format!(
        "- `code.txt` contains {} bytes including headings and separators.\n",
        order.code_bytes
    ));
    out.push_str("- Byte counts in `map.jsonl` and `token_estimation.source_bytes` in `manifest.json` are estimates.\n");
    out.push_str("- `code_audit.overhead_bytes` and `overhead_pct` use the selected-file estimate. They can be zero even when headings are present.\n");
    if let Some(summary) = omission_summary(order.reads) {
        out.push_str(&format!("- {summary}\n"));
        out.push_str("- Check `code.txt` for omission markers and inspect the source checkout. Use `git diff <base> <head> -- <path>` to review the full change.\n");
    }
}

fn push_changed_surfaces_section(
    out: &mut String,
    links: &HandoffLinkInputs<'_>,
    summary: &LinkedEvidenceSummary,
) {
    out.push_str("\n## Changed Surfaces\n\n");
    if let Some(route) = &summary.proof_route {
        out.push_str(&format!(
            "- Proof route reports {} changed file(s), {} routed file(s), {} unmatched file(s), and {} skipped lane(s).\n",
            route.changed_file_count,
            route.routed_file_count,
            route.unmatched_file_count,
            route.skipped_lane_count
        ));
        if !route.surfaces.is_empty() {
            out.push_str("- Routed surfaces: ");
            out.push_str(&route.surfaces.join(", "));
            out.push('\n');
        }
        if !route.first_changed_files.is_empty() {
            out.push_str("- Routed files to inspect first:\n");
            for file in &route.first_changed_files {
                let packs = if file.proof_packs.is_empty() {
                    "unknown".to_string()
                } else {
                    file.proof_packs.join(", ")
                };
                out.push_str(&format!(
                    "  - `{}` -> `{}` ({})\n",
                    file.path, file.surface, packs
                ));
            }
            if route.routed_file_count > route.first_changed_files.len() {
                out.push_str(&format!(
                    "  - ... {} more routed file(s); open the proof route for the full list.\n",
                    route.routed_file_count - route.first_changed_files.len()
                ));
            }
        }
        if !route.first_unmatched_files.is_empty() {
            out.push_str("- Unmatched route files:\n");
            for path in &route.first_unmatched_files {
                out.push_str(&format!("  - `{path}`\n"));
            }
        }
    } else if links.proof_route.is_some() {
        out.push_str("- Proof route receipt is linked but not readable; regenerate or inspect `proof-links.json`.\n");
    }

    if let Some(affected) = &summary.affected {
        out.push_str(&format!(
            "- Affected proof reports {} changed file(s), {} matched scope(s), and {} unknown file(s).\n",
            affected.changed_files, affected.scopes, affected.unknown_files
        ));
        if !affected.scope_names.is_empty() {
            out.push_str("- Matched scopes: ");
            out.push_str(&affected.scope_names.join(", "));
            out.push('\n');
        }
        if !affected.changed_file_paths.is_empty() {
            out.push_str("- Changed files to inspect first:\n");
            for path in &affected.changed_file_paths {
                out.push_str(&format!("  - `{path}`\n"));
            }
            if affected.changed_files > affected.changed_file_paths.len() {
                out.push_str(&format!(
                    "  - ... {} more changed file(s); open the affected report for the full list.\n",
                    affected.changed_files - affected.changed_file_paths.len()
                ));
            }
        }
    } else if links.affected.is_some() {
        out.push_str("- Affected proof report is linked but not readable; regenerate or inspect `proof-links.json`.\n");
    } else {
        out.push_str("- No affected-proof report linked. Treat bundled files as context, not a complete change list.\n");
    }

    if let Some(packet) = &summary.evidence_packet {
        if !packet.paths.is_empty() {
            out.push_str("- Evidence packet scope:\n");
            for path in packet.paths.iter().take(5) {
                out.push_str(&format!("  - `{path}`\n"));
            }
            if packet.paths.len() > 5 {
                out.push_str(&format!(
                    "  - ... {} more path(s); open the evidence packet manifest for the full scope.\n",
                    packet.paths.len() - 5
                ));
            }
        }
    } else if links.evidence_packet.is_some() {
        out.push_str("- Evidence packet manifest is linked but not readable; regenerate or inspect `evidence-packet-links.json`.\n");
    }
}

fn push_linked_evidence_section(out: &mut String, links: &HandoffLinkInputs<'_>) {
    out.push_str("\n## Linked Evidence\n\n");
    push_linked_path_line(out, "Review packet directory", links.review_packet_dir);
    push_linked_path_line(
        out,
        "Review packet verifier receipt",
        links.review_packet_check,
    );
    push_linked_path_line(out, "Proof route receipt", links.proof_route);
    push_linked_path_line(out, "Affected proof report", links.affected);
    push_linked_path_line(out, "Proof plan report", links.proof_plan);
    push_linked_path_line(out, "Evidence packet manifest", links.evidence_packet);
}

fn push_linked_path_line(out: &mut String, label: &str, path: Option<&Path>) {
    match path {
        Some(path) => out.push_str(&format!("- {}: `{}`\n", label, path_string(path))),
        None => out.push_str(&format!("- {}: not linked\n", label)),
    }
}

fn push_review_evidence_section(
    out: &mut String,
    links: &HandoffLinkInputs<'_>,
    summary: &LinkedEvidenceSummary,
) {
    out.push_str("\n## Review Evidence\n\n");
    let review_packet_linked =
        links.review_packet_dir.is_some() || links.review_packet_check.is_some();
    let evidence_packet_linked = links.evidence_packet.is_some();
    if !review_packet_linked && !evidence_packet_linked {
        out.push_str("- Review packet: not linked.\n");
        out.push_str("- Open first: `work-order.md`, then `code.txt`.\n");
        return;
    }

    if let Some(check) = &summary.review_packet_check {
        match check.ok {
            Some(true) => out.push_str("- Review packet verifier: linked and ok.\n"),
            Some(false) => out.push_str("- Review packet verifier: linked and failing.\n"),
            None => out.push_str("- Review packet verifier: linked with unknown status.\n"),
        }
    } else if links.review_packet_check.is_some() {
        out.push_str("- Review packet verifier: linked but not readable.\n");
    } else {
        out.push_str("- Review packet verifier: not linked.\n");
    }

    if let Some(review_map) = &summary.review_map {
        out.push_str(&format!(
            "- Review map: linked with {} item(s).\n",
            review_map.item_count
        ));
        if !review_map.first_items.is_empty() {
            out.push_str("- Open first from review packet: `review-map.md`.\n");
        }
    } else if links.review_packet_dir.is_some() {
        out.push_str("- Review map: linked but not readable.\n");
    }

    if let Some(packet) = &summary.evidence_packet {
        out.push_str(&format!(
            "- Evidence packet: linked with status `{}`",
            packet.status_label()
        ));
        if let Some(preset) = &packet.preset {
            out.push_str(&format!(" and preset `{preset}`"));
        }
        out.push_str(".\n");
        if !packet.review_priority.is_empty() {
            out.push_str("- Open first from evidence packet review priority:\n");
            for item in &packet.review_priority {
                out.push_str(&format!(
                    "  - `{}`: {}/{} score {} - {}\n",
                    item.path, item.category, item.severity, item.score, item.reason
                ));
            }
        }
        if !packet.reproduce.is_empty() {
            out.push_str("- Reproduce evidence packet with:\n");
            for command in packet.reproduce.iter().take(3) {
                out.push_str(&format!("  - `{command}`\n"));
            }
            if packet.reproduce.len() > 3 {
                out.push_str(&format!(
                    "  - ... {} more command(s); open the evidence packet manifest for the full list.\n",
                    packet.reproduce.len() - 3
                ));
            }
        }
    } else if links.evidence_packet.is_some() {
        out.push_str("- Evidence packet: linked but not readable.\n");
    }

    let map = summary
        .review_map
        .as_ref()
        .is_some_and(|map| map.has_commands);
    let commands = summary
        .evidence_packet
        .as_ref()
        .is_some_and(|packet| !packet.reproduce.is_empty());
    let source = match (map, commands) {
        (true, true) => "review map or evidence packet manifest",
        (true, false) => "review map",
        (false, true) => "evidence packet manifest",
        (false, false) => return,
    };
    out.push_str(&format!(
        "- Reproduce review evidence with commands listed in the linked {source}.\n"
    ));
}

fn push_proof_expectations_section(
    out: &mut String,
    links: &HandoffLinkInputs<'_>,
    summary: &LinkedEvidenceSummary,
) {
    out.push_str("\n## Proof Expectations\n\n");
    if !proof_links_present(links) {
        out.push_str("- Proof route, affected proof, and proof plan: not linked.\n");
        out.push_str("- Do not claim scoped proof coverage from this handoff alone.\n");
        return;
    }

    if let Some(route) = &summary.proof_route {
        out.push_str(&format!(
            "- Proof route: {} routed file(s), {} unmatched file(s), {} skipped lane(s).\n",
            route.routed_file_count, route.unmatched_file_count, route.skipped_lane_count
        ));
        if route.skipped_blocking_lanes > 0 {
            out.push_str(&format!(
                "- Proof route skipped {} blocking lane(s) by policy; do not treat them as executed proof.\n",
                route.skipped_blocking_lanes
            ));
        }
    } else if links.proof_route.is_some() {
        out.push_str("- Proof route: linked but not readable.\n");
    }

    if let Some(affected) = &summary.affected {
        out.push_str(&format!(
            "- Affected proof: {} changed file(s), {} scope(s), {} unknown file(s).\n",
            affected.changed_files, affected.scopes, affected.unknown_files
        ));
    } else if links.affected.is_some() {
        out.push_str("- Affected proof: linked but not readable.\n");
    }

    if let Some(proof_plan) = &summary.proof_plan {
        out.push_str(&format!(
            "- Proof plan: {} command(s), {} required, {} advisory.\n",
            proof_plan.commands, proof_plan.required, proof_plan.advisory
        ));
        if !proof_plan.first_commands.is_empty() {
            out.push_str("- Run expected proof before claiming done:\n");
            for command in &proof_plan.first_commands {
                out.push_str(&format!("  - `{command}`\n"));
            }
            if proof_plan.commands > proof_plan.first_commands.len() {
                out.push_str(&format!(
                    "  - ... {} more command(s); open the proof plan for the full list.\n",
                    proof_plan.commands - proof_plan.first_commands.len()
                ));
            }
        }
    } else if links.proof_plan.is_some() {
        out.push_str("- Proof plan: linked but not readable.\n");
    }

    if links.proof_plan.is_some() {
        out.push_str(
            "- Treat proof plans as expectations until an executed proof receipt exists.\n",
        );
    }
    if links.proof_route.is_some() {
        out.push_str(
            "- Treat proof routes as selection and skip-policy receipts, not execution proof.\n",
        );
    }
}

fn push_missing_evidence_section(
    out: &mut String,
    links: &HandoffLinkInputs<'_>,
    summary: &LinkedEvidenceSummary,
) {
    out.push_str("\n## Missing / Stale / Degraded Evidence\n\n");
    let mut emitted = false;

    if let Some(review_map) = &summary.review_map {
        emitted |= push_issue_count(out, "Review evidence missing", review_map.missing);
        emitted |= push_issue_count(out, "Review evidence stale", review_map.stale);
        emitted |= push_issue_count(out, "Review evidence degraded", review_map.degraded);
        emitted |= push_issue_count(out, "Review evidence skipped", review_map.skipped);
        emitted |= push_issue_count(out, "Review evidence unavailable", review_map.unavailable);
    }

    if let Some(affected) = &summary.affected
        && affected.unknown_files > 0
    {
        out.push_str(&format!(
            "- Affected proof has {} unknown file(s); update proof routing before trusting scoped proof.\n",
            affected.unknown_files
        ));
        emitted = true;
    }

    if let Some(route) = &summary.proof_route {
        if route.unmatched_file_count > 0 {
            out.push_str(&format!(
                "- Proof route has {} unmatched file(s); update CI route ownership before trusting scoped proof.\n",
                route.unmatched_file_count
            ));
            emitted = true;
        }
        if route.skipped_lane_count > 0 {
            out.push_str(&format!(
                "- Proof route skipped {} lane(s) by policy; audit skipped reasons before claiming broader proof.\n",
                route.skipped_lane_count
            ));
            emitted = true;
        }
    }

    if let Some(packet) = &summary.evidence_packet {
        if !packet.valid_manifest {
            out.push_str("- The linked JSON is an invalid evidence packet. Check the manifest against the v1 schema before using it.\n");
            emitted = true;
        } else if packet.is_failed() {
            out.push_str("- Evidence packet status is failed; regenerate the packet before treating it as review evidence.\n");
            emitted = true;
        } else if packet.is_partial() {
            out.push_str("- Evidence packet status is partial; acknowledge limitations before using it as complete evidence.\n");
            emitted = true;
        }
        emitted |= packet.push_warnings(out);
        for error in &packet.errors {
            out.push_str(&format!("- Evidence packet error: {error}\n"));
            emitted = true;
        }
    } else if links.evidence_packet.is_some() {
        out.push_str(
            "- Evidence packet manifest is missing or unreadable. Check the linked file.\n",
        );
        emitted = true;
    }

    if !emitted {
        out.push_str("- No missing, stale, degraded, skipped, unavailable, or unknown-file evidence was reported by linked summaries.\n");
    }
}

fn push_issue_count(out: &mut String, label: &str, count: Option<u64>) -> bool {
    let Some(count) = count else {
        return false;
    };
    if count == 0 {
        return false;
    }
    out.push_str(&format!("- {label}: {count}\n"));
    true
}

fn push_included_files_section(out: &mut String, selected: &[ContextFileRow]) {
    out.push_str("\n## Included Files\n\n");
    if selected.is_empty() {
        out.push_str("- No files were bundled.\n");
        return;
    }
    for file in selected.iter().take(20) {
        let effective_tokens = file.effective_tokens.unwrap_or(file.tokens);
        out.push_str(&format!(
            "- `{}`: {}, policy `{}`, {} effective tokens",
            file.path,
            file.lang,
            policy_label(file.policy),
            effective_tokens
        ));
        if !file.rank_reason.is_empty() {
            out.push_str(&format!(", reason: {}", file.rank_reason));
        }
        out.push('\n');
    }
    if selected.len() > 20 {
        out.push_str(&format!(
            "- ... {} more bundled file(s); see `manifest.json` for the full list.\n",
            selected.len() - 20
        ));
    }
}

fn push_agent_stop_conditions_section(
    out: &mut String,
    links: &HandoffLinkInputs<'_>,
    summary: &LinkedEvidenceSummary,
) {
    out.push_str("\n## Agent Stop Conditions\n\n");
    out.push_str("- Stop after the requested repair or review slice is complete; do not broaden the lane by default.\n");
    if links.review_packet_check.is_some() {
        out.push_str(
            "- Stop if the linked review-packet verifier is missing, unreadable, or failing.\n",
        );
    }
    if let Some(affected) = &summary.affected
        && affected.unknown_files > 0
    {
        out.push_str("- Stop before claiming proof if affected routing still has unknown files.\n");
    }
    if let Some(route) = &summary.proof_route {
        if route.unmatched_file_count > 0 {
            out.push_str(
                "- Stop before claiming routed proof if proof-route receipt has unmatched files.\n",
            );
        }
        if route.skipped_blocking_lanes > 0 {
            out.push_str("- Stop before claiming full blocking proof until skipped blocking route lanes are run, label-requested, or explicitly deferred.\n");
        }
    }
    if links.proof_plan.is_some() {
        out.push_str("- Stop before claiming done until required proof commands are run or explicitly deferred.\n");
    }
    if let Some(packet) = &summary.evidence_packet {
        if !packet.valid_manifest {
            out.push_str("- Stop before claiming review evidence is usable until the linked evidence packet manifest is valid.\n");
        } else if packet.is_failed() || !packet.errors.is_empty() {
            out.push_str("- Stop before claiming review evidence is usable until the linked evidence packet errors are resolved.\n");
        } else if packet.is_partial() || !packet.warnings.is_empty() {
            out.push_str("- Stop before claiming complete review evidence until linked evidence packet warnings are acknowledged or resolved.\n");
        }
    } else if links.evidence_packet.is_some() {
        out.push_str("- Stop before claiming review evidence is usable if the linked evidence packet manifest is unreadable.\n");
    }
    out.push_str("- Stop before promoting advisory proof, enabling Codecov defaults, adding AST defaults, or treating cockpit/handoff output as a merge verdict.\n");
}

fn push_agent_guardrails_section(out: &mut String) {
    out.push_str("\n## Agent Guardrails\n\n");
    out.push_str("- Treat missing, stale, degraded, skipped, or unavailable evidence as work to resolve, not as passing proof.\n");
    out.push_str("- Check the source revision and reproduce the result before claiming a repair is proven.\n");
    out.push_str(
        "- Keep generated receipts with the work when they explain review or proof state.\n",
    );
    out.push_str("- Do not promote advisory proof, enable default Codecov upload, or turn this handoff into a merge verdict.\n");
}

fn policy_label(policy: InclusionPolicy) -> &'static str {
    match policy {
        InclusionPolicy::Full => "full",
        InclusionPolicy::HeadTail => "head_tail",
        InclusionPolicy::Summary => "summary",
        InclusionPolicy::Skip => "skip",
    }
}

fn write_map_jsonl(path: &Path, export: &ExportData) -> Result<(u64, String)> {
    let mut writer = PayloadWriter::create(path)
        .with_context(|| DestinationError(format!("Failed to create {}", path.display())))?;

    for row in export.rows.iter().filter(|r| r.kind == FileKind::Parent) {
        let json = serde_json::to_string(row)?;
        writeln!(writer, "{}", json)?;
    }

    Ok(writer.finish()?)
}

fn write_code_bundle(
    path: &Path,
    selected: &[ContextFileRow],
    compress: bool,
    sources: &SourcePaths<'_>,
) -> Result<(u64, String, BundleReadStats)> {
    let mut writer = PayloadWriter::create(path)
        .with_context(|| DestinationError(format!("Failed to create {}", path.display())))?;
    let reads =
        crate::context_pack::write_handoff_bundle_output(&mut writer, selected, compress, sources)?;
    let (bytes, digest) = writer.finish()?;
    Ok((bytes, digest, reads))
}

fn hash_bytes(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokmd_types::{ChildIncludeMode, FileRow};

    fn evidence_manifest(status: &str, warnings: &[String], errors: &[&str]) -> serde_json::Value {
        serde_json::json!({
            "schema": tokmd_types::EVIDENCE_PACKET_SCHEMA,
            "tokmd_version": "1.15.0",
            "preset": "bun-ub",
            "base": "main",
            "head": "HEAD",
            "paths": ["src"],
            "status": status,
            "artifacts": {
                "analyze_md": "analyze.md",
                "analyze_json": "analyze.json",
                "context_md": "context.md"
            },
            "warnings": warnings,
            "errors": errors,
            "non_claims": [],
            "reproduce": [],
        })
    }

    fn render_packet_advice(status: &str, warnings: &[String], errors: &[&str]) -> Result<String> {
        let packet = evidence_manifest(status, warnings, errors);
        let out = render_linked_advice(Some(&serde_json::to_vec(&packet)?))?;
        assert!(!out.contains("invalid evidence packet"));
        Ok(out)
    }

    fn render_linked_advice(bytes: Option<&[u8]>) -> Result<String> {
        render_advice_with_map(bytes, None)
    }

    fn render_advice_with_map(bytes: Option<&[u8]>, map: Option<&[u8]>) -> Result<String> {
        let dir = tempfile::tempdir()?;
        if let Some(data) = map {
            fs::write(dir.path().join("review-map.json"), data)?;
        }
        let manifest = dir.path().join("manifest.json");
        if let Some(bytes) = bytes {
            fs::write(&manifest, bytes)?;
        }
        let links = HandoffLinkInputs {
            review_packet_dir: map.map(|_| dir.path()),
            review_packet_check: None,
            affected: None,
            proof_plan: None,
            proof_route: None,
            evidence_packet: Some(&manifest),
        };
        let linked = linked_evidence::summarize(&links);
        let mut out = String::new();
        push_review_evidence_section(&mut out, &links, &linked);
        push_missing_evidence_section(&mut out, &links, &linked);
        push_agent_stop_conditions_section(&mut out, &links, &linked);
        push_agent_guardrails_section(&mut out);
        Ok(out)
    }

    #[test]
    fn handoff_refers_to_review_map_commands_only_when_present() -> Result<()> {
        let bad_packet = Some(b"{}".as_slice());
        for map in [
            None,
            Some(b"{".as_slice()),
            Some(br#"{"items":[]}"#.as_slice()),
            Some(br#"{"items":[{"path":"a.rs","reproduce":[" ",null]}]}"#.as_slice()),
        ] {
            let out = render_advice_with_map(bad_packet, map)?;
            assert!(out.contains("## Agent Guardrails"));
            assert!(!out.contains("Run reproduction commands from the linked review map"));
            assert!(!out.contains("Reproduce review evidence"));
            assert!(out.contains("invalid evidence packet"));
        }

        let map = br#"{"items":[{"path":"a.rs","reproduce":["tokmd cockpit"]}]}"#;
        let out = render_advice_with_map(bad_packet, Some(map))?;
        assert!(
            out.contains(
                "Reproduce review evidence with commands listed in the linked review map."
            )
        );
        assert!(!out.contains("review map or evidence packet manifest"));
        assert!(out.contains("Stop before claiming review evidence is usable"));

        let mut packet = evidence_manifest("complete", &[], &[]);
        *packet
            .get_mut("reproduce")
            .context("fixture is missing reproduce")? = serde_json::json!([" "]);
        let blank = render_linked_advice(Some(&serde_json::to_vec(&packet)?))?;
        assert!(!blank.contains("Reproduce review evidence"));
        assert!(!blank.contains("Reproduce evidence packet with"));
        *packet
            .get_mut("reproduce")
            .context("fixture is missing reproduce")? = serde_json::json!(["tokmd analyze"]);
        let good = serde_json::to_vec(&packet)?;
        let both = render_advice_with_map(Some(&good), Some(map))?;
        assert!(both.contains("review map or evidence packet manifest"));
        let packet_only = render_advice_with_map(Some(&good), Some(br#"{"items":[]}"#))?;
        assert!(packet_only.contains(
            "Reproduce review evidence with commands listed in the linked evidence packet manifest."
        ));
        Ok(())
    }

    #[test]
    fn handoff_does_not_clear_missing_or_unreadable_packet_links() -> Result<()> {
        for bytes in [None, Some(b"{".as_slice())] {
            let out = render_linked_advice(bytes)?;
            assert!(!out.contains("No missing, stale"));
            assert!(out.contains("Evidence packet manifest is missing or unreadable"));
            assert!(!out.contains("Reproduce review evidence"));
            assert!(out.contains("Stop before claiming review evidence is usable"));
        }
        Ok(())
    }

    #[test]
    fn handoff_distinguishes_a_clean_packet_from_another_receipt() -> Result<()> {
        let clean = render_packet_advice("complete", &[], &[])?;
        assert!(clean.contains("No missing, stale"));
        assert!(!clean.contains("Stop before claiming review evidence is usable"));
        let mut wrong_kind = evidence_manifest("complete", &[], &[]);
        *wrong_kind
            .get_mut("schema")
            .context("fixture is missing schema")? = "tokmd.doc_artifacts_check.v1".into();
        for other in [
            wrong_kind,
            serde_json::json!({}),
            serde_json::json!({"schema":"tokmd.doc_artifacts_check.v1", "ok": true}),
            evidence_manifest("unknown", &[], &[]),
        ] {
            let out = render_linked_advice(Some(&serde_json::to_vec(&other)?))?;
            assert!(out.contains("invalid evidence packet"));
            assert!(!out.contains("No missing, stale"));
            assert!(out.contains("Stop before claiming review evidence is usable"));
        }
        Ok(())
    }

    #[test]
    fn handoff_preserves_diagnostics_in_a_malformed_packet() -> Result<()> {
        let warnings = (1..=6).map(unsupported_warning).collect::<Vec<_>>();
        let mut packet = evidence_manifest("complete", &warnings, &[]);
        *packet
            .get_mut("errors")
            .context("fixture is missing errors")? = serde_json::json!([false, "read failed"]);
        *packet
            .get_mut("reproduce")
            .context("fixture is missing reproduce")? = serde_json::json!(["unverified command"]);
        let out = render_linked_advice(Some(&serde_json::to_vec(&packet)?))?;
        assert!(out.contains("invalid evidence packet"));
        assert!(out.contains("Evidence packet error: read failed"));
        assert!(out.contains(&unsupported_warning(6)));
        assert!(!out.contains("unverified command"));
        assert!(!out.contains("Reproduce review evidence"));
        assert!(out.contains("Stop before claiming review evidence is usable"));
        Ok(())
    }

    fn unsupported_warning(n: usize) -> String {
        format!(
            "syntax_json warning: src/file-{n}.txt: unsupported_language: no locked Tree-sitter parser for file extension"
        )
    }

    #[test]
    fn handoff_limits_repeated_parser_warnings_and_links_the_full_list() -> Result<()> {
        let mut warnings = (1..=939).map(unsupported_warning).collect::<Vec<_>>();
        warnings.insert(1, "syntax_json status is partial".into());
        warnings.push("complexity scan bounded".into());
        let out = render_packet_advice("partial", &warnings, &[])?;
        assert_eq!(out.matches("- Evidence packet warning: ").count(), 7);
        for n in 1..=5 {
            assert!(out.contains(&unsupported_warning(n)));
        }
        assert!(!out.contains(&unsupported_warning(6)));
        assert!(!out.contains(&unsupported_warning(939)));
        assert!(out.contains("934 more unsupported-language warnings"));
        assert!(out.contains("evidence-packet-links.json"));
        assert!(out.contains("syntax_json status is partial"));
        assert!(out.contains("complexity scan bounded"));
        assert!(out.contains("Evidence packet status is partial"));
        assert!(out.contains("Stop before claiming complete review evidence"));
        Ok(())
    }

    #[test]
    fn handoff_preserves_small_warning_lists_in_order() -> Result<()> {
        let warnings = (1..=5).map(unsupported_warning).collect::<Vec<_>>();
        let out = render_packet_advice("complete", &warnings, &[])?;
        let displayed: Vec<_> = out
            .lines()
            .filter_map(|line| line.strip_prefix("- Evidence packet warning: "))
            .collect();
        assert_eq!(displayed, warnings);
        assert!(!out.contains("evidence-packet-links.json"));
        assert!(out.contains("Stop before claiming complete review evidence"));
        Ok(())
    }

    #[test]
    fn handoff_keeps_other_reasons_malformed_warnings_and_all_errors() -> Result<()> {
        let mut warnings = (1..=6).map(unsupported_warning).collect::<Vec<_>>();
        let distinct = [
            "syntax_json warning: src/x.cc: unsupported_language: different reason",
            "syntax_json warning: y.rs: parse_degraded: Tree-sitter parsed with syntax errors",
            "syntax_json warning: : unsupported_language: no locked Tree-sitter parser for file extension",
            "syntax_json warning: 90: notes.md: unsupported_language: no locked Tree-sitter parser for file extension",
            "syntax_json warning: 91\tname.md: unsupported_language: no locked Tree-sitter parser for file extension",
            "syntax_json warning: z: other: unsupported_language: no locked Tree-sitter parser for file extension",
            "other warning: x: unsupported_language: no locked Tree-sitter parser for file extension",
        ];
        warnings.extend(distinct.map(String::from));
        let error = unsupported_warning(99);
        let out = render_packet_advice("failed", &warnings, &[&error, "missing manifest"])?;
        for warning in distinct {
            assert!(out.contains(&format!("- Evidence packet warning: {warning}\n")));
        }
        assert!(out.contains(
            "1 more unsupported-language warning omitted here (showing 5 of 6 standard messages)."
        ));
        assert!(out.contains(&format!("- Evidence packet error: {error}\n")));
        assert!(out.contains("- Evidence packet error: missing manifest"));
        assert!(out.contains("Evidence packet status is failed"));
        assert!(out.contains("Stop before claiming review evidence is usable"));
        Ok(())
    }

    fn render_required_fixture(
        dir: &Path,
        selected: &[ContextFileRow],
        compress: bool,
    ) -> Result<Vec<u8>> {
        let path = dir.join("code.txt");
        if path.exists() {
            fs::remove_file(&path)?;
        }
        let (bytes, digest, _) =
            write_code_bundle(&path, selected, compress, &SourcePaths::Direct)?;
        let output = fs::read(&path)?;
        assert_eq!(digest, hash_bytes(&output));
        anyhow::ensure!(
            bytes == output.len() as u64,
            "handoff byte count disagrees with payload"
        );
        Ok(output)
    }

    #[test]
    fn context_pack_handoff_required_read_matrix() -> Result<()> {
        crate::context_pack::required_reads::required_read_matrix(render_required_fixture)
    }

    #[cfg(unix)]
    #[test]
    fn context_pack_handoff_dangling_selected_symlink() -> Result<()> {
        crate::context_pack::required_reads::dangling_symlink_matrix(render_required_fixture)
    }

    #[test]
    fn context_pack_handoff_missing_policy_exclusions() -> Result<()> {
        crate::context_pack::required_reads::policy_exclusions(render_required_fixture)
    }

    #[test]
    fn context_pack_handoff_map_jsonl_writes_parent_rows_only() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("map.jsonl");
        let export = ExportData {
            rows: vec![
                FileRow {
                    path: "src/lib.rs".to_string(),
                    module: "src".to_string(),
                    lang: "Rust".to_string(),
                    kind: FileKind::Parent,
                    code: 1,
                    comments: 0,
                    blanks: 0,
                    lines: 1,
                    bytes: 10,
                    tokens: 3,
                },
                FileRow {
                    path: "src/lib.rs:Markdown".to_string(),
                    module: "src".to_string(),
                    lang: "Markdown".to_string(),
                    kind: FileKind::Child,
                    code: 99,
                    comments: 0,
                    blanks: 0,
                    lines: 99,
                    bytes: 99,
                    tokens: 99,
                },
            ],
            module_roots: vec![],
            module_depth: 2,
            children: ChildIncludeMode::ParentsOnly,
        };

        let (bytes, digest) = write_map_jsonl(&path, &export)?;
        let contents = fs::read_to_string(path)?;

        assert_eq!(bytes, contents.len() as u64);
        assert_eq!(digest, hash_bytes(contents.as_bytes()));
        assert_eq!(contents.lines().count(), 1);
        assert!(contents.contains("src/lib.rs"));
        assert!(!contents.contains("Markdown"));
        Ok(())
    }

    #[test]
    fn handoff_warns_only_if_nonempty_reads_left_no_source() {
        let mut reads = BundleReadStats::default();
        assert!(omission_summary(reads).is_none());
        reads.source_files = 1;
        reads.source_bytes = 3;
        assert!(omission_summary(reads).is_some_and(|message| {
            message.contains("--compress") && !message.contains("limits omitted")
        }));
        reads.wrote_source = true;
        assert!(omission_summary(reads).is_none());
    }

    #[test]
    fn context_pack_handoff_hash_file_matches_hash_bytes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("artifact.txt");
        fs::write(&path, b"receipt-grade")?;

        let (_, from_file) = crate::bundle_generation::hash_file(&path)?;
        let from_bytes = hash_bytes(b"receipt-grade");

        assert_eq!(from_file, from_bytes);
        Ok(())
    }
}
