//! Git diff file-stat collection and change-surface metrics.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use anyhow::{Context, Result, bail, ensure};
use tokmd_types::cockpit::ChangeSurface;

use crate::FileStat;

/// Get file stats for changed files.
pub fn get_file_stats(
    repo_root: &Path,
    base: &str,
    head: &str,
    range_mode: tokmd_git::GitRangeMode,
) -> Result<Vec<FileStat>> {
    Ok(git_changes(repo_root, base, head, range_mode)?.stats)
}

#[derive(Default)]
pub(crate) struct GitChanges {
    pub stats: Vec<FileStat>,
    pub origins: BTreeMap<String, String>,
    /// Exact regular-file destinations in the requested Git tree.
    pub regular_files: BTreeSet<String>,
}

impl GitChanges {
    /// Count each change once. Policy checks must also see the old path.
    pub fn touched(&self) -> Vec<&str> {
        self.stats
            .iter()
            .map(AsRef::as_ref)
            .chain(self.origins.values().map(String::as_str))
            .collect()
    }

    pub fn pairs(&self) -> impl Iterator<Item = (Option<&str>, &str)> {
        self.stats.iter().map(|row| {
            (
                self.origins.get(&row.path).map(String::as_str),
                row.path.as_str(),
            )
        })
    }
}

