use anyhow::Result;

use tokmd_analysis_types::{EffortDeltaReport, GitReport};

use crate::analysis::Inventory;
#[cfg(feature = "git")]
use tokmd_analysis_types::EffortDeltaClassification;

#[cfg(feature = "git")]
use anyhow::Context;
#[cfg(feature = "git")]
use std::collections::BTreeSet;
#[cfg(feature = "git")]
use tokmd_git::GitRangeMode;
#[cfg(feature = "git")]
use tokmd_types::FileKind;

#[cfg(feature = "git")]
use super::cocomo81::cocomo81_baseline;

#[cfg(feature = "git")]
fn changed_kloc(files_changed: usize, changed_lines: usize, blast: f64) -> f64 {
    let kloc = if changed_lines > 0 {
        changed_lines as f64 / 1000.0
    } else {
        files_changed as f64 * 0.02
    };
    (kloc * (1.0 + blast / 100.0)).max(0.001)
}

pub(crate) fn build_delta(
    inventory: &Inventory<'_>,
    git: Option<&GitReport>,
    base_ref: &str,
    head_ref: &str,
) -> Result<EffortDeltaReport> {
    let base = base_ref.trim().to_string();
    let head = head_ref.trim().to_string();
    if base.is_empty() || head.is_empty() {
        anyhow::bail!("both base_ref and head_ref are required");
    }

    #[cfg(not(feature = "git"))]
    {
        let _ = (inventory, git);
        anyhow::bail!("delta estimation requires the tokmd-git feature");
    }

    #[cfg(feature = "git")]
    {
        let repo = inventory.repository()?;
        let repo_root = &repo.root;
        if !tokmd_git::rev_exists(repo_root, &base) {
            anyhow::bail!("effort delta skipped: could not resolve ref '{}'", base);
        }
        if !tokmd_git::rev_exists(repo_root, &head) {
            anyhow::bail!("effort delta skipped: could not resolve ref '{}'", head);
        }

        let changed = tokmd_git::get_added_lines(repo_root, &base, &head, GitRangeMode::TwoDot)
            .context("failed to compute changed files")?;

        let files_changed = changed.len();
        let changed_lines = changed.values().map(BTreeSet::len).sum();

        let all_modules: BTreeSet<_> = inventory
            .export
            .rows
            .iter()
            .filter(|row| row.kind == FileKind::Parent)
            .map(|row| row.module.as_str())
            .collect();
        let hotspots: BTreeSet<_> = git
            .into_iter()
            .flat_map(|report| &report.hotspots)
            .map(|row| row.path.as_str())
            .collect();
        let mut changed_modules = BTreeSet::new();
        let mut changed_langs = BTreeSet::new();
        let mut hotspot_files_touched = 0;

        // The diff covers the entire range. Only its intersection with this
        // inventory contributes module, language, coupling and hotspot joins.
        // An unrepresentable name cannot match a UTF-8 inventory row. Keep
        // it in the range totals above, without a lossy alias or a failed join.
        for key in changed.keys().filter_map(|path| path.to_str()) {
            if let Some((row, label)) = repo.changed_row(key) {
                changed_modules.insert(row.module.as_str());
                changed_langs.insert(row.lang.as_str());
                hotspot_files_touched += usize::from(hotspots.contains(label));
            }
        }

        let modules_ratio = if all_modules.is_empty() {
            0.0
        } else {
            (changed_modules.len() as f64) / (all_modules.len() as f64)
        };
        let coupled_neighbors_touched = git
            .into_iter()
            .flat_map(|report| &report.coupling)
            .filter(|c| {
                changed_modules.contains(c.left.as_str())
                    || changed_modules.contains(c.right.as_str())
            })
            .count();

        // Simple deterministic blast score:
        // 15*core + 3*modules + 1*log1p(files) + 2*hotspot + 2*coupled-neighbors
        let log_files = (files_changed as f64).ln_1p();
        let core_boundary_crossed = if files_changed > 0 { 1.0 } else { 0.0 };
        let blast_radius = (15.0 * core_boundary_crossed)
            + (3.0 * modules_ratio)
            + (1.0 * log_files)
            + (2.0 * (hotspot_files_touched as f64))
            + (2.0 * coupled_neighbors_touched as f64);

        let clamped_blast = blast_radius.clamp(0.0, 100.0);

        let changed_kloc = changed_kloc(files_changed, changed_lines, clamped_blast);
        let report = cocomo81_baseline(changed_kloc);

        let classification = classify_blast(clamped_blast);

        Ok(EffortDeltaReport {
            base,
            head,
            files_changed,
            modules_changed: changed_modules.len(),
            langs_changed: changed_langs.len(),
            hotspot_files_touched,
            coupled_neighbors_touched,
            blast_radius: clamped_blast,
            classification,
            effort_pm_low: report.effort_pm_low,
            effort_pm_est: report.effort_pm_p50,
            effort_pm_high: report.effort_pm_p80,
        })
    }
}

