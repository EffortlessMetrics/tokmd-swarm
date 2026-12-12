//! Select a run artifact without treating a broken link as a missing name.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// The first directory entry is authoritative even when opening its target
/// will fail. Only an absent entry permits trying the next filename.
pub(crate) fn first_artifact(root: &Path, names: &[&str]) -> Result<Option<PathBuf>> {
    for name in names {
        let path = root.join(name);
        match path.symlink_metadata() {
            Ok(_) => return Ok(Some(path)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).with_context(|| format!("Failed to read {}", path.display()));
            }
        }
    }
    Ok(None)
}

/// A FIFO at a conventional filename would block even directory discovery.
/// Follow symlinks, but require a regular file before opening the target.
pub(crate) fn read_text(path: &Path) -> Result<String> {
    let context = || format!("Failed to read {}", path.display());
    let metadata = std::fs::metadata(path).with_context(context)?;
    anyhow::ensure!(
        metadata.is_file(),
        "Expected a regular file at {}",
        path.display()
    );
    std::fs::read_to_string(path).with_context(context)
}
