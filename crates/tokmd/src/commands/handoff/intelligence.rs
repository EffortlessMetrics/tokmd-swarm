//! Handoff intelligence artifact construction.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use tokmd_core::context_git::GitScores;

use tokmd_types::{
    CapabilityState, CapabilityStatus, ExportData, FileKind, FileRow, HandoffDerived,
    HandoffHotspot, HandoffIntelligence,
};

use crate::cli;

use super::capabilities::{capability_reason, capability_state};
use super::{DEFAULT_TREE_DEPTH, round_f64};

mod complexity;

use complexity::build_simple_complexity;

/// Build intelligence data for the handoff.
pub(super) fn build_intelligence(
    export: &ExportData,
    args: &cli::HandoffArgs,
    capabilities: &[CapabilityStatus],
    git_scores: Option<&GitScores>,
    sources: &crate::context_pack::SourcePaths<'_>,
) -> HandoffIntelligence {
    let mut warnings = Vec::new();

    // Build tree (always included)
    let tree = Some(tokmd_format::render_handoff_tree(
        export,
        DEFAULT_TREE_DEPTH,
    ));
    let tree_depth = tree.as_ref().map(|_| DEFAULT_TREE_DEPTH);

    let hotspots = match args.preset {
        cli::HandoffPreset::Risk | cli::HandoffPreset::Deep => {
            match git_scores.filter(|scores| !scores.hotspots.is_empty()) {
                Some(scores) => Some(top_hotspots(&export.rows, scores)),
                None => {
                    warnings.extend(missing_hotspot_warning(capabilities));
                    None
                }
            }
        }
        _ => None,
    };

    let include_metrics = matches!(
        args.preset,
        cli::HandoffPreset::Standard | cli::HandoffPreset::Risk | cli::HandoffPreset::Deep
    );
    let complexity = include_metrics.then(|| build_simple_complexity(export, sources));
    let derived = include_metrics.then(|| build_simple_derived(export));

    HandoffIntelligence {
        tree,
        tree_depth,
        hotspots,
        complexity,
        derived,
        warnings,
    }
}

// Keep the weakest candidate at the top, breaking equal scores by path.
// Only the winners need owned labels or a lookup in the inventory.
fn top_hotspots(rows: &[FileRow], scores: &GitScores) -> Vec<HandoffHotspot> {
    const LIMIT: usize = 20;
    let mut best = BinaryHeap::with_capacity(LIMIT);
    for (path, &score) in &scores.hotspots {
        let rank = (Reverse(score), path.as_str());
        if best.len() < LIMIT {
            best.push(rank);
        } else if let Some(mut weakest) = best.peek_mut()
            && rank < *weakest
        {
            *weakest = rank;
        }
    }

    // Match the first parent row even when an embedded language or a second
    // report has the same label. Missing inventory data retains the zero default.
    let mut lines: BTreeMap<_, Option<usize>> =
        best.iter().map(|&(_, path)| (path, None)).collect();
    for row in rows.iter().filter(|row| row.kind == FileKind::Parent) {
        if let Some(count) = lines.get_mut(row.path.as_str()) {
            count.get_or_insert(row.lines);
        }
    }

    best.into_sorted_vec()
        .into_iter()
        .map(|(Reverse(score), path)| HandoffHotspot {
            path: path.to_owned(),
            commits: scores.commit_counts.get(path).copied().unwrap_or(0),
            lines: lines.get(path).copied().flatten().unwrap_or(0),
            score,
        })
        .collect()
}

fn missing_hotspot_warning(capabilities: &[CapabilityStatus]) -> Option<String> {
    let state = match capability_state(capabilities, "git_history")? {
        CapabilityState::Available => {
            return Some("hotspots unavailable: no git history found".to_owned());
        }
        CapabilityState::Skipped => "skipped",
        CapabilityState::Unavailable => "unavailable",
    };
    let mut warning = format!("hotspots unavailable: git history {state}");
    if let Some(reason) = capability_reason(capabilities, "git_history") {
        warning.push_str(" (");
        warning.push_str(&reason);
        warning.push(')');
    }
    Some(warning)
}

/// Build simple derived metrics from export data.
fn build_simple_derived(export: &ExportData) -> HandoffDerived {
    let parents: Vec<&FileRow> = export
        .rows
        .iter()
        .filter(|r| r.kind == FileKind::Parent)
        .collect();

    let total_files = parents.len();
    let total_code: usize = parents.iter().map(|r| r.code).sum();
    let total_lines: usize = parents.iter().map(|r| r.lines).sum();
    let total_tokens: usize = parents.iter().map(|r| r.tokens).sum();

    // Count languages
    let mut lang_counts: BTreeMap<String, usize> = BTreeMap::new();
    for row in &parents {
        *lang_counts.entry(row.lang.clone()).or_insert(0) += row.code;
    }
    let lang_count = lang_counts.len();

    // Find dominant language
    let (dominant_lang, dominant_code) = lang_counts
        .iter()
        .max_by_key(|(_, code)| *code)
        .map(|(lang, code)| (lang.clone(), *code))
        .unwrap_or_else(|| ("Unknown".to_string(), 0));

    let dominant_pct = if total_code > 0 {
        (dominant_code as f64 / total_code as f64) * 100.0
    } else {
        0.0
    };

    HandoffDerived {
        total_files,
        total_code,
        total_lines,
        total_tokens,
        lang_count,
        dominant_lang,
        dominant_pct: round_f64(dominant_pct, 2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotspots_keep_exact_top_twenty_and_first_parent_metadata() {
        let mut scores = GitScores {
            hotspots: (0..32).map(|i| (format!("{i:02}.rs"), 3)).collect(),
            commit_counts: BTreeMap::from([("31.rs".to_owned(), 7)]),
        };
        scores.hotspots.insert("31.rs".to_owned(), usize::MAX);
        let row = |kind, lines| FileRow {
            path: "31.rs".to_owned(),
            module: String::new(),
            lang: "Rust".to_owned(),
            kind,
            code: lines,
            comments: 0,
            blanks: 0,
            lines,
            bytes: 0,
            tokens: 0,
        };
        let rows = [
            row(FileKind::Child, 99),
            row(FileKind::Parent, 42),
            row(FileKind::Parent, 74),
        ];
        let results = top_hotspots(&rows, &scores);
        let expected = std::iter::once("31.rs".to_owned())
            .chain((0..19).map(|i| format!("{i:02}.rs")))
            .collect::<Vec<_>>();
        assert_eq!(
            results.iter().map(|h| &h.path).collect::<Vec<_>>(),
            expected.iter().collect::<Vec<_>>()
        );
        assert_eq!(
            results.first().map(|h| (h.score, h.lines, h.commits)),
            Some((usize::MAX, 42, 7))
        );
        assert!(
            results
                .iter()
                .skip(1)
                .all(|h| (h.score, h.lines, h.commits) == (3, 0, 0))
        );
    }

    #[test]
    fn test_build_simple_derived_empty() {
        let export = ExportData {
            rows: vec![],
            module_roots: vec![],
            module_depth: 2,
            children: tokmd_types::ChildIncludeMode::ParentsOnly,
        };
        let derived = build_simple_derived(&export);
        assert_eq!(derived.total_files, 0);
        assert_eq!(derived.total_code, 0);
        assert_eq!(derived.lang_count, 0);
    }
}