pub(crate) fn git_changes(
    repo_root: &Path,
    base: &str,
    head: &str,
    range_mode: tokmd_git::GitRangeMode,
) -> Result<GitChanges> {
    let range = range_mode.format(base, head);
    let output = tokmd_git::git_cmd()
        .arg("-C")
        .arg(repo_root)
        .args([
            "diff",
            "--numstat",
            "--raw",
            "--no-color",
            "-z",
            "--find-renames",
            "--no-ext-diff",
            "--no-textconv",
            "--end-of-options",
            &range,
            "--",
        ])
        .output()
        .context("Failed to run git diff --numstat")?;
    if !output.status.success() {
        bail!(
            "git diff --numstat failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    parse_numstat(&output.stdout)
}

/// Read destination modes from the raw prefix of the same diff. A deleted
/// name can still open a different file through a replacement directory
/// symlink or a case-insensitive checkout. Numstat alone loses that fact.
fn read_destination<'a>(
    header: &str,
    records: &mut impl Iterator<Item = &'a str>,
    regular_files: &mut BTreeSet<String>,
) -> Result<()> {
    let mut fields = header.split_ascii_whitespace();
    let mode = fields.nth(1).context("missing Git destination mode")?;
    // Skip the two object names. Only copies and renames have two paths.
    let status = fields.nth(2).context("missing Git change status")?;
    if status.starts_with(['R', 'C']) {
        records
            .next()
            .filter(|p| !p.is_empty())
            .context("missing Git change source")?;
    }
    let path = records
        .next()
        .filter(|p| !p.is_empty())
        .context("missing Git change path")?;
    if matches!(mode, "100644" | "100755") {
        regular_files.insert(path.to_owned());
    }
    Ok(())
}

/// With -z Git emits a NUL after the second tab for a rename, followed
/// by the two complete paths. Deletions keep their old name.
fn parse_numstat(bytes: &[u8]) -> Result<GitChanges> {
    let text = std::str::from_utf8(bytes).context(
        "Git diff contains a non-UTF-8 path that cannot be represented in a cockpit receipt",
    )?;
    ensure!(
        text.is_empty() || text.ends_with('\0'),
        "unterminated Git numstat record"
    );
    let mut records = text.split_terminator('\0');
    let mut changes = GitChanges::default();
    while let Some(record) = records.next() {
        if record.starts_with(':') {
            read_destination(record, &mut records, &mut changes.regular_files)?;
            continue;
        }
        let mut fields = record.splitn(3, '\t');
        let added = fields.next().context("missing Git insertion count")?;
        let removed = fields.next().context("missing Git deletion count")?;
        let (insertions, deletions) = match (added, removed) {
            ("-", "-") => (0, 0),
            _ => (
                added.parse().context("invalid Git insertion count")?,
                removed.parse().context("invalid Git deletion count")?,
            ),
        };
        let mut path = fields.next().context("missing Git diff path")?;
        if path.is_empty() {
            let old = records
                .next()
                .filter(|s| !s.is_empty())
                .context("missing Git rename source")?;
            path = records
                .next()
                .filter(|s| !s.is_empty())
                .context("missing Git rename destination")?;
            ensure!(
                changes
                    .origins
                    .insert(path.to_owned(), old.to_owned())
                    .is_none(),
                "duplicate Git rename destination"
            );
        }
        changes.stats.push(FileStat {
            path: path.to_owned(),
            insertions,
            deletions,
        });
    }
    Ok(changes)
}

/// Compute change surface metrics.
pub(crate) fn compute_change_surface(
    repo_root: &Path,
    base: &str,
    head: &str,
    file_stats: &[FileStat],
    range_mode: tokmd_git::GitRangeMode,
) -> Result<ChangeSurface> {
    let range = range_mode.format(base, head);
    let output = tokmd_git::git_cmd()
        .arg("-C")
        .arg(repo_root)
        .args(["rev-list", "--count", "--end-of-options", &range, "--"])
        .output()
        .context("Failed to run git rev-list --count")?;

    let commits = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or(0);

    let files_changed = file_stats.len();
    let insertions = file_stats.iter().map(|s| s.insertions).sum();
    let deletions = file_stats.iter().map(|s| s.deletions).sum();
    let net_lines = (insertions as i64) - (deletions as i64);

    let churn_velocity = if commits > 0 {
        (insertions + deletions) as f64 / commits as f64
    } else {
        0.0
    };

    // Simple change concentration: what % of changes are in top 20% of files.
    let mut changes: Vec<usize> = file_stats
        .iter()
        .map(|s| s.insertions + s.deletions)
        .collect();
    changes.sort_unstable_by(|a, b| b.cmp(a));

    let top_count = (files_changed as f64 * 0.2).ceil() as usize;
    let total_changes: usize = changes.iter().sum();
    let top_changes: usize = changes.iter().take(top_count).sum();

    let change_concentration = if total_changes > 0 {
        top_changes as f64 / total_changes as f64
    } else {
        0.0
    };

    Ok(ChangeSurface {
        commits,
        files_changed,
        insertions,
        deletions,
        net_lines,
        churn_velocity,
        change_concentration,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numstat_preserves_the_actual_path_and_binary_rows() -> Result<()> {
        let changes = parse_numstat(b"2\t1\tone\tline\n.rs\0-\t-\t\0old.bin\0new.bin\0")?;
        let rows: Vec<_> = changes
            .stats
            .iter()
            .map(|f| (f.path.as_str(), f.insertions, f.deletions))
            .collect();
        assert_eq!(rows, [("one\tline\n.rs", 2, 1), ("new.bin", 0, 0)]);
        assert_eq!(
            changes.origins.get("new.bin").map(String::as_str),
            Some("old.bin")
        );
        assert!(parse_numstat(b"")?.stats.is_empty());
        Ok(())
    }

    #[test]
    fn raw_prefix_distinguishes_destinations_from_deletions_and_links() -> Result<()> {
        let changes = parse_numstat(
            b":100644 100755 1234 5678 R090\0before.rs\0:after\nfile.rs\0\
              :100644 000000 1234 0000 D\0old/a.rs\0\
              :000000 120000 0000 abcd A\0link.rs\0\
              1\t1\t\0before.rs\0:after\nfile.rs\0\
              0\t1\told/a.rs\0\
              1\t0\tlink.rs\0",
        )?;
        assert_eq!(
            changes.regular_files,
            BTreeSet::from([":after\nfile.rs".to_owned()])
        );
        assert_eq!(changes.stats.len(), 3);
        assert_eq!(
            changes.origins.get(":after\nfile.rs").map(String::as_str),
            Some("before.rs")
        );
        assert!(parse_numstat(b":100644 100644 1234 5678 R100\0old.rs\0").is_err());
        Ok(())
    }

    #[test]
    fn numstat_rejects_missing_or_lossy_records() {
        for bad in [
            "0\t0\tp",
            "0\t0\0",
            "0\t0\t\0",
            "0\t0\t\0old\0",
            "0\t0\t\0\0new\0",
            "0\t0\t\0old\0\0",
            "?\t2\tp\0",
            "0\t-\tp\0",
            "0\t0\t\0a\0b\x000\t0\t\0c\0b\0",
        ] {
            assert!(parse_numstat(bad.as_bytes()).is_err(), "{bad:?}");
        }
        assert!(parse_numstat(b"0\t0\t\xff.rs\0").is_err());
    }

    fn make_stat(path: &str, insertions: usize, deletions: usize) -> FileStat {
        FileStat {
            path: path.to_string(),
            insertions,
            deletions,
        }
    }

    /// Initialise a temp git repository with two commits so the change surface
    /// helpers have a real range to walk. Returns the temp dir handle (which
    /// owns the lifetime of the repository).
    fn init_repo_with_two_commits(
        file_changes: &[(&str, &str, &str)],
    ) -> anyhow::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let run_git = |args: &[&str]| -> anyhow::Result<()> {
            let status = tokmd_git::git_cmd()
                .args(args)
                .current_dir(dir.path())
                .status()?;
            anyhow::ensure!(status.success(), "git {args:?} failed with {status}");
            Ok(())
        };

        run_git(&["init", "-b", "main"])?;
        run_git(&["config", "user.email", "tokmd@example.com"])?;
        run_git(&["config", "user.name", "tokmd"])?;
        run_git(&["config", "commit.gpgsign", "false"])?;

        // Seed each file with its "base" content and commit.
        for (path, base_content, _) in file_changes {
            let full = dir.path().join(path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&full, base_content)?;
        }
        run_git(&["add", "."])?;
        run_git(&["commit", "-m", "base"])?;

        // Overwrite with "head" content and commit again. The commit must
        // succeed even if no files actually changed (some tests pass identical
        // base/head content to exercise the change-surface bookkeeping
        // independently of the git diff), so use --allow-empty.
        for (path, _, head_content) in file_changes {
            std::fs::write(dir.path().join(path), head_content)?;
        }
        run_git(&["add", "."])?;
        run_git(&["commit", "--allow-empty", "-m", "head"])?;

        Ok(dir)
    }

    #[test]
    fn compute_change_surface_empty_stats() -> anyhow::Result<()> {
        let dir = init_repo_with_two_commits(&[("src/lib.rs", "fn a() {}\n", "fn a() {}\n")])?;
        let surface = compute_change_surface(
            dir.path(),
            "HEAD~1",
            "HEAD",
            &[],
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        assert_eq!(surface.files_changed, 0);
        assert_eq!(surface.insertions, 0);
        assert_eq!(surface.deletions, 0);
        assert_eq!(surface.net_lines, 0);
        // 0 changes / N commits is still 0.0.
        assert_eq!(surface.churn_velocity, 0.0);
        // No files -> no concentration to report.
        assert_eq!(surface.change_concentration, 0.0);
        Ok(())
    }

    #[test]
    fn compute_change_surface_single_file_sums_and_averages() -> anyhow::Result<()> {
        let dir = init_repo_with_two_commits(&[("src/lib.rs", "fn a() {}\n", "fn b() {}\n")])?;
        let stats = vec![make_stat("src/lib.rs", 10, 4)];

        let surface = compute_change_surface(
            dir.path(),
            "HEAD~1",
            "HEAD",
            &stats,
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        assert_eq!(surface.commits, 1, "HEAD~1..HEAD spans one commit");
        assert_eq!(surface.files_changed, 1);
        assert_eq!(surface.insertions, 10);
        assert_eq!(surface.deletions, 4);
        assert_eq!(surface.net_lines, 6);
        // 1 file: churn = (10 + 4) / 1 commit = 14.0; all changes are
        // concentrated in the single file → 100%.
        assert_eq!(surface.churn_velocity, 14.0);
        assert_eq!(surface.change_concentration, 1.0);
        Ok(())
    }

    #[test]
    fn compute_change_surface_negative_net_lines() -> anyhow::Result<()> {
        let dir = init_repo_with_two_commits(&[("src/lib.rs", "fn a() {}\n", "fn b() {}\n")])?;
        let stats = vec![make_stat("src/lib.rs", 3, 20)];

        let surface = compute_change_surface(
            dir.path(),
            "HEAD~1",
            "HEAD",
            &stats,
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        assert_eq!(surface.insertions, 3);
        assert_eq!(surface.deletions, 20);
        assert_eq!(surface.net_lines, -17);
        Ok(())
    }

    #[test]
    fn compute_change_surface_concentration_in_top_files() -> anyhow::Result<()> {
        // 5 files: top 20% = ceil(5 * 0.2) = 1 file. The largest file
        // contributes 50/(50+10+5+3+2) = 50/70 of the changes.
        let dir = init_repo_with_two_commits(&[("src/a.rs", "x\n", "x\n")])?;
        let stats = vec![
            make_stat("src/a.rs", 30, 20), // 50
            make_stat("src/b.rs", 5, 5),   // 10
            make_stat("src/c.rs", 4, 1),   // 5
            make_stat("src/d.rs", 2, 1),   // 3
            make_stat("src/e.rs", 1, 1),   // 2
        ];

        let surface = compute_change_surface(
            dir.path(),
            "HEAD~1",
            "HEAD",
            &stats,
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        assert_eq!(surface.files_changed, 5);
        let expected = 50.0_f64 / 70.0;
        assert!(
            (surface.change_concentration - expected).abs() < 1e-9,
            "concentration {} should be ~{}",
            surface.change_concentration,
            expected
        );
        Ok(())
    }

    #[test]
    fn compute_change_surface_handles_no_change_files() -> anyhow::Result<()> {
        // file_stats reports two zero-line files: total_changes = 0, so
        // change_concentration short-circuits to 0.0 without dividing.
        let dir = init_repo_with_two_commits(&[("src/lib.rs", "x\n", "x\n")])?;
        let stats = vec![make_stat("a.rs", 0, 0), make_stat("b.rs", 0, 0)];

        let surface = compute_change_surface(
            dir.path(),
            "HEAD~1",
            "HEAD",
            &stats,
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        assert_eq!(surface.files_changed, 2);
        assert_eq!(surface.insertions, 0);
        assert_eq!(surface.deletions, 0);
        assert_eq!(surface.change_concentration, 0.0);
        assert_eq!(surface.churn_velocity, 0.0);
        Ok(())
    }

    #[test]
    fn compute_change_surface_zero_commits_short_circuits_velocity() -> anyhow::Result<()> {
        // HEAD..HEAD has zero commits, so the `commits > 0` guard must keep
        // churn_velocity at 0.0 instead of triggering a division by zero.
        let dir = init_repo_with_two_commits(&[("src/lib.rs", "x\n", "y\n")])?;
        let stats = vec![make_stat("src/lib.rs", 10, 5)];

        let surface = compute_change_surface(
            dir.path(),
            "HEAD",
            "HEAD",
            &stats,
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        assert_eq!(surface.commits, 0);
        assert_eq!(surface.insertions, 10);
        assert_eq!(surface.deletions, 5);
        assert_eq!(surface.churn_velocity, 0.0);
        Ok(())
    }

    #[test]
    fn get_file_stats_reports_per_file_numstat() -> anyhow::Result<()> {
        let dir = init_repo_with_two_commits(&[
            ("a.txt", "one\n", "one\ntwo\nthree\n"),
            ("b.txt", "alpha\nbeta\ngamma\n", "alpha\n"),
        ])?;

        let stats = get_file_stats(
            dir.path(),
            "HEAD~1",
            "HEAD",
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        let a = stats
            .iter()
            .find(|s| s.path == "a.txt")
            .context("a.txt should appear in numstat")?;
        let b = stats
            .iter()
            .find(|s| s.path == "b.txt")
            .context("b.txt should appear in numstat")?;

        // a.txt: added two lines, deleted zero.
        assert_eq!(a.insertions, 2);
        assert_eq!(a.deletions, 0);
        // b.txt: kept one of three lines.
        assert_eq!(b.insertions, 0);
        assert_eq!(b.deletions, 2);
        Ok(())
    }

    #[test]
    fn get_file_stats_invalid_range_errors() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        // No git repo here: git diff must fail and bubble up an Err.
        let err = get_file_stats(
            dir.path(),
            "main",
            "feature",
            tokmd_git::GitRangeMode::TwoDot,
        )
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.to_lowercase().contains("git"),
            "expected error to mention git, got: {msg}"
        );
        Ok(())
    }

    #[test]
    fn get_file_stats_empty_diff_returns_empty_vec() -> anyhow::Result<()> {
        // Same commit on both sides → no numstat output → empty Vec.
        let dir = init_repo_with_two_commits(&[("src/lib.rs", "x\n", "y\n")])?;
        let stats = get_file_stats(dir.path(), "HEAD", "HEAD", tokmd_git::GitRangeMode::TwoDot)?;
        assert!(stats.is_empty());
        Ok(())
    }

    #[test]
    fn change_surface_top_count_ceiling_picks_at_least_one() -> anyhow::Result<()> {
        // 3 files: ceil(3 * 0.2) = 1, the largest contributes 100/(100+1+1).
        let dir = init_repo_with_two_commits(&[("src/lib.rs", "x\n", "y\n")])?;
        let stats = vec![
            make_stat("big.rs", 60, 40),
            make_stat("tiny_a.rs", 1, 0),
            make_stat("tiny_b.rs", 0, 1),
        ];

        let surface = compute_change_surface(
            dir.path(),
            "HEAD~1",
            "HEAD",
            &stats,
            tokmd_git::GitRangeMode::TwoDot,
        )?;

        let expected = 100.0_f64 / 102.0;
        assert!(
            (surface.change_concentration - expected).abs() < 1e-9,
            "concentration {} should be ~{}",
            surface.change_concentration,
            expected
        );
        Ok(())
    }
}
