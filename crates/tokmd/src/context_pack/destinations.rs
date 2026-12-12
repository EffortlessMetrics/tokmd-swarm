//! Check the paths the renderer will actually open before creating any output.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use tokmd_types::ContextFileRow;

use super::render::bundle_source_path;
use crate::cli::CliContextArgs;
use crate::error_hints::OutputAlias;

#[cfg(unix)]
type FileId = (u64, u64);
#[cfg(not(unix))]
type FileId = PathBuf;

fn file_id(path: &Path) -> std::io::Result<FileId> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = path.metadata()?;
        Ok((meta.dev(), meta.ino()))
    }
    #[cfg(not(unix))]
    path.canonicalize()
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
    let mut destinations: Vec<(PathBuf, PathBuf, Option<FileId>)> = Vec::new();
    let artifacts = args.bundle_dir.iter().flat_map(|dir| bundle_artifacts(dir));
    for path in args
        .output
        .iter()
        .chain(&args.log)
        .cloned()
        .chain(artifacts)
    {
        let id = match file_id(&path) {
            Ok(id) => Some(id),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("Failed to inspect output path: {}", path.display()));
            }
        };
        let physical = destination_path(&path)?;
        for (other, resolved, identity) in &destinations {
            ensure!(
                physical != *resolved && (id.is_none() || id != *identity),
                OutputAlias(format!(
                    "Output destinations {} and {} refer to the same file. Choose distinct paths",
                    path.display(),
                    other.display()
                ))
            );
        }
        destinations.push((path, physical, id));
    }
    if destinations.is_empty() {
        return Ok(());
    }

    // An exact exclusion can remove an explicitly named file from the walk.
    // Keep protecting that input even when selection is empty. Modeled names
    // can also resolve to outputs, so check the paths the renderer will open.
    let roots = args.paths.as_deref().unwrap_or_default();
    let check_source = |path: &Path| -> Result<()> {
        let id =
            file_id(path).with_context(|| format!("Failed to open file: {}", path.display()))?;
        for (output, _, target) in &destinations {
            ensure!(
                target.as_ref() != Some(&id),
                OutputAlias(format!(
                    "Output {} aliases selected source {}. Choose a different destination",
                    output.display(),
                    path.display()
                ))
            );
        }
        Ok(())
    };
    for path in roots.iter().filter(|p| p.is_file()) {
        check_source(path)?;
    }
    for row in selected {
        check_source(&bundle_source_path(&row.path, roots))?;
    }
    Ok(())
}
