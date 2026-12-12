//! Flat bundle replacement. The manifest is withdrawn first and installed last.
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use tokmd_scan::exclude::DestinationError;
use tokmd_types::{ArtifactEntry, ContextBundleManifest, HandoffManifest};

mod payload;
mod switch;

pub(crate) use payload::{PayloadWriter, hash_file};
#[cfg(test)]
mod tests;

const MANIFEST: &str = "manifest.json";
pub(crate) const STAGE: &str = ".tokmd-bundle-stage";
// Only these writer-owned names may be moved or removed.
pub(crate) const CONTEXT_MEMBERS: [&str; 3] = ["bundle.txt", "receipt.json", MANIFEST];
pub(crate) const HANDOFF_MEMBERS: [&str; 8] = [
    MANIFEST,
    "map.jsonl",
    "intelligence.json",
    "code.txt",
    "review-links.json",
    "proof-links.json",
    "evidence-packet-links.json",
    "work-order.md",
];

fn members() -> impl Iterator<Item = &'static str> {
    CONTEXT_MEMBERS
        .into_iter()
        .chain(HANDOFF_MEMBERS.into_iter().filter(|name| *name != MANIFEST))
}

/// Keep the serialized index and the inventory being verified on one value.
pub(crate) trait BundleManifest: serde::Serialize {
    const MEMBERS: &'static [&'static str];
    fn artifacts(&self) -> &[ArtifactEntry];
}

impl BundleManifest for ContextBundleManifest {
    const MEMBERS: &'static [&'static str] = &CONTEXT_MEMBERS;

    fn artifacts(&self) -> &[ArtifactEntry] {
        &self.artifacts
    }
}

impl BundleManifest for HandoffManifest {
    const MEMBERS: &'static [&'static str] = &HANDOFF_MEMBERS;

    fn artifacts(&self) -> &[ArtifactEntry] {
        &self.artifacts
    }
}

pub(crate) struct Generation {
    dest: PathBuf,
    stage: PathBuf,
    keep: bool,
}

impl Generation {
    pub(crate) fn begin(dest: &Path, force: bool) -> Result<Self> {
        fs::create_dir_all(dest).with_context(|| {
            DestinationError(format!(
                "Failed to create bundle directory: {}",
                dest.display()
            ))
        })?;
        let stage = dest.join(STAGE);
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            let mut private = builder;
            std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
            private
        };
        builder.create(&stage).with_context(|| {
            DestinationError(format!(
                "Cannot reserve bundle staging directory {}",
                stage.display()
            ))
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
                    DestinationError(format!(
                        "Bundle directory is not empty: {}. Use --force to overwrite.",
                        dest.display()
                    ))
                );
            }
        }
        Ok(generation)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.stage
    }

    pub(crate) fn publish<M: BundleManifest>(self, manifest: &M) -> Result<usize> {
        let manifest_json = serde_json::to_vec_pretty(manifest)?;
        write_file(&self.stage.join(MANIFEST), &manifest_json)?;
        ensure!(
            fs::read(self.stage.join(MANIFEST))? == manifest_json,
            "Staged manifest changed"
        );
        let names = self.verified_members(manifest.artifacts(), M::MEMBERS)?;
        switch::replace(self, &names)?;
        Ok(manifest_json.len())
    }

    /// Validate the complete inventory before touching the previous generation.
    fn verified_members<'a>(
        &self,
        entries: &'a [ArtifactEntry],
        members: &[&str],
    ) -> Result<Vec<&'a str>> {
        let mut names = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = entry.path.as_str();
            ensure!(
                members.contains(&name) && !names.contains(&name),
                "Unexpected bundle member {name}"
            );
            names.push(name);
            let path = self.stage.join(name);
            if name == MANIFEST {
                ensure!(
                    entry.bytes == 0 && entry.hash.is_none(),
                    "Invalid manifest self-entry"
                );
            } else {
                let expected = entry.hash.as_ref().context("Missing artifact hash")?;
                let (len, digest) = hash_file(&path).with_context(|| {
                    DestinationError(format!("Failed to verify {}", path.display()))
                })?;
                ensure!(
                    len == entry.bytes && expected.algo == "blake3" && expected.hash == digest,
                    "Staged artifact mismatch: {name}"
                );
            }
        }
        for &name in members {
            if !matches!(
                name,
                "review-links.json" | "proof-links.json" | "evidence-packet-links.json"
            ) {
                ensure!(names.contains(&name), "Missing bundle member {name}");
            }
        }
        names.retain(|name| *name != MANIFEST);
        names.push(MANIFEST);
        Ok(names)
    }
}

impl Drop for Generation {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        // Not every artifact is present. Report leftovers with one directory-level
        // diagnostic, and never panic on a second I/O error during cleanup.
        for name in members() {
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
pub(crate) use tests::boundary;
