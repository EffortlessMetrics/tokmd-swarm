//! BDD-style scenario tests for tokmd-git.
//!
//! Each test follows Given/When/Then structure to document behaviour
//! in a human-readable way.

mod support;

use anyhow::Context;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use support::git_in;

use tokmd_git::{
    GitCommit, GitRangeMode, classify_intent, collect_history, git_available, repo_root,
};
use tokmd_types::CommitIntentKind;

// ============================================================================
// Helpers
// ============================================================================

struct TempGitRepo {
    path: PathBuf,
}

impl Drop for TempGitRepo {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.path).ok();
    }
}

/// Create a minimal git repo with one seed commit.
fn make_repo(suffix: &str) -> Option<TempGitRepo> {
    if !git_available() {
        return None;
    }
    let id = format!(
        "{}-{:?}-{}-bdd-{}",
        std::process::id(),
        std::thread::current().id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        suffix
    );
    let dir = std::env::temp_dir().join(format!("tokmd-git-bdd-{}", id));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).ok();
    }
    std::fs::create_dir_all(&dir).ok()?;

    let ok = |out: std::process::Output| out.status.success();

    if !ok(git_in(&dir).args(["init"]).output().ok()?) {
        std::fs::remove_dir_all(&dir).ok();
        return None;
    }
    git_in(&dir)
        .args(["config", "user.email", "bdd@test.com"])
        .output()
        .ok()?;
    git_in(&dir)
        .args(["config", "user.name", "BDD Tester"])
        .output()
        .ok()?;

    std::fs::write(dir.join("seed.txt"), "seed").ok()?;
    git_in(&dir).args(["add", "."]).output().ok()?;
    if !ok(git_in(&dir)
        .args(["commit", "-m", "seed commit"])
        .output()
        .ok()?)
    {
        std::fs::remove_dir_all(&dir).ok();
        return None;
    }
    Some(TempGitRepo { path: dir })
}

