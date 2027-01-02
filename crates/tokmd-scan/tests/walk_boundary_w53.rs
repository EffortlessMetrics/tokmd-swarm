//! Walk module boundary tests.
//!
//! Verifies that tokmd-scan walk helpers handle empty directories, non-existent
//! paths, ignored files, and asset detection edge cases gracefully.

use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;
use tokmd_scan::walk::{file_size, license_candidates, list_files};

// ── list_files: empty directory ──────────────────────────────────────

#[test]
fn list_files_empty_dir_returns_empty_vec() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let files = list_files(dir.path(), None)?;
    assert!(files.is_empty(), "empty directory should yield no files");
    Ok(())
}

#[test]
fn list_files_empty_dir_with_max_files() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let files = list_files(dir.path(), Some(10))?;
    assert!(files.is_empty());
    Ok(())
}

#[test]
fn list_files_max_files_zero_returns_empty() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    fs::write(dir.path().join("a.txt"), "hello")?;
    let files = list_files(dir.path(), Some(0))?;
    assert!(files.is_empty(), "max_files=0 should return empty vec");
    Ok(())
}

// ── list_files: non-existent paths ───────────────────────────────────

#[test]
fn list_files_nonexistent_path_returns_error_or_empty() {
    let bogus = PathBuf::from("__nonexistent_w53_dir__");
    // May error or return empty depending on implementation
    if let Ok(files) = list_files(&bogus, None) {
        assert!(files.is_empty());
    }
}

// ── list_files: directories with only ignored files ──────────────────

#[test]
fn list_files_respects_gitignore() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    // Create .gitignore that ignores *.log
    fs::write(dir.path().join(".gitignore"), "*.log\n")?;
    fs::write(dir.path().join("debug.log"), "log content")?;
    fs::write(dir.path().join("app.rs"), "fn main() {}")?;
    // Create .git marker for ignore crate to work
    fs::create_dir(dir.path().join(".git"))?;
    let files = list_files(dir.path(), None)?;
    let has_log = files.iter().any(|p| p.to_string_lossy().contains(".log"));
    assert!(!has_log, "ignored .log files should not appear");
    let has_rs = files.iter().any(|p| p.to_string_lossy().contains("app.rs"));
    assert!(has_rs, "non-ignored .rs files should appear");
    Ok(())
}

#[test]
fn list_files_results_are_sorted() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    fs::write(dir.path().join("c.txt"), "c")?;
    fs::write(dir.path().join("a.txt"), "a")?;
    fs::write(dir.path().join("b.txt"), "b")?;
    let files = list_files(dir.path(), None)?;
    let sorted: Vec<_> = {
        let mut v = files.clone();
        v.sort();
        v
    };
    assert_eq!(files, sorted, "list_files should return sorted results");
    Ok(())
}

#[test]
fn list_files_respects_max_files_limit() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    for i in 0..10 {
        fs::write(dir.path().join(format!("f{i}.txt")), format!("content {i}"))?;
    }
    let files = list_files(dir.path(), Some(3))?;
    assert!(
        files.len() <= 3,
        "should respect max_files limit, got {}",
        files.len()
    );
    Ok(())
}

// ── license_candidates ───────────────────────────────────────────────

#[test]
fn license_candidates_detects_license_files() {
    let files = vec![
        PathBuf::from("LICENSE"),
        PathBuf::from("LICENSE-MIT"),
        PathBuf::from("src/main.rs"),
    ];
    let cands = license_candidates(&files);
    assert_eq!(cands.license_files.len(), 2);
}

#[test]
fn license_candidates_detects_copying_and_notice() {
    let files = vec![
        PathBuf::from("COPYING"),
        PathBuf::from("NOTICE"),
        PathBuf::from("README.md"),
    ];
    let cands = license_candidates(&files);
    assert!(
        cands.license_files.len() >= 2,
        "should detect COPYING and NOTICE"
    );
}

#[test]
fn license_candidates_detects_metadata_files() {
    let files = vec![
        PathBuf::from("Cargo.toml"),
        PathBuf::from("package.json"),
        PathBuf::from("pyproject.toml"),
        PathBuf::from("src/lib.rs"),
    ];
    let cands = license_candidates(&files);
    assert_eq!(cands.metadata_files.len(), 3);
}

#[test]
fn license_candidates_empty_input() {
    let cands = license_candidates(&[]);
    assert!(cands.license_files.is_empty());
    assert!(cands.metadata_files.is_empty());
}

#[test]
fn license_candidates_results_are_sorted() {
    let files = vec![
        PathBuf::from("LICENSE-MIT"),
        PathBuf::from("LICENSE-APACHE"),
        PathBuf::from("COPYING"),
    ];
    let cands = license_candidates(&files);
    let sorted = {
        let mut v = cands.license_files.clone();
        v.sort();
        v
    };
    assert_eq!(
        cands.license_files, sorted,
        "license files should be sorted"
    );
}

// ── file_size ────────────────────────────────────────────────────────

#[test]
fn file_size_returns_correct_bytes() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let content = "hello world";
    fs::write(dir.path().join("test.txt"), content)?;
    let size = file_size(dir.path(), &PathBuf::from("test.txt"))?;
    assert_eq!(size, content.len() as u64);
    Ok(())
}

#[test]
fn file_size_empty_file_returns_zero() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    fs::write(dir.path().join("empty.txt"), "")?;
    let size = file_size(dir.path(), &PathBuf::from("empty.txt"))?;
    assert_eq!(size, 0);
    Ok(())
}

#[test]
fn file_size_nonexistent_file_returns_error() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let result = file_size(dir.path(), &PathBuf::from("missing.txt"));
    assert!(result.is_err(), "non-existent file should return error");
    Ok(())
}

#[test]
fn file_size_rejects_parent_traversal() -> anyhow::Result<()> {
    let outer = TempDir::new()?;
    let root = outer.path().join("root");
    fs::create_dir_all(&root)?;
    fs::write(outer.path().join("secret.txt"), "secret")?;

    let result = file_size(&root, Path::new("../secret.txt"));

    assert!(result.is_err(), "parent traversal should be rejected");
    Ok(())
}
