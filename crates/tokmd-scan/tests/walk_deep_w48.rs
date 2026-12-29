//! Deep tests for tokmd-scan walk helpers (wave 48).
//!
//! Covers filesystem traversal with tempdir fixtures, .gitignore/.tokeignore
//! handling, hidden file behavior, symlink handling, asset detection,
//! property-based determinism, and edge cases.

#[path = "support/inventory.rs"]
mod inventory;

#[path = "support/git.rs"]
mod fixture_git;

use anyhow::Context as _;
use std::fs;
use std::path::{Path, PathBuf};
use tokmd_scan::walk::{file_size, license_candidates, list_files};

// ============================================================================
// 1. Filesystem traversal with tempdir fixtures
// ============================================================================

#[test]
fn walk_flat_dir_finds_all_files() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("main.rs"), "fn main() {}")?;
    fs::write(dir.path().join("lib.rs"), "pub fn lib() {}")?;
    fs::write(dir.path().join("README.md"), "# readme")?;
    let files = list_files(dir.path(), None)?;
    assert_eq!(files.len(), 3, "Expected 3 files, got {:?}", files);
    Ok(())
}

#[test]
fn walk_multi_level_nesting() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("src/util/internal"))?;
    fs::write(dir.path().join("src/main.rs"), "x")?;
    fs::write(dir.path().join("src/util/helpers.rs"), "x")?;
    fs::write(dir.path().join("src/util/internal/deep.rs"), "x")?;
    let files = list_files(dir.path(), None)?;
    assert!(files.len() >= 3, "Expected >=3 files, got {}", files.len());
    Ok(())
}

#[test]
fn walk_returns_relative_paths_only() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("a/b"))?;
    fs::write(dir.path().join("a/b/file.rs"), "x")?;
    let files = list_files(dir.path(), None)?;
    for f in &files {
        assert!(f.is_relative(), "Path {:?} must be relative to root", f);
        assert!(
            !f.to_string_lossy().contains(
                dir.path()
                    .to_str()
                    .context("fixture directory is not UTF-8")?
            ),
            "Path {:?} must not contain the root prefix",
            f
        );
    }
    Ok(())
}

#[test]
fn walk_directories_are_excluded() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("empty_dir"))?;
    fs::create_dir_all(dir.path().join("another_dir/sub"))?;
    fs::write(dir.path().join("file.txt"), "content")?;
    let files = list_files(dir.path(), None)?;
    assert_eq!(files.len(), 1);
    assert!(files[0].to_string_lossy().contains("file.txt"));
    Ok(())
}

#[test]
fn walk_max_files_respected() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for i in 0..20 {
        fs::write(dir.path().join(format!("file_{i:02}.txt")), "x")?;
    }
    let files = list_files(dir.path(), Some(5))?;
    assert!(
        files.len() <= 5,
        "Expected at most 5 files, got {}",
        files.len()
    );
    Ok(())
}

// ============================================================================
// 2. Respecting .gitignore patterns
// ============================================================================

fn init_git(dir: &Path) {
    fixture_git::run(dir, &["init", "-q"]);
}

#[test]
fn gitignore_wildcard_extension() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    init_git(dir.path());
    fs::write(dir.path().join(".gitignore"), "*.log\n")?;
    fs::write(dir.path().join("app.rs"), "fn main() {}")?;
    fs::write(dir.path().join("debug.log"), "log data")?;
    fs::write(dir.path().join("error.log"), "log data")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.ends_with(".log")),
        "*.log should be ignored, got: {:?}",
        names
    );
    assert!(names.iter().any(|n| n.ends_with("app.rs")));
    Ok(())
}

#[test]
fn gitignore_directory_pattern() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    init_git(dir.path());
    fs::write(dir.path().join(".gitignore"), "target/\n")?;
    fs::create_dir_all(dir.path().join("target/debug"))?;
    fs::write(dir.path().join("target/debug/binary"), "bin")?;
    fs::write(dir.path().join("src.rs"), "fn main() {}")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("target")),
        "target/ dir should be ignored, got: {:?}",
        names
    );
    Ok(())
}

