//! Flat bundle replacement. The manifest is withdrawn first and installed last.
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use tokmd_types::ArtifactEntry;

mod switch;
#[cfg(test)]
mod tests;

const MANIFEST: &str = "manifest.json";
const STAGE: &str = ".tokmd-bundle-stage";
// Only these writer-owned names may be moved or removed.
const MEMBERS: &[&str] = &[
    MANIFEST,
    "receipt.json",
    "bundle.txt",
    "map.jsonl",
    "intelligence.json",
    "code.txt",
    "review-links.json",
    "proof-links.json",
    "evidence-packet-links.json",
    "work-order.md",
];

pub(crate) struct Generation {
    dest: PathBuf,
    stage: PathBuf,
    keep: bool,
}

impl Generation {
    pub(crate) fn begin(dest: &Path, force: bool) -> Result<Self> {
        fs::create_dir_all(dest)
            .with_context(|| format!("Failed to create bundle directory: {}", dest.display()))?;
        let stage = dest.join(STAGE);
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut private = builder;
            std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
            private
        };
        builder.create(&stage).with_context(|| {
            format!(
                "Cannot reserve bundle staging directory {}",
                stage.display()
            )
        })?;
        let generation = Self {
            dest: dest.into(),
            stage,
            keep: false,
        };
        #[cfg(windows)]
        {
            // Restrict only the new empty reservation before any payload is created.
            let status = std::process::Command::new(
                PathBuf::from(
                    std::env::var_os("SystemRoot").context("Missing Windows system root")?,
                )
                .join("System32/icacls.exe"),
            )
            .arg(&generation.stage)
            .args(["/inheritance:r", "/grant:r", "*S-1-3-4:(OI)(CI)F", "/Q"])
            .stdout(std::process::Stdio::null())
            .status()
            .context("Could not restrict the Windows bundle staging directory")?;
            ensure!(status.success(), "Cannot make bundle staging private");
        }
        if !force {
            for entry in fs::read_dir(dest)? {
                ensure!(
                    entry?.file_name() == STAGE,
                    "Bundle directory is not empty: {}. Use --force to overwrite.",
                    dest.display()
                );
            }
        }
        Ok(generation)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.stage
    }

    pub(crate) fn publish(self, manifest_json: &str, entries: &[ArtifactEntry]) -> Result<()> {
        write_file(&self.stage.join(MANIFEST), manifest_json)?;
        ensure!(
            fs::read(self.stage.join(MANIFEST))? == manifest_json.as_bytes(),
            "Staged manifest changed"
        );
        let names = self.verified_members(entries)?;
        switch::replace(self, &names)
    }

    /// Validate the complete inventory before touching the previous generation.
    fn verified_members<'a>(&self, entries: &'a [ArtifactEntry]) -> Result<Vec<&'a str>> {
        let mut names = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = entry.path.as_str();
            ensure!(
                MEMBERS.contains(&name) && !names.contains(&name),
                "Unexpected bundle member {name}"
            );
            names.push(name);
            let path = self.stage.join(name);
            if name != MANIFEST {
                let expected = entry.hash.as_ref().context("Missing artifact hash")?;
                let mut hasher = blake3::Hasher::new();
                let len = io::copy(&mut File::open(&path)?, &mut hasher)?;
                ensure!(
                    len == entry.bytes
                        && expected.algo == "blake3"
                        && expected.hash == hasher.finalize().to_hex().as_str(),
                    "Staged artifact mismatch: {name}"
                );
                boundary("verify hash", &path)?;
            }
        }
        ensure!(names.contains(&MANIFEST), "Missing manifest");
        names.retain(|name| *name != MANIFEST);
        names.push(MANIFEST);
        Ok(names)
    }
}

/// Stream a digest for both bundle writers without loading the payload in memory.
pub(crate) fn hash_file(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let hash = blake3::Hasher::new().update_reader(file)?.finalize();
    boundary("hash", path)?;
    Ok(hash.to_hex().to_string())
}

impl Drop for Generation {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        // Not every artifact is present. Report leftovers with one directory-level
        // diagnostic, and never panic on a second I/O error during cleanup.
        for name in MEMBERS {
            drop(fs::remove_file(self.stage.join(name)));
            drop(fs::remove_file(self.stage.join(format!("previous-{name}"))));
            drop(fs::remove_file(self.stage.join(format!("original-{name}"))));
        }
        if let Err(error) = fs::remove_dir(&self.stage) {
            drop(writeln!(
                io::stderr().lock(),
                "Bundle staging cleanup incomplete at {}: {error}",
                self.stage.display()
            ));
        }
    }
}

/// Keep the fault seam at the actual writer, including streamed output.
pub(crate) struct StagedWriter<'a> {
    file: File,
    path: &'a Path,
}

impl<'a> StagedWriter<'a> {
    pub(crate) fn create(path: &'a Path) -> io::Result<Self> {
        Ok(Self {
            file: File::create_new(path)?,
            path,
        })
    }
}

impl Write for StagedWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let count = self.file.write(buf)?;
        boundary("write", self.path)?;
        Ok(count)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()?;
        boundary("flush", self.path)
    }
}

pub(crate) fn write_file(path: &Path, bytes: impl AsRef<[u8]>) -> io::Result<()> {
    let mut writer = StagedWriter::create(path)?;
    writer.write_all(bytes.as_ref())?;
    writer.flush()
}

#[cfg(not(test))]
#[inline]
pub(crate) fn boundary(_: &str, _: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
thread_local! {
    static FAULT: std::cell::RefCell<Option<(usize, usize)>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn boundary(op: &str, path: &Path) -> io::Result<()> {
    if matches!(op, "withdraw" | "install") && FAULT.with_borrow(Option::is_some) {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("missing destination"))?;
        if op == "install" && path == parent.join(MANIFEST) {
            let result = tests::verify_visible(parent);
            assert!(
                result.is_ok(),
                "mixed visible generation after {op}: {result:?}"
            );
        } else {
            let public = fs::symlink_metadata(parent.join(MANIFEST));
            assert!(
                matches!(public, Err(ref error) if error.kind() == io::ErrorKind::NotFound),
                "public manifest visible or inaccessible during {op} of {}: {public:?}",
                path.display()
            );
        }
    }
    FAULT.with_borrow_mut(|fault| {
        if let Some((fail_at, count)) = fault {
            *count += 1;
            if *count == *fail_at {
                return Err(io::Error::other(format!(
                    "injected {op} after {}",
                    path.display()
                )));
            }
        }
        Ok(())
    })
}