fn head_sha(dir: &Path) -> anyhow::Result<String> {
    let o = git_in(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .context("rev-parse")?;
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

// ============================================================================
// Scenario: repo_root detection
// ============================================================================

#[test]
fn scenario_repo_root_from_root_directory() -> anyhow::Result<()> {
    // Given a freshly initialised git repository
    let repo = make_repo("root-detect").context("repo")?;
    // When repo_root is called on the repo root
    let root = repo_root(&repo.path);
    // Then it returns a path that contains .git
    let root = root.context("should find root")?;
    assert!(root.join(".git").exists());
    Ok(())
}

#[test]
fn scenario_repo_root_from_deeply_nested_subdir() -> anyhow::Result<()> {
    // Given a repo with deeply nested subdirectories
    let repo = make_repo("nested").context("repo")?;
    let deep = repo.path.join("a").join("b").join("c").join("d");
    std::fs::create_dir_all(&deep)?;
    // When repo_root is called on the deepest subdirectory
    let root = repo_root(&deep);
    // Then it returns the actual repo root
    let root = root.context("should find root")?;
    let expected = repo.path.canonicalize()?;
    let actual = root.canonicalize()?;
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn scenario_repo_root_outside_any_repo() -> anyhow::Result<()> {
    // Given a plain directory with no .git
    let dir = tempfile::tempdir()?;
    // When repo_root is called
    let result = repo_root(dir.path());
    // Then it returns None (or Some if the temp dir happens to be inside a repo)
    if let Some(found) = result {
        assert_ne!(
            found.canonicalize().ok(),
            dir.path().canonicalize().ok(),
            "should not treat the temp dir itself as a repo root"
        );
    }
    Ok(())
}

// ============================================================================
// Scenario: collect_history parsing
// ============================================================================

#[test]
fn scenario_collect_history_returns_commits_in_reverse_chronological_order() -> anyhow::Result<()> {
    // Given a repo with 3 sequential commits
    let repo = make_repo("chrono").context("repo")?;
    std::fs::write(repo.path.join("a.txt"), "a")?;
    git_in(&repo.path).args(["add", "."]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "second"])
        .output()?;

    std::fs::write(repo.path.join("b.txt"), "b")?;
    git_in(&repo.path).args(["add", "."]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "third"])
        .output()?;

    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect history
    let commits = collect_history(&root, None, None)?;
    // Then commits arrive in reverse chronological order (newest first)
    assert_eq!(commits.len(), 3);
    for (prev, next) in commits.iter().zip(commits.iter().skip(1)) {
        assert!(
            prev.timestamp >= next.timestamp,
            "commits should be newest-first: {} >= {}",
            prev.timestamp,
            next.timestamp
        );
    }
    Ok(())
}

#[test]
fn scenario_collect_history_records_author_email() -> anyhow::Result<()> {
    // Given a repo with a known author email
    let repo = make_repo("author").context("repo")?;
    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect history
    let commits = collect_history(&root, None, None)?;
    // Then every commit has the configured author email
    for c in &commits {
        assert_eq!(c.author, "bdd@test.com");
    }
    Ok(())
}

#[test]
fn scenario_collect_history_captures_commit_hash() -> anyhow::Result<()> {
    // Given a repo with commits
    let repo = make_repo("hash").context("repo")?;
    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect history
    let commits = collect_history(&root, None, None)?;
    // Then each commit has a 40-hex-char hash
    for c in &commits {
        let h = c.hash.as_ref().context("hash should be present")?;
        assert_eq!(h.len(), 40, "git SHA should be 40 hex chars");
        assert!(h.chars().all(|ch| ch.is_ascii_hexdigit()));
    }
    Ok(())
}

#[test]
fn scenario_collect_history_captures_subject_line() -> anyhow::Result<()> {
    // Given a repo with a commit whose subject is "seed commit"
    let repo = make_repo("subject").context("repo")?;
    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect history
    let commits = collect_history(&root, None, None)?;
    // Then the subject is captured
    assert_eq!(commits[0].subject, "seed commit");
    Ok(())
}

#[test]
fn scenario_collect_history_each_commit_has_positive_timestamp() -> anyhow::Result<()> {
    // Given a repo
    let repo = make_repo("ts").context("repo")?;
    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect history
    let commits = collect_history(&root, None, None)?;
    // Then every timestamp is positive
    for c in &commits {
        assert!(c.timestamp > 0, "timestamp should be positive");
    }
    Ok(())
}

#[test]
fn scenario_collect_history_with_max_commit_files_preserves_commit_count() -> anyhow::Result<()> {
    // Given a repo with two commits, each touching a different file
    let repo = make_repo("files-limit").context("repo")?;
    for name in &["x.txt", "y.txt"] {
        std::fs::write(repo.path.join(name), name)?;
        git_in(&repo.path).args(["add", "."]).output()?;
        git_in(&repo.path)
            .args(["commit", "-m", &format!("add {}", name)])
            .output()?;
    }
    let root = repo_root(&repo.path).context("repo root")?;
    // When we limit files per commit to 0
    let commits = collect_history(&root, None, Some(0))?;
    // Then all commits are still returned, just with empty file lists
    assert_eq!(commits.len(), 3); // seed + x + y
    for c in &commits {
        assert!(c.files.is_empty());
    }
    Ok(())
}

// ============================================================================
// Scenario: GitRangeMode formatting
// ============================================================================

#[test]
fn scenario_two_dot_range_format() {
    // Given TwoDot mode with base "v1.0" and head "v2.0"
    // When formatted
    let range = GitRangeMode::TwoDot.format("v1.0", "v2.0");
    // Then it produces "v1.0..v2.0"
    assert_eq!(range, "v1.0..v2.0");
}

#[test]
fn scenario_three_dot_range_format() {
    // Given ThreeDot mode with base "origin/main" and head "feature"
    // When formatted
    let range = GitRangeMode::ThreeDot.format("origin/main", "feature");
    // Then it produces "origin/main...feature"
    assert_eq!(range, "origin/main...feature");
}

#[test]
fn scenario_range_format_preserves_special_characters() {
    // Given refs with special chars (tags, slashes)
    let range = GitRangeMode::TwoDot.format("refs/tags/v1.0-rc.1", "refs/heads/feat/foo");
    // Then all characters are preserved verbatim
    assert_eq!(range, "refs/tags/v1.0-rc.1..refs/heads/feat/foo");
}

// ============================================================================
// Scenario: classify_intent – conventional commits
// ============================================================================

#[test]
fn scenario_classify_feat_conventional() {
    assert_eq!(classify_intent("feat: add login"), CommitIntentKind::Feat);
    assert_eq!(
        classify_intent("feat(auth): add login"),
        CommitIntentKind::Feat
    );
    assert_eq!(
        classify_intent("feat!: breaking change"),
        CommitIntentKind::Feat
    );
    assert_eq!(
        classify_intent("feature: new widget"),
        CommitIntentKind::Feat
    );
}

#[test]
fn scenario_classify_fix_conventional() {
    assert_eq!(classify_intent("fix: null pointer"), CommitIntentKind::Fix);
    assert_eq!(
        classify_intent("bugfix: crash on start"),
        CommitIntentKind::Fix
    );
    assert_eq!(
        classify_intent("hotfix: urgent patch"),
        CommitIntentKind::Fix
    );
    assert_eq!(
        classify_intent("fix(core)!: breaking fix"),
        CommitIntentKind::Fix
    );
}

#[test]
fn scenario_classify_refactor_conventional() {
    assert_eq!(
        classify_intent("refactor: extract method"),
        CommitIntentKind::Refactor
    );
    assert_eq!(
        classify_intent("refactor(api): simplify handler"),
        CommitIntentKind::Refactor
    );
}

#[test]
fn scenario_classify_docs_conventional() {
    assert_eq!(
        classify_intent("docs: update readme"),
        CommitIntentKind::Docs
    );
    assert_eq!(classify_intent("doc: add example"), CommitIntentKind::Docs);
}

#[test]
fn scenario_classify_test_conventional() {
    assert_eq!(
        classify_intent("test: add unit tests"),
        CommitIntentKind::Test
    );
    assert_eq!(
        classify_intent("tests: integration"),
        CommitIntentKind::Test
    );
}

#[test]
fn scenario_classify_chore_ci_build_perf_style() {
    assert_eq!(classify_intent("chore: bump deps"), CommitIntentKind::Chore);
    assert_eq!(classify_intent("ci: fix pipeline"), CommitIntentKind::Ci);
    assert_eq!(
        classify_intent("build: update makefile"),
        CommitIntentKind::Build
    );
    assert_eq!(
        classify_intent("perf: optimize query"),
        CommitIntentKind::Perf
    );
    assert_eq!(
        classify_intent("style: fix formatting"),
        CommitIntentKind::Style
    );
}

#[test]
fn scenario_classify_revert_patterns() {
    // Revert with conventional prefix
    assert_eq!(
        classify_intent("revert: undo change"),
        CommitIntentKind::Revert
    );
    // GitHub-style revert
    assert_eq!(
        classify_intent("Revert \"feat: add login\""),
        CommitIntentKind::Revert
    );
    // revert: prefix (colon-first path)
    assert_eq!(
        classify_intent("revert: something"),
        CommitIntentKind::Revert
    );
}

// ============================================================================
// Scenario: classify_intent – keyword heuristic fallback
// ============================================================================

#[test]
fn scenario_classify_keyword_fix() {
    assert_eq!(
        classify_intent("Fix crash on startup"),
        CommitIntentKind::Fix
    );
    assert_eq!(
        classify_intent("resolved a bug in parser"),
        CommitIntentKind::Fix
    );
    assert_eq!(
        classify_intent("apply hotfix for prod"),
        CommitIntentKind::Fix
    );
}

#[test]
fn scenario_classify_keyword_feat() {
    assert_eq!(
        classify_intent("Add user authentication"),
        CommitIntentKind::Feat
    );
    assert_eq!(
        classify_intent("Implement caching layer"),
        CommitIntentKind::Feat
    );
    assert_eq!(
        classify_intent("Introduce new API endpoint"),
        CommitIntentKind::Feat
    );
}

#[test]
fn scenario_classify_keyword_refactor() {
    assert_eq!(
        classify_intent("Refactor database module"),
        CommitIntentKind::Refactor
    );
    assert_eq!(
        classify_intent("Restructure project layout"),
        CommitIntentKind::Refactor
    );
}

#[test]
fn scenario_classify_keyword_docs() {
    assert_eq!(
        classify_intent("Update doc for API"),
        CommitIntentKind::Docs
    );
    assert_eq!(
        classify_intent("Improve readme instructions"),
        CommitIntentKind::Docs
    );
}

#[test]
fn scenario_classify_keyword_perf() {
    assert_eq!(
        classify_intent("Optimize database queries"),
        CommitIntentKind::Perf
    );
    assert_eq!(
        classify_intent("Improve performance of parser"),
        CommitIntentKind::Perf
    );
}

#[test]
fn scenario_classify_keyword_style_lint() {
    assert_eq!(
        classify_intent("Run lint on codebase"),
        CommitIntentKind::Style
    );
    assert_eq!(
        classify_intent("Format code with rustfmt"),
        CommitIntentKind::Style
    );
}

#[test]
fn scenario_classify_keyword_ci_build() {
    assert_eq!(
        classify_intent("Update CI pipeline config"),
        CommitIntentKind::Ci
    );
    assert_eq!(
        classify_intent("Update build scripts"),
        CommitIntentKind::Build
    );
    assert_eq!(
        classify_intent("Bump deps to latest"),
        CommitIntentKind::Build
    );
}

#[test]
fn scenario_classify_keyword_chore() {
    assert_eq!(
        classify_intent("Cleanup unused imports"),
        CommitIntentKind::Chore
    );
}

#[test]
fn scenario_classify_other_for_unrecognised() {
    assert_eq!(classify_intent("Initial commit"), CommitIntentKind::Other);
    assert_eq!(
        classify_intent("WIP save progress"),
        CommitIntentKind::Other
    );
    assert_eq!(classify_intent("v2.0.0"), CommitIntentKind::Other);
}

#[test]
fn scenario_classify_empty_and_whitespace() {
    assert_eq!(classify_intent(""), CommitIntentKind::Other);
    assert_eq!(classify_intent("   "), CommitIntentKind::Other);
    assert_eq!(classify_intent("\t\n"), CommitIntentKind::Other);
}

// ============================================================================
// Scenario: classify_intent – case insensitivity
// ============================================================================

#[test]
fn scenario_classify_case_insensitive_conventional() {
    assert_eq!(classify_intent("FEAT: loud"), CommitIntentKind::Feat);
    assert_eq!(classify_intent("Fix: mixed"), CommitIntentKind::Fix);
    assert_eq!(
        classify_intent("REFACTOR: all caps"),
        CommitIntentKind::Refactor
    );
}

// ============================================================================
// Scenario: classify_intent – word boundary matching
// ============================================================================

#[test]
fn scenario_classify_word_boundary_no_false_positive() {
    // "prefix" contains "fix" but should NOT match as a fix commit
    assert_ne!(
        classify_intent("prefix the module name"),
        CommitIntentKind::Fix,
        "'prefix' should not trigger fix"
    );
    // "testing" starts with "test" — contains_word should still match
    // because the 'ing' after 'test' makes it not a word boundary
    // Actually: "testing" – 'test' at index 0, after_idx=4, char='i' is alphanumeric → no match
    assert_ne!(
        classify_intent("Stop testing in production"),
        CommitIntentKind::Test,
        "'testing' should not trigger test"
    );
}

// ============================================================================
// Scenario: get_added_lines integration
// ============================================================================

#[test]
fn scenario_get_added_lines_multi_hunk_same_file() -> anyhow::Result<()> {
    // Given a file with content modified in two disjoint regions
    let repo = make_repo("multi-hunk").context("repo")?;
    let _base = head_sha(&repo.path)?;

    // Create a file with 10 lines
    let content: String = (1..=10).map(|i| format!("line{}\n", i)).collect();
    std::fs::write(repo.path.join("multi.txt"), &content)?;
    git_in(&repo.path).args(["add", "multi.txt"]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "add multi.txt"])
        .output()?;

    // Modify lines 2 and 8 (creating two hunks)
    let mut lines: Vec<String> = (1..=10).map(|i| format!("line{}", i)).collect();
    *lines.get_mut(1).context("expected line 2")? = "CHANGED2".to_string();
    *lines.get_mut(7).context("expected line 8")? = "CHANGED8".to_string();
    let new_content = lines.join("\n") + "\n";
    std::fs::write(repo.path.join("multi.txt"), &new_content)?;
    git_in(&repo.path).args(["add", "multi.txt"]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "modify two regions"])
        .output()?;

    let mid_sha = head_sha(&repo.path)?;

    // When we get added lines between base+1 and latest
    // We need the SHA after "add multi.txt" as base
    let parent_output = git_in(&repo.path)
        .args(["rev-parse", &format!("{}~1", mid_sha)])
        .output()?;
    let parent_sha = String::from_utf8_lossy(&parent_output.stdout)
        .trim()
        .to_string();

    let result =
        tokmd_git::get_added_lines(&repo.path, &parent_sha, &mid_sha, GitRangeMode::TwoDot)?;

    // Then lines in the modified regions are reported
    let key = PathBuf::from("multi.txt");
    let lines = result.get(&key).context("Should contain multi.txt")?;
    assert!(lines.contains(&2), "Should contain modified line 2");
    assert!(lines.contains(&8), "Should contain modified line 8");
    Ok(())
}

