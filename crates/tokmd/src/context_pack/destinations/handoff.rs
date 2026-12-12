//! Keep rendered handoff inputs and linked evidence separate from generated files.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};
use tokmd_scan::exclude::DestinationError;
use tokmd_types::{ArtifactEntry, ContextFileRow};

use super::{bundle_key, bundle_source_path, check_leaf};
use crate::bundle_generation::STAGE;

/// The scanner sees native names. The renderer opens a path reconstructed
/// from the selected model row. Check this second spelling before staging
/// creates any file that could be mistaken for a source.
pub(crate) fn check_selected(
    dir: &Path,
    exclusions: &[PathBuf],
    roots: &[PathBuf],
    selected: &[ContextFileRow],
) -> Result<()> {
    if selected.is_empty() {
        return Ok(());
    }
    let outputs = Outputs::new(dir, exclusions.iter().cloned())?;
    let mut parents = HashMap::new();
    for row in selected {
        let input = bundle_source_path(&row.path, roots);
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
        let key = bundle_key(input)?;
        if let Some(resolved) = key.parent() {
            parents.insert(parent.to_owned(), resolved.to_owned());
        }
        return Ok(key);
    }
    bundle_key(input)
}

/// Only the files actually produced can replace explicit inputs and links.
/// A user may link an existing optional file this run will not overwrite.
pub(crate) fn check_replacement(
    dir: &Path,
    artifacts: &[ArtifactEntry],
    inputs: &[PathBuf],
    links: impl Iterator<Item = PathBuf>,
) -> Result<()> {
    let paths = artifacts.iter().map(|artifact| dir.join(&artifact.path));
    let outputs = Outputs::new(dir, paths)?;
    for input in inputs {
        outputs.check_input(input)?;
    }
    for link in links {
        ensure!(
            link.to_str().is_some(),
            DestinationError(format!(
                "Evidence path is not valid UTF-8: {}",
                link.display()
            ))
        );
        outputs.check_input(&link)?;
    }
    // Publication also checks each existing leaf. Refuse an alias here
    // before withdrawing the old manifest or touching previous payloads.
    for artifact in artifacts {
        check_leaf(&dir.join(&artifact.path))?;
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
    for name in ["first.rs", "second.rs", "link.rs", "missing.rs"] {
        let input = alias.join(name);
        assert_eq!(selected_key(&input, &mut parents)?, bundle_key(&input)?);
    }
    assert!(selected_key(&alias.join("broken.rs"), &mut parents).is_err());
    Ok(())
}
