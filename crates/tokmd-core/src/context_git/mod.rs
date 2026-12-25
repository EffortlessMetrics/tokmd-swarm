//! Lightweight git scoring for context ranking.

use std::collections::BTreeMap;
#[cfg(feature = "git")]
use std::path::Path;

#[cfg(feature = "git")]
use tokmd_types::FileRow;

/// Git-derived scores for file ranking.
pub struct GitScores {
    /// Per-file hotspot scores: path → (lines × commits)
    pub hotspots: BTreeMap<String, usize>,
    /// Per-file commit counts: path → commits
    pub commit_counts: BTreeMap<String, usize>,
}

/// Compute scores for rows whose labels are relative to the Git worktree.
///
/// Return repository-relative keys without leading `./` segments. A backslash is
/// a separator on Windows and part of the filename on Unix.
#[cfg(feature = "git")]
pub fn compute_git_scores(
    root: &Path,
    rows: &[FileRow],
    max_commits: usize,
    max_commit_files: usize,
) -> Option<GitScores> {
    let repo_root = tokmd_git::repo_root(root)?;
    __repository::score_relative(&repo_root, rows, max_commits, max_commit_files)
}

/// Explicit source mapping for callers that retain native input paths.
#[doc(hidden)]
#[cfg(feature = "git")]
#[path = "repository.rs"]
pub mod __repository;

#[cfg(not(feature = "git"))]
pub fn compute_git_scores(
    _root: &std::path::Path,
    _rows: &[tokmd_types::FileRow],
    _max_commits: usize,
    _max_commit_files: usize,
) -> Option<GitScores> {
    None
}

#[cfg(test)]
mod tests_no_feature {
    use super::*;

    #[test]
    fn git_scores_can_be_constructed() {
        let scores = GitScores {
            hotspots: BTreeMap::new(),
            commit_counts: BTreeMap::new(),
        };
        assert!(scores.hotspots.is_empty());
        assert!(scores.commit_counts.is_empty());
    }

    #[test]
    fn git_scores_btreemap_is_sorted() {
        let mut hotspots = BTreeMap::new();
        hotspots.insert("z/file.rs".to_string(), 100);
        hotspots.insert("a/file.rs".to_string(), 50);
        let scores = GitScores {
            hotspots,
            commit_counts: BTreeMap::new(),
        };
        let keys: Vec<&String> = scores.hotspots.keys().collect();
        assert_eq!(keys[0], "a/file.rs");
        assert_eq!(keys[1], "z/file.rs");
    }
}

#[cfg(all(test, feature = "git"))]
#[path = "../../tests/support/git.rs"]
mod git_setup;

#[cfg(all(test, feature = "git"))]
mod tests {
    use super::*;
    use anyhow::{Context, Result};
    use tokmd_types::{FileKind, FileRow};