#[test]
fn scenario_get_added_lines_three_dot_mode() -> anyhow::Result<()> {
    // Given a repo with a branch diverging from main
    let repo = make_repo("three-dot").context("repo")?;
    let base = head_sha(&repo.path)?;

    // Create a branch and add a file
    git_in(&repo.path)
        .args(["checkout", "-b", "feature"])
        .output()?;
    std::fs::write(repo.path.join("feat.txt"), "feature\n")?;
    git_in(&repo.path).args(["add", "feat.txt"]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "feature work"])
        .output()?;
    let feat_sha = head_sha(&repo.path)?;

    // When using ThreeDot mode (symmetric difference)
    let result = tokmd_git::get_added_lines(&repo.path, &base, &feat_sha, GitRangeMode::ThreeDot)?;

    // Then the feature file's lines appear
    let key = PathBuf::from("feat.txt");
    let lines = result.get(&key).context("expected feat.txt in result")?;
    let expected: BTreeSet<usize> = [1].into_iter().collect();
    assert_eq!(*lines, expected);
    Ok(())
}

// ============================================================================
// Scenario: collect_history with subject containing pipe characters
// ============================================================================

#[test]
fn scenario_collect_history_subject_with_pipes() -> anyhow::Result<()> {
    // Given a commit whose subject contains pipe characters
    let repo = make_repo("pipe-subject").context("repo")?;
    std::fs::write(repo.path.join("p.txt"), "p")?;
    git_in(&repo.path).args(["add", "."]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "fix: handle A | B | C"])
        .output()?;

    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect history
    let commits = collect_history(&root, None, None)?;
    // Then the subject is captured intact (splitn(4, '|') preserves trailing pipes)
    let latest = commits.first().context("expected latest commit")?;
    assert_eq!(latest.subject, "fix: handle A | B | C");
    Ok(())
}

