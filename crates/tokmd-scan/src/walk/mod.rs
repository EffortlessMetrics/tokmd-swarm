//! File walking and repository asset discovery helpers.
//!
//! This module provides deterministic filesystem traversal with gitignore
//! support for scan and analysis workflows.
//!
//! ## What belongs here
//! * Filesystem traversal respecting gitignore
//! * License candidate detection
//! * File size queries
//!
//! ## What does NOT belong here
//! * Content scanning (use tokmd-analysis content helpers)
//! * Git history analysis (use tokmd-git)
//! * File modification

use std::collections::BTreeSet;
use std::io;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result};
use ignore::WalkBuilder;
use tokmd_io_port::MemFs;

use crate::path::{BoundedPath, PathViolation, ValidatedRoot, normalize_bounded_relative_path};

mod git;

#[derive(Debug, Clone)]
pub struct LicenseCandidates {
    pub license_files: Vec<PathBuf>,
    pub metadata_files: Vec<PathBuf>,
}

pub fn list_files(root: &Path, max_files: Option<usize>) -> Result<Vec<PathBuf>> {
    // Early return for zero-file limit
    if max_files == Some(0) {
        return Ok(Vec::new());
    }

    let root = ValidatedRoot::new(root)?;

    if let Some(files) = git::git_ls_files(root.canonical())? {
        let mut selected = PathSelector::new(max_files);
        for path in files {
            if let Some(path) = git::bound_git_relative_path(&root, &path)? {
                selected.push(path);
            }
        }
        return Ok(selected.finish());
    }

    let mut selected = PathSelector::new(max_files);
    let mut builder = WalkBuilder::new(root.canonical());
    builder.hidden(false);
    builder.git_ignore(true);
    builder.git_exclude(true);
    builder.git_global(true);
    builder.follow_links(false);

    for entry in builder.build() {
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) if is_skippable_walk_error(&err) => continue,
            Err(err) => return Err(err.into()),
        };
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let rel = match BoundedPath::existing_child(&root, entry.path()) {
            Ok(path) => path.relative().to_path_buf(),
            Err(err) if is_skippable_path_violation(&err) => continue,
            Err(err) => return Err(err.into()),
        };
        selected.push(rel);
    }

    Ok(selected.finish())
}

/// List files from an in-memory filesystem backend.
///
/// Returned paths are relative to `root` and sorted for deterministic output.
pub fn list_files_from_memfs(
    fs: &MemFs,
    root: &Path,
    max_files: Option<usize>,
) -> Result<Vec<PathBuf>> {
    if max_files == Some(0) {
        return Ok(Vec::new());
    }

    let normalized_root = normalize_memfs_root(root)?;
    let mut selected = PathSelector::new(max_files);
    for path in fs.file_paths() {
        if let Some(relative) = memfs_relative_path(path, &normalized_root) {
            selected.push(relative);
        }
    }
    Ok(selected.finish())
}

/// Retain deterministic lexicographic membership without retaining every path
/// when a limit is configured. Determinism requires observing the full input
/// stream, but the limited form keeps selection memory bounded by the limit.
pub(super) struct PathSelector {
    limit: Option<usize>,
    smallest: BTreeSet<PathBuf>,
}

impl PathSelector {
    pub(super) fn new(limit: Option<usize>) -> Self {
        Self {
            limit,
            smallest: BTreeSet::new(),
        }
    }

    pub(super) fn push(&mut self, path: PathBuf) {
        self.smallest.insert(path);
        if self.limit.is_some_and(|limit| self.smallest.len() > limit) {
            self.smallest.pop_last();
        }
    }

    pub(super) fn finish(self) -> Vec<PathBuf> {
        self.smallest.into_iter().collect()
    }
}

pub fn license_candidates(files: &[PathBuf]) -> LicenseCandidates {
    license_candidates_by(files, |path| path)
}

pub(super) fn license_candidates_by<'a>(
    files: &'a [PathBuf],
    original: impl Fn(&'a Path) -> &'a Path,
) -> LicenseCandidates {
    let mut license_files = Vec::new();
    let mut metadata_files = Vec::new();

    for rel in files {
        let name = original(rel)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_lowercase();
        if name == "cargo.toml" || name == "package.json" || name == "pyproject.toml" {
            metadata_files.push(rel.clone());
            continue;
        }
        if name.starts_with("license") || name.starts_with("copying") || name.starts_with("notice")
        {
            license_files.push(rel.clone());
        }
    }

    license_files.sort();
    metadata_files.sort();

    LicenseCandidates {
        license_files,
        metadata_files,
    }
}

