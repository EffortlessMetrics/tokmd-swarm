//! W66 deep tests for ``tokmd-analysis` Git module`.
//!
//! Exercises hotspot calculation, coupling metrics, freshness, bus factor,
//! intent classification, churn trends, and determinism.

use anyhow::Context;
use std::path::Path;

use super::super::{build_git_report, build_predictive_churn_report};
use tokmd_git::GitCommit;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── Helpers ─────────────────────────────────────────────────────

const DAY: i64 = 86_400;

fn make_row(path: &str, module: &str, lines: usize) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: module.to_string(),
        lang: "Rust".to_string(),
        kind: FileKind::Parent,
        code: lines,
        comments: 0,
        blanks: 0,
        lines,
        bytes: lines * 10,
        tokens: lines * 5,
    }
}

fn make_export(rows: Vec<FileRow>) -> ExportData {
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn make_commit(ts: i64, author: &str, subject: &str, files: &[&str]) -> GitCommit {
    GitCommit {
        timestamp: ts,
        author: author.to_string(),
        hash: None,
        subject: subject.to_string(),
        files: files.iter().map(|s| s.to_string()).collect(),
    }
}

// ── Hotspot edge cases ──────────────────────────────────────────

mod hotspot_w66 {
    use super::*;

    #[test]
    fn empty_commits_produces_no_hotspots() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let r = build_git_report(Path::new("."), &export, &[])?;
        assert!(r.hotspots.is_empty());
        assert_eq!(r.commits_scanned, 0);
        Ok(())
    }

    #[test]
    fn commits_referencing_unknown_files_ignored() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let commits = vec![make_commit(DAY, "a", "c1", &["unknown.rs"])];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert!(r.hotspots.is_empty());
        Ok(())
    }

    #[test]
    fn hotspot_with_single_commit() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 50)]);
        let commits = vec![make_commit(DAY, "a", "init", &["src/lib.rs"])];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.hotspots.len(), 1);
        assert_eq!(r.hotspots[0].score, 50);
        Ok(())
    }

    #[test]
    fn hotspot_tiebreak_by_path() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/a.rs", "src", 100),
            make_row("src/b.rs", "src", 100),
        ]);
        let commits = vec![make_commit(DAY, "a", "c", &["src/a.rs", "src/b.rs"])];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.hotspots[0].path, "src/a.rs");
        assert_eq!(r.hotspots[1].path, "src/b.rs");
        Ok(())
    }
}

// ── Bus factor ──────────────────────────────────────────────────

mod bus_factor_w66 {
    use super::*;

    #[test]
    fn single_author_gives_bus_factor_one() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let commits = vec![
            make_commit(DAY, "alice", "c1", &["src/lib.rs"]),
            make_commit(2 * DAY, "alice", "c2", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.bus_factor[0].authors, 1);
        Ok(())
    }

    #[test]
    fn multiple_authors_counted() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let commits = vec![
            make_commit(DAY, "alice", "c1", &["src/lib.rs"]),
            make_commit(2 * DAY, "bob", "c2", &["src/lib.rs"]),
            make_commit(3 * DAY, "carol", "c3", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.bus_factor[0].authors, 3);
        Ok(())
    }

