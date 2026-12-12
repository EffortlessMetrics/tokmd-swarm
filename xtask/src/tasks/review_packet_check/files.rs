//! Keep the file that was checked open through decoding or hashing.
use super::HOSTED_COMMENT_COPY;
use anyhow::{Context, Result, bail, ensure};
use same_file::Handle;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

pub(super) struct PacketFiles {
    root: PathBuf,
    #[cfg(any(unix, windows))]
    directory: File,
    hosted: Option<Handle>,
}

impl PacketFiles {
    pub(super) fn new(dir: &Path) -> Result<Self> {
        let root = dir
            .canonicalize()
            .with_context(|| format!("resolve review packet directory {}", dir.display()))?;
        let mut packet = Self {
            #[cfg(unix)]
            directory: unix_open_root(&root)?,
            #[cfg(windows)]
            directory: windows_open(&root, true)?,
            root,
            hosted: None,
        };
        // Hold the reserved file's identity even if it has another hard link.
        // The hosted copy is optional and its contents are never read.
        match fs::symlink_metadata(packet.root.join(HOSTED_COMMENT_COPY)) {
            Ok(metadata) if metadata.is_file() => {
                let copy = packet.open_below(Path::new(HOSTED_COMMENT_COPY))?;
                packet.hosted = Some(Handle::from_file(copy)?);
            }
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        Ok(packet)
    }

    /// Accept an internal directory alias, but never a link in the file slot.
    pub(super) fn open(&self, relative: &Path) -> Result<Handle> {
        let path = self.root.join(relative);
        let before = fs::symlink_metadata(&path).context("is missing")?;
        ensure!(before.is_file(), "is not a regular file");
        let resolved = path.canonicalize().context("could not be resolved")?;
        let local = resolved
            .strip_prefix(&self.root)
            .context("resolves outside packet directory")?;
        let file = self.open_below(local).context("could not be opened")?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), "is not a regular file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                (metadata.dev(), metadata.ino()) == (before.dev(), before.ino()),
                "changed while opening"
            );
        }
        let handle = Handle::from_file(file)?;
        if local == Path::new(HOSTED_COMMENT_COPY) || self.hosted.as_ref() == Some(&handle) {
            bail!("hosted comment copy `{HOSTED_COMMENT_COPY}` must not be listed in manifest");
        }
        Ok(handle)
    }

    // The input is relative to the canonical packet root. Reopen no pathname
    // after this walk. Never follow a substituted link in any component.
    #[cfg(unix)]
    fn open_below(&self, local: &Path) -> Result<File> {
        use rustix::fs::{Mode, OFlags, openat};
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK;
        let mut directory = self.directory.try_clone()?;
        let parent = local.parent().context("missing packet file name")?;
        for component in parent.iter() {
            directory = openat(
                &directory,
                component,
                flags | OFlags::DIRECTORY,
                Mode::empty(),
            )?
            .into();
        }
        let name = local.file_name().context("missing packet file name")?;
        Ok(openat(&directory, name, flags, Mode::empty())?.into())
    }

    #[cfg(windows)]
    fn open_below(&self, local: &Path) -> Result<File> {
        // Keep each directory open without sharing delete access until the
        // leaf is open. Reparse points are inspected instead of traversed.
        let mut directories = vec![self.directory.try_clone()?];
        let mut path = self.root.clone();
        for component in local.parent().context("missing packet file name")?.iter() {
            path.push(component);
            directories.push(windows_open(&path, true)?);
        }
        path.push(local.file_name().context("missing packet file name")?);
        windows_open(&path, false)
    }

    #[cfg(not(any(unix, windows)))]
    fn open_below(&self, _local: &Path) -> Result<File> {
        bail!("packet file identity checks require Unix or Windows")
    }
}

#[cfg(unix)]
fn unix_open_root(root: &Path) -> Result<File> {
    use rustix::fs::{Mode, OFlags, open};
    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY | OFlags::NOFOLLOW;
    Ok(open(root, flags, Mode::empty())?.into())
}

#[cfg(windows)]
fn windows_open(path: &Path, directory: bool) -> Result<File> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let mut options = File::options();
    options
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
    let mut flags = FILE_FLAG_OPEN_REPARSE_POINT;
    if directory {
        flags |= FILE_FLAG_BACKUP_SEMANTICS;
        options.access_mode(0);
    }
    let file = options.custom_flags(flags).open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 && meta.is_dir() == directory,
        "unexpected packet entry type"
    );
    Ok(file)
}
