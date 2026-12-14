//! Reserve the managed index and package directory before creating any
//! output parents. Resolve existing ancestors, including directory aliases.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use super::DIRECTORY;
use crate::tasks::no_panic::ALLOWLIST_PATH;

fn physical(path: &Path) -> Result<PathBuf> {
    let full = std::path::absolute(path)?;
    let mut existing = full.as_path();
    let mut tail = Vec::new();
    while !existing.try_exists()? {
        ensure!(!existing.is_symlink(), "dangling output link {existing:?}");
        tail.push(existing.file_name().context("unresolved output parent")?);
        existing = existing.parent().context("missing output parent")?;
    }
    let mut resolved = existing.canonicalize()?;
    resolved.extend(tail.into_iter().rev());
    Ok(resolved)
}

fn same_destination(left: &Path, right: &Path) -> Result<bool> {
    if physical(left)? == physical(right)? {
        return Ok(true);
    }
    if left.try_exists()? && right.try_exists()? {
        return Ok(same_file::is_same_file(left, right)?);
    }
    Ok(false)
}

pub(super) fn is_index(root: &Path, destination: &Path) -> Result<bool> {
    match fs::symlink_metadata(destination) {
        Ok(info) => ensure!(info.is_file(), "expected a regular file: {destination:?}"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("inspect no-panic output"),
    }
    let index = root.join(ALLOWLIST_PATH);
    let directory = index.with_file_name(DIRECTORY);
    let target = physical(destination)?;
    let parts = physical(&directory)?;
    ensure!(
        !target.starts_with(&parts),
        "output overlaps the managed no-panic files: {destination:?}"
    );
    if destination.try_exists()? && directory.try_exists()? {
        for item in fs::read_dir(&directory)? {
            let path = item?.path();
            ensure!(
                !same_file::is_same_file(destination, &path)?,
                "output aliases a no-panic part: {path:?}"
            );
        }
    }
    let checked = physical(&index)?;
    if target == checked {
        return Ok(true);
    }
    ensure!(
        !same_destination(destination, &index)?,
        "output aliases the no-panic index"
    );
    Ok(false)
}

pub(in crate::tasks::no_panic) fn external(root: &Path, path: &Path) -> Result<()> {
    ensure!(!is_index(root, path)?, "reserved no-panic index {path:?}");
    Ok(())
}

pub(in crate::tasks::no_panic) fn receipt(root: &Path, output: &Path, path: &Path) -> Result<()> {
    external(root, path)?;
    ensure!(
        !same_destination(path, output)?,
        "the baseline and its receipt must have different paths"
    );
    Ok(())
}
