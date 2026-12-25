//! Withdraw the previous manifest first and advertise the new one last.
use super::{DestinationError, Generation, StagedWriter, boundary, recovery_name};
use anyhow::{Result, bail, ensure};
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Each successful filesystem change is recorded before the next fallible step.
struct Switch<'a> {
    dest: &'a Path,
    stage: &'a Path,
    standalone: bool,
    saved: Vec<&'a str>,
    installed: Vec<&'a str>,
    rewritten: Vec<&'a str>,
}

pub(super) fn replace(generation: Generation, names: &[&str]) -> Result<()> {
    replace_and_retire(generation, names, &[])
}

/// Retired members need the same rollback protection as replacements. Save
/// them after withdrawing the index, but never install them in the new set.
pub(super) fn replace_and_retire(
    mut generation: Generation,
    names: &[&str],
    retired: &[&str],
) -> Result<()> {
    let mut switch = Switch {
        dest: &generation.dest,
        stage: &generation.stage,
        standalone: generation.single.is_some(),
        saved: Vec::with_capacity(names.len() + retired.len()),
        installed: Vec::with_capacity(names.len()),
        rewritten: Vec::with_capacity(names.len()),
    };

    if let Some(owner) = &generation.owner {
        // Resizing through a renamed handle fails on Windows drives in WSL.
        ensure_single_link(owner)?;
        (&*owner).write_all(b"x")?;
    }
    // On an interrupted switch or a failed recovery, leave the reservation and backups intact.
    generation.keep = true;
    let result = switch.apply(names, retired);
    if let Err(error) = &result
        && let Err(rollback) = switch.rollback()
    {
        bail!(DestinationError(format!(
            "{error:#}; rollback failed: {rollback}; recover files from {}",
            generation.stage.display()
        )));
    }
    if result.is_err() {
        generation.keep = false;
        return result;
    }

    // The index is visible. Never roll back on a cleanup error, and never
    // let Drop retry cleanup after a new writer can own this directory.
    generation.cleanup().map_err(|error| {
        DestinationError(format!(
            "Bundle published but staging cleanup failed at {}: {error}",
            generation.stage.display()
        ))
        .into()
    })
}

impl<'a> Switch<'a> {
    fn original(&self, name: &str) -> PathBuf {
        self.stage.join(recovery_name("original", name))
    }

    fn backup(&self, name: &str) -> PathBuf {
        self.stage.join(recovery_name("previous", name))
    }

    fn apply(&mut self, names: &[&'a str], retired: &[&'a str]) -> Result<()> {
        for &name in names.iter().rev().chain(retired) {
            self.withdraw(name)?;
        }
        for &name in names {
            self.install(name)?;
        }
        Ok(())
    }

    fn withdraw(&mut self, name: &'a str) -> Result<()> {
        let path = self.dest.join(name);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        ensure!(
            meta.is_file(),
            DestinationError(format!("Refusing to replace non-file {}", path.display()))
        );
        ensure!(
            !meta.permissions().readonly(),
            DestinationError(format!("Read-only bundle artifact {}", path.display()))
        );
        // Keep the existing file object, its ownership and access controls.
        // A private copy supplies the bytes if the installation fails.
        let backup = self.backup(name);
        {
            let mut old = File::options().read(true).write(true).open(&path)?;
            ensure_single_link(&old)?;
            let mut copy = StagedWriter::create(&backup)?;
            io::copy(&mut old, &mut copy)?;
            copy.flush()?;
        }
        verify_copy(&path, &backup)?;
        fs::rename(&path, self.original(name))?;
        self.saved.push(name);
        boundary("withdraw", &path)?;
        Ok(())
    }