#[cfg(feature = "git")]
fn classify_blast(blast_radius: f64) -> EffortDeltaClassification {
    if blast_radius < 10.0 {
        EffortDeltaClassification::Low
    } else if blast_radius < 20.0 {
        EffortDeltaClassification::Medium
    } else if blast_radius < 35.0 {
        EffortDeltaClassification::High
    } else {
        EffortDeltaClassification::Critical
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokmd_types::ExportData;

    #[cfg(feature = "git")]
    #[test]
    fn classify_blast_boundaries() {
        // Each bucket boundary is exclusive on the high end of the lower band.
        assert_eq!(classify_blast(0.0), EffortDeltaClassification::Low);
        assert_eq!(classify_blast(9.999), EffortDeltaClassification::Low);
        assert_eq!(classify_blast(10.0), EffortDeltaClassification::Medium);
        assert_eq!(classify_blast(19.999), EffortDeltaClassification::Medium);
        assert_eq!(classify_blast(20.0), EffortDeltaClassification::High);
        assert_eq!(classify_blast(34.999), EffortDeltaClassification::High);
        assert_eq!(classify_blast(35.0), EffortDeltaClassification::Critical);
        assert_eq!(classify_blast(100.0), EffortDeltaClassification::Critical);
    }

    #[test]
    fn build_delta_requires_base_and_head() -> Result<()> {
        let export = ExportData {
            rows: Vec::new(),
            module_roots: Vec::new(),
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };
        let dir = tempfile::tempdir()?;
        let inventory = Inventory::new(dir.path(), &export, None);
        let err = build_delta(&inventory, None, "", "HEAD")
            .err()
            .ok_or_else(|| anyhow::anyhow!("expected delta failure"))?;
        assert!(err.to_string().contains("base_ref and head_ref"));
        let err = build_delta(&inventory, None, "HEAD~1", "  ")
            .err()
            .ok_or_else(|| anyhow::anyhow!("expected delta failure"))?;
        assert!(err.to_string().contains("base_ref and head_ref"));
        Ok(())
    }

    #[cfg(not(feature = "git"))]
    #[test]
    fn build_delta_without_git_feature_errors() -> Result<()> {
        let export = ExportData {
            rows: Vec::new(),
            module_roots: Vec::new(),
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };
        let dir = tempfile::tempdir()?;
        let inventory = Inventory::new(dir.path(), &export, None);
        let err = build_delta(&inventory, None, "HEAD~1", "HEAD")
            .err()
            .ok_or_else(|| anyhow::anyhow!("expected delta failure"))?;
        assert!(err.to_string().contains("tokmd-git feature"));
        Ok(())
    }

    #[cfg(feature = "git")]
    #[test]
    fn build_delta_reports_unresolved_refs() -> Result<()> {
        let export = ExportData {
            rows: Vec::new(),
            module_roots: Vec::new(),
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };
        let dir = tempfile::tempdir()?;
        super::super::fixture_git(dir.path(), &["init", "--quiet"])?;
        std::fs::write(dir.path().join("main.rs"), "fn main() {}\n")?;
        super::super::fixture_git(dir.path(), &["add", "main.rs"])?;
        super::super::fixture_git(dir.path(), &["commit", "-qm", "initial"])?;

        let inventory = Inventory::new(dir.path(), &export, None);
        let err = build_delta(&inventory, None, "nope-xyz-123", "HEAD")
            .err()
            .ok_or_else(|| anyhow::anyhow!("expected delta failure"))?;

        assert!(
            err.to_string()
                .contains("could not resolve ref 'nope-xyz-123'"),
            "unexpected error: {err}"
        );
        Ok(())
    }

    #[cfg(feature = "git")]
    #[test]
    fn effort_counts_each_added_line_across_separate_hunks() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        super::super::fixture_git(root, &["init", "--quiet"])?;
        let middle = "unchanged\n".repeat(16);
        for (name, contents) in [
            ("base", middle.clone()),
            (
                "edits",
                format!("first\nsecond\n{middle}third\nfourth\nfifth\n"),
            ),
        ] {
            std::fs::write(root.join("sample.rs"), contents)?;
            super::super::fixture_git(root, &["add", "-f", "sample.rs"])?;
            super::super::fixture_git(root, &["commit", "-qm", name])?;
        }
        let export = ExportData {
            rows: Vec::new(),
            module_roots: Vec::new(),
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };
        let inventory = Inventory::new(root, &export, None);
        let actual = build_delta(&inventory, None, "HEAD~1", "HEAD")?;
        assert_eq!(actual.files_changed, 1);
        let effort =
            |lines| cocomo81_baseline(changed_kloc(1, lines, actual.blast_radius)).effort_pm_p50;
        assert_eq!(actual.effort_pm_est, effort(5));
        assert_ne!(actual.effort_pm_est, effort(2));
        Ok(())
    }
}