    #[test]
    fn repository_scoring_declines_non_repository_labels() -> Result<()> {
        let repo = create_test_repo()?;
        for key in [
            "../main.rs",
            "/main.rs",
            "src//main.rs",
            "src/./main.rs",
            "",
        ] {
            let rows = [make_row("lib.rs", 1), make_row(key, 1)];
            assert!(
                compute_git_scores(repo.path(), &rows, 100, 100).is_none(),
                "unexpected partial score for {key:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn repository_scoring_leaves_out_nested_checkouts() -> Result<()> {
        let repo = create_test_repo()?;
        let root = repo.path();
        // The outer history also names a file that the checkout now holds.
        std::fs::create_dir_all(root.join("sub/src"))?;
        std::fs::write(root.join("sub/src/main.rs"), "1")?;
        super::git_setup::run(root, &["add", "sub"])?;
        super::git_setup::run(root, &["commit", "--quiet", "-m", "c4"])?;
        std::fs::create_dir(root.join("sub/.git"))?;
        let nested = make_row("sub/src/main.rs", 1);
        assert!(compute_git_scores(root, std::slice::from_ref(&nested), 100, 100).is_none());
        let scores = compute_git_scores(root, &[make_row("lib.rs", 1), nested], 100, 100)
            .context("scores for the outer file")?;
        let expected = BTreeMap::from([("lib.rs".to_owned(), 1)]);
        assert_eq!(scores.hotspots, expected);
        assert_eq!(scores.commit_counts, expected);
        Ok(())
    }

    #[test]
    fn repository_scoring_uses_explicit_mapping_or_declines_the_join() -> Result<()> {
        use std::borrow::Cow;

        use super::__repository::{self, RepositoryPaths};

        struct Mapped<'a>(&'a Path);

        impl RepositoryPaths for Mapped<'_> {
            fn root(&self) -> &Path {
                self.0
            }

            fn repository_key<'a>(&self, label: &'a str) -> Option<Cow<'a, str>> {
                match label {
                    "alias" | "second" => Some(Cow::Borrowed("main.rs")),
                    "outside" => Some(Cow::Borrowed("../main.rs")),
                    "nested" => Some(Cow::Borrowed("sub/main.rs")),
                    _ => None,
                }
            }
        }

        let repo = create_test_repo()?;
        std::fs::create_dir_all(repo.path().join("sub"))?;
        std::fs::write(repo.path().join("sub/.git"), "gitdir: ../.git")?;
        let paths = Mapped(repo.path());
        for (rows, expected) in [
            (vec![make_row("alias", 7)], 0),
            (vec![make_row("alias", 7), make_row("nested", 4)], 1),
        ] {
            let (scores, unmapped) = __repository::score(&paths, &rows, 100, 100)
                .context("map a receipt label to the two commits for main.rs")?;
            assert_eq!(scores.hotspots, BTreeMap::from([("alias".to_owned(), 14)]));
            assert_eq!(
                scores.commit_counts,
                BTreeMap::from([("alias".to_owned(), 2)])
            );
            assert_eq!(unmapped, expected);
        }
        for other in ["missing", "second", "outside"] {
            let rows = [make_row("alias", 7), make_row(other, 4)];
            assert!(
                __repository::score(&paths, &rows, 100, 100).is_none(),
                "{other}"
            );
        }
        Ok(())
    }

    fn make_row(path: &str, lines: usize) -> FileRow {
        FileRow {
            path: path.to_string(),
            module: "(root)".to_string(),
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

    fn create_test_repo() -> Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let git = |args: &[&str]| super::git_setup::run(root, args);
        git(&["init", "--quiet"])?;
        for (path, body, message) in [
            ("main.rs", "1\n2\n3", "c1"),
            ("main.rs", "1\n2\n3\n4", "c2"),
            ("lib.rs", "1\n2\n3\n4\n5", "c3"),
        ] {
            std::fs::write(root.join(path), body)?;
            git(&["add", path])?;
            git(&["commit", "--quiet", "-m", message])?;
        }
        Ok(dir)
    }

    fn fixture_scores(rows: &[FileRow]) -> Result<GitScores> {
        let repo = create_test_repo()?;
        compute_git_scores(repo.path(), rows, 100, 100)
            .context("missing scores for fixture history")
    }

    #[test]
    fn test_compute_git_scores_commit_counts() -> Result<()> {
        let rows = vec![make_row("main.rs", 4), make_row("lib.rs", 5)];
        let scores = fixture_scores(&rows)?;

        // main.rs has 2 commits, lib.rs has 1 commit
        assert_eq!(scores.commit_counts.get("main.rs"), Some(&2));
        assert_eq!(scores.commit_counts.get("lib.rs"), Some(&1));
        Ok(())
    }

    #[test]
    fn test_compute_git_scores_hotspots() -> Result<()> {
        let rows = vec![make_row("main.rs", 4), make_row("lib.rs", 5)];
        let scores = fixture_scores(&rows)?;

        // hotspot = lines * commits
        // main.rs: 4 lines * 2 commits = 8
        // lib.rs: 5 lines * 1 commit = 5
        assert_eq!(scores.hotspots.get("main.rs"), Some(&8));
        assert_eq!(scores.hotspots.get("lib.rs"), Some(&5));
        Ok(())
    }

    #[test]
    fn test_compute_git_scores_filters_children() -> Result<()> {
        // Only include child rows - should be filtered out
        let rows = vec![FileRow {
            path: "main.rs".to_string(),
            module: "(root)".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Child, // Child, not Parent
            code: 4,
            comments: 0,
            blanks: 0,
            lines: 4,
            bytes: 40,
            tokens: 20,
        }];
        let scores = fixture_scores(&rows)?;
        assert!(scores.commit_counts.is_empty());
        Ok(())
    }

    #[test]
    fn test_compute_git_scores_non_repo_returns_none() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let rows = vec![];
        // Not a git repo, should return None
        assert!(compute_git_scores(dir.path(), &rows, 100, 100).is_none());
        Ok(())
    }

    // ==================== Mutant killer tests ====================

    #[test]
    fn test_compute_git_scores_returns_some() -> Result<()> {
        // Kills "compute_git_scores -> None" mutant
        let rows = vec![make_row("main.rs", 4)];
        let repo = create_test_repo()?;
        let result = compute_git_scores(repo.path(), &rows, 100, 100);
        assert!(
            result.is_some(),
            "compute_git_scores should return Some for valid git repo"
        );
        Ok(())
    }

    #[test]
    fn test_compute_git_scores_not_default() -> Result<()> {
        // Kills "compute_git_scores -> Some(Default::default())" mutant
        let rows = vec![make_row("main.rs", 4), make_row("lib.rs", 5)];
        let scores = fixture_scores(&rows)?;

        // Scores should not be empty (kills Default::default() mutant)
        assert!(
            !scores.commit_counts.is_empty(),
            "commit_counts should not be empty"
        );
        assert!(!scores.hotspots.is_empty(), "hotspots should not be empty");
        Ok(())
    }

    #[test]
    fn test_commit_count_increment() -> Result<()> {
        // Kills "+= -> -=" mutant on commit counting
        // main.rs has 2 commits, so count must be > 0 (not negative from subtraction)
        let rows = vec![make_row("main.rs", 4)];
        let scores = fixture_scores(&rows)?;

        let count = scores.commit_counts.get("main.rs").copied().unwrap_or(0);
        assert!(count > 0, "commit count must be positive, got {count}");
        assert_eq!(count, 2, "main.rs should have exactly 2 commits");
        Ok(())
    }

    #[test]
    fn test_hotspot_multiplication() -> Result<()> {
        // Kills "lines * commits -> lines + commits" or "lines / commits" mutants
        // main.rs: 4 lines, 2 commits
        // If multiplication: 4 * 2 = 8
        // If addition: 4 + 2 = 6
        // If division: 4 / 2 = 2
        let rows = vec![make_row("main.rs", 4)];
        let scores = fixture_scores(&rows)?;

        let hotspot = scores.hotspots.get("main.rs").copied().unwrap_or(0);
        assert_eq!(
            hotspot, 8,
            "hotspot should be lines * commits = 4 * 2 = 8, got {hotspot}"
        );
        Ok(())
    }

    #[test]
    fn test_filter_only_parent_files() -> Result<()> {
        // Kills "== FileKind::Parent -> != FileKind::Parent" mutant
        // Mix of parent and child rows
        let rows = vec![
            make_row("main.rs", 4), // Parent
            FileRow {
                path: "lib.rs".to_string(),
                module: "(root)".to_string(),
                lang: "Rust".to_string(),
                kind: FileKind::Child, // Child - should be filtered
                code: 5,
                comments: 0,
                blanks: 0,
                lines: 5,
                bytes: 50,
                tokens: 25,
            },
        ];
        let scores = fixture_scores(&rows)?;

        // Only main.rs (Parent) should appear
        assert!(scores.commit_counts.contains_key("main.rs"));
        assert!(
            !scores.commit_counts.contains_key("lib.rs"),
            "Child file lib.rs should be filtered out"
        );
        Ok(())
    }

    #[test]
    fn public_scores_preserve_normalized_worktree_keys() -> Result<()> {
        let rows = [make_row("././main.rs", 4), make_row("./lib.rs", 5)];
        let scores = fixture_scores(&rows)?;
        assert_eq!(scores.commit_counts.get("main.rs"), Some(&2));
        assert_eq!(scores.hotspots.get("main.rs"), Some(&8));
        assert_eq!(scores.commit_counts.get("lib.rs"), Some(&1));
        assert_eq!(scores.hotspots.get("lib.rs"), Some(&5));
        assert_eq!(scores.commit_counts.len(), 2);
        assert_eq!(scores.hotspots.len(), 2);

        // The public API collapses aliases to a single worktree key. Callers
        // supplying an explicit receipt mapping still require a one-to-one join.
        let aliases = [make_row("./main.rs", 4), make_row("main.rs", 4)];
        let scores = fixture_scores(&aliases)?;
        assert_eq!(scores.hotspots.len(), 1);
        assert_eq!(scores.hotspots.get("main.rs"), Some(&8));
        Ok(())
    }

    #[test]
    fn public_scores_respect_native_backslashes() -> Result<()> {
        let rows = [make_row(r".\main.rs", 4)];
        let scores = fixture_scores(&rows)?;
        #[cfg(windows)]
        assert_eq!(scores.hotspots.get("main.rs"), Some(&8));
        #[cfg(not(windows))]
        assert!(scores.hotspots.is_empty());
        Ok(())
    }
}

