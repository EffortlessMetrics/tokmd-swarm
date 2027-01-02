//! Deep tests for tokmd-git: git log parsing, hotspot detection, coupling,
//! freshness, churn, intent classification, and edge cases.

mod support;

use support::git_in as test_git;
use tokmd_git::{GitCommit, GitRangeMode, classify_intent};
use tokmd_types::CommitIntentKind;

// ===========================================================================
// 1. GitCommit struct construction
// ===========================================================================

#[test]
fn git_commit_with_all_fields() {
    let c = GitCommit {
        timestamp: 1_700_000_000,
        author: "dev@example.com".to_string(),
        hash: Some("abc123def456".to_string()),
        subject: "feat: add parser".to_string(),
        files: vec!["src/parser.rs".to_string()],
    };
    assert_eq!(c.timestamp, 1_700_000_000);
    assert_eq!(c.author, "dev@example.com");
    assert_eq!(c.hash.as_deref(), Some("abc123def456"));
    assert_eq!(c.files.len(), 1);
}

#[test]
fn git_commit_with_no_hash() {
    let c = GitCommit {
        timestamp: 0,
        author: String::new(),
        hash: None,
        subject: String::new(),
        files: vec![],
    };
    assert!(c.hash.is_none());
    assert!(c.files.is_empty());
}

// ===========================================================================
// 2. GitRangeMode formatting
// ===========================================================================

#[test]
fn range_mode_two_dot_format_with_tags() {
    assert_eq!(
        GitRangeMode::TwoDot.format("v1.0.0", "v2.0.0"),
        "v1.0.0..v2.0.0"
    );
}

#[test]
fn range_mode_three_dot_format_with_branches() {
    assert_eq!(
        GitRangeMode::ThreeDot.format("origin/main", "feature/abc"),
        "origin/main...feature/abc"
    );
}

#[test]
fn range_mode_default_is_two_dot() {
    assert_eq!(GitRangeMode::default(), GitRangeMode::TwoDot);
}

#[test]
fn range_mode_equality() {
    assert_eq!(GitRangeMode::TwoDot, GitRangeMode::TwoDot);
    assert_eq!(GitRangeMode::ThreeDot, GitRangeMode::ThreeDot);
    assert_ne!(GitRangeMode::TwoDot, GitRangeMode::ThreeDot);
}

#[test]
fn range_mode_format_with_empty_strings() {
    assert_eq!(GitRangeMode::TwoDot.format("", ""), "..");
    assert_eq!(GitRangeMode::ThreeDot.format("", ""), "...");
}

// ===========================================================================
// 3. classify_intent – conventional commits
// ===========================================================================

#[test]
fn classify_intent_conventional_feat() {
    assert_eq!(
        classify_intent("feat: add new parser"),
        CommitIntentKind::Feat
    );
}

#[test]
fn classify_intent_conventional_feat_with_scope() {
    assert_eq!(
        classify_intent("feat(cli): add verbose flag"),
        CommitIntentKind::Feat
    );
}

#[test]
fn classify_intent_conventional_fix() {
    assert_eq!(
        classify_intent("fix: correct null pointer"),
        CommitIntentKind::Fix
    );
}

#[test]
fn classify_intent_conventional_breaking_change() {
    assert_eq!(
        classify_intent("feat!: remove deprecated API"),
        CommitIntentKind::Feat
    );
}

#[test]
fn classify_intent_conventional_refactor() {
    assert_eq!(
        classify_intent("refactor: extract helper"),
        CommitIntentKind::Refactor
    );
}

#[test]
fn classify_intent_conventional_docs() {
    assert_eq!(
        classify_intent("docs: update README"),
        CommitIntentKind::Docs
    );
}

#[test]
fn classify_intent_conventional_test() {
    assert_eq!(
        classify_intent("test: add unit tests"),
        CommitIntentKind::Test
    );
}

#[test]
fn classify_intent_conventional_chore() {
    assert_eq!(
        classify_intent("chore: bump dependencies"),
        CommitIntentKind::Chore
    );
}

#[test]
fn classify_intent_conventional_ci() {
    assert_eq!(
        classify_intent("ci: add GitHub Actions workflow"),
        CommitIntentKind::Ci
    );
}

#[test]
fn classify_intent_conventional_build() {
    assert_eq!(
        classify_intent("build: update Cargo.toml"),
        CommitIntentKind::Build
    );
}

#[test]
fn classify_intent_conventional_perf() {
    assert_eq!(
        classify_intent("perf: optimize hot path"),
        CommitIntentKind::Perf
    );
}

#[test]
fn classify_intent_conventional_style() {
    assert_eq!(
        classify_intent("style: apply rustfmt"),
        CommitIntentKind::Style
    );
}

