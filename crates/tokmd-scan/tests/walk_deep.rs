//! Deep tests for tokmd-scan walk helpers filesystem traversal.

#[path = "support/inventory.rs"]
mod inventory;

use std::fs;
use std::path::{Path, PathBuf};
use tokmd_scan::walk::{file_size, license_candidates, list_files};

// ---- list_files basic ----

#[test]
fn list_files_on_tempdir_with_files() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), "fn main() {}")?;
    fs::write(dir.path().join("b.rs"), "fn foo() {}")?;
    let files = list_files(dir.path(), None)?;
    assert!(files.len() >= 2);
    Ok(())
}

#[test]
fn list_files_empty_directory() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let files = list_files(dir.path(), None)?;
    assert!(files.is_empty(), "Empty directory should yield no files");
    Ok(())
}

#[test]
fn list_files_single_file() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("only.txt"), "content")?;
    let files = list_files(dir.path(), None)?;
    assert_eq!(files.len(), 1);
    Ok(())
}

#[test]
fn list_files_nested_directories() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("a").join("b").join("c"))?;
    fs::write(
        dir.path().join("a").join("b").join("c").join("deep.rs"),
        "x",
    )?;
    fs::write(dir.path().join("top.rs"), "y")?;
    let files = list_files(dir.path(), None)?;
    assert!(files.len() >= 2);
    Ok(())
}

#[test]
fn list_files_max_zero_returns_empty() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), "content")?;
    let files = list_files(dir.path(), Some(0))?;
    assert!(files.is_empty());
    Ok(())
}

#[test]
fn list_files_respects_max_limit() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for i in 0..10 {
        fs::write(dir.path().join(format!("file{i}.txt")), "x")?;
    }
    let files = list_files(dir.path(), Some(3))?;
    assert!(
        files.len() <= 3,
        "Expected at most 3 files, got {}",
        files.len()
    );
    Ok(())
}

#[test]
fn list_files_max_one() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.txt"), "a")?;
    fs::write(dir.path().join("b.txt"), "b")?;
    let files = list_files(dir.path(), Some(1))?;
    assert!(files.len() <= 1);
    Ok(())
}

#[test]
fn list_files_max_larger_than_total() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.txt"), "a")?;
    let files = list_files(dir.path(), Some(100))?;
    assert_eq!(files.len(), 1);
    Ok(())
}

// ---- Path normalization ----

#[test]
fn list_files_returns_relative_paths() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("test.rs"), "code")?;
    let files = list_files(dir.path(), None)?;
    for f in &files {
        assert!(f.is_relative(), "Path {:?} should be relative", f);
    }
    Ok(())
}

// ---- Deterministic output (sorted) ----

#[test]
fn list_files_sorted_output() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("z.txt"), "z")?;
    fs::write(dir.path().join("a.txt"), "a")?;
    fs::write(dir.path().join("m.txt"), "m")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "Files should be sorted");
    Ok(())
}

#[test]
fn list_files_deterministic_repeated_calls() -> anyhow::Result<()> {
    let (_parent, dir) = inventory::fixed_tree()?;
    for i in 0..5 {
        fs::write(dir.path().join(format!("f{i}.rs")), format!("// {i}"))?;
    }
    let files1 = list_files(dir.path(), None)?;
    let files2 = list_files(dir.path(), None)?;
    let expected: Vec<_> = (0..5)
        .map(|i| std::path::PathBuf::from(format!("f{i}.rs")))
        .collect();
    assert_eq!(files1, expected);
    assert_eq!(
        files1, files2,
        "Repeated calls must produce identical results"
    );
    Ok(())
}

// ---- license_candidates ----

#[test]
fn license_candidates_detects_license_files() {
    let files = vec![
        PathBuf::from("LICENSE"),
        PathBuf::from("LICENSE.md"),
        PathBuf::from("LICENSE-MIT"),
        PathBuf::from("COPYING"),
        PathBuf::from("NOTICE"),
    ];
    let result = license_candidates(&files);
    assert_eq!(result.license_files.len(), 5);
}

