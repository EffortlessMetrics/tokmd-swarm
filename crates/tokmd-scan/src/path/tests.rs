use std::path::{Path, PathBuf};

use super::*;

#[test]
fn validated_root_accepts_existing_directory() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = ValidatedRoot::new(dir.path())?;

    assert_eq!(root.input(), dir.path());
    assert!(root.canonical().is_absolute());
    Ok(())
}

#[test]
fn validated_root_rejects_missing_path() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let err = ValidatedRoot::new(dir.path().join("missing")).unwrap_err();

    assert!(err.to_string().contains("Path not found"));
    Ok(())
}

#[test]
fn bounded_relative_path_strips_current_directory_segments() -> anyhow::Result<()> {
    let normalized = normalize_bounded_relative_path(Path::new("./src/./lib.rs"))?;

    assert_eq!(normalized, PathBuf::from("src/lib.rs"));
    Ok(())
}

#[test]
fn bounded_relative_path_rejects_absolute_path() {
    let err = normalize_bounded_relative_path(Path::new("/src/lib.rs")).unwrap_err();

    assert!(err.to_string().contains("must be relative"));
}

#[test]
fn bounded_relative_path_rejects_parent_traversal() {
    let err = normalize_bounded_relative_path(Path::new("../secret.txt")).unwrap_err();

    assert!(err.to_string().contains("parent traversal"));
}

#[test]
fn bounded_existing_relative_returns_root_relative_path() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "pub fn lib() {}\n")?;
    let root = ValidatedRoot::new(dir.path())?;

    let bounded = BoundedPath::existing_relative(&root, Path::new("./src/lib.rs"))?;

    assert_eq!(bounded.relative(), Path::new("src/lib.rs"));
    assert!(bounded.canonical().starts_with(root.canonical()));
    Ok(())
}

#[test]
fn bounded_existing_child_rejects_path_outside_root() -> anyhow::Result<()> {
    let root_dir = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let outside_file = outside.path().join("secret.txt");
    std::fs::write(&outside_file, "secret")?;
    let root = ValidatedRoot::new(root_dir.path())?;

    let err = BoundedPath::existing_child(&root, &outside_file).unwrap_err();

    assert!(err.to_string().contains("escapes scan root"));
    Ok(())
}

#[test]
fn bounded_existing_relative_rejects_symlink_escape_when_supported() -> anyhow::Result<()> {
    let root_dir = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let outside_file = outside.path().join("secret.txt");
    let link = root_dir.path().join("secret-link.txt");
    std::fs::write(&outside_file, "secret")?;

    if create_file_symlink(&outside_file, &link).is_err() {
        return Ok(());
    }

    let root = ValidatedRoot::new(root_dir.path())?;
    let err = BoundedPath::existing_relative(&root, Path::new("secret-link.txt")).unwrap_err();

    assert!(err.to_string().contains("escapes scan root"));
    Ok(())
}

#[test]
fn bounded_existing_relative_reports_missing_only_for_true_not_found() -> anyhow::Result<()> {
    let root_dir = tempfile::tempdir()?;
    let root = ValidatedRoot::new(root_dir.path())?;

    let err = BoundedPath::existing_relative(&root, Path::new("missing.rs")).unwrap_err();

    assert!(matches!(err, PathViolation::Missing(_)));
    Ok(())
}

#[test]
fn bounded_existing_relative_dangling_symlink_is_not_missing_when_supported() -> anyhow::Result<()>
{
    let root_dir = tempfile::tempdir()?;
    let missing_target = root_dir.path().join("missing-target.txt");
    let link = root_dir.path().join("dangling-link.txt");

    if create_file_symlink(&missing_target, &link).is_err() {
        return Ok(());
    }

    let root = ValidatedRoot::new(root_dir.path())?;
    let err = BoundedPath::existing_relative(&root, Path::new("dangling-link.txt")).unwrap_err();

    assert!(matches!(err, PathViolation::CanonicalizeFailed { .. }));
    assert!(err.to_string().contains("Failed to resolve bounded path"));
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
