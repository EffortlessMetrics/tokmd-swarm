//! Separate the scanned folders from the host folders above them.
//!
//! A row label keeps the caller's spelling, so a checkout below `/build` has
//! labels such as `build/src/main.rs`. The host folder says nothing about
//! the source and must not reach the directory heuristics.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use tokmd_io_port::source_path_label;
use tokmd_scan::__cli::SourcePaths;

struct ScanRoot {
    input: String,
    /// Unix labels lose the leading slash. A live path still has it.
    rooted: Option<bool>,
    /// Only a leading separator disappears. A drive prefix remains in the label.
    lost_separator: bool,
    /// The input's path from its checkout or an enclosing live input.
    prefix: Option<String>,
}

#[derive(Default)]
pub struct ScanRoots<'scan> {
    sources: Option<&'scan SourcePaths<'scan>>,
    host: Vec<ScanRoot>,
    saved_relative: Vec<String>,
    #[cfg(feature = "effort")]
    shared: BTreeMap<PathBuf, PathBuf>,
}

impl<'scan> ScanRoots<'scan> {
    /// `live` is the directory from which a live scan resolved its inputs.
    /// A saved scan can come from another host, so do not inspect this one.
    pub fn new(inputs: &[PathBuf], live: Option<&Path>) -> Self {
        let enclosing = live
            .map(|cwd| enclosing_inputs(inputs, cwd))
            .unwrap_or_default();
        let host: Vec<_> = inputs
            .iter()
            .filter_map(|input| {
                let inherited = enclosing.prefixes.get(input.as_path());
                if inherited.is_none() && !names_host_folders(input, live.is_none()) {
                    return None;
                }
                let label = source_path_label(input).ok()?;
                let lost_separator = live.is_none()
                    && input.to_str()?.starts_with(std::path::is_separator)
                    && !label.strip_prefix("?/").is_some_and(|rest| {
                        rest.starts_with("UNC/") || drive_prefix(rest.as_bytes())
                    });
                Some(ScanRoot {
                    input: label,
                    rooted: live.map(|_| input.has_root()),
                    lost_separator,
                    prefix: inherited
                        .cloned()
                        .or_else(|| live.and_then(|cwd| path_in_checkout(input, cwd))),
                })
            })
            .collect();
        // Only a saved inventory can lose the distinction between a leading
        // slash and a same-named directory relative to the scan caller.
        let saved_relative = if host.iter().any(|root| root.lost_separator) {
            inputs
                .iter()
                // A relative path containing `..` needs its own anchor,
                // but can still collide with a saved absolute label.
                .filter(|input| !is_rooted(input, true))
                .filter_map(|input| source_path_label(input).ok())
                .collect()
        } else {
            Vec::new()
        };
        Self {
            sources: None,
            host,
            saved_relative,
            #[cfg(feature = "effort")]
            shared: enclosing.shared,
        }
    }

    /// Match rules by the common target when a live scanner could emit
    /// either spelling. Do not resolve individual files or saved labels.
    #[cfg(feature = "effort")]
    pub(crate) fn shared_target(&self, file: &Path) -> Option<PathBuf> {
        if self.shared.is_empty() {
            return None;
        }
        let base = file
            .ancestors()
            .find(|base| self.shared.contains_key(*base))?;
        let suffix = file.strip_prefix(base).ok()?;
        if suffix.components().any(|part| part == Component::ParentDir) {
            return None;
        }
        let target = self.shared.get(base)?;
        Some(if suffix.as_os_str().is_empty() {
            target.clone()
        } else {
            target.join(suffix)
        })
    }

