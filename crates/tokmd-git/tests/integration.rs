//! Integration tests for tokmd-git crate.
//!
//! These tests create a temporary git repository to test the git functions,
//! ensuring they work even when the test is run from a non-git directory
//! (e.g., during mutation testing).

mod support;

use anyhow::Context;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::git_in;
use tokmd_git::{GitRangeMode, collect_history, get_added_lines, git_available, repo_root};

/// Run `git rev-parse HEAD` in the given directory and return the SHA.
fn get_head_sha(dir: &Path) -> anyhow::Result<String> {
    let output = git_in(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .context("git rev-parse HEAD should succeed")?;
    assert!(output.status.success(), "git rev-parse HEAD failed");
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Create an empty initialized git repository with one seed commit.
fn init_test_repo(suffix: &str) -> Option<TempGitRepo> {
    if !git_available() {
        return None;
    }

    let unique_id = format!(
        "{}-{:?}-{}-{}",
        std::process::id(),
        std::thread::current().id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        suffix
    );
    let temp_dir = std::env::temp_dir().join(format!("tokmd-git-test-{}", unique_id));

    if temp_dir.exists() {
        std::fs::remove_dir_all(&temp_dir).ok();
    }

    std::fs::create_dir_all(&temp_dir).ok()?;

    let status = git_in(&temp_dir).args(["init"]).output().ok()?;
    if !status.status.success() {
        std::fs::remove_dir_all(&temp_dir).ok();
        return None;
    }

    git_in(&temp_dir)
        .args(["config", "user.email", "test@example.com"])
        .output()
        .ok()?;
    git_in(&temp_dir)
        .args(["config", "user.name", "Test User"])
        .output()
        .ok()?;

    // Seed commit so HEAD exists
    std::fs::write(temp_dir.join("README.md"), "initial").ok()?;
    git_in(&temp_dir).args(["add", "README.md"]).output().ok()?;
    let commit = git_in(&temp_dir)
        .args(["commit", "-m", "Initial commit"])
        .output()
        .ok()?;
    if !commit.status.success() {
        std::fs::remove_dir_all(&temp_dir).ok();
        return None;
    }

    Some(TempGitRepo { path: temp_dir })
}

/// Helper to create a temporary git repository with some commits.
fn create_test_repo() -> Option<TempGitRepo> {
    if !git_available() {
        return None;
    }

    // Use thread ID and a random number to avoid conflicts between concurrent tests
    let unique_id = format!(
        "{}-{:?}-{}",
        std::process::id(),
        std::thread::current().id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let temp_dir = std::env::temp_dir().join(format!("tokmd-git-test-{}", unique_id));

    // Clean up any existing directory first
    if temp_dir.exists() {
        std::fs::remove_dir_all(&temp_dir).ok();
    }

    std::fs::create_dir_all(&temp_dir).ok()?;

    // Initialize git repo
    let status = git_in(&temp_dir).args(["init"]).output().ok()?;
    if !status.status.success() {
        std::fs::remove_dir_all(&temp_dir).ok();
        return None;
    }

    // Configure git user for commits
    git_in(&temp_dir)
        .args(["config", "user.email", "test@example.com"])
        .output()
        .ok()?;
    git_in(&temp_dir)
        .args(["config", "user.name", "Test User"])
        .output()
        .ok()?;
    // Disable commit signing so a host-global signing config can't break
    // this fixture's ability to record commits.
    git_in(&temp_dir)
        .args(["config", "commit.gpgsign", "false"])
        .output()
        .ok()?;
    git_in(&temp_dir)
        .args(["config", "tag.gpgsign", "false"])
        .output()
        .ok()?;

    // Create first commit with a file
    let file1 = temp_dir.join("file1.txt");
    std::fs::write(&file1, "content1").ok()?;
    git_in(&temp_dir).args(["add", "file1.txt"]).output().ok()?;
    let commit1 = git_in(&temp_dir)
        .args(["commit", "-m", "First commit"])
        .output()
        .ok()?;
    if !commit1.status.success() {
        std::fs::remove_dir_all(&temp_dir).ok();
        return None;
    }

    // Create second commit with another file
    let file2 = temp_dir.join("file2.txt");
    std::fs::write(&file2, "content2").ok()?;
    git_in(&temp_dir).args(["add", "file2.txt"]).output().ok()?;
    git_in(&temp_dir)
        .args(["commit", "-m", "Second commit"])
        .output()
        .ok()?;

    // Create third commit modifying existing file
    std::fs::write(&file1, "modified content").ok()?;
    git_in(&temp_dir).args(["add", "file1.txt"]).output().ok()?;
    git_in(&temp_dir)
        .args(["commit", "-m", "Third commit"])
        .output()
        .ok()?;

    Some(TempGitRepo { path: temp_dir })
}

/// RAII wrapper for cleanup of temp git repo.
struct TempGitRepo {
    path: PathBuf,
}

impl Drop for TempGitRepo {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.path).ok();
    }
}

/// Test that git_available returns true when git is installed.
/// This test assumes git is available in the test environment.
#[test]
fn test_git_available_returns_true() {
    // On CI and dev machines, git should be available
    assert!(
        git_available(),
        "git should be available in the test environment"
    );
}

/// Test that repo_root returns a valid path for a git repository.
#[test]
fn test_repo_root_returns_path_for_valid_repo() -> anyhow::Result<()> {
    let repo = create_test_repo().context("Should create test repo")?;

    let root = repo_root(&repo.path);
    let root_path = root.context("repo_root should return Some for a valid git repository")?;
    assert!(root_path.exists(), "repo root should exist on disk");
    assert!(
        root_path.join(".git").exists(),
        "repo root should contain .git directory"
    );
    Ok(())
}

/// Test that repo_root returns None for a non-repository path.
#[test]
fn test_repo_root_returns_none_for_non_repo() {
    // Create a directory that is definitely not a git repo
    let non_repo_path =
        std::env::temp_dir().join(format!("tokmd-test-not-a-repo-{}", std::process::id()));
    std::fs::create_dir_all(&non_repo_path).ok();

    // Ensure no .git directory exists
    let git_dir = non_repo_path.join(".git");
    if git_dir.exists() {
        std::fs::remove_dir_all(&git_dir).ok();
    }

    let root = repo_root(&non_repo_path);

    // If the temp directory itself is inside a git repo, this might return Some
    // So we check that if it returns Some, it's not the non_repo_path itself
    if let Some(found_root) = root {
        // The found root should not be our test directory
        assert_ne!(
            found_root, non_repo_path,
            "repo_root should not return the test directory as a git root"
        );
    }

    // Clean up
    std::fs::remove_dir_all(&non_repo_path).ok();
}

/// Test that collect_history returns commits for a git repository.
#[test]
fn test_collect_history_returns_commits() -> anyhow::Result<()> {
    let repo = create_test_repo().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    // Use None for max_commits to read all output
    let commits =
        collect_history(&root, None, None).context("Should collect history successfully")?;

    assert!(!commits.is_empty(), "repo should have commits");
    assert_eq!(commits.len(), 3, "Should have 3 commits");

    // Verify commit structure - all commits should have valid timestamps
    for commit in &commits {
        assert!(commit.timestamp > 0, "Commit should have valid timestamp");
        assert!(
            !commit.author.is_empty(),
            "Commit should have non-empty author"
        );
    }
    Ok(())
}

/// Test that repo_root result contains the actual path, not just empty.
#[test]
fn test_repo_root_path_is_not_empty() -> anyhow::Result<()> {
    let repo = create_test_repo().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    // The path should not be empty
    assert!(
        !root.as_os_str().is_empty(),
        "repo root path should not be empty"
    );

    // It should be a real directory
    assert!(root.is_dir(), "repo root should be a directory");
    Ok(())
}

/// Test commit has files.
#[test]
fn test_commits_have_files() -> anyhow::Result<()> {
    let repo = create_test_repo().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    // Get all commits
    let commits = collect_history(&root, None, None).context("Should collect history")?;

    // All commits in our test repo should have files
    for commit in &commits {
        assert!(
            !commit.files.is_empty(),
            "Each commit should have associated files"
        );
    }
    Ok(())
}

/// Test that history collection fails gracefully for non-existent path.
#[test]
fn test_collect_history_fails_for_invalid_path() {
    let invalid_path = Path::new("/this/path/does/not/exist/anywhere/tokmd-test");

    let result = collect_history(invalid_path, None, None);

    // Should fail because the path doesn't exist
    assert!(
        result.is_err(),
        "collect_history should fail for invalid path"
    );
}

/// Test that repo_root returns the correct path for a subdirectory.
#[test]
fn test_repo_root_from_subdirectory() -> anyhow::Result<()> {
    let repo = create_test_repo().context("Should create test repo")?;

    // Create a subdirectory
    let subdir = repo.path.join("subdir");
    std::fs::create_dir_all(&subdir).ok();

    let root = repo_root(&subdir);
    let root_path = root.context("repo_root should return Some for subdirectory of git repo")?;
    // Normalize paths for comparison
    let expected = repo.path.canonicalize().ok();
    let actual = root_path.canonicalize().ok();

    assert_eq!(
        expected, actual,
        "repo_root should return the repo root, not the subdirectory"
    );
    Ok(())
}

/// A fulfilled commit limit succeeds even when Git has unconsumed history.
#[test]
fn test_max_commits_exact_limit() -> anyhow::Result<()> {
    let repo = create_test_repo().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    let commits = collect_history(&root, Some(3), None).context("Should collect history")?;
    assert_eq!(commits.len(), 3);
    let commits = collect_history(&root, Some(10), None).context("Should collect history")?;
    assert_eq!(commits.len(), 3);

    let commits = collect_history(&root, Some(2), None)?;
    assert_eq!(commits.len(), 2);
    Ok(())
}

/// Helper to create a repo with commits having multiple files.
fn create_test_repo_with_multi_file_commits() -> Option<TempGitRepo> {
    if !git_available() {
        return None;
    }

    let unique_id = format!(
        "{}-{:?}-{}-multifile",
        std::process::id(),
        std::thread::current().id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let temp_dir = std::env::temp_dir().join(format!("tokmd-git-test-{}", unique_id));

    if temp_dir.exists() {
        std::fs::remove_dir_all(&temp_dir).ok();
    }

    std::fs::create_dir_all(&temp_dir).ok()?;

    // Initialize git repo
    let status = git_in(&temp_dir).args(["init"]).output().ok()?;
    if !status.status.success() {
        std::fs::remove_dir_all(&temp_dir).ok();
        return None;
    }

    // Configure git user for commits
    git_in(&temp_dir)
        .args(["config", "user.email", "test@example.com"])
        .output()
        .ok()?;
    git_in(&temp_dir)
        .args(["config", "user.name", "Test User"])
        .output()
        .ok()?;
    // Disable commit signing so a host-global signing config can't break
    // this fixture's ability to record commits.
    git_in(&temp_dir)
        .args(["config", "commit.gpgsign", "false"])
        .output()
        .ok()?;
    git_in(&temp_dir)
        .args(["config", "tag.gpgsign", "false"])
        .output()
        .ok()?;

    // Create a commit with 5 files
    for i in 1..=5 {
        let file = temp_dir.join(format!("file{}.txt", i));
        std::fs::write(&file, format!("content{}", i)).ok()?;
    }
    git_in(&temp_dir).args(["add", "."]).output().ok()?;
    let commit_result = git_in(&temp_dir)
        .args(["commit", "-m", "Commit with 5 files"])
        .output()
        .ok()?;
    if !commit_result.status.success() {
        std::fs::remove_dir_all(&temp_dir).ok();
        return None;
    }

    Some(TempGitRepo { path: temp_dir })
}

/// Test that max_commit_files limit is respected exactly.
/// If we ask for max 2 files per commit, a commit with 5 files should only show 2.
#[test]
fn test_max_commit_files_exact_limit() -> anyhow::Result<()> {
    let repo = create_test_repo_with_multi_file_commits().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    // The commit has 5 files. If we limit to 2, we should get exactly 2 files.
    let commits =
        collect_history(&root, None, Some(2)).context("Should collect history with file limit")?;

    assert_eq!(commits.len(), 1, "Should have exactly 1 commit");

    let commit = commits.first().context("expected first commit")?;
    assert_eq!(
        commit.files.len(),
        2,
        "Commit should have exactly 2 files when max_commit_files=2, got: {:?}",
        commit.files
    );
    Ok(())
}

/// Test that max_commit_files limit of 1 gives exactly 1 file.
#[test]
fn test_max_commit_files_limit_one() -> anyhow::Result<()> {
    let repo = create_test_repo_with_multi_file_commits().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    // The commit has 5 files. If we limit to 1, we should get exactly 1 file.
    let commits =
        collect_history(&root, None, Some(1)).context("Should collect history with file limit")?;

    assert_eq!(commits.len(), 1, "Should have exactly 1 commit");

    let commit = commits.first().context("expected first commit")?;
    assert_eq!(
        commit.files.len(),
        1,
        "Commit should have exactly 1 file when max_commit_files=1, got: {:?}",
        commit.files
    );
    Ok(())
}

/// Test that max_commit_files=0 gives 0 files.
#[test]
fn test_max_commit_files_limit_zero() -> anyhow::Result<()> {
    let repo = create_test_repo_with_multi_file_commits().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    // The commit has 5 files. If we limit to 0, we should get 0 files.
    let commits =
        collect_history(&root, None, Some(0)).context("Should collect history with file limit")?;

    assert_eq!(commits.len(), 1, "Should have exactly 1 commit");

    let commit = commits.first().context("expected first commit")?;
    assert_eq!(
        commit.files.len(),
        0,
        "Commit should have 0 files when max_commit_files=0, got: {:?}",
        commit.files
    );
    Ok(())
}

/// Test that without file limit, all files are returned.
#[test]
fn test_no_max_commit_files_returns_all() -> anyhow::Result<()> {
    let repo = create_test_repo_with_multi_file_commits().context("Should create test repo")?;
    let root = repo_root(&repo.path).context("Should find repo root")?;

    // Without file limit, we should get all 5 files
    let commits = collect_history(&root, None, None).context("Should collect history")?;

    assert_eq!(commits.len(), 1, "Should have exactly 1 commit");

    let commit = commits.first().context("expected first commit")?;
    assert_eq!(
        commit.files.len(),
        5,
        "Commit should have all 5 files when no limit, got: {:?}",
        commit.files
    );
    Ok(())
}

// ============================================================================
// get_added_lines tests
// ============================================================================

/// Modifying a file between two commits produces correct added line numbers.
#[test]
fn test_get_added_lines_single_file() -> anyhow::Result<()> {
    let repo = init_test_repo("added-single").context("Should create test repo")?;
    let base_sha = get_head_sha(&repo.path)?;

    // Replace README.md content so the diff shows 3 added lines
    std::fs::write(repo.path.join("README.md"), "line1\nline2\nline3\n")?;
    git_in(&repo.path).args(["add", "README.md"]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "modify readme"])
        .output()?;
    let head_sha = get_head_sha(&repo.path)?;

    let result = get_added_lines(&repo.path, &base_sha, &head_sha, GitRangeMode::TwoDot)
        .context("get_added_lines should succeed")?;

    let lines = result.get(&PathBuf::from("README.md")).with_context(|| {
        format!(
            "Should contain README.md, got keys: {:?}",
            result.keys().collect::<Vec<_>>()
        )
    })?;
    let expected: BTreeSet<usize> = [1, 2, 3].into_iter().collect();
    assert_eq!(*lines, expected, "Should report lines 1-3 as added");
    Ok(())
}

/// Changes across multiple files and a brand-new file are all captured.
#[test]
fn test_get_added_lines_multiple_files() -> anyhow::Result<()> {
    let repo = init_test_repo("added-multi").context("Should create test repo")?;
    let base_sha = get_head_sha(&repo.path)?;

    // Modify existing file
    std::fs::write(repo.path.join("README.md"), "updated\n")?;
    // Add a brand-new file
    std::fs::write(repo.path.join("new.txt"), "alpha\nbeta\n")?;
    git_in(&repo.path)
        .args(["add", "README.md", "new.txt"])
        .output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "multi-file change"])
        .output()?;
    let head_sha = get_head_sha(&repo.path)?;

    let result = get_added_lines(&repo.path, &base_sha, &head_sha, GitRangeMode::TwoDot)
        .context("get_added_lines should succeed")?;

    assert!(
        result.contains_key(&PathBuf::from("README.md")),
        "Should contain README.md"
    );
    let new_lines = result
        .get(&PathBuf::from("new.txt"))
        .context("Should contain new.txt")?;
    let expected: BTreeSet<usize> = [1, 2].into_iter().collect();
    assert_eq!(*new_lines, expected, "new.txt should have lines 1-2 added");
    Ok(())
}

