//! Tests for tokmd-scan walk helpers file listing utilities.

#[path = "support/git.rs"]
mod fixture_git;

use std::path::PathBuf;

use tempfile::TempDir;
use tokmd_scan::walk::{file_size, license_candidates, list_files};

// ========================
// License Candidates Tests
// ========================

#[test]
fn license_candidates_finds_license_file() {
    let files = vec![
        PathBuf::from("src/lib.rs"),
        PathBuf::from("LICENSE"),
        PathBuf::from("README.md"),
    ];

    let candidates = license_candidates(&files);
    assert_eq!(candidates.license_files, vec![PathBuf::from("LICENSE")]);
    assert!(candidates.metadata_files.is_empty());
}

#[test]
fn license_candidates_finds_license_with_extension() {
    let files = vec![
        PathBuf::from("LICENSE.txt"),
        PathBuf::from("LICENSE.md"),
        PathBuf::from("LICENSE-MIT"),
    ];

    let candidates = license_candidates(&files);
    assert_eq!(candidates.license_files.len(), 3);
    assert!(
        candidates
            .license_files
            .contains(&PathBuf::from("LICENSE.txt"))
    );
    assert!(
        candidates
            .license_files
            .contains(&PathBuf::from("LICENSE.md"))
    );
    assert!(
        candidates
            .license_files
            .contains(&PathBuf::from("LICENSE-MIT"))
    );
}

#[test]
fn license_candidates_finds_copying_file() {
    let files = vec![PathBuf::from("COPYING"), PathBuf::from("src/main.rs")];

    let candidates = license_candidates(&files);
    assert_eq!(candidates.license_files, vec![PathBuf::from("COPYING")]);
}

#[test]
fn license_candidates_finds_notice_file() {
    let files = vec![PathBuf::from("NOTICE"), PathBuf::from("NOTICE.txt")];

    let candidates = license_candidates(&files);
    assert_eq!(candidates.license_files.len(), 2);
}

#[test]
fn license_candidates_case_insensitive() {
    let files = vec![
        PathBuf::from("license"),
        PathBuf::from("License"),
        PathBuf::from("LICENSE"),
        PathBuf::from("copying"),
        PathBuf::from("Copying"),
        PathBuf::from("COPYING"),
        PathBuf::from("notice"),
        PathBuf::from("Notice"),
        PathBuf::from("NOTICE"),
    ];

    let candidates = license_candidates(&files);
    // All should be found due to case-insensitive matching
    assert_eq!(candidates.license_files.len(), 9);
}

#[test]
fn license_candidates_finds_cargo_toml() {
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("src/lib.rs")];

    let candidates = license_candidates(&files);
    assert!(candidates.license_files.is_empty());
    assert_eq!(candidates.metadata_files, vec![PathBuf::from("Cargo.toml")]);
}

#[test]
fn license_candidates_finds_package_json() {
    let files = vec![PathBuf::from("package.json"), PathBuf::from("src/index.js")];

    let candidates = license_candidates(&files);
    assert!(candidates.license_files.is_empty());
    assert_eq!(
        candidates.metadata_files,
        vec![PathBuf::from("package.json")]
    );
}

#[test]
fn license_candidates_finds_pyproject_toml() {
    let files = vec![
        PathBuf::from("pyproject.toml"),
        PathBuf::from("src/__init__.py"),
    ];

    let candidates = license_candidates(&files);
    assert!(candidates.license_files.is_empty());
    assert_eq!(
        candidates.metadata_files,
        vec![PathBuf::from("pyproject.toml")]
    );
}

#[test]
fn license_candidates_metadata_case_insensitive() {
    let files = vec![
        PathBuf::from("cargo.toml"),
        PathBuf::from("Cargo.toml"),
        PathBuf::from("CARGO.TOML"),
        PathBuf::from("Package.json"),
        PathBuf::from("PACKAGE.JSON"),
        PathBuf::from("PyProject.toml"),
    ];

    let candidates = license_candidates(&files);
    // Case insensitive matching
    assert_eq!(candidates.metadata_files.len(), 6);
}