#[test]
fn license_candidates_detects_metadata_files() {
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
fn license_candidates_empty_input() {
    let result = license_candidates(&[]);
    assert!(result.license_files.is_empty());
    assert!(result.metadata_files.is_empty());
}

#[test]
fn license_candidates_case_insensitive() {
    let files = vec![
        PathBuf::from("license"),
        PathBuf::from("License.txt"),
        PathBuf::from("LICENSE-APACHE"),
    ];
    let result = license_candidates(&files);
    assert_eq!(result.license_files.len(), 3);
}

#[test]
fn license_candidates_no_false_positives() {
    let files = vec![
        PathBuf::from("src/main.rs"),
        PathBuf::from("README.md"),
        PathBuf::from("Makefile"),
        PathBuf::from(".gitignore"),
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
fn license_candidates_mixed() {
    let files = vec![
        PathBuf::from("LICENSE"),
        PathBuf::from("Cargo.toml"),
        PathBuf::from("src/lib.rs"),
        PathBuf::from("NOTICE.txt"),
        PathBuf::from("package.json"),
    ];
    let result = license_candidates(&files);
    assert_eq!(result.license_files.len(), 2);
    assert_eq!(result.metadata_files.len(), 2);
}

#[test]
fn license_candidates_copying_variant() {
    let files = vec![PathBuf::from("COPYING.LESSER"), PathBuf::from("copying")];
    let result = license_candidates(&files);
    assert_eq!(result.license_files.len(), 2);
}

#[test]
fn license_candidates_notice_variant() {
    let files = vec![PathBuf::from("NOTICE"), PathBuf::from("notice.txt")];
    let result = license_candidates(&files);
    assert_eq!(result.license_files.len(), 2);
}

// ---- file_size ----

#[test]
fn file_size_returns_correct_bytes() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let content = "hello world";
    fs::write(dir.path().join("test.txt"), content)?;
    let size = file_size(dir.path(), Path::new("test.txt"))?;
    assert_eq!(size, content.len() as u64);
    Ok(())
}

#[test]
fn file_size_empty_file() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("empty.txt"), "")?;
    let size = file_size(dir.path(), Path::new("empty.txt"))?;
    assert_eq!(size, 0);
    Ok(())
}

#[test]
fn file_size_missing_file_errors() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let result = file_size(dir.path(), Path::new("nonexistent.txt"));
    assert!(result.is_err());
    Ok(())
}

#[test]
fn file_size_large_content() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let content = "x".repeat(10_000);
    fs::write(dir.path().join("big.txt"), &content)?;
    let size = file_size(dir.path(), Path::new("big.txt"))?;
    assert_eq!(size, 10_000);
    Ok(())
}

#[test]
fn file_size_nested_path() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("sub"))?;
    fs::write(dir.path().join("sub").join("file.txt"), "abc")?;
    let size = file_size(dir.path(), Path::new("sub/file.txt"))?;
    assert_eq!(size, 3);
    Ok(())
}

// ---- LicenseCandidates struct ----

#[test]
fn license_candidates_debug_impl() {
    let result = license_candidates(&[PathBuf::from("LICENSE")]);
    let debug = format!("{:?}", result);
    assert!(debug.contains("LicenseCandidates"));
}

#[test]
fn license_candidates_clone() {
    let result = license_candidates(&[PathBuf::from("LICENSE")]);
    let cloned = result.clone();
    assert_eq!(result.license_files, cloned.license_files);
    assert_eq!(result.metadata_files, cloned.metadata_files);
}

// ---- Property-based tests ----

mod properties {
    use proptest::prelude::*;
    use std::path::PathBuf;
    use tokmd_scan::walk::license_candidates;

    proptest! {
        #[test]
        fn license_candidates_never_panics(
            files in proptest::collection::vec("[a-zA-Z0-9_./-]{1,30}", 0..20)
        ) {
            let paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            let _ = license_candidates(&paths);
        }

        #[test]
        fn license_files_always_sorted(
            files in proptest::collection::vec("[a-zA-Z0-9_./-]{1,30}", 0..20)
        ) {
            let paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            let result = license_candidates(&paths);
            let names: Vec<String> = result.license_files.iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect();
            let mut sorted = names.clone();
            sorted.sort();
            prop_assert_eq!(names, sorted);
        }

        #[test]
        fn metadata_files_always_sorted(
            files in proptest::collection::vec("[a-zA-Z0-9_./-]{1,30}", 0..20)
        ) {
            let paths: Vec<PathBuf> = files.into_iter().map(PathBuf::from).collect();
            let result = license_candidates(&paths);
            let names: Vec<String> = result.metadata_files.iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect();
            let mut sorted = names.clone();
            sorted.sort();
            prop_assert_eq!(names, sorted);
        }
    }
}