/// Same SHA for base and head returns empty map.
#[test]
fn test_get_added_lines_no_changes() -> anyhow::Result<()> {
    let repo = init_test_repo("added-noop").context("Should create test repo")?;
    let sha = get_head_sha(&repo.path)?;

    let result = get_added_lines(&repo.path, &sha, &sha, GitRangeMode::TwoDot)
        .context("get_added_lines should succeed")?;

    assert!(
        result.is_empty(),
        "Same base and head should yield empty map, got: {:?}",
        result
    );
    Ok(())
}

/// The user's XDG ignore file must not hide a new file in the test repository.
#[test]
fn fixture_stages_text_despite_user_ignore_rules() -> anyhow::Result<()> {
    let config = tempfile::tempdir()?;
    std::fs::create_dir(config.path().join("git"))?;
    std::fs::write(config.path().join("git/ignore"), "*.txt\n")?;
    let template = config.path().join("template");
    std::fs::create_dir_all(template.join("info"))?;
    std::fs::write(template.join("info/exclude"), "*.txt\n")?;

    // Set the environment only in the child. The selected test commits brand_new.txt
    // and checks the exact line numbers returned by the real diff.
    let case = "test_get_added_lines_new_file_all_lines";
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", case, "--color", "never"])
        .env("XDG_CONFIG_HOME", config.path())
        .env("GIT_TEMPLATE_DIR", template)
        .env("GIT_CONFIG_GLOBAL", config.path().join("empty"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    anyhow::ensure!(
        output.status.success() && stdout.contains(case) && stdout.contains("1 passed"),
        "fixture diff under user ignore rules failed: {stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

/// Brand-new file reports all lines as added.
#[test]
fn test_get_added_lines_new_file_all_lines() -> anyhow::Result<()> {
    let repo = init_test_repo("added-newfile").context("Should create test repo")?;
    let base_sha = get_head_sha(&repo.path)?;

    std::fs::write(repo.path.join("brand_new.txt"), "alpha\nbeta\ngamma\n")?;
    git_in(&repo.path).args(["add", "brand_new.txt"]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "add brand new file"])
        .output()?;
    let head_sha = get_head_sha(&repo.path)?;

    let result = get_added_lines(&repo.path, &base_sha, &head_sha, GitRangeMode::TwoDot)
        .context("get_added_lines should succeed")?;

    let key = PathBuf::from("brand_new.txt");
    let lines = result.get(&key).context("Should contain brand_new.txt")?;
    let expected: BTreeSet<usize> = [1, 2, 3].into_iter().collect();
    assert_eq!(*lines, expected, "All 3 lines should be added");
    Ok(())
}

/// Deleted file does not appear in result.
#[test]
fn test_get_added_lines_deleted_file_excluded() -> anyhow::Result<()> {
    let repo = init_test_repo("added-deleted").context("Should create test repo")?;
    let base_sha = get_head_sha(&repo.path)?;

    git_in(&repo.path).args(["rm", "README.md"]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "delete readme"])
        .output()?;
    let head_sha = get_head_sha(&repo.path)?;

    let result = get_added_lines(&repo.path, &base_sha, &head_sha, GitRangeMode::TwoDot)
        .context("get_added_lines should succeed")?;

    assert!(
        !result.contains_key(&PathBuf::from("README.md")),
        "Deleted file should not appear in added lines"
    );
    assert!(result.is_empty(), "Only deletion should yield empty map");
    Ok(())
}

/// Nonexistent ref returns Err.
#[test]
fn test_get_added_lines_invalid_ref_errors() -> anyhow::Result<()> {
    let repo = init_test_repo("added-badref").context("Should create test repo")?;

    let result = get_added_lines(
        &repo.path,
        "deadbeef0000000000000000000000000000dead",
        "HEAD",
        GitRangeMode::TwoDot,
    );

    assert!(
        result.is_err(),
        "Nonexistent base ref should produce an error"
    );
    Ok(())
}

/// Nested paths (e.g. `src/lib.rs`) are correctly keyed.
#[test]
fn test_get_added_lines_subdirectory_paths() -> anyhow::Result<()> {
    let repo = init_test_repo("added-subdir").context("Should create test repo")?;
    let base_sha = get_head_sha(&repo.path)?;

    let src_dir = repo.path.join("src");
    std::fs::create_dir_all(&src_dir)?;
    std::fs::write(src_dir.join("lib.rs"), "fn main() {}\n")?;
    git_in(&repo.path).args(["add", "src/lib.rs"]).output()?;
    git_in(&repo.path)
        .args(["commit", "-m", "add nested file"])
        .output()?;
    let head_sha = get_head_sha(&repo.path)?;

    let result = get_added_lines(&repo.path, &base_sha, &head_sha, GitRangeMode::TwoDot)
        .context("get_added_lines should succeed")?;

    let key = PathBuf::from("src/lib.rs");
    let lines = result.get(&key).with_context(|| {
        format!(
            "Should contain src/lib.rs, got keys: {:?}",
            result.keys().collect::<Vec<_>>()
        )
    })?;
    let expected: BTreeSet<usize> = [1].into_iter().collect();
    assert_eq!(*lines, expected, "Should report line 1 as added");
    Ok(())
}

#[cfg(unix)]
#[test]
fn repo_root_preserves_native_components_and_only_removes_the_git_line_end() -> anyhow::Result<()> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    if !git_available() {
        return Ok(());
    }
    let parent = tempfile::tempdir()?;
    for name in [
        b"repo ".as_slice(),
        b"repo\t",
        b"repo\r",
        b"repo\n",
        b"repo\n\n",
        #[cfg(not(target_vendor = "apple"))]
        b"repo\xff",
    ] {
        let checkout = parent.path().join(OsStr::from_bytes(name));
        let child = checkout.join("src");
        std::fs::create_dir_all(&child)?;
        let output = tokmd_git::git_cmd()
            .current_dir(&checkout)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", parent.path().join("unused"))
            .args(["init", "-q"])
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "git init: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            repo_root(&child),
            Some(checkout.canonicalize()?),
            "{name:?}"
        );
    }
    Ok(())
}