#[test]
fn license_candidates_nested_files() {
    let files = vec![
        PathBuf::from("LICENSE"),
        PathBuf::from("packages/foo/LICENSE"),
        PathBuf::from("packages/foo/Cargo.toml"),
        PathBuf::from("packages/bar/package.json"),
    ];

    let candidates = license_candidates(&files);
    assert_eq!(candidates.license_files.len(), 2);
    assert_eq!(candidates.metadata_files.len(), 2);
}

#[test]
fn license_candidates_sorted_output() {
    let files = vec![
        PathBuf::from("packages/zoo/LICENSE"),
        PathBuf::from("LICENSE"),
        PathBuf::from("apps/LICENSE"),
        PathBuf::from("packages/zoo/Cargo.toml"),
        PathBuf::from("Cargo.toml"),
        PathBuf::from("apps/package.json"),
    ];

    let candidates = license_candidates(&files);

    // License files should be sorted
    assert_eq!(candidates.license_files[0], PathBuf::from("LICENSE"));
    assert_eq!(candidates.license_files[1], PathBuf::from("apps/LICENSE"));
    assert_eq!(
        candidates.license_files[2],
        PathBuf::from("packages/zoo/LICENSE")
    );

    // Metadata files should be sorted
    assert_eq!(candidates.metadata_files[0], PathBuf::from("Cargo.toml"));
    assert_eq!(
        candidates.metadata_files[1],
        PathBuf::from("apps/package.json")
    );
    assert_eq!(
        candidates.metadata_files[2],
        PathBuf::from("packages/zoo/Cargo.toml")
    );
}

#[test]
fn license_candidates_empty_input() {
    let files: Vec<PathBuf> = vec![];

    let candidates = license_candidates(&files);
    assert!(candidates.license_files.is_empty());
    assert!(candidates.metadata_files.is_empty());
}

#[test]
fn license_candidates_no_matches() {
    let files = vec![
        PathBuf::from("src/lib.rs"),
        PathBuf::from("tests/test.rs"),
        PathBuf::from("README.md"),
    ];

    let candidates = license_candidates(&files);
    assert!(candidates.license_files.is_empty());
    assert!(candidates.metadata_files.is_empty());
}

#[test]
fn license_candidates_distinguishes_license_vs_metadata() {
    let files = vec![PathBuf::from("LICENSE"), PathBuf::from("Cargo.toml")];

    let candidates = license_candidates(&files);
    // LICENSE should be in license_files, not metadata_files
    assert_eq!(candidates.license_files, vec![PathBuf::from("LICENSE")]);
    // Cargo.toml should be in metadata_files, not license_files
    assert_eq!(candidates.metadata_files, vec![PathBuf::from("Cargo.toml")]);
}

// ========================
// File Size Tests
// ========================

#[test]
fn file_size_basic() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let file_path = temp.path().join("test.txt");
    std::fs::write(&file_path, "hello world")?;

    let size = file_size(temp.path(), std::path::Path::new("test.txt"))?;
    assert_eq!(size, 11);
    Ok(())
}

#[test]
fn file_size_empty_file() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let file_path = temp.path().join("empty.txt");
    std::fs::write(&file_path, "")?;

    let size = file_size(temp.path(), std::path::Path::new("empty.txt"))?;
    assert_eq!(size, 0);
    Ok(())
}

#[test]
fn file_size_nested_path() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    std::fs::create_dir_all(temp.path().join("sub/dir"))?;
    let file_path = temp.path().join("sub/dir/file.txt");
    std::fs::write(&file_path, "content here")?;

    let size = file_size(temp.path(), std::path::Path::new("sub/dir/file.txt"))?;
    assert_eq!(size, 12);
    Ok(())
}

#[test]
fn file_size_nonexistent_file() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    let result = file_size(temp.path(), std::path::Path::new("nonexistent.txt"));
    assert!(result.is_err());
    Ok(())
}

#[test]
fn file_size_with_bytes() -> anyhow::Result<()> {
    let temp = TempDir::new()?;
    let file_path = temp.path().join("binary.bin");
    // Write 1024 bytes
    std::fs::write(&file_path, vec![0u8; 1024])?;

    let size = file_size(temp.path(), std::path::Path::new("binary.bin"))?;
    assert_eq!(size, 1024);
    Ok(())
}

