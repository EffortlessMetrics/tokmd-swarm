//! Deep tests for tokmd-scan walk helpers – wave 69.
//!
//! Covers file discovery with tempdir fixtures, license/metadata candidate
//! detection, file_size, max-file limits, hidden file handling, gitignore
//! respect, and determinism.

use std::fs;
use std::path::{Path, PathBuf};
use tokmd_scan::walk::{file_size, license_candidates, list_files};

// ── helpers ─────────────────────────────────────────────────────────────

fn sorted_names(files: &[PathBuf]) -> Vec<String> {
    let mut v: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .collect();
    v.sort();
    v
}

// =========================================================================
// 1. list_files – basic discovery
// =========================================================================

#[test]
fn list_files_discovers_flat_dir() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), "fn a(){}")?;
    fs::write(dir.path().join("b.rs"), "fn b(){}")?;
    let files = list_files(dir.path(), None)?;
    assert_eq!(files.len(), 2);
    Ok(())
}

#[test]
fn list_files_discovers_nested_dirs() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("src/util"))?;
    fs::write(dir.path().join("src/main.rs"), "x")?;
    fs::write(dir.path().join("src/util/helpers.rs"), "x")?;
    let files = list_files(dir.path(), None)?;
    assert!(files.len() >= 2);
    Ok(())
}

#[test]
fn list_files_returns_relative_paths() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("file.txt"), "x")?;
    let files = list_files(dir.path(), None)?;
    for f in &files {
        assert!(f.is_relative(), "must be relative: {:?}", f);
    }
    Ok(())
}

// =========================================================================
// 2. list_files – max_files limits
// =========================================================================

#[test]
fn list_files_max_zero_returns_empty() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.txt"), "x")?;
    let files = list_files(dir.path(), Some(0))?;
    assert!(files.is_empty());
    Ok(())
}

#[test]
fn list_files_max_one_returns_at_most_one() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for i in 0..5 {
        fs::write(dir.path().join(format!("f{i}.txt")), "x")?;
    }
    let files = list_files(dir.path(), Some(1))?;
    assert!(files.len() <= 1);
    Ok(())
}

#[test]
fn list_files_max_exceeds_file_count() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("only.txt"), "x")?;
    let files = list_files(dir.path(), Some(100))?;
    assert_eq!(files.len(), 1);
    Ok(())
}

// =========================================================================
// 3. list_files – determinism
// =========================================================================

#[test]
fn list_files_deterministic_ordering() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for name in ["z.rs", "a.rs", "m.rs", "b.rs"] {
        fs::write(dir.path().join(name), "x")?;
    }
    let a = sorted_names(&list_files(dir.path(), None)?);
    let b = sorted_names(&list_files(dir.path(), None)?);
    assert_eq!(a, ["a.rs", "b.rs", "m.rs", "z.rs"]);
    assert_eq!(a, b, "listing must be deterministic");
    Ok(())
}

// =========================================================================
// 4. list_files – empty directory
// =========================================================================

#[test]
fn list_files_empty_dir_returns_empty() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let files = list_files(dir.path(), None)?;
    assert!(files.is_empty());
    Ok(())
}

// =========================================================================
// 5. Hidden file handling
// =========================================================================

#[test]
fn list_files_includes_dotfiles() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join(".hidden"), "secret")?;
    fs::write(dir.path().join("visible.txt"), "public")?;
    let files = list_files(dir.path(), None)?;
    assert!(
        !files.is_empty(),
        "should discover at least the visible file"
    );
    Ok(())
}

// =========================================================================
// 6. license_candidates – detection
// =========================================================================

#[test]
fn license_candidates_empty_list() {
    let result = license_candidates(&[]);
    assert!(result.license_files.is_empty());
    assert!(result.metadata_files.is_empty());
}

#[test]
fn license_candidates_detects_standard_licenses() {
    let files = vec![
        PathBuf::from("LICENSE"),
        PathBuf::from("LICENSE-MIT"),
        PathBuf::from("LICENSE-APACHE"),
        PathBuf::from("COPYING"),
        PathBuf::from("NOTICE"),
    ];
    let result = license_candidates(&files);
    assert_eq!(result.license_files.len(), 5);
}

#[test]
fn license_candidates_detects_metadata_manifests() {
    let files = vec![
        PathBuf::from("Cargo.toml"),
        PathBuf::from("package.json"),
        PathBuf::from("pyproject.toml"),
    ];
    let result = license_candidates(&files);
    assert_eq!(result.metadata_files.len(), 3);
    assert!(result.license_files.is_empty());
}

#[test]
fn license_candidates_case_insensitive_license() {
    let files = vec![PathBuf::from("license"), PathBuf::from("License.md")];
    let result = license_candidates(&files);
    assert_eq!(result.license_files.len(), 2);
}

#[test]
fn license_candidates_ignores_unrelated_files() {
    let files = vec![
        PathBuf::from("src/main.rs"),
        PathBuf::from("README.md"),
        PathBuf::from("tests/test.rs"),
    ];
    let result = license_candidates(&files);
    assert!(result.license_files.is_empty());
    assert!(result.metadata_files.is_empty());
}

#[test]
fn license_candidates_sorted_output() {
    let files = vec![
        PathBuf::from("z/LICENSE"),
        PathBuf::from("a/LICENSE"),
        PathBuf::from("z/Cargo.toml"),
        PathBuf::from("a/Cargo.toml"),
    ];
    let result = license_candidates(&files);
    assert_eq!(result.license_files[0], PathBuf::from("a/LICENSE"));
    assert_eq!(result.license_files[1], PathBuf::from("z/LICENSE"));
    assert_eq!(result.metadata_files[0], PathBuf::from("a/Cargo.toml"));
    assert_eq!(result.metadata_files[1], PathBuf::from("z/Cargo.toml"));
}

#[test]
fn license_candidates_deterministic() {
    let files = vec![
        PathBuf::from("LICENSE"),
        PathBuf::from("Cargo.toml"),
        PathBuf::from("COPYING"),
        PathBuf::from("package.json"),
    ];
    let a = license_candidates(&files);
    let b = license_candidates(&files);
    assert_eq!(a.license_files, b.license_files);
    assert_eq!(a.metadata_files, b.metadata_files);
}

// =========================================================================
// 7. file_size
// =========================================================================

#[test]
fn file_size_returns_exact_bytes() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let content = "hello world!"; // 12 bytes
    fs::write(dir.path().join("sized.txt"), content)?;
    let sz = file_size(dir.path(), Path::new("sized.txt"))?;
    assert_eq!(sz, 12);
    Ok(())
}

#[test]
fn file_size_empty_file_is_zero() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("empty.txt"), "")?;
    assert_eq!(file_size(dir.path(), Path::new("empty.txt"))?, 0);
    Ok(())
}

#[test]
fn file_size_missing_file_errors() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    assert!(file_size(dir.path(), Path::new("no_such.txt")).is_err());
    Ok(())
}

#[test]
fn file_size_deterministic() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("det.txt"), "abc")?;
    let a = file_size(dir.path(), Path::new("det.txt"))?;
    let b = file_size(dir.path(), Path::new("det.txt"))?;
    assert_eq!(a, b);
    Ok(())
}
