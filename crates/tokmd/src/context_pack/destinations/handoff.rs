//! Resolve handoff exclusions before scanning or replacing any output.

use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use tokmd_scan::exclude::{DestinationError, destination_path, output_exclusion};
use tokmd_types::HandoffExcludedPath;

use super::{check_leaf, comparison_path};

pub(crate) struct HandoffDestinations {
    pub paths: Vec<PathBuf>,
    pub excluded: Vec<HandoffExcludedPath>,
    pub patterns: Vec<String>,
}

impl HandoffDestinations {
    pub(crate) fn prepare(
        inputs: &[PathBuf],
        root: &Path,
        dir: &Path,
        mut patterns: Vec<String>,
        links: impl Iterator<Item = PathBuf>,
        artifacts: Vec<&str>,
        previous: impl Iterator<Item = PathBuf>,
    ) -> Result<Self> {
        let mut targets: Vec<_> = artifacts.into_iter().map(|name| dir.join(name)).collect();
        let shared = shares_input(dir, inputs, &targets, links)?;
        let paths = if shared {
            targets.extend(previous);
            targets
        } else {
            vec![dir.to_owned()]
        };
        let mut excluded = Vec::with_capacity(paths.len());
        for path in &paths {
            let (label, pattern) = output_exclusion(root, path)?;
            tokmd_scan::add_exclude_pattern(&mut patterns, pattern);
            excluded.push(HandoffExcludedPath {
                path: label,
                reason: if shared { "output_file" } else { "output_dir" }.to_owned(),
            });
        }
        Ok(Self {
            paths,
            excluded,
            patterns,
        })
    }
}

fn shares_input(
    dir: &Path,
    inputs: &[PathBuf],
    targets: &[PathBuf],
    links: impl Iterator<Item = PathBuf>,
) -> Result<bool> {
    ensure!(
        dir.to_str().is_some(),
        DestinationError("Handoff output directory must have a UTF-8 path".into())
    );
    let dest = destination_path(dir)?;
    let mut outputs = Vec::with_capacity(targets.len());
    for path in targets {
        // Check every actual write even when a small budget or the scanner
        // would omit the corresponding source.
        let existing = check_leaf(path)?.is_some();
        if existing {
            ensure!(
                path.is_file(),
                DestinationError(format!(
                    "Handoff output {} is not a regular file",
                    path.display()
                ))
            );
        }
        outputs.push(destination_path(path)?);
    }
    let mut shared = false;
    for input in inputs {
        // The scanner owns missing or unreadable root diagnostics.
        let Ok(path) = input.canonicalize() else {
            continue;
        };
        ensure!(
            !outputs.contains(&path),
            DestinationError(format!(
                "Handoff output aliases input {}. Choose a different output directory",
                input.display()
            ))
        );
        shared |= path.starts_with(&dest);
    }
    // Preserve missing advisory inputs at distinct paths. A new output must
    // not manufacture the evidence it claims to reference.
    let mut links = links.peekable();
    if links.peek().is_none() {
        return Ok(shared);
    }
    // The stage is populated before links and work orders are written.
    // A reference into that directory would disappear on publication.
    outputs.push(dest.join(crate::bundle_generation::STAGE));
    let fold = super::FOLD_NEW_NAMES;
    let keys = outputs
        .iter()
        .map(|path| comparison_path(path, fold))
        .collect::<Result<Vec<_>>>()?;
    for link in links {
        #[cfg(windows)]
        super::check_windows_components(&link)?;
        ensure!(
            link.to_str().is_some(),
            DestinationError("Handoff linked input must have a UTF-8 path".into())
        );
        let physical = destination_path(&link)?;
        let key = comparison_path(&physical, fold)?;
        for (output, target) in outputs.iter().zip(&keys) {
            ensure!(
                !key.starts_with(target) && !target.starts_with(&key),
                DestinationError(format!(
                    "Handoff output {} aliases linked input {}. Choose a different output directory",
                    output.display(),
                    link.display()
                ))
            );
        }
    }
    Ok(shared)
}