// ========================
// List Files Tests
// ========================

#[test]
fn list_files_returns_files_in_directory() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    // Create some files
    std::fs::write(temp.path().join("a.txt"), "content")?;
    std::fs::write(temp.path().join("b.txt"), "content")?;
    std::fs::write(temp.path().join("c.txt"), "content")?;

    let files = list_files(temp.path(), None)?;

    // Must return non-empty (kills: list_files -> Ok(vec![]))
    assert!(
        !files.is_empty(),
        "list_files should return files, not empty vec"
    );

    // Must contain actual file paths (kills: list_files -> Ok(vec![Default::default()]))
    for f in &files {
        let name = f.to_string_lossy();
        assert!(
            name.contains(".txt"),
            "file should have .txt extension, got: {}",
            name
        );
    }

    assert_eq!(files.len(), 3);
    Ok(())
}

#[test]
fn list_files_with_max_files_zero_returns_empty() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    // Create files
    std::fs::write(temp.path().join("a.txt"), "content")?;
    std::fs::write(temp.path().join("b.txt"), "content")?;

    // With max_files=0, should return empty (kills: == with != mutation)
    let files = list_files(temp.path(), Some(0))?;
    assert!(
        files.is_empty(),
        "max_files=0 should return empty vec, got {} files",
        files.len()
    );
    Ok(())
}

#[test]
fn list_files_with_max_files_one_returns_one() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    // Create multiple files
    std::fs::write(temp.path().join("a.txt"), "content")?;
    std::fs::write(temp.path().join("b.txt"), "content")?;
    std::fs::write(temp.path().join("c.txt"), "content")?;

    // With max_files=1, should return exactly 1 file (kills: >= with < mutations)
    let files = list_files(temp.path(), Some(1))?;
    assert_eq!(files.len(), 1, "max_files=1 should return exactly 1 file");
    Ok(())
}

#[test]
fn list_files_with_max_files_two_returns_two() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    // Create multiple files
    std::fs::write(temp.path().join("a.txt"), "content")?;
    std::fs::write(temp.path().join("b.txt"), "content")?;
    std::fs::write(temp.path().join("c.txt"), "content")?;

    // With max_files=2, should return exactly 2 files (kills: > vs >= mutations)
    let files = list_files(temp.path(), Some(2))?;
    assert_eq!(files.len(), 2, "max_files=2 should return exactly 2 files");
    Ok(())
}

#[test]
fn list_files_excludes_directories() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    // Create a file
    std::fs::write(temp.path().join("file.txt"), "content")?;

    // Create a subdirectory
    std::fs::create_dir(temp.path().join("subdir"))?;

    // Create a file in subdirectory
    std::fs::write(temp.path().join("subdir/nested.txt"), "content")?;

    let files = list_files(temp.path(), None)?;

    // Should only contain files, not directories (kills: delete ! in is_file check)
    for f in &files {
        let full_path = temp.path().join(f);
        assert!(
            full_path.is_file(),
            "list_files should only return files, not directories: {}",
            f.display()
        );
    }

    // Should have 2 files (file.txt and subdir/nested.txt)
    assert_eq!(files.len(), 2);
    Ok(())
}

fn init_repo(root: &std::path::Path) {
    fixture_git::run(root, &["init"]);
    fixture_git::run(root, &["config", "user.email", "test@test.com"]);
    fixture_git::run(root, &["config", "user.name", "Test User"]);
    fixture_git::run(root, &["config", "commit.gpgsign", "false"]);
}

#[test]
fn list_files_in_git_repo_returns_tracked_files() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    init_repo(temp.path());

    // Create and add files
    std::fs::write(temp.path().join("tracked.txt"), "tracked")?;
    std::fs::write(temp.path().join("also_tracked.txt"), "also tracked")?;

    fixture_git::run(temp.path(), &["add", "."]);

    fixture_git::run(temp.path(), &["commit", "-m", "initial"]);

    // Create an untracked file
    std::fs::write(temp.path().join("untracked.txt"), "untracked")?;

    let files = list_files(temp.path(), None)?;

    // git_ls_files should return tracked files only (kills git_ls_files mutations)
    assert!(!files.is_empty(), "should return tracked files");

    // Should have tracked files (and NOT the untracked one)
    let file_names: Vec<String> = files
        .iter()
        .map(|f| f.to_string_lossy().to_string())
        .collect();
    assert!(
        file_names.contains(&"tracked.txt".to_string()),
        "should contain tracked.txt"
    );
    assert!(
        file_names.contains(&"also_tracked.txt".to_string()),
        "should contain also_tracked.txt"
    );
    assert!(
        !file_names.contains(&"untracked.txt".to_string()),
        "should NOT contain untracked.txt"
    );
    Ok(())
}