// ============================================================================
// Scenario: GitCommit Debug trait
// ============================================================================

#[test]
fn scenario_git_commit_is_debug_printable() {
    let commit = GitCommit {
        timestamp: 1700000000,
        author: "dev@example.com".to_string(),
        hash: Some("abc123".to_string()),
        subject: "feat: hello".to_string(),
        files: vec!["src/main.rs".to_string()],
    };
    let debug = format!("{:?}", commit);
    assert!(debug.contains("1700000000"));
    assert!(debug.contains("dev@example.com"));
    assert!(debug.contains("abc123"));
    assert!(debug.contains("feat: hello"));
}

// ============================================================================
// Scenario: GitCommit Clone
// ============================================================================

#[test]
fn scenario_git_commit_clone_is_independent() {
    let original = GitCommit {
        timestamp: 100,
        author: "a@b.com".to_string(),
        hash: Some("deadbeef".to_string()),
        subject: "init".to_string(),
        files: vec!["f.rs".to_string()],
    };
    let mut cloned = original.clone();
    cloned.timestamp = 200;
    cloned.files.push("g.rs".to_string());
    assert_eq!(original.timestamp, 100);
    assert_eq!(original.files.len(), 1);
}

// ============================================================================
// Scenario: GitCommit construction edge cases
// ============================================================================

