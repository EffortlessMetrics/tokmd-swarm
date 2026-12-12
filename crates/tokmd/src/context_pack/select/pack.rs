//! Ranking and packing strategies for context file selection.

use std::collections::{BTreeMap, HashSet};

use crate::cli::ValueMetric;
use tokmd_core::context_git::GitScores;
use tokmd_types::{ContextFileRow, FileKind, FileRow, InclusionPolicy};

/// Get the value of a file row based on the selected metric.
pub(super) fn get_value(
    row: &FileRow,
    metric: ValueMetric,
    git_scores: Option<&GitScores>,
) -> usize {
    match metric {
        ValueMetric::Code => row.code,
        ValueMetric::Tokens => row.tokens,
        ValueMetric::Hotspot => git_scores
            .and_then(|gs| gs.hotspots.get(&row.path).copied())
            .unwrap_or(row.code),
        ValueMetric::Churn => {
            // Use commit count as churn proxy, scaled by code lines for tie-breaking.
            git_scores
                .and_then(|gs| gs.commit_counts.get(&row.path).copied())
                .map(|commits| commits * 1000 + row.code)
                .unwrap_or(row.code)
        }
    }
}

/// Pack files using greedy strategy: select by value until budget exhausted.
pub fn pack_greedy<'a>(
    rows: impl IntoIterator<Item = &'a FileRow>,
    budget: usize,
    metric: ValueMetric,
    git_scores: Option<&GitScores>,
    charge: impl Fn(&FileRow) -> usize,
) -> Vec<ContextFileRow> {
    // Filter to parent files only and sort by value descending.
    let mut candidates: Vec<_> = rows
        .into_iter()
        .filter(|r| r.kind == FileKind::Parent)
        .collect();

    candidates.sort_by(|a, b| {
        let va = get_value(a, metric, git_scores);
        let vb = get_value(b, metric, git_scores);
        vb.cmp(&va).then_with(|| a.path.cmp(&b.path))
    });

    let mut selected = Vec::new();
    let mut used_tokens = 0;

    for row in candidates {
        let cost = charge(row);
        if cost <= budget - used_tokens {
            used_tokens += cost;
            selected.push(to_context_row(row, metric, git_scores));
        }
    }

    selected
}

/// Pack files using spread strategy: round-robin across groups, then greedy fill.
pub fn pack_spread<'a>(
    rows: impl IntoIterator<Item = &'a FileRow>,
    budget: usize,
    metric: ValueMetric,
    git_scores: Option<&GitScores>,
    charge: impl Fn(&FileRow) -> usize,
) -> Vec<ContextFileRow> {
    // Filter to parent files only.
    let parents: Vec<_> = rows
        .into_iter()
        .filter(|r| r.kind == FileKind::Parent)
        .collect();

    // BTreeMap preserves module order. Each cursor advances once per
    // round, even when that module's candidate does not fit.
    let mut groups: BTreeMap<&str, Vec<&FileRow>> = BTreeMap::new();
    for &row in &parents {
        groups.entry(&row.module).or_default().push(row);
    }
    let mut modules: Vec<_> = groups
        .into_values()
        .map(|mut group| {
            group.sort_by(|a, b| {
                let va = get_value(a, metric, git_scores);
                let vb = get_value(b, metric, git_scores);
                vb.cmp(&va).then_with(|| a.path.cmp(&b.path))
            });
            group.into_iter()
        })
        .collect();

    let mut selected = Vec::new();
    let mut used_tokens = 0;
    let spread_budget = (budget as f64 * 0.7) as usize;

    let mut made_progress = true;
    while made_progress && used_tokens < spread_budget {
        made_progress = false;
        // Retain module order without revisiting exhausted groups. Each
        // cursor visit consumes one row, even for highly uneven modules.
        modules.retain_mut(|group| {
            let Some(row) = group.next() else {
                return false;
            };

            let cost = charge(row);
            if cost <= spread_budget - used_tokens {
                used_tokens += cost;
                selected.push(to_context_row(row, metric, git_scores));
                made_progress = true;
            }
            !group.as_slice().is_empty()
        });
    }

    // Keep the parent order for stable ties. Index the spread picks by
    // path only, then reuse the parent buffer for the greedy fill.
    let mut remaining = parents;
    {
        let picked: HashSet<_> = selected.iter().map(|row| row.path.as_str()).collect();
        remaining.retain(|row| !picked.contains(row.path.as_str()));
    }

    remaining.sort_by(|a, b| {
        let va = get_value(a, metric, git_scores);
        let vb = get_value(b, metric, git_scores);
        vb.cmp(&va).then_with(|| a.path.cmp(&b.path))
    });

    for row in remaining {
        let cost = charge(row);
        if cost <= budget - used_tokens {
            used_tokens += cost;
            selected.push(to_context_row(row, metric, git_scores));
        }
    }

    selected
}

pub(super) fn to_context_row(
    row: &FileRow,
    metric: ValueMetric,
    git_scores: Option<&GitScores>,
) -> ContextFileRow {
    to_context_row_with_reason(row, metric, git_scores, "")
}

pub(super) fn to_context_row_with_reason(
    row: &FileRow,
    metric: ValueMetric,
    git_scores: Option<&GitScores>,
    reason: &str,
) -> ContextFileRow {
    ContextFileRow {
        path: row.path.clone(),
        module: row.module.clone(),
        lang: row.lang.clone(),
        tokens: row.tokens,
        code: row.code,
        lines: row.lines,
        bytes: row.bytes,
        value: get_value(row, metric, git_scores),
        rank_reason: reason.to_string(),
        policy: InclusionPolicy::Full,
        effective_tokens: None,
        policy_reason: None,
        classifications: Vec::new(),
    }
}