pub(crate) fn is_skippable_path_violation(err: &PathViolation) -> bool {
    match err {
        PathViolation::Missing(_) => true,
        PathViolation::CanonicalizeFailed { path, source } => {
            source.kind() == io::ErrorKind::NotFound && path_is_symlink(path)
        }
        PathViolation::Empty
        | PathViolation::Absolute(_)
        | PathViolation::ParentTraversal(_)
        | PathViolation::RootEscape { .. } => false,
    }
}

fn is_skippable_walk_error(err: &ignore::Error) -> bool {
    err.io_error()
        .is_some_and(|source| source.kind() == io::ErrorKind::NotFound)
        && walk_error_path(err).is_some()
}

fn walk_error_path(err: &ignore::Error) -> Option<&Path> {
    match err {
        ignore::Error::WithPath { path, .. } => Some(path.as_path()),
        ignore::Error::Partial(errors) => match errors.as_slice() {
            [only] => walk_error_path(only),
            _ => None,
        },
        ignore::Error::WithLineNumber { err, .. } | ignore::Error::WithDepth { err, .. } => {
            walk_error_path(err)
        }
        _ => None,
    }
}

fn path_is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|metadata| metadata.file_type().is_symlink())
        .unwrap_or(false)
}

pub fn file_size(root: &Path, relative: &Path) -> Result<u64> {
    let root = ValidatedRoot::new(root)?;
    let path = BoundedPath::existing_relative(&root, relative)?;
    let meta = std::fs::metadata(path.canonical())
        .with_context(|| format!("Failed to stat {}", path.canonical().display()))?;
    Ok(meta.len())
}

/// Query a file size from an in-memory filesystem backend.
pub fn file_size_from_memfs(fs: &MemFs, root: &Path, relative: &Path) -> Result<u64> {
    let normalized_root = normalize_memfs_root(root)?;
    let normalized_relative = normalize_bounded_relative_path(relative)?;
    let path = if normalized_root.as_os_str().is_empty() {
        normalized_relative
    } else {
        normalized_root.join(normalized_relative)
    };
    fs.file_size(&path)
        .with_context(|| format!("Failed to stat {}", path.display()))
}

fn normalize_memfs_root(path: &Path) -> Result<PathBuf> {
    // Native roots are filesystem-canonicalized through ValidatedRoot.
    // MemFs roots are logical roots over an in-memory tree: empty and `.`
    // are rootless, normal relative paths scope the tree, and absolute or
    // parent-traversing roots are rejected.
    let mut normalized = PathBuf::new();
    if path.as_os_str().is_empty() {
        return Ok(normalized);
    }
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => {
                return Err(PathViolation::ParentTraversal(path.to_path_buf()).into());
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(PathViolation::Absolute(path.to_path_buf()).into());
            }
        }
    }
    Ok(normalized)
}

