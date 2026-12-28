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

/// Only a directly selected operand can be a pipe. One selected by pathname
/// still participates in the reservation checks for the entry and its target.
/// One inherited as a descriptor does not: bundle members are regular files.
pub(crate) fn read_operand(path: &Path, role: Option<FileRole>) -> Result<String> {
    read_checked(path, role, true)
}

/// Inspect the entry of an explicit operand before following any links.
/// Keep the selected path for reservations, diagnostics and source labels.
pub(crate) fn operand_entry(path: &Path) -> std::io::Result<std::fs::Metadata> {
    #[cfg(target_os = "macos")]
    let path = darwin_operand_link(path);
    path.symlink_metadata()
}

#[cfg(any(target_os = "macos", test))]
fn darwin_operand_link(path: &Path) -> &Path {
    // Darwin's /dev/stdin links to fd/0. Inspecting the link itself avoids
    // asking devfs for the synthetic node's type before we inspect stdin.
    if path.as_os_str() == "/dev/fd/0" {
        Path::new("/dev/stdin")
    } else {
        path
    }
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

/// A socket has no reader-side pathname. Only an inherited descriptor, such as
/// the stdin that Node gives a child process, can select one.
#[cfg(unix)]
fn is_socket_descriptor(path: &Path, meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::FileTypeExt;
    is_descriptor(path) && meta.file_type().is_socket()
}

/// Inspect the inherited descriptor itself. Darwin's devfs type is a
/// snapshot shared across lookups of the same descriptor number. Linux
/// cannot reopen a socket through its procfs link.
#[cfg(unix)]
fn stdin_socket(path: &Path, entry: &std::fs::Metadata) -> std::io::Result<Option<File>> {
    use std::os::fd::AsFd;
    use std::os::unix::fs::FileTypeExt;

    let stdin_path = path == Path::new("/dev/stdin")
        || path == Path::new("/dev/fd/0")
        || path == Path::new("/proc/self/fd/0");
    if !stdin_path || !(entry.is_symlink() || entry.file_type().is_socket()) {
        return Ok(None);
    }
    let input = File::from(std::io::stdin().as_fd().try_clone_to_owned()?);
    Ok(input.metadata()?.file_type().is_socket().then_some(input))
}

/// The object to read, and the name whose directory can reserve it.
struct Target {
    source: PathBuf,
    name: Option<PathBuf>,
}

fn resolve_target(path: &Path, operand: bool) -> std::io::Result<Target> {
    #[cfg(not(unix))]
    let _ = operand;
    // A descriptor already selects its object. Its pathname may be gone,
    // unsearchable or reused, so it only locates the reservation to check.
    #[cfg(unix)]
    if operand && is_descriptor(path) {
        return Ok(Target {
            source: path.to_owned(),
            name: descriptor_name(&path.metadata()?, || find_name(path))?,
        });
    }
    let source = path.canonicalize()?;
    Ok(Target {
        name: Some(source.clone()),
        source,
    })
}

/// Name the regular file behind a descriptor. Pipes, sockets and unlinked
/// files have no name. If a file's name cannot be reached, neither can a
/// reservation beside it, and the shared lock still excludes an active writer.
#[cfg(unix)]
fn descriptor_name(
    meta: &std::fs::Metadata,
    find: impl FnOnce() -> std::io::Result<PathBuf>,
) -> std::io::Result<Option<PathBuf>> {
    use std::io::ErrorKind;
    use std::os::unix::fs::MetadataExt;
    if !meta.is_file() || meta.nlink() == 0 {
        return Ok(None);
    }
    match find() {
        Ok(name) => Ok(Some(name)),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::PermissionDenied
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Linux procfs links lead to the name of the open file.
#[cfg(all(unix, not(target_os = "macos")))]
fn find_name(path: &Path) -> std::io::Result<PathBuf> {
    path.canonicalize()
}

/// Darwin's realpath invents `/dev/fd/<filename>` for a file on stdin, so ask
/// the descriptor. `/dev/stdin` is the only descriptor link on this platform.
#[cfg(target_os = "macos")]
fn find_name(_path: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let name = rustix::fs::getpath(std::io::stdin())?;
    Path::new(std::ffi::OsStr::from_bytes(name.as_bytes())).canonicalize()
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
    let entry = if operand {
        operand_entry(path)
    } else {
        path.symlink_metadata()
    }
    .map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound && !matches!(role, Some(FileRole::Baseline))
        {
            anyhow::Error::new(error).context(format!("Path not found: {}", path.display()))
        } else {
            anyhow::Error::new(error).context(context())
        }
    })?;
    #[cfg(unix)]
    if operand && let Some(socket) = stdin_socket(path, &entry).with_context(context)? {
        let text = std::io::read_to_string(socket).with_context(context)?;
        ensure_available(parent).with_context(context)?;
        return Ok(text);
    }
    let target = entry
        .is_symlink()
        .then(|| resolve_target(path, operand))
        .transpose()
        .with_context(context)?;
    let target_parent = target
        .as_ref()
        .and_then(|target| target.name.as_deref())
        .and_then(Path::parent);
    if let Some(dir) = target_parent {
        ensure_available(dir).with_context(context)?;
    }
    let (source, metadata) = match target.as_ref() {
        Some(Target { source, .. }) => (source.as_path(), source.metadata().with_context(context)?),
        None => (path, entry),
    };
    if metadata.is_dir()
        && let Some(role) = role
    {
        return Err(directory_error(source, role)).with_context(context);
    }
    let pipe = operand && is_pipe(&metadata);
    #[cfg(unix)]
    let socket = operand && is_socket_descriptor(path, &metadata);
    #[cfg(not(unix))]
    let socket = false;
    if !metadata.is_file() && !pipe && !socket {
        return Err(InputProblem::NotRegular(path.to_owned())).with_context(context);
    }
    let text = if pipe || socket {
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

    #[test]
    fn darwin_redirects_only_the_literal_stdin_alias() {
        assert_eq!(
            darwin_operand_link(Path::new("/dev/fd/0")),
            Path::new("/dev/stdin")
        );
        for name in [
            "/dev/fd/0/",
            "/dev/fd/0/.",
            "/dev/fd/1",
            "/dev/fd/00",
            "fd/0",
        ] {
            let path = Path::new(name);
            assert_eq!(darwin_operand_link(path).as_os_str(), path.as_os_str());
        }
    }

    // The lookup stands in for the platform call, so this covers macOS rules.
    #[cfg(unix)]
    #[test]
    fn only_a_reachable_file_name_locates_a_reservation() -> Result<()> {
        use std::io::ErrorKind;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lang.json");
        let file = File::create(&path)?;
        let named = file.metadata()?;
        assert_eq!(
            descriptor_name(&named, || Ok(path.clone()))?.as_ref(),
            Some(&path)
        );
        for kind in [
            ErrorKind::NotFound,
            ErrorKind::NotADirectory,
            ErrorKind::PermissionDenied,
        ] {
            assert_eq!(descriptor_name(&named, || Err(kind.into()))?, None);
        }
        let failure = descriptor_name(&named, || Err(ErrorKind::Other.into()));
        assert_eq!(
            failure.err().map(|error| error.kind()),
            Some(ErrorKind::Other)
        );

        std::fs::remove_file(&path)?;
        for unnamed in [file.metadata()?, dir.path().metadata()?] {
            assert_eq!(descriptor_name(&unnamed, || Ok(path.clone()))?, None);
        }
        Ok(())
    }

    // A socket file is an endpoint, not a stream that an operand can select.
    #[cfg(unix)]
    #[test]
    fn a_socket_pathname_is_not_a_receipt() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("old.json");
        let _listener = std::os::unix::net::UnixListener::bind(&path)?;
        let failure = read_operand(&path, None)
            .err()
            .context("read a socket file")?;
        assert!(matches!(
            failure.downcast_ref::<InputProblem>(),
            Some(InputProblem::NotRegular(_))
        ));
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
