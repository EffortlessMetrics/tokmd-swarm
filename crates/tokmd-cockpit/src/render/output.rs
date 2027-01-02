//! Contained artifact output writer for cockpit artifacts and review packets.
//!
//! Ensures every subdirectory and target file written inside an output
//! directory stays within the resolved output root and never follows
//! pre-existing symlinks or Windows reparse points.

use std::ffi::OsStr;
use std::fs::{self, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// An output directory whose canonical root has been established and under
/// which all writes are strictly contained.
pub(super) struct ContainedOutputDir {
    root: PathBuf,
}

impl ContainedOutputDir {
    /// Ensure `dir` exists as a directory and resolve its canonical root.
    pub(super) fn create(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)
            .with_context(|| format!("create output directory {}", dir.display()))?;
        let root = dir
            .canonicalize()
            .with_context(|| format!("resolve output directory {}", dir.display()))?;
        ensure!(
            root.is_dir(),
            "output path is not a directory: {}",
            dir.display()
        );
        Ok(Self { root })
    }

    /// Pre-validate that a relative path under the output root does not
    /// traverse outside the root and that no existing component along the path
    /// is a symlink/reparse point or unexpected entry type.
    pub(super) fn check_relative(&self, relative: &Path) -> Result<()> {
        let components = validated_components(relative)?;
        let mut cursor = self.root.clone();
        let last_index = components.len().saturating_sub(1);

        for (idx, component) in components.into_iter().enumerate() {
            cursor.push(component);
            match fs::symlink_metadata(&cursor) {
                Ok(meta) => {
                    ensure!(
                        !is_symlink_or_reparse(&meta),
                        "refusing to follow symlink inside output directory: {}",
                        relative.display()
                    );
                    if idx < last_index {
                        ensure!(
                            meta.is_dir(),
                            "expected directory inside output directory: {}",
                            relative.display()
                        );
                    } else {
                        ensure!(
                            meta.is_file(),
                            "expected regular file inside output directory: {}",
                            relative.display()
                        );
                    }
                    self.ensure_contained(&cursor, relative)?;
                }
                Err(err) if err.kind() == io::ErrorKind::NotFound => break,
                Err(err) => {
                    return Err(err).with_context(|| {
                        format!(
                            "inspect output path {} under {}",
                            relative.display(),
                            self.root.display()
                        )
                    });
                }
            }
        }
        Ok(())
    }

    /// Write `contents` to `relative` inside the contained output root,
    /// creating any missing subdirectories safely and rejecting symlinks or
    /// reparse points at any directory or file component.
    pub(super) fn write_file(&self, relative: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
        let components = validated_components(relative)?;
        let mut cursor = self.root.clone();
        let last_index = components.len().saturating_sub(1);

        for (idx, component) in components.into_iter().enumerate() {
            cursor.push(component);
            if idx < last_index {
                self.ensure_subdir(&cursor, relative)?;
            }
        }

        write_regular_file(&self.root, &cursor, relative, contents.as_ref())
    }

    fn ensure_subdir(&self, path: &Path, relative: &Path) -> Result<()> {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                ensure!(
                    !is_symlink_or_reparse(&meta),
                    "refusing to follow symlinked directory inside output directory: {}",
                    relative.display()
                );
                ensure!(
                    meta.is_dir(),
                    "output subdirectory path is not a directory: {}",
                    relative.display()
                );
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => match fs::create_dir(path) {
                Ok(()) => {}
                Err(create_err) if create_err.kind() == io::ErrorKind::AlreadyExists => {
                    let meta = fs::symlink_metadata(path).with_context(|| {
                        format!("inspect created subdirectory for {}", relative.display())
                    })?;
                    ensure!(
                        !is_symlink_or_reparse(&meta) && meta.is_dir(),
                        "output subdirectory path is not a regular directory: {}",
                        relative.display()
                    );
                }
                Err(create_err) => {
                    return Err(create_err).with_context(|| {
                        format!("create subdirectory for {}", relative.display())
                    });
                }
            },
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("inspect subdirectory for {}", relative.display()));
            }
        }
        self.ensure_contained(path, relative)
    }

    fn ensure_contained(&self, path: &Path, relative: &Path) -> Result<()> {
        let resolved = path
            .canonicalize()
            .with_context(|| format!("resolve output path {}", relative.display()))?;
        ensure!(
            resolved.starts_with(&self.root),
            "output path resolves outside output directory: {}",
            relative.display()
        );
        Ok(())
    }
}

fn validated_components(relative: &Path) -> Result<Vec<&OsStr>> {
    ensure!(
        !relative.is_absolute(),
        "output path must be relative: {}",
        relative.display()
    );
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part),
            _ => bail!(
                "output path must contain only normal components: {}",
                relative.display()
            ),
        }
    }
    ensure!(!parts.is_empty(), "output path must not be empty");
    Ok(parts)
}

fn is_symlink_or_reparse(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_type().is_symlink()
            || (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

fn write_regular_file(root: &Path, target: &Path, relative: &Path, bytes: &[u8]) -> Result<()> {
    match fs::symlink_metadata(target) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            }
            let mut file = options
                .open(target)
                .with_context(|| format!("create output file {}", relative.display()))?;
            let meta = file
                .metadata()
                .with_context(|| format!("inspect created output file {}", relative.display()))?;
            ensure!(
                !is_symlink_or_reparse(&meta) && meta.is_file(),
                "created output target is not a regular file: {}",
                relative.display()
            );
            file.write_all(bytes)
                .with_context(|| format!("write output file {}", relative.display()))?;
            Ok(())
        }
        Ok(before) => {
            ensure!(
                !is_symlink_or_reparse(&before),
                "refusing to follow symlinked target file inside output directory: {}",
                relative.display()
            );
            ensure!(
                before.is_file(),
                "output target is not a regular file: {}",
                relative.display()
            );
            let resolved = target
                .canonicalize()
                .with_context(|| format!("resolve output file {}", relative.display()))?;
            ensure!(
                resolved.starts_with(root),
                "output file resolves outside output directory: {}",
                relative.display()
            );

            let mut options = OpenOptions::new();
            options.write(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            }
            let mut file = options
                .open(target)
                .with_context(|| format!("open output file {}", relative.display()))?;
            let after = file
                .metadata()
                .with_context(|| format!("inspect output file {}", relative.display()))?;
            ensure!(
                !is_symlink_or_reparse(&after) && after.is_file(),
                "output target changed while opening: {}",
                relative.display()
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                ensure!(
                    (after.dev(), after.ino()) == (before.dev(), before.ino()),
                    "output target changed while opening: {}",
                    relative.display()
                );
            }
            file.set_len(0)
                .with_context(|| format!("truncate output file {}", relative.display()))?;
            file.write_all(bytes)
                .with_context(|| format!("write output file {}", relative.display()))?;
            Ok(())
        }
        Err(err) => Err(err).with_context(|| format!("inspect output file {}", relative.display())),
    }
}