    /// Anchor a label at its scan root. An input inside a checkout keeps the
    /// checkout's own folders, so selecting its `vendor/` still says so.
    /// Overlapping inputs use the outermost root.
    pub fn anchor<'a>(&self, label: &'a str) -> Cow<'a, str> {
        // A saved inventory still needs a density split. The caller reports
        // ambiguous rows and keeps their original labels for this split.
        self.checked(label).unwrap_or(Cow::Borrowed(label))
    }

    /// Borrow the scan's label index rather than building a second one.
    pub fn with_sources(mut self, sources: &'scan SourcePaths<'scan>) -> Self {
        self.sources = Some(sources);
        self
    }

    pub(super) fn has_ambiguous_parent(&self, rows: &[tokmd_types::FileRow]) -> bool {
        !self.saved_relative.is_empty()
            && rows.iter().any(|row| {
                row.kind == tokmd_types::FileKind::Parent && self.checked(&row.path).is_err()
            })
    }

    pub(crate) fn checked<'a>(&self, label: &'a str) -> anyhow::Result<Cow<'a, str>> {
        let source = match self.sources {
            Some(SourcePaths::Direct) => Some(false),
            Some(SourcePaths::UnixAbsolute) => Some(true),
            Some(SourcePaths::Indexed(paths)) => paths.get(label).map(|p| p.has_root()),
            None => None,
        };
        let mut lost_separator = false;
        let anchored = self
            .host
            .iter()
            .filter_map(|root| {
                if let (Some(rooted), Some(absolute)) = (root.rooted, source)
                    && absolute != rooted
                {
                    return None;
                }
                let below = if label == root.input {
                    ""
                } else {
                    strip_folder(label, &root.input)?
                };
                lost_separator |= root.lost_separator;
                let relative = match root.prefix.as_deref() {
                    Some("") => Cow::Borrowed(below),
                    Some(input) if below.is_empty() => Cow::Borrowed(input),
                    Some(input) => Cow::Owned(format!("{input}/{below}")),
                    // The input is the file itself.
                    None if below.is_empty() => Cow::Borrowed(label.rsplit('/').next()?),
                    None => Cow::Borrowed(below),
                };
                // Live labels use the most specific declared input. Its
                // inherited prefix already accounts for enclosing roots.
                // Saved labels lack that physical identity.
                let rank = if root.rooted.is_some() {
                    root.input.len()
                } else {
                    relative.len()
                };
                Some((rank, relative))
            })
            .max_by_key(|(rank, _)| *rank);
        let Some((_, relative)) = anchored else {
            return Ok(Cow::Borrowed(label));
        };
        if lost_separator
            && !self.saved_relative.is_empty()
            && self
                .saved_relative
                .iter()
                .any(|input| label == input || strip_folder(label, input).is_some())
        {
            anyhow::bail!(
                "saved export has ambiguous scan roots. Analyze the original paths or export them separately"
            );
        }
        // Keep a separator for heuristics such as `/tests/`.
        Ok(Cow::Owned(format!("/{relative}")))
    }
}

#[derive(Default)]
struct Enclosing<'a> {
    prefixes: BTreeMap<&'a Path, String>,
    #[cfg(feature = "effort")]
    shared: BTreeMap<PathBuf, PathBuf>,
}

/// A nested input can own a row whose label contains "..". Resolve only
/// declared live inputs. Cancelling components as text would count siblings
/// as descendants when a link precedes the parent component.
fn enclosing_inputs<'a>(inputs: &'a [PathBuf], cwd: &Path) -> Enclosing<'a> {
    if inputs.len() < 2 {
        return Enclosing::default();
    }
    let targets: Vec<_> = inputs
        .iter()
        .filter_map(|input| Some((input.as_path(), cwd.join(input).canonicalize().ok()?)))
        .collect();
    // One physical root can have several caller spellings. Prefer a
    // caller-relative name over a host path, irrespective of input order.
    // With several relative aliases prefer a direct spelling. A link's
    // name must not hide a selected vendor or test directory.
    let physical_cwd = cwd.canonicalize().unwrap_or_else(|_| cwd.to_owned());
    let mut folders = BTreeMap::<&Path, (bool, bool, &Path)>::new();
    let mut aliases = BTreeSet::new();
    for &(input, ref target) in &targets {
        let choice = (
            !names_host_folders(input, false),
            physical_cwd.join(input) == *target,
            input,
        );
        folders
            .entry(target)
            .and_modify(|prior| {
                if prior.2 != input {
                    aliases.insert(target.as_path());
                }
                *prior = (*prior).max(choice);
            })
            .or_insert(choice);
    }
    let prefixes = targets
        .iter()
        .filter_map(|&(input, ref target)| {
            let (outer, &(plain, _, anchor)) = target
                .ancestors()
                .filter_map(|folder| Some((folder, folders.get(folder)?)))
                .last()?;
            let shared = aliases.contains(outer);
            if target == outer && !shared {
                return None;
            }
            let prefix = if plain {
                anchor.to_owned()
            } else if shared {
                // The scanner displays the last equal-depth spelling. Use
                // one physical checkout name regardless of which one won.
                match path_in_checkout(outer, cwd) {
                    Some(name) => PathBuf::from(name),
                    None if outer.is_file() => PathBuf::from(outer.file_name()?),
                    None => PathBuf::new(),
                }
            } else {
                PathBuf::from(path_in_checkout(anchor, cwd).unwrap_or_default())
            };
            let path = prefix.join(target.strip_prefix(outer).ok()?);
            let prefix = source_path_label(&path).ok()?;
            // Preserve the fast path for ordinary overlapping names.
            if !names_host_folders(input, false) && source_path_label(input).ok()? == prefix {
                return None;
            }
            Some((input, prefix))
        })
        .collect();
    Enclosing {
        prefixes,
        #[cfg(feature = "effort")]
        shared: targets
            .iter()
            .filter(|(_, target)| aliases.contains(target.as_path()))
            .map(|(input, target)| (cwd.join(input), target.clone()))
            .collect(),
    }
}

fn names_host_folders(input: &Path, saved: bool) -> bool {
    is_rooted(input, saved) || input.components().any(|part| part == Component::ParentDir)
}

fn is_rooted(input: &Path, saved: bool) -> bool {
    input.has_root()
        // A saved Windows label has no root on other hosts.
        || (saved && drive_prefix(input.as_os_str().as_encoded_bytes()))
}