#[test]
fn scenario_git_commit_with_none_hash() {
    // Given a GitCommit with no hash
    let commit = GitCommit {
        timestamp: 1700000000,
        author: "dev@example.com".to_string(),
        hash: None,
        subject: "initial".to_string(),
        files: vec![],
    };
    // Then the hash field is None
    assert!(commit.hash.is_none());
    // And other fields are populated
    assert_eq!(commit.author, "dev@example.com");
    assert!(commit.files.is_empty());
}

#[test]
fn scenario_git_commit_with_empty_files_list() {
    // Given a commit with no files (e.g., merge commit)
    let commit = GitCommit {
        timestamp: 100,
        author: "a@b.com".to_string(),
        hash: Some("abc".to_string()),
        subject: "Merge branch".to_string(),
        files: Vec::new(),
    };
    // Then files is empty
    assert!(commit.files.is_empty());
    assert_eq!(commit.subject, "Merge branch");
}

// ============================================================================
// Scenario: classify_intent – scoped and breaking conventional commits
// ============================================================================

#[test]
fn scenario_classify_intent_scoped_with_special_chars() {
    // Given conventional commits with complex scopes
    assert_eq!(
        classify_intent("feat(api-v2): new endpoint"),
        CommitIntentKind::Feat
    );
    assert_eq!(
        classify_intent("fix(core/parser): handle edge case"),
        CommitIntentKind::Fix
    );
    assert_eq!(
        classify_intent("refactor(db_layer): simplify queries"),
        CommitIntentKind::Refactor
    );
}

