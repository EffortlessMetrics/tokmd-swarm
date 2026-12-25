//! Select a run artifact without treating a broken link as a missing name.

use std::fs::{File, TryLockError};
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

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
pub(crate) fn ensure_available(root: &Path) -> Result<()> {
    let stage = root.join(crate::bundle_generation::STAGE);
    match stage.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).context(InputProblem::Inspect(stage)),
        Ok(_) => Err(InputProblem::Reserved(stage).into()),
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

/// Read an input the caller named, which may be a pipe such as `<(command)`.
/// Artifacts found inside a directory must use `read_text` instead.
pub(crate) fn read_operand(path: &Path, role: Option<FileRole>) -> Result<String> {
    #[cfg(unix)]
    if is_stream(path) {
        return std::fs::read_to_string(path).with_context(|| ReadContext {
            role,
            path: path.to_owned(),
        });
    }
    read_checked(path, role)
}

/// A pipe or an unlinked here-document behind `/dev/fd` has no filename to
/// resolve, and no bundle switch can replace it.
#[cfg(unix)]
fn is_stream(path: &Path) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};

    path.metadata().is_ok_and(|meta| {
        meta.file_type().is_fifo() || (meta.nlink() == 0 && path.canonicalize().is_err())
    })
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
    let text = File::open(source)
        .and_then(|file| {
            let lock = file.try_lock_shared();
            read_locked(file, lock)
        })
        .with_context(context)?;
    ensure_available(parent).with_context(context)?;
    if let Some(dir) = target_parent {
        ensure_available(dir).with_context(context)?;
    }
    Ok(text)
}

// Preserve the platform's original directory error, including on Windows
// where opening a directory for reading may fail with PermissionDenied.
fn directory_error(source: &Path, role: FileRole) -> anyhow::Error {
    let error = match File::open(source).and_then(|mut file| file.read(&mut [0])) {
        Err(error) => anyhow::Error::new(error),
        Ok(_) => anyhow::anyhow!("Input changed while reading"),
    };
    error.context(DirectoryRead(role))
}

fn read_locked(mut file: File, lock: Result<(), TryLockError>) -> std::io::Result<String> {
    // A switch preserves existing file objects. A check of the directory
    // alone cannot detect two generations read through one file handle.
    let locked = match lock {
        Ok(()) => true,
        Err(error @ TryLockError::WouldBlock) => return Err(error.into()),
        // Some network and virtual filesystems have no advisory locks, and the
        // error code varies. Only contention shows that a writer is active.
        Err(TryLockError::Error(_)) => false,
    };
    let mut text = String::new();
    let read = file.read_to_string(&mut text);
    if locked {
        read.and(file.unlock())?;
    } else {
        read?;
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_contended_lock_prevents_reading() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lang.json");
        std::fs::write(&path, "saved")?;
        let unavailable = std::io::Error::from(std::io::ErrorKind::Unsupported);
        assert_eq!(
            read_locked(File::open(&path)?, Err(TryLockError::Error(unavailable)))?,
            "saved"
        );
        let busy = read_locked(File::open(&path)?, Err(TryLockError::WouldBlock));
        assert_eq!(
            busy.err().map(|error| error.kind()),
            Some(std::io::ErrorKind::WouldBlock)
        );
        Ok(())
    }
}
