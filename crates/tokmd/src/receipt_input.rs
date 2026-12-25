//! Select a run artifact without treating a broken link as a missing name.

use std::fs::{File, TryLockError};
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
    abandoned_stage(root).map(|_| ())
}

/// Only an inspected, abandoned reservation can be ignored during a live scan.
pub(crate) fn abandoned_stage(root: &Path) -> Result<Option<PathBuf>> {
    let stage = root.join(crate::bundle_generation::STAGE);
    match stage.symlink_metadata() {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).context(InputProblem::Inspect(stage)),
        Ok(_) => match Reservation::inspect(&stage, false) {
            Ok(Reservation::Abandoned(_)) => Ok(Some(stage)),
            Ok(Reservation::Active | Reservation::Unresolved) => {
                Err(InputProblem::Reserved(stage).into())
            }
            Err(err) => Err(err).context(InputProblem::Inspect(stage)),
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
    read_checked(path, None, false)
}

#[cfg(feature = "analysis")]
pub(crate) fn read_configured_baseline(path: &Path) -> Result<String> {
    read_checked(path, Some(FileRole::Baseline), false)
}

/// Only a directly selected operand can be a pipe. Named pipes still
/// participate in the reservation checks for the entry and its target.
pub(crate) fn read_operand(path: &Path, role: Option<FileRole>) -> Result<String> {
    read_checked(path, role, true)
}

#[cfg(unix)]
fn is_descriptor(path: &Path) -> bool {
    path == Path::new("/dev/stdin")
        || (matches!(path.parent(), Some(dir) if dir == Path::new("/dev/fd") || dir == Path::new("/proc/self/fd"))
            && path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().iter().all(u8::is_ascii_digit)))
}

fn is_pipe(meta: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        meta.file_type().is_fifo()
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        false
    }
}

#[cfg(all(unix, feature = "analysis"))]
pub(crate) fn is_stream_operand(path: &Path) -> bool {
    is_descriptor(path) || path.metadata().is_ok_and(|meta| is_pipe(&meta))
}

#[cfg(unix)]
fn is_pipe_or_unlinked_file(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    is_pipe(meta) || (meta.is_file() && meta.nlink() == 0)
}

/// Linux names anonymous pipes and deleted files in /proc without a
/// resolvable pathname. Only the explicit descriptor can open that object.
fn resolve_target(path: &Path, operand: bool) -> std::io::Result<Option<PathBuf>> {
    #[cfg(not(unix))]
    let _ = operand;
    // Darwin's /dev/stdin points to fd/0. Its devfs descriptor has no
    // stable filename for realpath to recover. Keep that device path, so
    // both the pipe and an unlinked file open the inherited descriptor.
    // Inspect the device entry itself. Links (including Linux procfs) and
    // still-named regular files must keep the normal reservation checks.
    #[cfg(unix)]
    if operand && path == Path::new("/dev/stdin") {
        let target = Path::new("/dev").join(path.read_link()?);
        if target == Path::new("/dev/fd/0") && is_pipe_or_unlinked_file(&target.symlink_metadata()?)
        {
            return Ok(Some(target));
        }
    }
    match path.canonicalize() {
        Ok(target) => Ok(Some(target)),
        #[cfg(unix)]
        Err(error)
            if operand && is_descriptor(path) && error.kind() == std::io::ErrorKind::NotFound =>
        {
            if is_pipe_or_unlinked_file(&path.metadata()?) {
                Ok(None)
            } else {
                Err(error)
            }
        }
        Err(error) => Err(error),
    }
}

fn read_checked(path: &Path, role: Option<FileRole>, operand: bool) -> Result<String> {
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
        .then(|| resolve_target(path, operand))
        .transpose()
        .with_context(context)?
        .flatten();
    let target_parent = target.as_deref().and_then(Path::parent);
    if let Some(dir) = target_parent {
        ensure_available(dir).with_context(context)?;
    }
    let (source, metadata) = match target.as_deref() {
        Some(source) => (source, source.metadata().with_context(context)?),
        None if entry.is_symlink() => (path, path.metadata().with_context(context)?),
        None => (path, entry),
    };
    if metadata.is_dir()
        && let Some(role) = role
    {
        return Err(directory_error(source, role)).with_context(context);
    }
    let pipe = operand && is_pipe(&metadata);
    if !metadata.is_file() && !pipe {
        return Err(InputProblem::NotRegular(path.to_owned())).with_context(context);
    }
    let text = if pipe {
        std::fs::read_to_string(source)
    } else {
        File::open(source).and_then(|file| {
            let lock = file.try_lock_shared();
            read_locked(file, lock)
        })
    }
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
        Err(TryLockError::Error(error)) if error.kind() == std::io::ErrorKind::Unsupported => false,
        Err(error) => return Err(error.into()),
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

    #[cfg(unix)]
    #[test]
    fn descriptor_shortcut_excludes_links_and_named_files() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let name = dir.path().join("lang.json");
        let link = dir.path().join("link");
        let file = File::create(&name)?;
        std::os::unix::fs::symlink(&name, &link)?;
        assert!(!is_pipe_or_unlinked_file(&link.symlink_metadata()?));
        assert!(!is_pipe_or_unlinked_file(&file.metadata()?));
        std::fs::remove_file(&name)?;
        assert!(is_pipe_or_unlinked_file(&file.metadata()?));
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn unlinked_regular_descriptor_still_observes_a_writer_lock() -> Result<()> {
        use std::io::Write;
        use std::os::fd::AsRawFd;
        let mut file = tempfile::tempfile()?;
        file.write_all(b"saved")?;
        let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        file.try_lock()?;
        let blocked = read_operand(&path, None)
            .err()
            .context("read through a writer lock")?;
        assert_eq!(
            blocked
                .downcast_ref::<std::io::Error>()
                .map(|error| error.kind()),
            Some(std::io::ErrorKind::WouldBlock)
        );
        file.unlock()?;
        assert_eq!(read_operand(&path, None)?, "saved");
        Ok(())
    }

    #[test]
    fn only_unsupported_locks_allow_unlocked_reading() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lang.json");
        std::fs::write(&path, "saved")?;
        let unavailable = std::io::Error::from(std::io::ErrorKind::Unsupported);
        assert_eq!(
            read_locked(File::open(&path)?, Err(TryLockError::Error(unavailable)))?,
            "saved"
        );
        for kind in [
            std::io::ErrorKind::PermissionDenied,
            std::io::ErrorKind::Other,
        ] {
            let failure = read_locked(File::open(&path)?, Err(TryLockError::Error(kind.into())));
            assert_eq!(failure.err().map(|error| error.kind()), Some(kind));
        }
        let busy = read_locked(File::open(&path)?, Err(TryLockError::WouldBlock));
        assert_eq!(
            busy.err().map(|error| error.kind()),
            Some(std::io::ErrorKind::WouldBlock)
        );
        Ok(())
    }
}