    #[test]
    fn bus_factor_sorted_ascending_by_authors() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/a.rs", "mod_a", 50),
            make_row("src/b.rs", "mod_b", 50),
        ]);
        let commits = vec![
            make_commit(DAY, "alice", "c1", &["src/a.rs"]),
            make_commit(2 * DAY, "bob", "c2", &["src/b.rs"]),
            make_commit(3 * DAY, "carol", "c3", &["src/b.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.bus_factor[0].module, "mod_a");
        assert_eq!(r.bus_factor[0].authors, 1);
        assert_eq!(r.bus_factor[1].module, "mod_b");
        assert_eq!(r.bus_factor[1].authors, 2);
        Ok(())
    }
}

// ── Coupling metric determinism ─────────────────────────────────

mod coupling_w66 {
    use super::*;

    #[test]
    fn no_coupling_when_single_module() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/a.rs", "src", 50),
            make_row("src/b.rs", "src", 50),
        ]);
        let commits = vec![make_commit(DAY, "a", "c", &["src/a.rs", "src/b.rs"])];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert!(r.coupling.is_empty());
        Ok(())
    }

    #[test]
    fn coupling_detected_across_modules() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/a.rs", "mod_a", 50),
            make_row("src/b.rs", "mod_b", 50),
        ]);
        let commits = vec![make_commit(DAY, "a", "c", &["src/a.rs", "src/b.rs"])];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.coupling.len(), 1);
        assert_eq!(r.coupling[0].count, 1);
        Ok(())
    }

    #[test]
    fn coupling_sorted_by_count_desc() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/a.rs", "alpha", 50),
            make_row("src/b.rs", "beta", 50),
            make_row("src/c.rs", "gamma", 50),
        ]);
        let commits = vec![
            make_commit(DAY, "a", "c1", &["src/a.rs", "src/b.rs"]),
            make_commit(2 * DAY, "a", "c2", &["src/a.rs", "src/b.rs"]),
            make_commit(3 * DAY, "a", "c3", &["src/a.rs", "src/c.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert!(r.coupling.len() >= 2);
        assert!(r.coupling[0].count >= r.coupling[1].count);
        Ok(())
    }

    #[test]
    fn coupling_jaccard_present() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/a.rs", "mod_a", 50),
            make_row("src/b.rs", "mod_b", 50),
        ]);
        let commits = vec![
            make_commit(DAY, "a", "c1", &["src/a.rs", "src/b.rs"]),
            make_commit(2 * DAY, "a", "c2", &["src/a.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert!(!r.coupling.is_empty());
        assert!(r.coupling[0].jaccard.is_some());
        let j = r
            .coupling
            .first()
            .context("missing coupling")?
            .jaccard
            .context("missing Jaccard index")?;
        assert!(j > 0.0 && j <= 1.0);
        Ok(())
    }
}

// ── Freshness ───────────────────────────────────────────────────

mod freshness_w66 {
    use super::*;

    #[test]
    fn all_recent_files_zero_stale() -> anyhow::Result<()> {
        let now = 400 * DAY;
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let commits = vec![make_commit(now - DAY, "a", "recent", &["src/lib.rs"])];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.freshness.stale_files, 0);
        assert_eq!(r.freshness.stale_pct, 0.0);
        Ok(())
    }

    #[test]
    fn old_file_marked_stale() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/lib.rs", "src", 100),
            make_row("src/new.rs", "src", 50),
        ]);
        let commits = vec![
            make_commit(DAY, "a", "old", &["src/lib.rs"]),
            make_commit(400 * DAY, "a", "recent", &["src/new.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.freshness.stale_files, 1);
        assert!(r.freshness.stale_pct > 0.0);
        Ok(())
    }

    #[test]
    fn freshness_by_module_populated() -> anyhow::Result<()> {
        let now = 100 * DAY;
        let export = make_export(vec![
            make_row("src/a.rs", "mod_a", 50),
            make_row("src/b.rs", "mod_b", 50),
        ]);
        let commits = vec![
            make_commit(now - 10 * DAY, "a", "c1", &["src/a.rs"]),
            make_commit(now - 20 * DAY, "a", "c2", &["src/b.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(r.freshness.by_module.len(), 2);
        Ok(())
    }
}

// ── Churn trends ────────────────────────────────────────────────

mod churn_w66 {
    use super::*;

    #[test]
    fn empty_commits_produces_empty_churn() {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let r = build_predictive_churn_report(&export, &[], Path::new("."));
        assert!(r.per_module.is_empty());
    }

    #[test]
    fn single_commit_produces_flat_trend() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let commits = vec![make_commit(DAY, "a", "init", &["src/lib.rs"])];
        let r = build_predictive_churn_report(&export, &commits, Path::new("."));
        let trend = r.per_module.get("src").context("missing src module")?;
        assert_eq!(trend.slope, 0.0);
        Ok(())
    }

    #[test]
    fn churn_report_deterministic() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let week = 7 * DAY;
        let commits = vec![
            make_commit(week, "a", "c1", &["src/lib.rs"]),
            make_commit(2 * week, "a", "c2", &["src/lib.rs"]),
            make_commit(3 * week, "a", "c3", &["src/lib.rs"]),
        ];
        let r1 = build_predictive_churn_report(&export, &commits, Path::new("."));
        let r2 = build_predictive_churn_report(&export, &commits, Path::new("."));
        assert_eq!(serde_json::to_string(&r1)?, serde_json::to_string(&r2)?,);
        Ok(())
    }
}

// ── Intent classification ───────────────────────────────────────

mod intent_w66 {
    use super::*;

    #[test]
    fn feat_commits_classified() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let commits = vec![
            make_commit(DAY, "a", "feat: new thing", &["src/lib.rs"]),
            make_commit(2 * DAY, "a", "fix: broken thing", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        let intent = r.intent.context("missing intent report")?;
        assert_eq!(intent.overall.total, 2);
        Ok(())
    }

    #[test]
    fn empty_commits_gives_zero_intent() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let r = build_git_report(Path::new("."), &export, &[])?;
        let intent = r.intent.context("missing intent report")?;
        assert_eq!(intent.overall.total, 0);
        assert_eq!(intent.unknown_pct, 0.0);
        Ok(())
    }

    #[test]
    fn corrective_ratio_present_when_commits_exist() -> anyhow::Result<()> {
        let export = make_export(vec![make_row("src/lib.rs", "src", 100)]);
        let commits = vec![
            make_commit(DAY, "a", "feat: add", &["src/lib.rs"]),
            make_commit(2 * DAY, "a", "fix: bug", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &export, &commits)?;
        let intent = r.intent.context("missing intent report")?;
        assert!(intent.corrective_ratio.is_some());
        Ok(())
    }
}

// ── Determinism ─────────────────────────────────────────────────

mod determinism_w66 {
    use super::*;

    #[test]
    fn git_report_deterministic() -> anyhow::Result<()> {
        let export = make_export(vec![
            make_row("src/a.rs", "mod_a", 50),
            make_row("src/b.rs", "mod_b", 80),
        ]);
        let commits = vec![
            make_commit(DAY, "alice", "feat: init", &["src/a.rs", "src/b.rs"]),
            make_commit(2 * DAY, "bob", "fix: bug", &["src/a.rs"]),
        ];
        let r1 = build_git_report(Path::new("."), &export, &commits)?;
        let r2 = build_git_report(Path::new("."), &export, &commits)?;
        assert_eq!(serde_json::to_string(&r1)?, serde_json::to_string(&r2)?,);
        Ok(())
    }
}