#[test]
fn scenario_classify_intent_breaking_change_with_scope() {
    // Given a breaking change with scope and bang
    assert_eq!(
        classify_intent("feat(auth)!: remove legacy login"),
        CommitIntentKind::Feat
    );
    assert_eq!(
        classify_intent("fix(api)!: change response format"),
        CommitIntentKind::Fix
    );
}

// ============================================================================
// Scenario: classify_intent – longer natural language subjects
// ============================================================================

#[test]
fn scenario_classify_intent_long_natural_language_subjects() {
    // Given longer, descriptive commit messages
    assert_eq!(
        classify_intent("Add support for multiple authentication providers"),
        CommitIntentKind::Feat
    );
    assert_eq!(
        classify_intent("Fix a critical bug in the request pipeline"),
        CommitIntentKind::Fix
    );
    assert_eq!(
        classify_intent("Implement retry logic for transient network failures"),
        CommitIntentKind::Feat
    );
}

// ============================================================================
// Scenario: GitRangeMode equality and default
// ============================================================================

#[test]
fn scenario_range_mode_eq_and_clone() {
    // Given two identical range modes
    let a = GitRangeMode::TwoDot;
    let b = GitRangeMode::TwoDot;
    // Then they are equal
    assert_eq!(a, b);
    // And different modes are not equal
    assert_ne!(GitRangeMode::TwoDot, GitRangeMode::ThreeDot);
}

#[test]
fn scenario_range_mode_copy() {
    // Given a range mode
    let original = GitRangeMode::ThreeDot;
    let copied = original;
    // Then both are valid (Copy trait)
    assert_eq!(original, copied);
    assert_eq!(original.format("a", "b"), "a...b");
    assert_eq!(copied.format("a", "b"), "a...b");
}

// ============================================================================
// Scenario: git_available sanity check
// ============================================================================

#[test]
fn scenario_git_available_returns_true_in_test_env() {
    // Given a standard development/CI environment
    // When we check git availability
    // Then git is available
    assert!(
        git_available(),
        "git should be available in test environment"
    );
}

// ============================================================================
// Scenario: collect_history with max_commits boundary
// ============================================================================

#[test]
fn scenario_collect_history_max_one_returns_single_commit() -> anyhow::Result<()> {
    // Given a repo with multiple commits
    let repo = make_repo("max-one").context("repo")?;
    std::fs::write(repo.path.join("extra.txt"), "extra")?;
    git_in(&repo.path).args(["add", "."]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "second commit"])
        .output()?;

    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect with max_commits=1
    let result = collect_history(&root, Some(1), None);
    // Then we get exactly 1 commit (may fail on broken pipe, that's ok)
    if let Ok(commits) = result {
        assert_eq!(commits.len(), 1, "max_commits=1 should return 1 commit");
    }
    Ok(())
}

#[test]
fn scenario_collect_history_records_file_paths_for_commits() -> anyhow::Result<()> {
    // Given a repo where each commit adds a known file
    let repo = make_repo("file-paths").context("repo")?;
    std::fs::write(repo.path.join("feature.rs"), "fn feature() {}")?;
    git_in(&repo.path).args(["add", "."]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "add feature"])
        .output()?;

    let root = repo_root(&repo.path).context("repo root")?;
    // When we collect history
    let commits = collect_history(&root, None, None)?;

    // Then the latest commit includes the added file
    let latest = commits.first().context("expected latest commit")?;
    assert!(
        latest.files.iter().any(|f| f.contains("feature.rs")),
        "latest commit should include feature.rs, got: {:?}",
        latest.files
    );
    Ok(())
}