#[cfg(test)]
mod tests_no_git {
    use super::*;

    #[test]
    fn test_git_scores_struct_default() {
        let scores = GitScores {
            hotspots: BTreeMap::new(),
            commit_counts: BTreeMap::new(),
        };
        assert!(scores.hotspots.is_empty());
        assert!(scores.commit_counts.is_empty());
    }

    #[test]
    fn test_git_scores_struct_with_data() {
        let mut hotspots = BTreeMap::new();
        hotspots.insert("src/main.rs".to_string(), 100);
        hotspots.insert("src/lib.rs".to_string(), 50);
        let mut commit_counts = BTreeMap::new();
        commit_counts.insert("src/main.rs".to_string(), 10);
        commit_counts.insert("src/lib.rs".to_string(), 5);

        let scores = GitScores {
            hotspots,
            commit_counts,
        };

        assert_eq!(scores.hotspots.len(), 2);
        assert_eq!(scores.commit_counts.get("src/main.rs"), Some(&10));
        assert_eq!(scores.hotspots.get("src/lib.rs"), Some(&50));
    }

    #[test]
    fn test_git_scores_btreemap_ordering() {
        let mut hotspots = BTreeMap::new();
        hotspots.insert("z.rs".to_string(), 1);
        hotspots.insert("a.rs".to_string(), 2);
        hotspots.insert("m.rs".to_string(), 3);

        let scores = GitScores {
            hotspots,
            commit_counts: BTreeMap::new(),
        };

        let keys: Vec<&String> = scores.hotspots.keys().collect();
        assert_eq!(keys, vec!["a.rs", "m.rs", "z.rs"]);
    }
}