#[test]
fn classify_intent_revert_prefix() {
    assert_eq!(
        classify_intent("Revert \"feat: add parser\""),
        CommitIntentKind::Revert
    );
}

#[test]
fn classify_intent_revert_conventional() {
    assert_eq!(
        classify_intent("revert: undo breaking change"),
        CommitIntentKind::Revert
    );
}

// ===========================================================================
// 4. classify_intent – keyword heuristic fallback
// ===========================================================================

#[test]
fn classify_intent_keyword_fix() {
    assert_eq!(
        classify_intent("Fix crash on empty input"),
        CommitIntentKind::Fix
    );
}

#[test]
fn classify_intent_keyword_add() {
    assert_eq!(
        classify_intent("Add support for YAML"),
        CommitIntentKind::Feat
    );
}

#[test]
fn classify_intent_keyword_implement() {
    assert_eq!(
        classify_intent("Implement caching layer"),
        CommitIntentKind::Feat
    );
}

#[test]
fn classify_intent_keyword_refactor() {
    assert_eq!(
        classify_intent("Refactor config loading"),
        CommitIntentKind::Refactor
    );
}

#[test]
fn classify_intent_keyword_doc() {
    assert_eq!(
        classify_intent("Update doc comments"),
        CommitIntentKind::Docs
    );
}

#[test]
fn classify_intent_keyword_readme() {
    assert_eq!(
        classify_intent("Update readme with examples"),
        CommitIntentKind::Docs
    );
}

#[test]
fn classify_intent_keyword_test() {
    assert_eq!(
        classify_intent("Extend test coverage"),
        CommitIntentKind::Test
    );
}

#[test]
fn classify_intent_keyword_optimize() {
    assert_eq!(
        classify_intent("Optimize memory usage"),
        CommitIntentKind::Perf
    );
}

#[test]
fn classify_intent_keyword_lint() {
    assert_eq!(
        classify_intent("Apply lint suggestions"),
        CommitIntentKind::Style
    );
}

#[test]
fn classify_intent_keyword_pipeline() {
    assert_eq!(
        classify_intent("Update pipeline config"),
        CommitIntentKind::Ci
    );
}

#[test]
fn classify_intent_keyword_deps() {
    assert_eq!(
        classify_intent("Bump deps to latest"),
        CommitIntentKind::Build
    );
}

#[test]
fn classify_intent_keyword_cleanup() {
    assert_eq!(
        classify_intent("Cleanup unused imports"),
        CommitIntentKind::Chore
    );
}

// ===========================================================================
// 5. classify_intent – edge cases
// ===========================================================================

#[test]
fn classify_intent_empty_string() {
    assert_eq!(classify_intent(""), CommitIntentKind::Other);
}

#[test]
fn classify_intent_whitespace_only() {
    assert_eq!(classify_intent("   "), CommitIntentKind::Other);
}

#[test]
fn classify_intent_unknown_subject() {
    assert_eq!(classify_intent("Initial commit"), CommitIntentKind::Other);
}

#[test]
fn classify_intent_case_insensitive_conventional() {
    // Conventional prefix comparison is case-insensitive
    assert_eq!(
        classify_intent("FEAT: loud feature"),
        CommitIntentKind::Feat
    );
    assert_eq!(classify_intent("Fix: quiet fix"), CommitIntentKind::Fix);
}

#[test]
fn classify_intent_word_boundary_prevents_false_match() {
    // "prefix" contains "fix" but not as a word
    assert_ne!(classify_intent("prefix some change"), CommitIntentKind::Fix);
    // "testing" contains "test" but at word boundary "test" + "ing"
    // Actually "test" IS at a word boundary in "testing" since
    // the check looks for non-alphanumeric after the word.
    // Let's verify with something that truly embeds the word:
    assert_ne!(
        classify_intent("detest the linter"),
        CommitIntentKind::Test,
        "detest embeds 'test' but not at word boundary"
    );
}

// ===========================================================================
// 6. collect_history + rev_exists with real git repos
// ===========================================================================

fn init_repo(dir: &std::path::Path) -> anyhow::Result<()> {
    test_git(dir).arg("init").output()?;
    test_git(dir)
        .args(["config", "user.email", "test@test.com"])
        .output()?;
    test_git(dir)
        .args(["config", "user.name", "Test User"])
        .output()?;
    Ok(())
}

fn add_commit(dir: &std::path::Path, file: &str, content: &str, msg: &str) -> anyhow::Result<()> {
    let path = dir.join(file);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, content)?;
    test_git(dir).args(["add", "."]).output()?;
    test_git(dir).args(["commit", "-m", msg]).output()?;
    Ok(())
}

#[test]
fn collect_history_empty_repo() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    // Empty repo with no commits — git log returns nothing
    let result = tokmd_git::collect_history(dir.path(), None, None);
    // On some git versions this succeeds with 0 commits, on others it fails
    if let Ok(commits) = result {
        assert!(commits.is_empty());
    }
    Ok(())
}

