//! Flat bundle replacement. The manifest is withdrawn first and installed last.
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use tokmd_scan::__cli::DestinationError;
use tokmd_types::{ArtifactEntry, ContextBundleManifest, HandoffManifest};

mod payload;
mod switch;

pub(crate) use payload::{PayloadWriter, hash_file};
#[cfg(test)]
mod tests;

pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const STAGE: &str = ".tokmd-bundle-stage";
/// The writer of a staging directory locks this file until it finishes or
/// dies. Any content means that the public files may no longer be intact.
const OWNER: &str = "owner.lock";
/// The public name of a standalone report is arbitrary, including owner.lock.
/// Only this private name is eligible for pre-switch staging cleanup.
const REPORT: &str = "single-report";
// Only these writer-owned names may be moved or removed.
pub(crate) const CONTEXT_MEMBERS: [&str; 3] = ["bundle.txt", RUN_RECEIPT, MANIFEST];
pub(crate) const HANDOFF_REQUIRED: [&str; 5] = [
    MANIFEST,
    "map.jsonl",
    "intelligence.json",
    "code.txt",
    "work-order.md",
];
pub(crate) const REVIEW_LINKS: &str = "review-links.json";
pub(crate) const PROOF_LINKS: &str = "proof-links.json";
pub(crate) const EVIDENCE_LINKS: &str = "evidence-packet-links.json";
const HANDOFF_OPTIONAL: [&str; 3] = [REVIEW_LINKS, PROOF_LINKS, EVIDENCE_LINKS];

const RUN_PAYLOADS: [&str; 3] = ["lang.json", "module.json", "export.jsonl"];
const RUN_ANALYSIS: [&str; 2] = ["analysis.md", "analysis.json"];
const RUN_RECEIPT: &str = "receipt.json";

const PACKET_PAYLOADS: [&str; 3] = ["analyze.md", "analyze.json", "context.md"];
pub(crate) const SYNTAX: &str = "syntax.json";

#[cfg(feature = "analysis")]
pub(crate) fn packet_members() -> impl Iterator<Item = &'static str> {
    PACKET_PAYLOADS.into_iter().chain([SYNTAX, MANIFEST])
}

fn members() -> impl Iterator<Item = &'static str> {
    CONTEXT_MEMBERS
        .into_iter()
        .chain(
            HANDOFF_REQUIRED
                .into_iter()
                .filter(|name| *name != MANIFEST),
        )
        .chain(HANDOFF_OPTIONAL)
        .chain(RUN_PAYLOADS)
        .chain(RUN_ANALYSIS)
        .chain(PACKET_PAYLOADS)
        .chain([SYNTAX])
}

/// Keep the serialized index and the inventory being verified on one value.
pub(crate) trait BundleManifest: serde::Serialize {
    const REQUIRED: &'static [&'static str];
    const OPTIONAL: &'static [&'static str] = &[];
    fn artifacts(&self) -> &[ArtifactEntry];
}

impl BundleManifest for ContextBundleManifest {
    const REQUIRED: &'static [&'static str] = &CONTEXT_MEMBERS;

    fn artifacts(&self) -> &[ArtifactEntry] {
        &self.artifacts
    }
}

impl BundleManifest for HandoffManifest {
    const REQUIRED: &'static [&'static str] = &HANDOFF_REQUIRED;
    const OPTIONAL: &'static [&'static str] = &HANDOFF_OPTIONAL;

    fn artifacts(&self) -> &[ArtifactEntry] {
        &self.artifacts
    }
}

// A user-specified index name can already fill a filesystem component.
// Keep normal recovery names readable and bound both paths for long leaves.
fn recovery_name(prefix: &str, name: &str) -> String {
    if prefix.len() + 1 + name.len() > 255 {
        format!("{prefix}-{}", blake3::hash(name.as_bytes()))
    } else {
        format!("{prefix}-{name}")
    }
}

#[cfg(windows)]
fn icacls(path: &Path, args: &[&str]) -> Result<()> {
    let system_root = std::env::var_os("SystemRoot").context("Missing Windows system root")?;
    let status = std::process::Command::new(PathBuf::from(system_root).join("System32/icacls.exe"))
        // icacls parses a leading forward slash as a switch.
        .arg(std::path::absolute(path)?)
        .args(args)
        .arg("/Q")
        .stdout(std::process::Stdio::null())
        .status()
        .with_context(|| format!("Could not run icacls on {}", path.display()))?;
    ensure!(status.success(), "icacls failed on {}", path.display());
    Ok(())
}

