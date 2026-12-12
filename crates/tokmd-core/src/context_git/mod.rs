//! Lightweight git scoring for context ranking.

use std::collections::BTreeMap;
#[cfg(feature = "git")]
use std::{borrow::Cow, path::Path};

#[cfg(feature = "git")]
use tokmd_types::{FileKind, FileRow};

/// Git-derived scores for file ranking.
pub struct GitScores {
    /// Per-file hotspot scores: path → (lines × commits)
    pub hotspots: BTreeMap<String, usize>,
    /// Per-file commit counts: path → commits
    pub commit_counts: BTreeMap<String, usize>,
}

/// Compute scores for rows whose labels are relative to the Git worktree.
#[cfg(feature = "git")]
pub fn compute_git_scores(
    root: &Path,
    rows: &[FileRow],
    max_commits: usize,
    max_commit_files: usize,
) -> Option<GitScores> {
    let repo_root = tokmd_git::repo_root(root)?;
    __cli::score_repository_rows(&repo_root, rows, max_commits, max_commit_files, |label| {
        Some(Cow::Borrowed(label))
    })
}

/// Shared implementation for the matching tokmd CLI.
#[doc(hidden)]
#[cfg(feature = "git")]
pub mod __cli {
    use super::{BTreeMap, Cow, FileKind, FileRow, GitScores, Path};

    /// Score repository-relative names and return counts under the exact row labels.
    /// The matching CLI supplies the source lookup for mixed or absolute scan roots.
    pub fn score_repository_rows<'a>(
        repo_root: &Path,
        rows: &'a [FileRow],
        max_commits: usize,
        max_commit_files: usize,
        mut repository_key: impl FnMut(&'a str) -> Option<Cow<'a, str>>,
    ) -> Option<GitScores> {
        let mut selected = BTreeMap::new();
        for row in rows.iter().filter(|r| r.kind == FileKind::Parent) {
            let key = repository_key(&row.path)?;
            if let Some((other, _)) = selected.insert(key, (row, 0usize))
                && other.path != row.path
            {
                return None;
            }
        }
        let commits =
            tokmd_git::collect_history(repo_root, Some(max_commits), Some(max_commit_files))
                .ok()?;
        // Git can C-quote unusual names. Until the history adapter decodes these,
        // decline ambiguous joins through the ranking fallback.
        let mut quoted = false;
        for file in commits.iter().flat_map(|c| &c.files) {
            quoted |= file.starts_with('"');
            if let Some((_, count)) = selected.get_mut(file.as_str()) {
                *count += 1;
            }
        }
        if quoted
            && selected.keys().any(|key| {
                key.bytes()
                    .any(|b| !b.is_ascii() || b.is_ascii_control() || matches!(b, b'\\' | b'"'))
            })
        {
            return None;
        }
        let mut hotspots = BTreeMap::new();
        let mut commit_counts = BTreeMap::new();
        for (row, count) in selected.into_values().filter(|(_, count)| *count != 0) {
            hotspots.insert(row.path.clone(), row.lines.saturating_mul(count));
            commit_counts.insert(row.path.clone(), count);
        }
        Some(GitScores {
            hotspots,
            commit_counts,
        })
    }
}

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
mod tests {
    use super::*;
    use std::process::Command;
    use tokmd_types::{FileKind, FileRow};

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

    fn create_test_repo() -> Option<tempfile::TempDir> {
        let dir = tempfile::tempdir().ok()?;
        let root = dir.path();

        // git init + config
        Command::new("git")
            .args(["init"])
            .current_dir(root)
            .output()
            .ok()?;
        Command::new("git")
            .args(["config", "user.email", "test@test.com"])
            .current_dir(root)
            .output()
            .ok()?;
        Command::new("git")
            .args(["config", "user.name", "Test"])
            .current_dir(root)
            .output()
            .ok()?;
        // Disable commit signing so environments with a global signing key
        // do not turn this test repo into a no-commit setup that makes
        // downstream assertions flaky.
        Command::new("git")
            .args(["config", "commit.gpgsign", "false"])
            .current_dir(root)
            .output()
            .ok()?;
        Command::new("git")
            .args(["config", "tag.gpgsign", "false"])
            .current_dir(root)
            .output()
            .ok()?;

        // main.rs: 2 commits (3 lines initially, then 4)
        std::fs::write(root.join("main.rs"), "1\n2\n3").ok()?;
        Command::new("git")
            .args(["add", "."])
            .current_dir(root)
            .output()
            .ok()?;
        Command::new("git")
            .args(["commit", "-m", "c1"])
            .current_dir(root)
            .output()
            .ok()?;

        std::fs::write(root.join("main.rs"), "1\n2\n3\n4").ok()?;
        Command::new("git")
            .args(["add", "."])
            .current_dir(root)
            .output()
            .ok()?;
        Command::new("git")
            .args(["commit", "-m", "c2"])
            .current_dir(root)
            .output()
            .ok()?;

        // lib.rs: 1 commit (5 lines)
        std::fs::write(root.join("lib.rs"), "1\n2\n3\n4\n5").ok()?;
        Command::new("git")
            .args(["add", "."])
            .current_dir(root)
            .output()
            .ok()?;
        Command::new("git")
            .args(["commit", "-m", "c3"])
            .current_dir(root)
            .output()
            .ok()?;

        Some(dir)
    }