fn drive_prefix(path: &[u8]) -> bool {
    matches!(path, [drive, b':', b'/', ..] | [drive, b':'] if drive.is_ascii_alphabetic())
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
    let checkout = path.ancestors().find(|folder| {
        // Git worktrees can point at their administrative directory via
        // a file. An empty .git directory alone is not a checkout.
        let marker = folder.join(".git");
        marker
            .join("HEAD")
            .metadata()
            .is_ok_and(|head| head.is_file() && head.len() > 0)
            || is_gitfile(&marker)
    })?;
    source_path_label(path.strip_prefix(checkout).ok()?).ok()
}

// Linked worktrees and submodules point to their Git directory. Check
// only the header so a placeholder file does not change the scan root.
fn is_gitfile(path: &Path) -> bool {
    use std::io::Read;

    let mut header = [0; 9];
    path.is_file()
        && std::fs::File::open(path)
            .and_then(|mut file| file.read_exact(&mut header))
            .is_ok()
        && header.starts_with(b"gitdir: ")
        && !matches!(header.last(), Some(b'\n' | b'\r' | 0))
}

fn strip_folder<'a>(label: &'a str, folder: &str) -> Option<&'a str> {
    let below = if folder.is_empty() {
        label
    } else {
        label.strip_prefix(folder)?.strip_prefix('/')?
    };
    // A walk cannot introduce a parent component. It must have come from
    // a different input such as `cover/../vendor` scanned alongside `cover`.
    (!below.split('/').any(|part| part == "..")).then_some(below)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_labels_lose_only_the_folders_of_the_input() -> anyhow::Result<()> {
        for (inputs, label, want) in [
            (vec!["/build"], "build/src/main.rs", "/src/main.rs"),
            (vec!["/build/"], "build/vendor/a.rs", "/vendor/a.rs"),
            (vec!["/build/a.rs"], "build/a.rs", "/a.rs"),
            (vec!["/"], "build/a.rs", "/build/a.rs"),
            (vec!["../build/app"], "../build/app/a.rs", "/a.rs"),
            // The parent component cannot come from walking /cover.
            (
                vec!["/cover", "cover/../vendor"],
                "cover/../vendor/a.rs",
                "/a.rs",
            ),
            (
                vec![".", "../build/app", "/other"],
                "../build/app/a.rs",
                "/a.rs",
            ),
            (vec!["C:/build/app"], "C:/build/app/a.rs", "/a.rs"),
            (
                vec![".", "//?/D:/build/app"],
                "?/D:/build/app/a.rs",
                "/a.rs",
            ),
            (
                vec!["/cover", "/cover/../vendor"],
                "cover/../vendor/a.rs",
                "/a.rs",
            ),
            (
                vec![".", "D:/build/app", "/other"],
                "D:/build/app/a.rs",
                "/a.rs",
            ),
            (
                vec!["x:sub/build/app"],
                "x:sub/build/app/a.rs",
                "x:sub/build/app/a.rs",
            ),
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
                ScanRoots::new(&paths, None).checked(label)?,
                want,
                "{inputs:?}"
            );
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_live_colon_is_not_a_drive_prefix() {
        for path in ["x:sub/build/app", "D:/build/app"] {
            assert!(!names_host_folders(Path::new(path), false));
        }
    }

    #[test]
    fn relative_parent_inputs_can_also_match_a_saved_absolute_root() {
        let inputs = [
            PathBuf::from("/cover/../project"),
            PathBuf::from("cover/../project/vendor"),
        ];
        let roots = ScanRoots::new(&inputs, None);
        assert!(roots.checked("cover/../project/vendor/inside.rs").is_err());
    }

    #[test]
    fn saved_network_root_can_lose_its_leading_separators() {
        let inputs = [PathBuf::from("."), PathBuf::from("//server/share/build")];
        let roots = ScanRoots::new(&inputs, None);
        assert!(roots.checked("server/share/build/a.rs").is_err());
    }

    #[test]
    fn linked_checkouts_keep_their_own_folders() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let marker = tmp.path().join(".git");
        std::fs::write(&marker, "unrelated text")?;
        assert!(!is_gitfile(&marker));
        std::fs::write(&marker, "gitdir: \n")?;
        assert!(!is_gitfile(&marker));
        std::fs::write(&marker, "gitdir: ../metadata/worktrees/app\n")?;
        let input = tmp.path().join("vendor/pkg");
        assert_eq!(
            path_in_checkout(&input, tmp.path()).as_deref(),
            Some("vendor/pkg")
        );
        Ok(())
    }

    #[test]
    fn a_checkout_keeps_its_own_folders() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let repo = dir.path().join("build/repo");
        std::fs::create_dir_all(repo.join("vendor/pkg"))?;
        std::fs::create_dir_all(repo.join("vendor/bin/deep"))?;
        std::fs::create_dir_all(repo.join("src"))?;
        std::fs::create_dir(repo.join(".git"))?;
        std::fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n")?;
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
            let file = input.join("a.rs");
            let label = source_path_label(&file)?;
            let roots = ScanRoots::new(&[input], Some(&cwd));
            assert_eq!(roots.checked(&label)?, "/vendor/pkg/a.rs");
        }
        Ok(())
    }
}
