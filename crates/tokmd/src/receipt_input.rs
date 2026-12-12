//! Select a run artifact without treating a broken link as a missing name.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// A withdrawn receipt is indistinguishable from a bare export or live
/// source directory without the reservation. It also survives failed recovery.
fn ensure_available(root: &Path) -> Result<()> {
    let stage = root.join(crate::bundle_generation::STAGE);
    match stage.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("Failed to inspect {}", stage.display())),
        Ok(_) => anyhow::bail!(
            "Bundle update in progress or requires recovery at {}",
            stage.display()
        ),
    }
}

/// The first directory entry is authoritative even when opening its target
/// will fail. Only an absent entry permits trying the next filename.
pub(crate) fn first_artifact(root: &Path, names: &[&str]) -> Result<Option<PathBuf>> {
    ensure_available(root)?;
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
    ensure_available(root)?;
    Ok(None)
}

/// A FIFO at a conventional filename would block even directory discovery.
/// Follow symlinks, but require a regular file before opening the target.
pub(crate) fn read_text(path: &Path) -> Result<String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    ensure_available(parent)?;
    let context = || format!("Failed to read {}", path.display());
    let metadata = std::fs::metadata(path).with_context(context)?;
    anyhow::ensure!(
        metadata.is_file(),
        "Expected a regular file at {}",
        path.display()
    );
    let text = std::fs::read_to_string(path).with_context(context)?;
    ensure_available(parent)?;
    Ok(text)
}