#[test]
fn list_files_in_git_repo_respects_max_files() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    init_repo(temp.path());

    // Create multiple files
    std::fs::write(temp.path().join("a.txt"), "a")?;
    std::fs::write(temp.path().join("b.txt"), "b")?;
    std::fs::write(temp.path().join("c.txt"), "c")?;
    std::fs::write(temp.path().join("d.txt"), "d")?;

    fixture_git::run(temp.path(), &["add", "."]);

    fixture_git::run(temp.path(), &["commit", "-m", "initial"]);

    // Test truncation with max_files (kills > mutations for git path)
    let files = list_files(temp.path(), Some(2))?;
    assert_eq!(
        files.len(),
        2,
        "max_files=2 should truncate git output to 2 files"
    );
    Ok(())
}

#[test]
fn list_files_in_git_repo_max_files_equals_file_count() -> anyhow::Result<()> {
    // This test attempts to kill the `> with >=` mutant for the git truncation path.
    // When limit == files.len(), we should NOT truncate.
    // Note: This mutation may be semantically equivalent since truncate(n) when len==n is a no-op.
    let temp = TempDir::new()?;

    init_repo(temp.path());

    // Create exactly 3 files
    std::fs::write(temp.path().join("a.txt"), "a")?;
    std::fs::write(temp.path().join("b.txt"), "b")?;
    std::fs::write(temp.path().join("c.txt"), "c")?;

    fixture_git::run(temp.path(), &["add", "."]);

    fixture_git::run(temp.path(), &["commit", "-m", "initial"]);

    // With max_files=3 and exactly 3 files, should return all 3 (not truncate)
    // This catches the `> with >=` mutation: 3 > 3 is false, but 3 >= 3 is true
    let files = list_files(temp.path(), Some(3))?;
    assert_eq!(
        files.len(),
        3,
        "max_files=3 with exactly 3 files should return all 3"
    );

    // Verify specific files are present
    let file_names: Vec<String> = files
        .iter()
        .map(|f| f.to_string_lossy().to_string())
        .collect();
    assert!(file_names.contains(&"a.txt".to_string()));
    assert!(file_names.contains(&"b.txt".to_string()));
    assert!(file_names.contains(&"c.txt".to_string()));
    Ok(())
}

#[test]
fn list_files_in_git_repo_with_max_files_zero() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    init_repo(temp.path());

    // Create and commit a file
    std::fs::write(temp.path().join("file.txt"), "content")?;

    fixture_git::run(temp.path(), &["add", "."]);

    fixture_git::run(temp.path(), &["commit", "-m", "initial"]);

    // max_files=0 should still return empty even in git repo
    let files = list_files(temp.path(), Some(0))?;
    assert!(
        files.is_empty(),
        "max_files=0 should return empty even in git repo"
    );
    Ok(())
}

#[test]
fn list_files_sorted_alphabetically() -> anyhow::Result<()> {
    let temp = TempDir::new()?;

    // Create files in non-sorted order
    std::fs::write(temp.path().join("zebra.txt"), "z")?;
    std::fs::write(temp.path().join("apple.txt"), "a")?;
    std::fs::write(temp.path().join("mango.txt"), "m")?;

    let files = list_files(temp.path(), None)?;

    // Files should be sorted alphabetically
    let file_names: Vec<String> = files
        .iter()
        .map(|f| f.to_string_lossy().to_string())
        .collect();

    assert_eq!(file_names[0], "apple.txt");
    assert_eq!(file_names[1], "mango.txt");
    assert_eq!(file_names[2], "zebra.txt");
    Ok(())
}
