//! Resolve handoff exclusions before scanning or replacing any output.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use tokmd_scan::exclude::{DestinationError, output_exclusion};
use tokmd_types::{ContextFileRow, HandoffExcludedPath};

use super::{SourcePaths, bundle_key, check_leaf, scan_paths};
use crate::bundle_generation::STAGE;

pub(crate) struct Plan {
    pub paths: Vec<PathBuf>,
    pub excluded: Vec<HandoffExcludedPath>,
    pub patterns: Vec<String>,
}

impl Plan {
    pub(crate) fn prepare(
        inputs: &[PathBuf],
        root: &Path,
        dir: &Path,
        mut patterns: Vec<String>,
        links: impl Iterator<Item = PathBuf>,
        artifacts: Vec<&str>,
        previous: impl Iterator<Item = PathBuf>,
    ) -> Result<Self> {
        check_replacement(dir, artifacts.iter().copied(), inputs, links)?;
        let (paths, reason) = match scan_paths(dir, inputs, &artifacts) {
            Some(mut files) => {
                files.extend(previous);
                (files, "output_file")
            }
            None => (vec![dir.to_owned()], "output_dir"),
        };
        let mut excluded = Vec::with_capacity(paths.len());
        for path in &paths {
            let (label, pattern) = output_exclusion(root, path)?;
            tokmd_scan::add_exclude_pattern(&mut patterns, pattern);
            excluded.push(HandoffExcludedPath {
                path: label,
                reason: reason.to_owned(),
            });
        }
        Ok(Self {
            paths,
            excluded,
            patterns,
        })
    }
}

/// Recheck the same native source the renderer will open, including a
/// symlink or a disappearing source after the scan.
pub(crate) fn check_selected(
    dir: &Path,
    exclusions: &[PathBuf],
    sources: &SourcePaths<'_>,
    selected: &[ContextFileRow],
) -> Result<()> {
    if selected.is_empty() {
        return Ok(());
    }
    let outputs = Outputs::new(dir, exclusions.iter().cloned())?;
    let mut parents = HashMap::new();
    for row in selected {
        let input = sources.resolve(&row.path)?;
        let key = selected_key(&input, &mut parents)?;
        outputs.check_key(&input, &key)?;
    }
    Ok(())
}

// Resolve each shared directory once during this preflight. On Linux a
// regular leaf keeps its native name. A link, a missing name, or a platform
// with additional name aliases needs the full resolution every time.
fn selected_key(input: &Path, parents: &mut HashMap<PathBuf, PathBuf>) -> Result<PathBuf> {
    if cfg!(target_os = "linux")
        && let (Some(parent), Some(name)) = (input.parent(), input.file_name())
        && input.symlink_metadata().is_ok_and(|meta| meta.is_file())
    {
        if let Some(resolved) = parents.get(parent) {
            return Ok(resolved.join(name));
        }
        let key = source_key(input)?;
        if let Some(resolved) = key.parent() {
            parents.insert(parent.to_owned(), resolved.to_owned());
        }
        return Ok(key);
    }
    source_key(input)
}

// A selected source must still exist. Keep its I/O cause and the spelling the
// reader uses instead of giving a write diagnostic for a dangling input.
fn source_key(input: &Path) -> Result<PathBuf> {
    let physical = input
        .canonicalize()
        .with_context(|| format!("Failed to open file: {}", input.display()))?;
    if super::FOLD_NEW_NAMES {
        Ok(super::comparison_path(&physical, true)?.into_owned())
    } else {
        Ok(physical)
    }
}

/// Only the files actually produced can replace explicit inputs and links.
/// A user may link an existing optional file this run will not overwrite.
pub(crate) fn check_replacement<'a>(
    dir: &Path,
    artifacts: impl Iterator<Item = &'a str>,
    inputs: &[PathBuf],
    links: impl Iterator<Item = PathBuf>,
) -> Result<()> {
    ensure!(
        dir.to_str().is_some(),
        DestinationError("Handoff output directory must have a UTF-8 path".into())
    );
    let paths: Vec<_> = artifacts.map(|name| dir.join(name)).collect();
    for path in &paths {
        if check_leaf(path)?.is_some() {
            ensure!(
                path.is_file(),
                DestinationError(format!(
                    "Handoff output {} is not a regular file",
                    path.display()
                ))
            );
        }
    }
    let outputs = Outputs::new(dir, paths.into_iter())?;
    for input in inputs {
        // The scanner owns missing or unreadable root diagnostics.
        if input.exists() {
            outputs.check_input(input)?;
        }
    }
    for link in links {
        ensure!(
            link.to_str().is_some(),
            DestinationError(format!(
                "Evidence path is not valid UTF-8: {}",
                link.display()
            ))
        );
        let key = bundle_key(&link)?;
        // A path that will become a new parent directory would also appear
        // to be evidence that was absent before the command started.
        ensure!(
            !outputs
                .paths
                .iter()
                .any(|(output, _)| output.starts_with(&key)),
            DestinationError(format!(
                "Handoff output aliases input {}. Choose a separate evidence path",
                link.display()
            ))
        );
        outputs.check_key(&link, &key)?;
    }
    Ok(())
}

struct Outputs {
    paths: Vec<(PathBuf, PathBuf)>,
}

impl Outputs {
    fn new(dir: &Path, paths: impl Iterator<Item = PathBuf>) -> Result<Self> {
        let mut resolved = Vec::with_capacity(paths.size_hint().0 + 1);
        for output in paths.chain([dir.join(STAGE)]) {
            resolved.push((bundle_key(&output)?, output));
        }
        Ok(Self { paths: resolved })
    }

    fn check_input(&self, input: &Path) -> Result<()> {
        // A link may be absent. Never make a new output become the evidence
        // it claims to link, including through an aliased parent.
        self.check_key(input, &bundle_key(input)?)
    }

    fn check_key(&self, input: &Path, source: &Path) -> Result<()> {
        for (resolved, output) in &self.paths {
            ensure!(
                !source.starts_with(resolved),
                DestinationError(format!(
                    "Output {} aliases input {}. Choose a different destination",
                    output.display(),
                    input.display()
                ))
            );
        }
        Ok(())
    }
}

#[cfg(unix)]
#[test]
fn selected_keys_preserve_parent_and_leaf_aliases() -> Result<()> {
    use std::os::unix::fs::symlink;

    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("src");
    let alias = tmp.path().join("alias");
    std::fs::create_dir(&src)?;
    symlink(&src, &alias)?;
    std::fs::write(src.join("first.rs"), "")?;
    std::fs::write(src.join("second.rs"), "")?;
    let output = tmp.path().join("code.txt");
    std::fs::write(&output, "old payload")?;
    symlink(&output, src.join("link.rs"))?;
    symlink("absent", src.join("broken.rs"))?;

    let mut parents = HashMap::new();
    for name in ["first.rs", "second.rs", "link.rs"] {
        let input = alias.join(name);
        assert_eq!(selected_key(&input, &mut parents)?, bundle_key(&input)?);
    }
    for name in ["broken.rs", "missing.rs"] {
        let input = alias.join(name);
        let error = selected_key(&input, &mut parents)
            .err()
            .context("expected a missing source")?;
        crate::context_pack::required_reads::expect_io(&error, &input, true)?;
    }
    Ok(())
}