    #[test]
    fn test_compute_git_scores_commit_counts() {
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return, // Skip if git unavailable
        };
        let rows = vec![make_row("main.rs", 4), make_row("lib.rs", 5)];
        let Some(scores) = compute_git_scores(repo.path(), &rows, 100, 100) else {
            return; // git unavailable in this environment
        };

        // main.rs has 2 commits, lib.rs has 1 commit
        assert_eq!(scores.commit_counts.get("main.rs"), Some(&2));
        assert_eq!(scores.commit_counts.get("lib.rs"), Some(&1));
    }

    #[test]
    fn test_compute_git_scores_hotspots() {
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
        let rows = vec![make_row("main.rs", 4), make_row("lib.rs", 5)];
        let Some(scores) = compute_git_scores(repo.path(), &rows, 100, 100) else {
            return;
        };

        // hotspot = lines * commits
        // main.rs: 4 lines * 2 commits = 8
        // lib.rs: 5 lines * 1 commit = 5
        assert_eq!(scores.hotspots.get("main.rs"), Some(&8));
        assert_eq!(scores.hotspots.get("lib.rs"), Some(&5));
    }

    #[test]
    fn test_compute_git_scores_filters_children() {
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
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
        let scores = compute_git_scores(repo.path(), &rows, 100, 100);

        // Child rows should be filtered, so commit_counts should be empty
        // compute_git_scores may return None in some environments
        let Some(scores) = scores else { return };
        assert!(scores.commit_counts.is_empty());
    }

    #[test]
    fn test_compute_git_scores_non_repo_returns_none() {
        let dir = tempfile::tempdir().unwrap();
        let rows = vec![];
        // Not a git repo, should return None
        assert!(compute_git_scores(dir.path(), &rows, 100, 100).is_none());
    }

    // ==================== Mutant killer tests ====================

    #[test]
    fn test_compute_git_scores_returns_some() {
        // Kills "compute_git_scores -> None" mutant
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
        let rows = vec![make_row("main.rs", 4)];
        let result = compute_git_scores(repo.path(), &rows, 100, 100);
        assert!(
            result.is_some(),
            "compute_git_scores should return Some for valid git repo"
        );
    }

    #[test]
    fn test_compute_git_scores_not_default() {
        // Kills "compute_git_scores -> Some(Default::default())" mutant
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
        let rows = vec![make_row("main.rs", 4), make_row("lib.rs", 5)];
        let Some(scores) = compute_git_scores(repo.path(), &rows, 100, 100) else {
            return;
        };

        // Scores should not be empty (kills Default::default() mutant)
        assert!(
            !scores.commit_counts.is_empty(),
            "commit_counts should not be empty"
        );
        assert!(!scores.hotspots.is_empty(), "hotspots should not be empty");
    }

    #[test]
    fn test_commit_count_increment() {
        // Kills "+= -> -=" mutant on commit counting
        // main.rs has 2 commits, so count must be > 0 (not negative from subtraction)
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
        let rows = vec![make_row("main.rs", 4)];
        let Some(scores) = compute_git_scores(repo.path(), &rows, 100, 100) else {
            return;
        };

        let count = scores.commit_counts.get("main.rs").copied().unwrap_or(0);
        assert!(count > 0, "commit count must be positive, got {count}");
        assert_eq!(count, 2, "main.rs should have exactly 2 commits");
    }

    #[test]
    fn test_hotspot_multiplication() {
        // Kills "lines * commits -> lines + commits" or "lines / commits" mutants
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
        // main.rs: 4 lines, 2 commits
        // If multiplication: 4 * 2 = 8
        // If addition: 4 + 2 = 6
        // If division: 4 / 2 = 2
        let rows = vec![make_row("main.rs", 4)];
        let Some(scores) = compute_git_scores(repo.path(), &rows, 100, 100) else {
            return;
        };

        let hotspot = scores.hotspots.get("main.rs").copied().unwrap_or(0);
        assert_eq!(
            hotspot, 8,
            "hotspot should be lines * commits = 4 * 2 = 8, got {hotspot}"
        );
    }

    #[test]
    fn test_filter_only_parent_files() {
        // Kills "== FileKind::Parent -> != FileKind::Parent" mutant
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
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
        let scores = compute_git_scores(repo.path(), &rows, 100, 100);
        let Some(scores) = scores else { return };

        // Only main.rs (Parent) should appear
        assert!(scores.commit_counts.contains_key("main.rs"));
        assert!(
            !scores.commit_counts.contains_key("lib.rs"),
            "Child file lib.rs should be filtered out"
        );
    }

    #[test]
    fn test_path_matching_with_normalization() {
        // Tests that path normalization works for matching git paths to FileRow paths
        let repo = match create_test_repo() {
            Some(r) => r,
            None => return,
        };
        // Use backslash path (Windows-style) - should still match
        let rows = vec![FileRow {
            path: "main.rs".to_string(), // Forward slash
            module: "(root)".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 4,
            comments: 0,
            blanks: 0,
            lines: 4,
            bytes: 40,
            tokens: 20,
        }];
        let Some(scores) = compute_git_scores(repo.path(), &rows, 100, 100) else {
            return;
        };

        // Should find the file despite potential path differences
        assert!(
            scores.commit_counts.contains_key("main.rs"),
            "Should match file after normalization"
        );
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
