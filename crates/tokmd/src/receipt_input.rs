//! Select a run artifact without treating a broken link as a missing name.

use std::io::Read;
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
    if let Some(path) = find_entry(root, names)? {
        return Ok(Some(path));
    }
    // A full switch can finish between two reservation checks. Repeat the
    // lookup before interpreting withdrawn artifacts as a live directory.
    ensure_available(root)?;
    find_entry(root, names)
}

fn find_entry(root: &Path, names: &[&str]) -> Result<Option<PathBuf>> {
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
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    ensure_available(parent)?;
    let context = || format!("Failed to read {}", path.display());
    let metadata = std::fs::metadata(path).with_context(context)?;
    anyhow::ensure!(
        metadata.is_file(),
        "Expected a regular file at {}",
        path.display()
    );
    // A switch preserves existing file objects. A check of the directory
    // alone cannot detect two generations read through one file handle.
    let mut file = std::fs::File::open(path).with_context(context)?;
    file.try_lock_shared().with_context(context)?;
    let mut text = String::new();
    file.read_to_string(&mut text).with_context(context)?;
    ensure_available(parent)?;
    Ok(text)
}