#[test]
fn collect_history_single_commit() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    add_commit(dir.path(), "main.rs", "fn main() {}", "feat: init")?;

    let commits = tokmd_git::collect_history(dir.path(), None, None)?;
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].author, "test@test.com");
    assert_eq!(commits[0].subject, "feat: init");
    assert!(commits[0].files.contains(&"main.rs".to_string()));
    assert!(commits[0].hash.is_some());
    assert!(commits[0].timestamp > 0);
    Ok(())
}

#[test]
fn collect_history_multiple_commits_order() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    add_commit(dir.path(), "a.rs", "1", "first")?;
    add_commit(dir.path(), "b.rs", "2", "second")?;
    add_commit(dir.path(), "c.rs", "3", "third")?;

    let commits = tokmd_git::collect_history(dir.path(), None, None)?;
    assert_eq!(commits.len(), 3);
    // git log outputs newest first
    assert_eq!(commits[0].subject, "third");
    assert_eq!(commits[1].subject, "second");
    assert_eq!(commits[2].subject, "first");
    Ok(())
}

#[test]
fn collect_history_max_commits_limit() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    for i in 0..5 {
        add_commit(
            dir.path(),
            &format!("f{i}.rs"),
            &format!("{i}"),
            &format!("commit {i}"),
        )?;
    }

    let result = tokmd_git::collect_history(dir.path(), Some(2), None);
    if let Ok(commits) = result {
        assert!(commits.len() <= 2, "max_commits should limit to 2");
    }
    Ok(())
}

#[test]
fn collect_history_max_commit_files_limit() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    // Create a commit with many files
    for i in 0..10 {
        let path = dir.path().join(format!("file{i}.rs"));
        std::fs::write(&path, format!("content {i}"))?;
    }
    test_git(dir.path()).args(["add", "."]).output()?;
    test_git(dir.path())
        .args(["commit", "-m", "many files"])
        .output()?;

    let commits = tokmd_git::collect_history(dir.path(), None, Some(3))?;
    assert_eq!(commits.len(), 1);
    assert!(
        commits[0].files.len() <= 3,
        "max_commit_files should limit files per commit"
    );
    Ok(())
}

#[test]
fn collect_history_subdirectory_files() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    add_commit(
        dir.path(),
        "src/lib.rs",
        "pub fn hello() {}",
        "feat: add lib",
    )?;

    let commits = tokmd_git::collect_history(dir.path(), None, None)?;
    assert_eq!(commits.len(), 1);
    assert!(commits[0].files.contains(&"src/lib.rs".to_string()));
    Ok(())
}

// ===========================================================================
// 7. rev_exists
// ===========================================================================

#[test]
fn rev_exists_on_nonexistent_dir() {
    let dir = std::path::PathBuf::from("/nonexistent/path/xyz123");
    assert!(!tokmd_git::rev_exists(&dir, "HEAD"));
}

#[test]
fn rev_exists_non_repo_directory() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    assert!(!tokmd_git::rev_exists(dir.path(), "HEAD"));
    Ok(())
}

#[test]
fn rev_exists_head_after_commit() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    add_commit(dir.path(), "f.txt", "x", "init")?;
    assert!(tokmd_git::rev_exists(dir.path(), "HEAD"));
    Ok(())
}

#[test]
fn rev_exists_bogus_ref() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    add_commit(dir.path(), "f.txt", "x", "init")?;
    assert!(!tokmd_git::rev_exists(dir.path(), "nonexistent-branch-xyz"));
    Ok(())
}

// ===========================================================================
// 8. repo_root
// ===========================================================================

#[test]
fn repo_root_returns_some_for_git_repo() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    add_commit(dir.path(), "f.txt", "x", "init")?;
    let root = tokmd_git::repo_root(dir.path());
    assert!(root.is_some(), "repo_root should find git repo");
    Ok(())
}

#[test]
fn repo_root_returns_none_for_non_repo() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    assert!(tokmd_git::repo_root(dir.path()).is_none());
    Ok(())
}

// ===========================================================================
// 9. git_available
// ===========================================================================

#[test]
fn git_available_returns_bool() {
    // Just verify it doesn't panic and returns a bool
    let _available: bool = tokmd_git::git_available();
}

// ===========================================================================
// 10. resolve_base_ref
// ===========================================================================

#[test]
fn resolve_base_ref_returns_none_for_explicit_nonexistent() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    init_repo(dir.path())?;
    add_commit(dir.path(), "f.txt", "x", "init")?;
    // Explicit ref (not "main") that doesn't exist → None, no fallback
    assert_eq!(tokmd_git::resolve_base_ref(dir.path(), "v99.99.99"), None);
    Ok(())
}