#[test]
fn gitignore_negation_pattern() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    init_git(dir.path());
    fs::write(dir.path().join(".gitignore"), "*.tmp\n!important.tmp\n")?;
    fs::write(dir.path().join("junk.tmp"), "junk")?;
    fs::write(dir.path().join("important.tmp"), "keep")?;
    fs::write(dir.path().join("code.rs"), "fn main() {}")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("junk.tmp")),
        "junk.tmp should be ignored"
    );
    assert!(
        names.iter().any(|n| n.contains("important.tmp")),
        "important.tmp should be preserved by negation, got: {:?}",
        names
    );
    Ok(())
}

#[test]
fn gitignore_nested_in_subdirectory() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    init_git(dir.path());
    fs::create_dir_all(dir.path().join("sub"))?;
    fs::write(dir.path().join("sub/.gitignore"), "*.bak\n")?;
    fs::write(dir.path().join("sub/keep.rs"), "x")?;
    fs::write(dir.path().join("sub/drop.bak"), "y")?;
    fs::write(dir.path().join("root.bak"), "z")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("drop.bak")),
        "sub/.gitignore should hide *.bak in sub/"
    );
    Ok(())
}

// ============================================================================
// 3. Respecting .tokeignore patterns (uses .gitignore format via ignore crate)
// ============================================================================

#[test]
fn tokeignore_pattern_via_custom_ignore_file() -> anyhow::Result<()> {
    // The ignore crate supports custom ignore files; the scan walk helper's WalkBuilder
    // uses git_ignore(true) which picks up .gitignore. Test the pattern with
    // a .gitignore since the walker doesn't explicitly load .tokeignore.
    let dir = tempfile::tempdir()?;
    init_git(dir.path());
    fs::write(dir.path().join(".gitignore"), "generated/\n*.gen.rs\n")?;
    fs::create_dir_all(dir.path().join("generated"))?;
    fs::write(dir.path().join("generated/output.rs"), "x")?;
    fs::write(dir.path().join("auto.gen.rs"), "x")?;
    fs::write(dir.path().join("manual.rs"), "x")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("generated")),
        "generated/ should be ignored"
    );
    assert!(
        !names.iter().any(|n| n.ends_with(".gen.rs")),
        "*.gen.rs should be ignored"
    );
    assert!(names.iter().any(|n| n.contains("manual.rs")));
    Ok(())
}

// ============================================================================
// 4. Hidden file handling
// ============================================================================

#[test]
fn hidden_files_are_included_by_walker() -> anyhow::Result<()> {
    // WalkBuilder is configured with hidden(false) = "do not skip hidden files"
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join(".hidden_config"), "config")?;
    fs::write(dir.path().join("visible.txt"), "visible")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        names.iter().any(|n| n.contains(".hidden_config")),
        "Hidden files should be included (hidden(false) means 'don't skip hidden'), got: {:?}",
        names
    );
    Ok(())
}

#[test]
fn hidden_directories_are_traversed() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join(".hidden_dir"))?;
    fs::write(dir.path().join(".hidden_dir/secret.txt"), "secret")?;
    fs::write(dir.path().join("public.txt"), "public")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        names.iter().any(|n| n.contains("secret.txt")),
        "Files in hidden directories should be included, got: {:?}",
        names
    );
    Ok(())
}

// ============================================================================
// 5. Symlink handling
// ============================================================================

