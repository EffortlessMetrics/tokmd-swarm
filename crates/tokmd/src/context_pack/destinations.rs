//! Check the paths the renderer will actually open before creating any output.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use tokmd_types::ContextFileRow;

use super::render::bundle_source_path;
use crate::cli::CliContextArgs;

// A symlink target can disappear from the scan under the output exclusion.
// A second hard link may also be outside the budget. Check the destination
// itself, even for empty selections, before opening any file for writing.
fn check_leaf(path: &Path) -> Result<()> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(err)
                .with_context(|| format!("Failed to inspect output path: {}", path.display()));
        }
    };
    ensure!(
        !meta.is_symlink(),
        "Output {} is a symbolic link. Choose a separate file",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            !meta.is_file() || meta.nlink() == 1,
            "Output {} has multiple hard links. Choose a separate file",
            path.display()
        );
    }
    Ok(())
}

// Resolve existing parent aliases even when the bundle directory is new.
fn destination_path(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        match ancestor.canonicalize() {
            Ok(parent) => {
                let missing = absolute.strip_prefix(ancestor)?;
                ensure!(
                    !missing
                        .components()
                        .any(|part| part == std::path::Component::ParentDir),
                    "Cannot resolve .. through a missing directory in {}. Use a direct output path",
                    path.display()
                );
                return Ok(parent.join(missing));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound && !ancestor.is_symlink() => {}
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("Failed to resolve output path: {}", path.display()));
            }
        }
    }
    Ok(absolute)
}

pub(crate) fn bundle_artifacts(dir: &Path) -> [PathBuf; 3] {
    ["bundle.txt", "receipt.json", "manifest.json"].map(|name| dir.join(name))
}

pub(crate) fn check(args: &CliContextArgs, selected: &[ContextFileRow]) -> Result<()> {
    let mut destinations: Vec<(PathBuf, PathBuf)> = Vec::new();
    let artifacts = args.bundle_dir.iter().flat_map(|dir| bundle_artifacts(dir));
    for path in args
        .output
        .iter()
        .chain(&args.log)
        .cloned()
        .chain(artifacts)
    {
        check_leaf(&path)?;
        let physical = destination_path(&path)?;
        for (other, resolved) in &destinations {
            ensure!(
                physical != *resolved,
                "Output destinations {} and {} refer to the same file. Choose distinct paths",
                path.display(),
                other.display()
            );
        }
        destinations.push((path, physical));
    }
    if destinations.is_empty() {
        return Ok(());
    }

    // A modeled path can alias an output even when the walk excluded the
    // exact output name. Check only the selected set, never the full inventory.
    for row in selected {
        let path = bundle_source_path(&row.path, args.paths.as_deref().unwrap_or_default());
        let source = path
            .canonicalize()
            .with_context(|| format!("Failed to open file: {}", path.display()))?;
        for (output, target) in &destinations {
            ensure!(
                *target != source,
                "Output {} aliases selected source {}. Choose a different destination",
                output.display(),
                path.display()
            );
        }
    }
    Ok(())
}