    fn install(&mut self, name: &'a str) -> Result<()> {
        let staged = self
            .stage
            .join(if self.standalone { super::REPORT } else { name });
        let source = if self.saved.contains(&name) {
            let path = self.original(name);
            overwrite_existing(&staged, &path, || self.rewritten.push(name))?;
            path
        } else {
            staged
        };
        let dest = self.dest.join(name);
        fs::rename(source, &dest)?;
        self.installed.push(name);
        // A rename keeps the private staging ACL. Give a new file the access
        // its directory grants. A replaced file already has its own ACL back.
        #[cfg(windows)]
        if !self.saved.contains(&name) {
            super::icacls(&dest, &["/reset"])?;
            // A directory without inheritable entries leaves an empty ACL.
            let opened = File::options().read(true).write(true).open(&dest);
            if opened.is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied) {
                super::icacls(&dest, &["/grant", "*S-1-3-4:F"])?;
            }
        }
        boundary("install", &dest)?;
        Ok(())
    }

    fn rollback(&self) -> io::Result<()> {
        for &name in self.installed.iter().rev() {
            if self.saved.contains(&name) {
                fs::rename(self.dest.join(name), self.original(name))?;
            } else {
                fs::remove_file(self.dest.join(name))?;
            }
        }
        // Stop at the first recovery failure. Never restore a manifest over mixed payloads.
        for &name in self.saved.iter().rev() {
            if self.rewritten.contains(&name) {
                overwrite_existing(&self.backup(name), &self.original(name), || {})?;
            }
            fs::rename(self.original(name), self.dest.join(name))?;
        }
        Ok(())
    }
}

fn overwrite_existing(source: &Path, dest: &Path, before_write: impl FnOnce()) -> io::Result<()> {
    overwrite_with_lock(source, dest, before_write, File::try_lock)
}

fn overwrite_with_lock(
    source: &Path,
    dest: &Path,
    before_write: impl FnOnce(),
    lock: impl FnOnce(&File) -> Result<(), TryLockError>,
) -> io::Result<()> {
    let mut input = File::open(source)?;
    let file = File::options().write(true).open(dest)?;
    // Renaming a file does not invalidate an open reader. Acquire its lock
    // before truncation, leaving a busy original intact for a simple rename.
    let locked = match lock(&file) {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                format!(
                    "Cannot lock {} for replacement. Retry after readers have finished",
                    dest.display()
                ),
            ));
        }
        Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Unsupported => false,
        Err(TryLockError::Error(error)) => return Err(error),
    };
    before_write();
    let mut output = StagedWriter { file, path: dest };
    let written = output
        .file
        .set_len(0)
        .and_then(|()| io::copy(&mut input, &mut output))
        .and_then(|_| output.flush());
    // A fork in another thread can retain the open file until exec. Release
    // the lock explicitly even on a failed write so rollback can reacquire it.
    written.and(if locked { output.file.unlock() } else { Ok(()) })?;
    drop(output);
    verify_copy(source, dest)
}

fn verify_copy(source: &Path, dest: &Path) -> io::Result<()> {
    fn digest(path: &Path) -> io::Result<blake3::Hash> {
        let hash = blake3::Hasher::new()
            .update_reader(File::open(path)?)?
            .finalize();
        boundary("copy hash", path)?;
        Ok(hash)
    }
    if digest(source)? != digest(dest)? {
        return Err(io::Error::other(format!(
            "Bundle copy mismatch at {}",
            dest.display()
        )));
    }
    Ok(())
}

pub(super) fn has_single_link(file: &File) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        Ok(metadata.nlink() == 1 && metadata.mode() & 0o7000 == 0)
    }
    #[cfg(windows)]
    {
        Ok(winapi_util::file::information(file)?.number_of_links() == 1)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = file;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Cannot verify output file links on this platform",
        ))
    }
}

pub(super) fn ensure_single_link(file: &File) -> Result<()> {
    ensure!(
        has_single_link(file)?,
        "Refusing to rewrite a multiply-linked or special-mode artifact"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unsupported_locking_allows_replacement_without_a_lock() -> Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("new");
        let dest = root.path().join("saved");
        fs::write(&source, b"updated")?;
        fs::write(&dest, b"retain this")?;
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::Other,
            io::ErrorKind::WouldBlock,
        ] {
            let mut started = false;
            let result = overwrite_with_lock(
                &source,
                &dest,
                || started = true,
                |_| {
                    if kind == io::ErrorKind::WouldBlock {
                        Err(TryLockError::WouldBlock)
                    } else {
                        Err(TryLockError::Error(kind.into()))
                    }
                },
            );
            assert_eq!(result.err().map(|error| error.kind()), Some(kind));
            assert!(!started);
            assert_eq!(fs::read(&dest)?, b"retain this");
        }
        let mut started = false;
        overwrite_with_lock(
            &source,
            &dest,
            || started = true,
            |_| Err(TryLockError::Error(io::ErrorKind::Unsupported.into())),
        )?;
        assert!(started);
        assert_eq!(fs::read(&dest)?, b"updated");
        Ok(())
    }
}
