//! Coordinate standalone indexing with the writers of packet artifacts.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result, ensure};
use tokmd_scan::__cli::{DestinationError, destination_path};
use tokmd_types::EvidencePacketManifest;

use super::{Inputs, build_manifest, write_manifest};
use crate::bundle_generation::{Generation, STAGE};
use crate::cli::EvidencePacketArgs;
use crate::context_pack::{bundle_key, check_report_file};
use crate::receipt_input::ensure_available;

pub(super) fn publish(args: &EvidencePacketArgs) -> Result<EvidencePacketManifest> {
    let output = &args.output;
    let name = output
        .file_name()
        .and_then(|s| s.to_str())
        .context("Expected a UTF-8 manifest filename")?;
    ensure!(
        output
            .as_os_str()
            .as_encoded_bytes()
            .ends_with(name.as_bytes()),
        "Expected a manifest file at {}",
        output.display()
    );
    check_report_file(output)?;
    let dir = parent(output);
    let target = bundle_key(output)?;
    let inputs = Inputs::new(args, None);
    let mut external = BTreeSet::new();
    let directory = destination_path(dir)?;
    let mut links = BTreeSet::new();
    check_label(output, &mut links)?;
    ensure_outside_stage(&target)?;

    // A missing artifact still owns its name. In particular, a new index
    // called syntax.json would become its own input on the next invocation.
    for artifact in [
        &inputs.analyze_md,
        &inputs.analyze_json,
        &inputs.context_md,
        &inputs.syntax,
    ] {
        let path = &artifact.source;
        check_label(path, &mut links)?;
        let (key, physical) = protect_input(&target, path)?;
        ensure!(
            !target.starts_with(key),
            DestinationError(format!(
                "Manifest directory would replace artifact {}",
                path.display()
            ))
        );
        ensure_outside_stage(&physical)?;
        for folder in [input_path(parent(path))?, parent(&physical).to_owned()] {
            if folder != directory {
                external.insert(folder);
            }
        }
    }
    for source in &args.paths {
        protect_input(&target, source)?;
    }

    // Hold the destination reservation across verification. Other artifact
    // directories may be read-only, so check their reservations on both sides.
    ensure_available(dir)?;
    let generation = Generation::begin(dir, true)?;
    let manifest = read_stable(&external, || build_manifest(args, inputs))?;
    // A diagnostic manifest with failed verification is still publishable.
    generation.publish_report(name, |path| write_manifest(path, &manifest))?;
    Ok(manifest)
}

// A complete switch can start and finish between reservation checks.
// Snapshot the directories after acquiring our own staging directory, so
// publishing an index beside a directory of inputs does not invalidate it.
fn read_stable<T>(folders: &BTreeSet<PathBuf>, read: impl FnOnce() -> Result<T>) -> Result<T> {
    let before = folders
        .iter()
        .map(|path| modified(path))
        .collect::<Result<Vec<_>>>()?;
    let result = read()?;
    for (path, stamp) in folders.iter().zip(before) {
        ensure!(
            modified(path)? == stamp,
            "Evidence changed during indexing at {}. Retry with stable inputs",
            path.display()
        );
    }
    Ok(result)
}

fn modified(dir: &Path) -> Result<Option<SystemTime>> {
    ensure_available(dir)?;
    match dir.metadata().and_then(|meta| meta.modified()) {
        Ok(time) => Ok(Some(time)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("Failed to inspect {}", dir.display())),
    }
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

// A label can cross a reservation and return via ".." even when neither
// its spelling nor the final canonical path contains the stage component.
// Examine the target spelling of each link once, including parent links.
fn check_label(label: &Path, checked: &mut BTreeSet<PathBuf>) -> Result<()> {
    let mut pending = vec![label.to_owned()];
    while let Some(path) = pending.pop() {
        ensure_outside_stage(&path)?;
        for link in path.ancestors().filter(|p| p.is_symlink()) {
            let Some(name) = link.file_name() else {
                continue;
            };
            let dir = parent(link);
            if checked.insert(destination_path(dir)?.join(name)) {
                pending.push(dir.join(std::fs::read_link(link)?));
            }
        }
    }
    Ok(())
}

fn ensure_outside_stage(path: &Path) -> Result<()> {
    ensure!(
        !path.components().any(|part| {
            if cfg!(any(windows, target_os = "macos")) {
                part.as_os_str().eq_ignore_ascii_case(STAGE)
            } else {
                part.as_os_str() == STAGE
            }
        }),
        DestinationError(format!("Reserved staging path {}", path.display()))
    );
    Ok(())
}

// A named source directory may contain the index. The reverse would turn
// a directory that should hold evidence into a regular file.
fn protect_input(output: &Path, input: &Path) -> Result<(PathBuf, PathBuf)> {
    // A dangling leaf is missing evidence, unless writing the index would
    // bring that link to life. Compare its intended target in that case.
    let physical = input_path(input)
        .with_context(|| format!("Cannot resolve evidence input {}", input.display()))?;
    let key = bundle_key(&physical)?;
    ensure!(
        !key.starts_with(output),
        DestinationError(format!(
            "Manifest would replace input {}. Choose a separate output",
            input.display()
        ))
    );
    Ok((key, physical))
}

fn input_path(path: &Path) -> Result<PathBuf> {
    let mut target = path.to_owned();
    // Resolve missing leaf links and missing linked parents without creating
    // either. try_exists propagates filesystem errors, including link loops.
    while !target.try_exists()? {
        let Some(link) = target.ancestors().find(|p| p.is_symlink()) else {
            break;
        };
        if link.try_exists()? {
            break;
        }
        let mut next = parent(link).join(std::fs::read_link(link)?);
        if target != link {
            next.push(target.strip_prefix(link)?);
        }
        target = next;
    }
    destination_path(&target)
}

#[cfg(all(test, unix))]
#[test]
fn reject_a_complete_intervening_switch_in_an_external_directory() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let folders = BTreeSet::from([root.to_owned()]);
    // Make the pre-read time distinct even on coarse clocks.
    std::fs::File::open(root)?.set_modified(SystemTime::UNIX_EPOCH)?;
    let result = read_stable(&folders, || {
        Generation::begin(root, true)?.publish_report("analyze.json", |path| {
            crate::bundle_generation::write_file(path, "{}")?;
            Ok(())
        })
    });
    let error = result
        .err()
        .context("accepted evidence from two generations")?;
    assert!(
        error
            .to_string()
            .contains("Evidence changed during indexing")
    );
    assert!(!root.join(STAGE).try_exists()?);
    read_stable(&folders, || Ok(()))
}
