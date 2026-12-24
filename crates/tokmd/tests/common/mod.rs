//! Shared test utilities for tokmd integration tests.
//!
//! This module provides hermetic test fixtures that work correctly across all
//! environments, including cargo-mutants which copies the crate to a temp
//! directory without the parent `.git/` marker.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static FIXTURE_ROOT: OnceLock<PathBuf> = OnceLock::new();

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Returns path to a hermetic copy of test fixtures with `.git/` marker.
///
/// The fixture is initialized once per test process using `OnceLock`.
/// This ensures that:
/// 1. The `ignore` crate honors `.gitignore` rules (requires `.git/` marker)
/// 2. Tests work in cargo-mutants environment (no parent `.git/`)
/// 3. Fixture is only copied once for efficiency
pub fn fixture_root() -> &'static Path {
    FIXTURE_ROOT
        .get_or_init(|| {
            let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests")
                .join("data");

            let dst = std::env::temp_dir().join(format!(
                "tokmd-fixtures-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));

            let _ = std::fs::remove_dir_all(&dst);
            copy_dir_recursive(&src, &dst).expect("copy test fixtures");
            std::fs::create_dir_all(dst.join(".git")).expect("create .git marker");

            dst
        })
        .as_path()
}

// ---------------------------------------------------------------------------
// Git helpers – shared by sensor_integration and cockpit_integration tests.
// ---------------------------------------------------------------------------

/// Returns `true` when `git --version` succeeds on the current `PATH`.
pub fn git_available() -> bool {
    tokmd_git::git_available()
}

// Keep user ignores, commit signing and hooks out of fixture setup. The CLI
// under test still sees the configuration selected by the test.
pub(super) fn git_in(dir: &Path) -> std::process::Command {
    let mut git = tokmd_git::git_cmd();
    git.current_dir(dir)
        .args(["-c", "maintenance.auto=false"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join(".git/empty-global"))
        .env("XDG_CONFIG_HOME", dir.join(".git/xdg"))
        .env_remove("GIT_TEMPLATE_DIR")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_AUTHOR_NAME")
        .env_remove("GIT_AUTHOR_EMAIL")
        .env_remove("GIT_AUTHOR_DATE")
        .env_remove("GIT_COMMITTER_NAME")
        .env_remove("GIT_COMMITTER_EMAIL")
        .env_remove("GIT_COMMITTER_DATE");
    git
}

pub fn run_git(dir: &Path, args: &[&str]) -> std::io::Result<()> {
    let output = git_in(dir).args(args).output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(format!(
            "fixture git {args:?} failed: {output:?}"
        )));
    }
    Ok(())
}

pub fn try_init_git_repo(dir: &Path) -> std::io::Result<()> {
    run_git(dir, &["init"])?;
    run_git(dir, &["symbolic-ref", "HEAD", "refs/heads/main"])?;
    run_git(dir, &["config", "user.email", "test@test.com"])?;
    run_git(dir, &["config", "user.name", "Test User"])
}

pub fn try_git_checkout_new_branch(dir: &Path, branch: &str) -> std::io::Result<()> {
    run_git(dir, &["checkout", "-b", branch])
}

pub fn try_git_add_commit(dir: &Path, message: &str) -> std::io::Result<()> {
    run_git(dir, &["add", "."])?;
    run_git(dir, &["commit", "-m", message])
}

// For tests returning (), fail at the caller. Only missing Git can skip setup.
#[track_caller]
pub fn init_git_repo(dir: &Path) {
    let result = try_init_git_repo(dir);
    assert!(result.is_ok(), "{result:?}");
}

#[track_caller]
pub fn git_checkout_new_branch(dir: &Path, branch: &str) {
    let result = try_git_checkout_new_branch(dir, branch);
    assert!(result.is_ok(), "{result:?}");
}

#[track_caller]
pub fn git_add_commit(dir: &Path, message: &str) {
    let result = try_git_add_commit(dir, message);
    assert!(result.is_ok(), "{result:?}");
}

/// Build a two-branch repository with caller-supplied edits on each branch.
pub fn scaffold_git_repo(
    base_files: &[(&str, &str)],
    feature_files: &[(&str, &str)],
) -> std::io::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir()?;
    try_init_git_repo(dir.path())?;
    let commit_files = |files: &[(&str, &str)], message: &str| -> std::io::Result<()> {
        for (name, content) in files {
            let path = dir.path().join(name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, content)?;
        }
        try_git_add_commit(dir.path(), message)
    };
    commit_files(base_files, "Initial commit")?;
    try_git_checkout_new_branch(dir.path(), "feature")?;
    commit_files(feature_files, "Feature changes")?;
    Ok(dir)
}

/// Return the HEAD commit SHA, or `None` on failure.
pub fn git_head(dir: &Path) -> Option<String> {
    git_in(dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Write a minimal `mutants-summary.json` that satisfies the mutation gate.
///
/// The sensor command checks for this file to decide whether mutation testing
/// already ran.  Writing it with the current HEAD commit prevents
/// cargo-mutants from being invoked during the test.
pub fn write_mutants_summary(dir: &Path, commit: &str, scope: &str, status: &str) {
    let json = format!(
        r#"{{"commit":"{}","scope":"{}","status":"{}","survivors":[],"killed":0,"timeout":0,"unviable":0}}"#,
        commit, scope, status
    );
    let mutants_dir = dir.join("mutants.out");
    std::fs::create_dir_all(&mutants_dir).expect("create mutants.out dir");
    std::fs::write(mutants_dir.join("mutants-summary.json"), json)
        .expect("write mutants-summary.json");
}
