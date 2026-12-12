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

#[cfg(unix)]
fn file_id(meta: &std::fs::Metadata) -> FileId {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

// A symlink target can disappear from the scan under the output exclusion.
// A second hard link may also be outside the budget. Check the destination
// itself, even for empty selections, before opening any file for writing.
fn check_leaf(path: &Path) -> Result<Option<FileId>> {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(err)
                .with_context(|| format!("Failed to inspect output path: {}", path.display()));
        }
    };
    ensure!(
        !meta.is_symlink(),
        OutputAlias(format!(
            "Output {} is a symbolic link. Choose a separate file",
            path.display()
        ))
    );
    // Opening the log or replacing a bundle marker can happen after other
    // files have already been written. Check every file destination first.
    ensure!(
        !meta.is_dir(),
        OutputAlias(format!(
            "Output {} is a directory. Choose a file path",
            path.display()
        ))
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            !meta.is_file() || meta.nlink() == 1,
            OutputAlias(format!(
                "Output {} has multiple hard links. Choose a separate file",
                path.display()
            ))
        );
        Ok(Some(file_id(&meta)))
    }
    #[cfg(not(unix))]
    Ok(Some(path.canonicalize()?))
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
                    OutputAlias(format!(
                        "Cannot resolve .. through a missing directory in {}. Use a direct output path",
                        path.display()
                    ))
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
        let id = check_leaf(&path)?;
        let physical = destination_path(&path)?;
        for (other, resolved, other_id) in &destinations {
            ensure!(
                physical != *resolved && (id.is_none() || id != *other_id),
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

    let check_source = |path: &Path| -> Result<()> {
        // Unix needs just one stat per selected row, independent of the
        // directory depth and number of destinations.
        #[cfg(unix)]
        let source = path.metadata().map(|meta| file_id(&meta));
        #[cfg(not(unix))]
        let source = path.canonicalize();
        let source = source.with_context(|| format!("Failed to open file: {}", path.display()))?;
        for (output, _, target) in &destinations {
            ensure!(
                target.as_ref() != Some(&source),
                OutputAlias(format!(
                    "Output {} aliases input {}. Choose a different destination",
                    output.display(),
                    path.display()
                ))
            );
        }
        Ok(())
    };

    // The scanner removes destinations before ranking. An explicitly named
    // input must still be protected even when the selection is empty.
    let roots = args.paths.as_deref().unwrap_or_default();
    for root in roots {
        check_source(root)?;
    }
    // A modeled path can also alias an output. Check only the selected set,
    // never the full inventory.
    for row in selected {
        check_source(&bundle_source_path(&row.path, roots))?;
    }
    Ok(())
}
