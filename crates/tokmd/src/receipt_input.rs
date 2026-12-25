//! Select a run artifact without treating a broken link as a missing name.

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::bundle_generation::Reservation;

/// Known UTF-8 JSON reader roles; file loading adds positive directory evidence.
#[derive(Clone, Copy, Debug)]
pub(crate) enum FileRole {
    Baseline,
    Receipt,
}

impl FileRole {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Baseline => "baseline",
            Self::Receipt => "receipt",
        }
    }
}

/// Typed context added after a failed read and positive directory metadata.
#[derive(Debug)]
pub(crate) struct DirectoryRead(pub(crate) FileRole);

impl std::fmt::Display for DirectoryRead {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Expected a {} JSON file, but found a directory",
            self.0.name()
        )
    }
}

/// Mark local read failures without interpreting words inside the selected name.
#[derive(Debug)]
pub(crate) struct ReadContext {
    role: Option<FileRole>,
    path: PathBuf,
}

impl std::fmt::Display for ReadContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.role {
            Some(role) => write!(
                f,
                "Failed to read {} from {}",
                role.name(),
                self.path.display()
            ),
            None => write!(f, "Failed to read {}", self.path.display()),
        }
    }
}

#[derive(Debug)]
pub(crate) enum InputProblem {
    Inspect(PathBuf),
    Reserved(PathBuf),
    Changed(PathBuf),
    NotRegular(PathBuf),
}

impl std::fmt::Display for InputProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inspect(path) => write!(f, "Failed to inspect {}", path.display()),
            Self::Reserved(path) => write!(
                f,
                "Bundle update in progress or requires recovery at {}",
                path.display()
            ),
            Self::Changed(path) => write!(
                f,
                "Directory changed during receipt discovery at {}. Retry with stable inputs",
                path.display()
            ),
            Self::NotRegular(path) => write!(f, "Expected a regular file at {}", path.display()),
        }
    }
}

impl std::error::Error for InputProblem {}

/// A withdrawn receipt is indistinguishable from a bare export or live
/// source directory without the reservation. It also survives failed recovery.
/// A writer that died before its switch left the public files as they were.
pub(crate) fn ensure_available(root: &Path) -> Result<()> {
    let stage = root.join(crate::bundle_generation::STAGE);
    match stage.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).context(InputProblem::Inspect(stage)),
        Ok(_) => match Reservation::inspect(&stage, false) {
            Ok(Reservation::Abandoned(_)) => Ok(()),
            _ => Err(InputProblem::Reserved(stage).into()),
        },
    }
}

/// The first directory entry is authoritative even when opening its target
/// will fail. Only an absent entry permits trying the next filename.
pub(crate) fn first_artifact(root: &Path, names: &[&str]) -> Result<Option<PathBuf>> {
    let modified = || root.metadata().and_then(|meta| meta.modified()).ok();
    let before = modified();
    ensure_available(root)?;
    if let Some(path) = find_entry(root, names)? {
        return Ok(Some(path));
    }
    // A full switch can finish between two reservation checks. Repeat the
    // lookup before interpreting withdrawn artifacts as a live directory.
    ensure_available(root)?;
    let selected = find_entry(root, names)?;
    if selected.is_none() {
        ensure_available(root)?;
        anyhow::ensure!(before == modified(), InputProblem::Changed(root.to_owned()));
    }
    Ok(selected)
}

fn find_entry(root: &Path, names: &[&str]) -> Result<Option<PathBuf>> {
    for name in names {
        let path = root.join(name);
        match path.symlink_metadata() {
            Ok(_) => return Ok(Some(path)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).context(ReadContext { role: None, path });
            }
        }
    }
    Ok(None)
}

/// A FIFO at a conventional filename would block even directory discovery.
/// Follow symlinks, but require a regular file before opening the target.
pub(crate) fn read_text(path: &Path) -> Result<String> {
    read_checked(path, None)
}

#[cfg(feature = "analysis")]
pub(crate) fn read_gate_json(path: &Path, role: FileRole) -> Result<String> {
    read_checked(path, Some(role))
}

fn read_checked(path: &Path, role: Option<FileRole>) -> Result<String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let context = || ReadContext {
        role,
        path: path.to_owned(),
    };
    ensure_available(parent).with_context(context)?;
    // Directory symlinks are followed by the parent check. For a file
    // symlink, pin the resolved name and check its reservation as well.
    let entry = path.symlink_metadata().map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound && !matches!(role, Some(FileRole::Baseline))
        {
            anyhow::Error::new(error).context(format!("Path not found: {}", path.display()))
        } else {
            anyhow::Error::new(error).context(context())
        }
    })?;
    let target = entry
        .is_symlink()
        .then(|| path.canonicalize())
        .transpose()
        .with_context(context)?;
    let target_parent = target.as_deref().and_then(Path::parent);
    if let Some(dir) = target_parent {
        ensure_available(dir).with_context(context)?;
    }
    let (source, metadata) = match target.as_deref() {
        Some(source) => (source, source.metadata().with_context(context)?),
        None => (path, entry),
    };
    if metadata.is_dir()
        && let Some(role) = role
    {
        return Err(directory_error(source, role)).with_context(context);
    }
    if !metadata.is_file() {
        return Err(InputProblem::NotRegular(path.to_owned())).with_context(context);
    }
    let text = read_locked(source).with_context(context)?;
    ensure_available(parent).with_context(context)?;
    if let Some(dir) = target_parent {
        ensure_available(dir).with_context(context)?;
    }
    Ok(text)
}

// Preserve the platform's original directory error, including on Windows
// where opening a directory for reading may fail with PermissionDenied.
fn directory_error(source: &Path, role: FileRole) -> anyhow::Error {
    let error = match std::fs::File::open(source).and_then(|mut file| file.read(&mut [0])) {
        Err(error) => anyhow::Error::new(error),
        Ok(_) => anyhow::anyhow!("Input changed while reading"),
    };
    error.context(DirectoryRead(role))
}

fn read_locked(source: &Path) -> std::io::Result<String> {
    // A switch preserves existing file objects. A check of the directory
    // alone cannot detect two generations read through one file handle.
    let mut file = std::fs::File::open(source)?;
    file.try_lock_shared().map_err(std::io::Error::from)?;
    let mut text = String::new();
    let read = file.read_to_string(&mut text);
    read.and(file.unlock())?;
    Ok(text)
}
