//! Coordinate standalone indexing with the writers of packet artifacts.

use std::collections::BTreeSet;
use std::path::Path;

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
        check_disjoint(&target, path)?;
        let physical = destination_path(path)?;
        ensure_outside_stage(&physical)?;
        for folder in [
            destination_path(parent(path))?,
            parent(&physical).to_owned(),
        ] {
            if folder != directory {
                external.insert(folder);
            }
        }
    }
    for source in &args.paths {
        check_disjoint(&target, source)?;
    }

    // Hold the destination reservation across verification. Other artifact
    // directories may be read-only, so check their reservations on both sides.
    ensure_available(dir)?;
    let generation = Generation::begin(dir, true)?;
    for folder in &external {
        ensure_available(folder)?;
    }
    let manifest = build_manifest(args, inputs)?;
    for folder in &external {
        ensure_available(folder)?;
    }
    // A diagnostic manifest with failed verification is still publishable.
    generation.publish_report(name, |path| write_manifest(path, &manifest))?;
    Ok(manifest)
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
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

fn check_disjoint(output: &Path, input: &Path) -> Result<()> {
    ensure!(
        output != bundle_key(input)?,
        DestinationError(format!(
            "Manifest would replace input {}. Choose a separate output",
            input.display()
        ))
    );
    Ok(())
}