/// What an existing staging directory says about its writer.
pub(crate) enum Reservation {
    Active,
    /// The writer died before it touched a public file. The handle keeps
    /// the lock used for the inspection.
    Abandoned(File),
    /// Backups, unknown files or no usable marker. Only a person can decide.
    Unresolved,
}

impl Reservation {
    /// Only a writer can take over. Readers may lack write access, and share
    /// the lock so that they do not refuse each other.
    pub(crate) fn inspect(stage: &Path, writer: bool) -> io::Result<Self> {
        let marker = stage.join(OWNER);
        if !stage.symlink_metadata()?.is_dir() {
            return Ok(Self::Unresolved);
        }
        match marker.symlink_metadata() {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Ok(Self::Unresolved),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::Unresolved),
            Err(error) => return Err(error),
        }
        let owner = File::options().read(true).write(writer).open(marker)?;
        let locked = if writer {
            owner.try_lock()
        } else {
            owner.try_lock_shared()
        };
        match locked {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(Self::Active),
            Err(TryLockError::Error(error)) => return Err(error),
        }
        if owner.metadata()?.len() != 0 || !switch::has_single_link(&owner)? {
            return Ok(Self::Unresolved);
        }
        for entry in fs::read_dir(stage)? {
            let entry = entry?;
            let name = entry.file_name();
            if !entry.file_type()?.is_file()
                || !members().chain([OWNER, REPORT]).any(|known| name == known)
            {
                return Ok(Self::Unresolved);
            }
        }
        Ok(Self::Abandoned(owner))
    }
}

pub(crate) struct Generation {
    dest: PathBuf,
    stage: PathBuf,
    single: Option<String>,
    owner: Option<File>,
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
        let mut created = builder.create(&stage);
        if matches!(&created, Err(error) if error.kind() == io::ErrorKind::AlreadyExists) {
            let refuse = |reason: &str| {
                DestinationError(format!(
                    "Cannot reserve bundle staging directory {}: {reason}",
                    stage.display()
                ))
            };
            match Reservation::inspect(&stage, true)
                .with_context(|| refuse("cannot inspect the existing reservation"))?
            {
                Reservation::Active => bail!(refuse(
                    "another tokmd process is using it. Retry after that process has finished"
                )),
                Reservation::Unresolved => bail!(refuse(
                    "it is in use, or an earlier update did not finish. Once all writers are idle, move the entire \
                     staging directory aside. Inspect previous-*, original-* and unknown files. Restore and verify \
                     the old reports before retrying"
                )),
                Reservation::Abandoned(owner) => Self {
                    dest: dest.into(),
                    stage: stage.clone(),
                    single: None,
                    owner: Some(owner),
                    keep: true,
                }
                .cleanup()
                .with_context(|| refuse("cannot remove an abandoned update"))?,
            }
            created = builder.create(&stage);
        }
        created.with_context(|| {
            DestinationError(format!(
                "Cannot reserve bundle staging directory {}",
                stage.display()
            ))
        })?;
        let mut generation = Self {
            dest: dest.into(),
            stage,
            single: None,
            owner: None,
            keep: false,
        };
        #[cfg(windows)]
        // Restrict only the new empty reservation before any payload is created.
        icacls(
            &generation.stage,
            &["/inheritance:r", "/grant:r", "*S-1-3-4:(OI)(CI)F"],
        )
        .context("Cannot make bundle staging private")?;
        // Lock the marker before it gets its name. A visible unlocked marker
        // then always belongs to a writer that is gone.
        let unnamed = generation.stage.join("owner.new");
        let owner = File::create_new(&unnamed)?;
        match owner.try_lock() {
            Ok(()) => {
                fs::rename(&unnamed, generation.stage.join(OWNER))?;
                generation.owner = Some(owner);
            }
            Err(error) => {
                drop(owner);
                fs::remove_file(unnamed)?;
                // No marker means an interruption needs manual recovery.
                if !matches!(&error, TryLockError::Error(e) if e.kind()==io::ErrorKind::Unsupported)
                {
                    return Err(io::Error::from(error))
                        .context("Cannot lock bundle staging marker");
                }
            }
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

    /// Standalone reports share the same reservation and rollback protocol
    /// as runs. Only the requested report is eligible for replacement.
    pub(crate) fn publish_report(
        mut self,
        name: &str,
        write: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            Path::new(name).file_name() == Some(name.as_ref()) && name != STAGE,
            "Invalid report name"
        );
        self.single = Some(name.to_owned());
        write(&self.stage.join(REPORT))?;
        switch::replace(self, &[name])
    }