fn memfs_relative_path(path: &Path, root: &Path) -> Option<PathBuf> {
    if root.as_os_str().is_empty() {
        return Some(path.to_path_buf());
    }
    path.strip_prefix(root).ok().map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    // ---- walk_error_path tests ----

    #[test]
    fn walk_error_path_unwraps_only_single_partial_errors() {
        let with_path = |path: &str| ignore::Error::WithPath {
            path: PathBuf::from(path),
            err: Box::new(ignore::Error::InvalidDefinition),
        };

        let single = ignore::Error::WithDepth {
            depth: 1,
            err: Box::new(ignore::Error::Partial(vec![with_path("gone")])),
        };
        assert_eq!(walk_error_path(&single), Some(Path::new("gone")));

        let several = ignore::Error::Partial(vec![with_path("a"), with_path("b")]);
        assert_eq!(walk_error_path(&several), None);
        assert_eq!(walk_error_path(&ignore::Error::Partial(Vec::new())), None);
        assert_eq!(
            walk_error_path(&ignore::Error::Partial(vec![
                ignore::Error::InvalidDefinition
            ])),
            None
        );
    }

    // ---- license_candidates tests ----

    #[test]
    fn test_license_candidates_detects_license_files() {
        let files = vec![
            PathBuf::from("LICENSE"),
            PathBuf::from("LICENSE.md"),
            PathBuf::from("LICENSE-MIT"),
            PathBuf::from("COPYING"),
            PathBuf::from("NOTICE"),
            PathBuf::from("src/main.rs"),
        ];
        let result = license_candidates(&files);
        assert_eq!(result.license_files.len(), 5);
        assert!(result.metadata_files.is_empty());
    }

    #[test]
    fn test_license_candidates_detects_metadata_files() {
        let files = vec![
            PathBuf::from("Cargo.toml"),
            PathBuf::from("package.json"),
            PathBuf::from("pyproject.toml"),
            PathBuf::from("src/lib.rs"),
        ];
        let result = license_candidates(&files);
        assert!(result.license_files.is_empty());
        assert_eq!(result.metadata_files.len(), 3);
    }

    #[test]
    fn test_license_candidates_mixed() {
        let files = vec![
            PathBuf::from("LICENSE"),
            PathBuf::from("Cargo.toml"),
            PathBuf::from("src/main.rs"),
        ];
        let result = license_candidates(&files);
        assert_eq!(result.license_files.len(), 1);
        assert_eq!(result.metadata_files.len(), 1);
    }

    #[test]
    fn test_license_candidates_empty_input() {
        let result = license_candidates(&[]);
        assert!(result.license_files.is_empty());
        assert!(result.metadata_files.is_empty());
    }

    #[test]
    fn test_license_candidates_case_insensitive() {
        let files = vec![PathBuf::from("license"), PathBuf::from("License.txt")];
        let result = license_candidates(&files);
        assert_eq!(result.license_files.len(), 2);
    }

    #[test]
    fn test_license_candidates_sorted_output() {
        let files = vec![
            PathBuf::from("z/Cargo.toml"),
            PathBuf::from("a/Cargo.toml"),
            PathBuf::from("z/LICENSE"),
            PathBuf::from("a/LICENSE"),
        ];
        let result = license_candidates(&files);
        assert_eq!(result.license_files[0], PathBuf::from("a/LICENSE"));
        assert_eq!(result.license_files[1], PathBuf::from("z/LICENSE"));
        assert_eq!(result.metadata_files[0], PathBuf::from("a/Cargo.toml"));
        assert_eq!(result.metadata_files[1], PathBuf::from("z/Cargo.toml"));
    }

    // ---- file_size tests ----

    #[test]
    fn test_file_size_returns_correct_bytes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let content = "hello world";
        fs::write(dir.path().join("test.txt"), content)?;
        let size = file_size(dir.path(), Path::new("test.txt"))?;
        assert_eq!(size, content.len() as u64);
        Ok(())
    }

    #[test]
    fn test_file_size_missing_file_errors() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let result = file_size(dir.path(), Path::new("nonexistent.txt"));
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn test_file_size_empty_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("empty.txt"), "")?;
        let size = file_size(dir.path(), Path::new("empty.txt"))?;
        assert_eq!(size, 0);
        Ok(())
    }

    // ---- list_files tests ----

    #[test]
    fn path_selector_membership_is_independent_of_discovery_order() -> Result<()> {
        let orders = [
            ["z.rs", "a.rs", "m.rs", "b.rs", "a.rs"],
            ["b.rs", "m.rs", "a.rs", "z.rs", "m.rs"],
            ["m.rs", "z.rs", "b.rs", "a.rs", "z.rs"],
        ];
        let expected = vec![PathBuf::from("a.rs"), PathBuf::from("b.rs")];

        for order in orders {
            let mut selected = PathSelector::new(Some(2));
            for path in order {
                selected.push(PathBuf::from(path));
            }
            anyhow::ensure!(selected.finish() == expected);
        }
        Ok(())
    }

    #[test]
    fn path_selector_zero_limit_retains_nothing() -> Result<()> {
        let mut selected = PathSelector::new(Some(0));
        selected.push(PathBuf::from("a.rs"));
        anyhow::ensure!(selected.finish().is_empty());
        Ok(())
    }

    #[test]
    fn path_selector_maximum_limit_does_not_preallocate_the_limit() -> Result<()> {
        let mut selected = PathSelector::new(Some(usize::MAX));
        selected.push(PathBuf::from("a.rs"));
        anyhow::ensure!(selected.finish() == vec![PathBuf::from("a.rs")]);
        Ok(())
    }

    #[test]
    fn fallback_walk_selects_lexicographically_smallest_membership() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for name in ["z.rs", "a.rs", "m.rs"] {
            fs::write(dir.path().join(name), "fn value() {}\n")?;
        }

        let files = list_files(dir.path(), Some(2))?;

        anyhow::ensure!(files == vec![PathBuf::from("a.rs"), PathBuf::from("m.rs")]);
        Ok(())
    }

    #[test]
    fn fallback_walk_applies_ignores_before_deterministic_limit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join(".ignore"), "a.rs\n")?;
        fs::write(dir.path().join("a.rs"), "fn ignored() {}\n")?;
        fs::write(dir.path().join("b.rs"), "fn kept() {}\n")?;
        fs::write(dir.path().join("c.rs"), "fn later() {}\n")?;

        let files = list_files(dir.path(), Some(2))?;

        anyhow::ensure!(
            files == vec![PathBuf::from(".ignore"), PathBuf::from("b.rs")],
            "unexpected limited membership: {files:?}"
        );
        anyhow::ensure!(!files.iter().any(|path| path == Path::new("a.rs")));
        Ok(())
    }

    #[test]
    fn memfs_uses_same_deterministic_membership_rule() -> Result<()> {
        let mut fs = MemFs::new();
        fs.add_file("z.rs", "fn z() {}");
        fs.add_file("a.rs", "fn a() {}");
        fs.add_file("m.rs", "fn m() {}");

        let files = list_files_from_memfs(&fs, Path::new("."), Some(2))?;

        anyhow::ensure!(files == vec![PathBuf::from("a.rs"), PathBuf::from("m.rs")]);
        Ok(())
    }

    #[test]
    fn test_list_files_max_zero_returns_empty() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("a.rs"), "content")?;
        let files = list_files(dir.path(), Some(0))?;
        assert!(files.is_empty());
        Ok(())
    }

    #[test]
    fn test_list_files_respects_max_limit() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        // Create .git dir so git_ls_files returns Some
        fs::create_dir_all(dir.path().join(".git"))?;
        for i in 0..10 {
            fs::write(dir.path().join(format!("file{i}.txt")), "x")?;
        }
        let files = list_files(dir.path(), Some(3))?;
        assert!(files.len() <= 3);
        Ok(())
    }

    #[test]
    fn test_list_files_deterministic_sort() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        // Create .git dir so git_ls_files returns Some
        fs::create_dir_all(dir.path().join(".git"))?;
        fs::create_dir_all(dir.path().join("foo"))?;
        fs::write(dir.path().join("foo/bar"), "content")?;
        fs::write(dir.path().join("foo/bar.rs"), "content")?;
        fs::write(dir.path().join("foo.rs"), "content")?;

        let files = list_files(dir.path(), None)?;
        // The resulting paths are relative to root
        // Expected sort: foo.rs, foo/bar, foo/bar.rs
        // rather than lossy string sort which puts foo/bar before foo.rs
        let expected = vec![
            PathBuf::from("foo/bar"),
            PathBuf::from("foo/bar.rs"),
            PathBuf::from("foo.rs"),
        ];
        // Only checking that our added test files are sorted identically
        // Note: git_ls_files relies on git, so we filter out .git
        let actual: Vec<PathBuf> = files
            .into_iter()
            .filter(|p| {
                let s = p.to_string_lossy();
                s.starts_with("foo")
            })
            .collect();
        // They should already be sorted correctly, but if they aren't, the test will fail
        assert_eq!(actual, expected);
        Ok(())
    }

    #[test]
    fn test_list_files_resolves_parent_segments_before_walking() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("repo");
        fs::create_dir_all(root.join("src"))?;
        fs::create_dir_all(root.join("nested"))?;
        fs::write(root.join("src/lib.rs"), "pub fn lib() {}\n")?;

        let files = list_files(&root.join("nested").join(".."), None)?;

        assert_eq!(files, vec![PathBuf::from("src/lib.rs")]);
        Ok(())
    }

    #[test]
    fn test_list_files_does_not_return_symlink_escape_when_supported() -> anyhow::Result<()> {
        let root_dir = tempfile::tempdir()?;
        let outside_dir = tempfile::tempdir()?;
        let outside_file = outside_dir.path().join("secret.rs");
        let link = root_dir.path().join("leak.rs");
        fs::write(&outside_file, "fn secret() {}\n")?;
        if create_file_symlink(&outside_file, &link).is_err() {
            return Ok(());
        }

        let files = list_files(root_dir.path(), None)?;

        assert!(
            !files.iter().any(|path| path == Path::new("leak.rs")),
            "walk should not expose symlink escapes: {files:?}"
        );
        Ok(())
    }

    #[test]
    fn test_list_files_skips_dangling_symlink_when_supported() -> anyhow::Result<()> {
        let root_dir = tempfile::tempdir()?;
        let missing_target = root_dir.path().join("missing-target.rs");
        let link = root_dir.path().join("broken-link.rs");
        fs::write(root_dir.path().join("keep.rs"), "fn keep() {}\n")?;
        if create_file_symlink(&missing_target, &link).is_err() {
            return Ok(());
        }

        let files = list_files(root_dir.path(), None)?;

        assert_eq!(files, vec![PathBuf::from("keep.rs")]);
        Ok(())
    }

    #[cfg(unix)]
    fn create_file_symlink(src: &Path, dst: &Path) -> std::io::Result<()> {
        std::os::unix::fs::symlink(src, dst)
    }

    #[cfg(windows)]
    fn create_file_symlink(src: &Path, dst: &Path) -> std::io::Result<()> {
        std::os::windows::fs::symlink_file(src, dst)
    }
}
