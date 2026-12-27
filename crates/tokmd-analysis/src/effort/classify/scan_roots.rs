//! Separate the scanned folders from the host folders above them.
//!
//! A row label keeps the caller's spelling, so a checkout below `/build` has
//! labels such as `build/src/main.rs`. The host folder says nothing about
//! the source and must not reach the directory heuristics.

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

use tokmd_io_port::source_path_label;

struct ScanRoot {
    input: String,
    /// The input's path from its checkout, if the scan can still see one.
    in_checkout: Option<String>,
}

/// Only inputs that name folders above or beside the working directory. Other
/// labels are already relative to it.
pub(in crate::effort) struct ScanRoots(Vec<ScanRoot>);

impl ScanRoots {
    /// `live` is the directory from which a live scan resolved its inputs.
    /// A saved scan can come from another host, so do not inspect this one.
    pub(in crate::effort) fn new(inputs: &[PathBuf], live: Option<&Path>) -> Self {
        Self(
            inputs
                .iter()
                .filter(|input| names_host_folders(input))
                .filter_map(|input| {
                    Some(ScanRoot {
                        input: source_path_label(input).ok()?,
                        in_checkout: live.and_then(|cwd| path_in_checkout(input, cwd)),
                    })
                })
                .collect(),
        )
    }

    /// Anchor a label at its scan root. An input inside a checkout keeps the
    /// checkout's own folders, so selecting its `vendor/` still says so.
    /// Overlapping inputs use the outermost root.
    pub(in crate::effort) fn anchor<'a>(&self, label: &'a str) -> Cow<'a, str> {
        self.0
            .iter()
            .filter_map(|root| {
                let below = if label == root.input {
                    ""
                } else {
                    strip_folder(label, &root.input)?
                };
                Some(match root.in_checkout.as_deref() {
                    Some("") => Cow::Borrowed(below),
                    Some(input) if below.is_empty() => Cow::Borrowed(input),
                    Some(input) => Cow::Owned(format!("{input}/{below}")),
                    // The input is the file itself.
                    None if below.is_empty() => Cow::Borrowed(label.rsplit('/').next()?),
                    None => Cow::Borrowed(below),
                })
            })
            .max_by_key(|relative| relative.len())
            .map_or(Cow::Borrowed(label), |relative| {
                // The labels had folders in front. Keep a separator there for
                // heuristics such as `/tests/`.
                Cow::Owned(format!("/{relative}"))
            })
    }
}

fn names_host_folders(input: &Path) -> bool {
    input.has_root()
        || input.components().any(|part| part == Component::ParentDir)
        // A saved Windows label has no root on other hosts.
        || input.to_str().is_some_and(|s| s.as_bytes().get(1) == Some(&b':'))
}

fn path_in_checkout(input: &Path, cwd: &Path) -> Option<String> {
    // The parent of `..` is not the text before it. Resolve through the last
    // one, because the checkout can be above every folder that the input names.
    let path = match input.ancestors().find(|folder| folder.ends_with("..")) {
        Some(parents) => cwd
            .join(parents)
            .canonicalize()
            .ok()?
            .join(input.strip_prefix(parents).ok()?),
        None => cwd.join(input),
    };
    let checkout = path
        .ancestors()
        .find(|folder| folder.join(".git").exists())?;
    source_path_label(path.strip_prefix(checkout).ok()?).ok()
}

fn strip_folder<'a>(label: &'a str, folder: &str) -> Option<&'a str> {
    if folder.is_empty() {
        return Some(label);
    }
    label.strip_prefix(folder)?.strip_prefix('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_labels_lose_only_the_folders_of_the_input() {
        for (inputs, label, want) in [
            (vec!["/build"], "build/src/main.rs", "/src/main.rs"),
            (vec!["/build/"], "build/vendor/a.rs", "/vendor/a.rs"),
            (vec!["/build/a.rs"], "build/a.rs", "/a.rs"),
            (vec!["/"], "build/a.rs", "/build/a.rs"),
            (vec!["../build/app"], "../build/app/a.rs", "/a.rs"),
            (vec!["C:/build/app"], "C:/build/app/a.rs", "/a.rs"),
            (
                vec!["/repo/vendor", "/repo"],
                "repo/vendor/a.rs",
                "/vendor/a.rs",
            ),
            // A similar name is a different folder.
            (vec!["/build"], "builder/a.rs", "builder/a.rs"),
            // Relative inputs already start at the working directory.
            (vec!["vendor"], "vendor/a.rs", "vendor/a.rs"),
            (vec!["."], "vendor/a.rs", "vendor/a.rs"),
            (vec![], "vendor/a.rs", "vendor/a.rs"),
        ] {
            let paths: Vec<_> = inputs.iter().map(PathBuf::from).collect();
            assert_eq!(
                ScanRoots::new(&paths, None).anchor(label),
                want,
                "{inputs:?}"
            );
        }
    }

    #[test]
    fn a_checkout_keeps_its_own_folders() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = dir.path().join("build/repo");
        std::fs::create_dir_all(repo.join("vendor/pkg"))?;
        std::fs::create_dir_all(repo.join("vendor/bin/deep"))?;
        std::fs::create_dir_all(repo.join("src"))?;
        std::fs::create_dir(repo.join(".git"))?;
        let absolute = repo.join("vendor/pkg");
        for (cwd, input) in [
            (dir.path().to_owned(), absolute),
            (repo.join("src"), PathBuf::from("../vendor/pkg")),
            // The checkout is above every folder that the input names.
            (repo.join("vendor/bin"), PathBuf::from("../pkg")),
            (repo.join("vendor/bin/deep"), PathBuf::from("../../pkg")),
            (repo.join("vendor/pkg"), PathBuf::from("../pkg")),
            (repo.join("vendor/bin"), repo.join("vendor/bin/../pkg")),
        ] {
            let label = source_path_label(&input.join("a.rs"))?;
            let roots = ScanRoots::new(&[input], Some(&cwd));
            assert_eq!(roots.anchor(&label), "/vendor/pkg/a.rs");
        }
        Ok(())
    }
}