    /// A run has no manifest. Its receipt is the index, so withdraw it
    /// first and install it last. Never touch an unrelated file or an
    /// analysis report omitted by the caller.
    #[cfg(feature = "analysis")]
    pub(crate) fn publish_run(self, with_analysis: bool) -> Result<()> {
        let mut names = RUN_PAYLOADS.to_vec();
        if with_analysis {
            names.extend(RUN_ANALYSIS);
        }
        names.push(RUN_RECEIPT);
        self.publish_files(&names, &[])
    }

    /// A skipped or unavailable parser must never inherit prior syntax.
    #[cfg(feature = "analysis")]
    pub(crate) fn publish_packet(self, with_syntax: bool) -> Result<()> {
        let mut names = PACKET_PAYLOADS.to_vec();
        let retired = if with_syntax {
            names.push(SYNTAX);
            None
        } else {
            Some(SYNTAX)
        };
        names.push(MANIFEST);
        self.publish_files(&names, retired.as_slice())
    }

    #[cfg(feature = "analysis")]
    fn publish_files(self, names: &[&str], retired: &[&str]) -> Result<()> {
        for name in names {
            ensure!(
                fs::symlink_metadata(self.stage.join(name))?.is_file(),
                "Invalid staged artifact {name}"
            );
        }
        switch::replace_and_retire(self, names, retired)
    }

    pub(crate) fn publish<M: BundleManifest>(self, manifest: &M) -> Result<usize> {
        let manifest_json = serde_json::to_vec_pretty(manifest)?;
        write_file(&self.stage.join(MANIFEST), &manifest_json)?;
        ensure!(
            fs::read(self.stage.join(MANIFEST))? == manifest_json,
            "Staged manifest changed"
        );
        let names = self.verified_members(manifest)?;
        switch::replace(self, &names)?;
        Ok(manifest_json.len())
    }

    /// Validate the complete inventory before touching the previous generation.
    fn verified_members<'a, M: BundleManifest>(&self, manifest: &'a M) -> Result<Vec<&'a str>> {
        let entries = manifest.artifacts();
        let mut names = Vec::with_capacity(entries.len());
        for entry in entries {
            let name = entry.path.as_str();
            ensure!(
                (M::REQUIRED.contains(&name) || M::OPTIONAL.contains(&name))
                    && !names.contains(&name),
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
        for &name in M::REQUIRED {
            ensure!(names.contains(&name), "Missing bundle member {name}");
        }
        names.retain(|name| *name != MANIFEST);
        names.push(MANIFEST);
        Ok(names)
    }

    fn cleanup(&mut self) -> io::Result<()> {
        // Remove only known names. A remaining backup or unexpected member
        // keeps the reservation in place and makes remove_dir fail.
        let remove = |name: &str| {
            drop(fs::remove_file(
                self.stage.join(recovery_name("previous", name)),
            ));
            drop(fs::remove_file(
                self.stage.join(recovery_name("original", name)),
            ));
        };
        drop(fs::remove_file(self.stage.join(REPORT)));
        if let Some(name) = self.single.as_deref() {
            remove(name);
        } else {
            members().for_each(|name| {
                drop(fs::remove_file(self.stage.join(name)));
                remove(name);
            });
        }
        if let Some(mut owner) = self.owner.take() {
            // Another process may have opened the marker already. Its content
            // stops that process from taking over the next writer's directory.
            switch::ensure_single_link(&owner).map_err(io::Error::other)?;
            owner.write_all(b"x")?;
            fs::remove_file(self.stage.join(OWNER))?;
        }
        fs::remove_dir(&self.stage)
    }
}

impl Drop for Generation {
    fn drop(&mut self) {
        // Best effort only while unwinding an earlier build or switch failure.
        if !self.keep
            && let Err(error) = self.cleanup()
        {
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
