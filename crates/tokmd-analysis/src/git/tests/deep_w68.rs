//! W68 deep tests for ``tokmd-analysis` Git module`.
//!
//! Exercises hotspot detection, coupling metrics, freshness computation,
//! bus factor, code age distribution, intent classification, predictive
//! churn, and edge cases (no commits, single commit, backslash paths).

use anyhow::Context;
use std::path::Path;

use super::super::{build_git_report, build_predictive_churn_report};
use tokmd_analysis_types::TrendClass;
use tokmd_git::GitCommit;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── Helpers ─────────────────────────────────────────────────────

const DAY: i64 = 86_400;
const WEEK: i64 = 7 * DAY;

fn row(path: &str, module: &str, lines: usize) -> FileRow {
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

fn export(rows: Vec<FileRow>) -> ExportData {
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn commit(ts: i64, author: &str, subject: &str, files: &[&str]) -> GitCommit {
    GitCommit {
        timestamp: ts,
        author: author.to_string(),
        hash: None,
        subject: subject.to_string(),
        files: files.iter().map(|s| s.to_string()).collect(),
    }
}

// ── Hotspot detection ───────────────────────────────────────────

mod hotspot_w68 {
    use super::*;

    #[test]
    fn score_equals_lines_times_commits() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 200)]);
        let commits = vec![
            commit(DAY, "a", "c1", &["src/lib.rs"]),
            commit(2 * DAY, "a", "c2", &["src/lib.rs"]),
            commit(3 * DAY, "a", "c3", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.hotspots.len(), 1);
        assert_eq!(r.hotspots[0].score, 200 * 3);
        assert_eq!(r.hotspots[0].commits, 3);
        assert_eq!(r.hotspots[0].lines, 200);
        Ok(())
    }

    #[test]
    fn hotspots_sorted_desc_by_score() -> anyhow::Result<()> {
        let e = export(vec![
            row("src/big.rs", "src", 300),
            row("src/small.rs", "src", 10),
        ]);
        let commits = vec![
            commit(DAY, "a", "c1", &["src/big.rs"]),
            commit(2 * DAY, "a", "c2", &["src/small.rs", "src/big.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert!(r.hotspots[0].score > r.hotspots[1].score);
        assert_eq!(r.hotspots[0].path, "src/big.rs");
        Ok(())
    }

    #[test]
    fn saved_backslash_paths_normalised_to_forward_slash() -> anyhow::Result<()> {
        let e = export(vec![row("src\\lib.rs", "src", 50)]);
        let commits = vec![commit(DAY, "a", "c", &["src/lib.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.hotspots.len(), 1);
        assert_eq!(r.hotspots[0].path, "src/lib.rs");
        Ok(())
    }

    #[test]
    fn dot_slash_prefix_stripped() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 50)]);
        let commits = vec![commit(DAY, "a", "c", &["./src/lib.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.hotspots.len(), 1);
        Ok(())
    }

    #[test]
    fn files_seen_counts_unique_matched_files() -> anyhow::Result<()> {
        let e = export(vec![row("src/a.rs", "src", 10), row("src/b.rs", "src", 10)]);
        let commits = vec![
            commit(DAY, "a", "c1", &["src/a.rs"]),
            commit(2 * DAY, "a", "c2", &["src/a.rs", "src/b.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.files_seen, 2);
        Ok(())
    }
}

// ── Coupling analysis ───────────────────────────────────────────

mod coupling_w68 {
    use super::*;

    #[test]
    fn coupling_pairs_every_module_in_a_commit_once() -> anyhow::Result<()> {
        let e = export(vec![
            row("c.rs", "c", 1),
            row("a.rs", "a", 1),
            row("b.rs", "b", 1),
        ]);
        let commits = [commit(DAY, "a", "c", &["c.rs", "a.rs", "b.rs"])];
        let report = build_git_report(Path::new("."), &e, &commits)?;
        let pairs: Vec<_> = report
            .coupling
            .iter()
            .map(|pair| (pair.left.as_str(), pair.right.as_str(), pair.count))
            .collect();
        assert_eq!(pairs, [("a", "b", 1), ("a", "c", 1), ("b", "c", 1)]);
        Ok(())
    }

    #[test]
    fn coupling_jaccard_range_zero_to_one() -> anyhow::Result<()> {
        let e = export(vec![
            row("src/a.rs", "alpha", 50),
            row("src/b.rs", "beta", 50),
        ]);
        let commits = vec![
            commit(DAY, "a", "c1", &["src/a.rs", "src/b.rs"]),
            commit(2 * DAY, "a", "c2", &["src/a.rs"]),
            commit(3 * DAY, "a", "c3", &["src/b.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        for c in &r.coupling {
            let j = c.jaccard.context("missing Jaccard index")?;
            assert!(j > 0.0 && j <= 1.0, "jaccard={j} out of range");
        }
        Ok(())
    }

    #[test]
    fn coupling_lift_above_one_when_correlated() -> anyhow::Result<()> {
        let e = export(vec![
            row("src/a.rs", "alpha", 50),
            row("src/b.rs", "beta", 50),
        ]);
        // Every commit touches both modules → perfectly correlated
        let commits = vec![
            commit(DAY, "a", "c1", &["src/a.rs", "src/b.rs"]),
            commit(2 * DAY, "a", "c2", &["src/a.rs", "src/b.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.coupling.len(), 1);
        let lift = r
            .coupling
            .first()
            .context("missing coupling")?
            .lift
            .context("missing lift")?;
        assert!(
            lift >= 1.0,
            "perfect co-occurrence should give lift >= 1.0, got {lift}"
        );
        Ok(())
    }

    #[test]
    fn coupling_n_left_n_right_populated() -> anyhow::Result<()> {
        let e = export(vec![
            row("src/a.rs", "alpha", 50),
            row("src/b.rs", "beta", 50),
        ]);
        let commits = vec![
            commit(DAY, "a", "c1", &["src/a.rs", "src/b.rs"]),
            commit(2 * DAY, "a", "c2", &["src/a.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.coupling.len(), 1);
        assert_eq!(
            r.coupling
                .first()
                .context("missing coupling")?
                .n_left
                .context("missing left count")?,
            2
        ); // alpha touched 2 times
        assert_eq!(
            r.coupling
                .first()
                .context("missing coupling")?
                .n_right
                .context("missing right count")?,
            1
        ); // beta touched 1 time
        Ok(())
    }

    #[test]
    fn three_modules_produce_three_pairs() -> anyhow::Result<()> {
        let e = export(vec![
            row("a.rs", "alpha", 10),
            row("b.rs", "beta", 10),
            row("c.rs", "gamma", 10),
        ]);
        // One commit touches all three → C(3,2)=3 pairs
        let commits = vec![commit(DAY, "a", "c1", &["a.rs", "b.rs", "c.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.coupling.len(), 3);
        Ok(())
    }

    #[test]
    fn coupling_pair_keys_are_ordered() -> anyhow::Result<()> {
        let e = export(vec![row("z.rs", "zulu", 10), row("a.rs", "alpha", 10)]);
        let commits = vec![commit(DAY, "a", "c1", &["z.rs", "a.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.coupling.len(), 1);
        assert!(
            r.coupling[0].left <= r.coupling[0].right,
            "left should be <= right"
        );
        Ok(())
    }
}

// ── Freshness computation ───────────────────────────────────────

mod freshness_w68 {
    use super::*;

    #[test]
    fn stale_threshold_is_365_days() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        let commits = vec![commit(DAY, "a", "old", &["src/lib.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.freshness.threshold_days, 365);
        Ok(())
    }

    #[test]
    fn file_at_exactly_365_days_not_stale() -> anyhow::Result<()> {
        let reference = 400 * DAY;
        let file_ts = reference - 365 * DAY;
        let e = export(vec![
            row("src/lib.rs", "src", 100),
            row("src/new.rs", "src", 50),
        ]);
        // Need a recent commit to set max_ts as our reference
        let commits = vec![
            commit(file_ts, "a", "old", &["src/lib.rs"]),
            commit(reference, "a", "recent", &["src/new.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        // 365 days is the exact boundary; > threshold is stale
        assert_eq!(r.freshness.stale_files, 0);
        Ok(())
    }

    #[test]
    fn file_at_366_days_is_stale() -> anyhow::Result<()> {
        let reference = 500 * DAY;
        let file_ts = reference - 366 * DAY;
        let e = export(vec![
            row("src/lib.rs", "src", 100),
            row("src/new.rs", "src", 50),
        ]);
        // Need a recent commit to set max_ts as our reference
        let commits = vec![
            commit(file_ts, "a", "old", &["src/lib.rs"]),
            commit(reference, "a", "recent", &["src/new.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.freshness.stale_files, 1);
        Ok(())
    }

    #[test]
    fn freshness_module_rows_sorted_by_module_name() -> anyhow::Result<()> {
        let e = export(vec![
            row("src/z.rs", "zulu", 10),
            row("src/a.rs", "alpha", 10),
            row("src/m.rs", "mike", 10),
        ]);
        let now = 100 * DAY;
        let commits = vec![commit(
            now - DAY,
            "a",
            "c",
            &["src/z.rs", "src/a.rs", "src/m.rs"],
        )];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let modules: Vec<&str> = r
            .freshness
            .by_module
            .iter()
            .map(|m| m.module.as_str())
            .collect();
        let mut sorted = modules.clone();
        sorted.sort();
        assert_eq!(modules, sorted);
        Ok(())
    }

    #[test]
    fn stale_pct_correct_when_half_stale() -> anyhow::Result<()> {
        let now = 500 * DAY;
        let e = export(vec![row("old.rs", "src", 100), row("new.rs", "src", 100)]);
        let commits = vec![
            commit(now - 400 * DAY, "a", "old", &["old.rs"]),
            commit(now - 10 * DAY, "a", "new", &["new.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.freshness.stale_files, 1);
        assert_eq!(r.freshness.total_files, 2);
        assert!((r.freshness.stale_pct - 0.5).abs() < 0.001);
        Ok(())
    }
}

// ── Code age distribution ───────────────────────────────────────

mod age_distribution_w68 {
    use super::*;

    #[test]
    fn five_buckets_always_present() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        let commits = vec![commit(DAY, "a", "c", &["src/lib.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let dist = r.age_distribution.context("missing age distribution")?;
        assert_eq!(dist.buckets.len(), 5);
        Ok(())
    }

    #[test]
    fn bucket_limits_are_inclusive() -> anyhow::Result<()> {
        let now = 500 * DAY;
        let ages = [0, 30, 31, 90, 91, 180, 181, 365, 366];
        let e = export(ages.map(|age| row(&format!("{age}.rs"), "src", 1)).to_vec());
        let commits = ages.map(|age| commit(now - age * DAY, "a", "c", &[&format!("{age}.rs")]));
        let files: Vec<usize> = build_git_report(Path::new("."), &e, &commits)?
            .age_distribution
            .iter()
            .flat_map(|age| &age.buckets)
            .map(|bucket| bucket.files)
            .collect();
        assert_eq!(files, [2, 2, 2, 2, 1]);
        Ok(())
    }

    #[test]
    fn bucket_pcts_sum_to_one() -> anyhow::Result<()> {
        let now = 500 * DAY;
        let e = export(vec![row("a.rs", "src", 10), row("b.rs", "src", 10)]);
        let commits = vec![
            commit(now - 10 * DAY, "a", "c1", &["a.rs"]),
            commit(now - 200 * DAY, "a", "c2", &["b.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let dist = r.age_distribution.context("missing age distribution")?;
        let total_pct: f64 = dist.buckets.iter().map(|b| b.pct).sum();
        assert!(
            (total_pct - 1.0).abs() < 0.01,
            "bucket pcts should sum to ~1.0, got {total_pct}"
        );
        Ok(())
    }

    #[test]
    fn refresh_trend_rising_when_all_recent() -> anyhow::Result<()> {
        let now = 100 * DAY;
        let e = export(vec![row("a.rs", "src", 10)]);
        // Commit in the recent 30-day window, none in prior window
        let commits = vec![commit(now - 5 * DAY, "a", "c", &["a.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let dist = r.age_distribution.context("missing age distribution")?;
        assert_eq!(dist.refresh_trend, TrendClass::Rising);
        Ok(())
    }
}

// ── Edge cases ──────────────────────────────────────────────────

mod edge_cases_w68 {
    use super::*;

    #[test]
    fn no_commits_all_fields_empty() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        let r = build_git_report(Path::new("."), &e, &[])?;
        assert_eq!(r.commits_scanned, 0);
        assert_eq!(r.files_seen, 0);
        assert!(r.hotspots.is_empty());
        assert!(r.bus_factor.is_empty());
        assert!(r.coupling.is_empty());
        assert_eq!(r.freshness.total_files, 0);
        Ok(())
    }

    #[test]
    fn single_commit_single_file() -> anyhow::Result<()> {
        let e = export(vec![row("main.rs", "root", 42)]);
        let commits = vec![commit(DAY, "alice", "feat: init", &["main.rs"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.commits_scanned, 1);
        assert_eq!(r.files_seen, 1);
        assert_eq!(r.hotspots.len(), 1);
        assert_eq!(r.bus_factor.len(), 1);
        assert_eq!(r.bus_factor[0].authors, 1);
        Ok(())
    }

    #[test]
    fn empty_export_with_commits_produces_empty_report() -> anyhow::Result<()> {
        let e = export(vec![]);
        let commits = vec![
            commit(DAY, "a", "c1", &["src/lib.rs"]),
            commit(2 * DAY, "b", "c2", &["src/main.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        assert_eq!(r.commits_scanned, 2);
        assert_eq!(r.files_seen, 0);
        assert!(r.hotspots.is_empty());
        Ok(())
    }

    #[test]
    fn child_file_rows_excluded_from_hotspots() -> anyhow::Result<()> {
        let mut e = export(vec![row("src/lib.rs", "src", 100)]);
        e.rows.push(FileRow {
            path: "src/embedded.html".to_string(),
            module: "src".to_string(),
            lang: "HTML".to_string(),
            kind: FileKind::Child,
            code: 50,
            comments: 0,
            blanks: 0,
            lines: 50,
            bytes: 500,
            tokens: 100,
        });
        let commits = vec![commit(DAY, "a", "c", &["src/lib.rs", "src/embedded.html"])];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        // Only parent rows should appear in hotspots
        assert_eq!(r.hotspots.len(), 1);
        assert_eq!(r.hotspots[0].path, "src/lib.rs");
        Ok(())
    }
}

// ── Predictive churn ────────────────────────────────────────────

mod churn_w68 {
    use super::*;

    #[test]
    fn increasing_commits_give_positive_slope() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        // 1 commit in week 1, 2 in week 2, 3 in week 3
        let commits = vec![
            commit(WEEK, "a", "c1", &["src/lib.rs"]),
            commit(2 * WEEK, "a", "c2", &["src/lib.rs"]),
            commit(2 * WEEK + DAY, "a", "c3", &["src/lib.rs"]),
            commit(3 * WEEK, "a", "c4", &["src/lib.rs"]),
            commit(3 * WEEK + DAY, "a", "c5", &["src/lib.rs"]),
            commit(3 * WEEK + 2 * DAY, "a", "c6", &["src/lib.rs"]),
        ];
        let r = build_predictive_churn_report(&e, &commits, Path::new("."));
        let trend = r.per_module.get("src").context("missing src module")?;
        assert!(
            trend.slope > 0.0,
            "slope should be positive for increasing churn"
        );
        assert_eq!(trend.classification, TrendClass::Rising);
        Ok(())
    }

    #[test]
    fn constant_commits_give_flat_trend() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        // Exactly 1 commit per week
        let commits: Vec<GitCommit> = (1..=5)
            .map(|w| commit(w * WEEK, "a", "c", &["src/lib.rs"]))
            .collect();
        let r = build_predictive_churn_report(&e, &commits, Path::new("."));
        let trend = r.per_module.get("src").context("missing src module")?;
        assert_eq!(trend.classification, TrendClass::Flat);
        Ok(())
    }

    #[test]
    fn churn_r2_in_valid_range() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        let commits: Vec<GitCommit> = (1..=10)
            .map(|w| commit(w * WEEK, "a", "c", &["src/lib.rs"]))
            .collect();
        let r = build_predictive_churn_report(&e, &commits, Path::new("."));
        let trend = r.per_module.get("src").context("missing src module")?;
        assert!(
            trend.r2 >= 0.0 && trend.r2 <= 1.0,
            "r2={} out of range",
            trend.r2
        );
        Ok(())
    }

    #[test]
    fn churn_per_module_keys_match_export_modules() {
        let e = export(vec![
            row("src/a.rs", "mod_a", 50),
            row("src/b.rs", "mod_b", 50),
        ]);
        let commits = vec![
            commit(WEEK, "a", "c1", &["src/a.rs"]),
            commit(2 * WEEK, "a", "c2", &["src/b.rs"]),
        ];
        let r = build_predictive_churn_report(&e, &commits, Path::new("."));
        assert!(r.per_module.contains_key("mod_a"));
        assert!(r.per_module.contains_key("mod_b"));
    }
}

// ── Intent classification ───────────────────────────────────────

mod intent_w68 {
    use super::*;

    #[test]
    fn corrective_ratio_zero_when_no_fixes() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        let commits = vec![
            commit(DAY, "a", "feat: add feature", &["src/lib.rs"]),
            commit(2 * DAY, "a", "docs: readme", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let intent = r.intent.context("missing intent report")?;
        assert_eq!(
            intent
                .corrective_ratio
                .context("missing corrective ratio")?,
            0.0
        );
        Ok(())
    }

    #[test]
    fn corrective_ratio_includes_fix_and_revert() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        let commits = vec![
            commit(DAY, "a", "feat: add", &["src/lib.rs"]),
            commit(2 * DAY, "a", "fix: bug", &["src/lib.rs"]),
            commit(3 * DAY, "a", "Revert \"feat: add\"", &["src/lib.rs"]),
            commit(4 * DAY, "a", "chore: cleanup", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let intent = r.intent.context("missing intent report")?;
        // 2 corrective out of 4 total = 0.5
        assert!(
            (intent
                .corrective_ratio
                .context("missing corrective ratio")?
                - 0.5)
                .abs()
                < 0.001
        );
        Ok(())
    }

    #[test]
    fn intent_by_module_populated() -> anyhow::Result<()> {
        let e = export(vec![
            row("src/a.rs", "mod_a", 50),
            row("src/b.rs", "mod_b", 50),
        ]);
        let commits = vec![
            commit(DAY, "a", "feat: add", &["src/a.rs"]),
            commit(2 * DAY, "a", "fix: bug", &["src/b.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let intent = r.intent.context("missing intent report")?;
        assert_eq!(intent.by_module.len(), 2);
        let modules: Vec<&str> = intent.by_module.iter().map(|m| m.module.as_str()).collect();
        assert!(modules.contains(&"mod_a"));
        assert!(modules.contains(&"mod_b"));
        Ok(())
    }

    #[test]
    fn unknown_pct_one_when_all_other() -> anyhow::Result<()> {
        let e = export(vec![row("src/lib.rs", "src", 100)]);
        let commits = vec![
            commit(DAY, "a", "random commit message", &["src/lib.rs"]),
            commit(2 * DAY, "a", "another random message", &["src/lib.rs"]),
        ];
        let r = build_git_report(Path::new("."), &e, &commits)?;
        let intent = r.intent.context("missing intent report")?;
        assert!((intent.unknown_pct - 1.0).abs() < 0.001);
        Ok(())
    }
}