#[cfg(unix)]
#[test]
fn symlink_to_file_does_not_cause_panic() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("target.txt"), "content")?;
    std::os::unix::fs::symlink(dir.path().join("target.txt"), dir.path().join("link.txt"))?;
    let files = list_files(dir.path(), None)?;
    assert!(
        !files.is_empty(),
        "Should still find files with symlinks present"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlink_to_directory_not_traversed() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let ext_dir = tempfile::tempdir()?;
    fs::write(ext_dir.path().join("external.txt"), "external")?;
    std::os::unix::fs::symlink(ext_dir.path(), dir.path().join("linked"))?;
    fs::write(dir.path().join("local.txt"), "local")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        !names.iter().any(|n| n.contains("external.txt")),
        "Symlinked directory should not be traversed (follow_links=false)"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn dangling_symlink_does_not_crash() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::os::unix::fs::symlink(
        "/nonexistent/path/file.txt",
        dir.path().join("dangling.txt"),
    )?;
    fs::write(dir.path().join("real.txt"), "content")?;
    // Should not panic
    let files = list_files(dir.path(), None)?;
    assert!(
        files
            .iter()
            .any(|f| f.to_string_lossy().contains("real.txt")),
        "Real files should still be found despite dangling symlinks"
    );
    Ok(())
}

#[cfg(windows)]
#[test]
fn symlink_creation_does_not_panic_walker() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("real.txt"), "content")?;
    // Symlink creation may require admin privileges on Windows
    let _ = std::os::windows::fs::symlink_file(
        dir.path().join("real.txt"),
        dir.path().join("link.txt"),
    );
    let files = list_files(dir.path(), None)?;
    assert!(!files.is_empty());
    Ok(())
}

// ============================================================================
// 6. Asset detection (images, binaries, lockfiles)
// ============================================================================

#[test]
fn asset_like_files_detected_by_license_candidates() {
    // license_candidates detects Cargo.toml, package.json, pyproject.toml as metadata
    let files = vec![
        PathBuf::from("Cargo.lock"),
        PathBuf::from("package-lock.json"),
        PathBuf::from("yarn.lock"),
        PathBuf::from("poetry.lock"),
        PathBuf::from("Cargo.toml"),
        PathBuf::from("package.json"),
    ];
    let result = license_candidates(&files);
    // Lockfiles are not detected as license or metadata
    assert_eq!(
        result.metadata_files.len(),
        2,
        "Only Cargo.toml and package.json are metadata"
    );
    assert!(result.license_files.is_empty());
}

#[test]
fn walk_includes_binary_extension_files() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("image.png"), [0x89, 0x50, 0x4E, 0x47])?;
    fs::write(dir.path().join("data.bin"), [0u8; 100])?;
    fs::write(dir.path().join("code.rs"), "fn main() {}")?;
    let files = list_files(dir.path(), None)?;
    let names: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().to_string())
        .collect();
    assert!(
        names.iter().any(|n| n.ends_with(".png")),
        "Images should be walked"
    );
    assert!(
        names.iter().any(|n| n.ends_with(".bin")),
        "Binary files should be walked"
    );
    assert!(names.iter().any(|n| n.ends_with(".rs")));
    Ok(())
}

#[test]
fn walk_includes_lockfiles() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("Cargo.lock"), "[metadata]")?;
    fs::write(dir.path().join("package-lock.json"), "{}")?;
    fs::write(dir.path().join("yarn.lock"), "# yarn")?;
    let files = list_files(dir.path(), None)?;
    assert!(files.len() >= 3, "All lockfiles should be walked");
    Ok(())
}

// ============================================================================
// 7. Property test: walk results are sorted deterministically
// ============================================================================

mod properties {
    use proptest::prelude::*;
    use std::fs;
    use tokmd_scan::walk::list_files;

    proptest! {
        #[test]
        fn walk_results_always_sorted(
            file_count in 1usize..15,
            seed in any::<u64>()
        ) {
            let _ = seed;
            let (_parent, dir) = super::inventory::fixed_tree()?;
            for i in 0..file_count {
                // Use reverse naming to stress sort
                let name = format!("file_{:02}.txt", file_count - i);
                fs::write(dir.path().join(&name), "x")?;
            }
            let files = list_files(dir.path(), None).map_err(|err| TestCaseError::fail(err.to_string()))?;
            prop_assert_eq!(files.len(), file_count);
            let names: Vec<String> = files.iter()
                .map(|p| p.to_string_lossy().to_string())
                .collect();
            let mut sorted = names.clone();
            sorted.sort();
            prop_assert_eq!(&names, &sorted, "Walk results must be sorted");
        }

        #[test]
        fn walk_deterministic_across_calls(file_count in 1usize..10) {
            let (_parent, dir) = super::inventory::fixed_tree()?;
            for i in 0..file_count {
                fs::write(dir.path().join(format!("f{i}.rs")), "x")?;
            }
            let a = list_files(dir.path(), None).map_err(|err| TestCaseError::fail(err.to_string()))?;
            let b = list_files(dir.path(), None).map_err(|err| TestCaseError::fail(err.to_string()))?;
            prop_assert_eq!(a.len(), file_count);
            prop_assert_eq!(a, b, "Repeated calls must yield identical results");
        }
    }
}

// ============================================================================
// 8. Edge cases
// ============================================================================

#[test]
fn edge_empty_directory() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let files = list_files(dir.path(), None)?;
    assert!(files.is_empty());
    Ok(())
}

#[test]
fn edge_deeply_nested_single_file() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let deep = dir.path().join("a/b/c/d/e/f/g/h");
    fs::create_dir_all(&deep)?;
    fs::write(deep.join("leaf.txt"), "leaf")?;
    let files = list_files(dir.path(), None)?;
    assert_eq!(files.len(), 1);
    let name = files
        .first()
        .context("expected a listed file")?
        .to_string_lossy()
        .to_string();
    assert!(name.contains("leaf.txt"));
    Ok(())
}

#[test]
fn edge_directory_with_only_hidden_files() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join(".env"), "MODE=x")?;
    fs::write(dir.path().join(".config"), "key=val")?;
    fs::write(dir.path().join(".gitkeep"), "")?;
    let files = list_files(dir.path(), None)?;
    // hidden(false) means hidden files are included
    assert!(
        files.len() >= 3,
        "All hidden files should be found, got {}",
        files.len()
    );
    Ok(())
}

#[test]
fn edge_unicode_filenames() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("données.txt"), "data")?;
    fs::write(dir.path().join("日本語.rs"), "fn main() {}")?;
    let files = list_files(dir.path(), None)?;
    assert!(files.len() >= 2, "Unicode filenames should be traversed");
    Ok(())
}

#[test]
fn edge_many_sibling_directories() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for i in 0..10 {
        let sub = dir.path().join(format!("mod_{i:02}"));
        fs::create_dir_all(&sub)?;
        fs::write(sub.join("lib.rs"), format!("// mod {i}"))?;
    }
    let files = list_files(dir.path(), None)?;
    assert_eq!(files.len(), 10, "Should find one file per directory");
    Ok(())
}

#[test]
fn edge_file_size_zero_byte_file() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("zero.bin"), "")?;
    let size = file_size(dir.path(), Path::new("zero.bin"))?;
    assert_eq!(size, 0);
    Ok(())
}

#[test]
fn edge_file_size_binary_content() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let data: Vec<u8> = (0..=255).cycle().take(4096).collect();
    fs::write(dir.path().join("blob.bin"), &data)?;
    let size = file_size(dir.path(), Path::new("blob.bin"))?;
    assert_eq!(size, 4096);
    Ok(())
}

#[test]
fn edge_max_zero_on_empty_dir() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let files = list_files(dir.path(), Some(0))?;
    assert!(files.is_empty());
    Ok(())
}

#[test]
fn edge_max_one_with_nested() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir_all(dir.path().join("a"))?;
    fs::write(dir.path().join("a/one.rs"), "x")?;
    fs::write(dir.path().join("a/two.rs"), "y")?;
    fs::write(dir.path().join("root.rs"), "z")?;
    let files = list_files(dir.path(), Some(1))?;
    assert!(files.len() <= 1);
    Ok(())
}
