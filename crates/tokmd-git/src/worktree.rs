//! Join Git history to the physical files below each caller-supplied root.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub struct Worktree {
    repo: PathBuf,
    cwd: PathBuf,
    /// Absolute caller spellings mapped to physical repository-relative prefixes.
    roots: HashMap<PathBuf, PathBuf>,
    direct: bool,
}

impl Worktree {
    /// Resolve each explicit root once relative to the caller.
    pub fn from_roots(cwd: &Path, inputs: &[PathBuf]) -> Option<Self> {
        let (first, rest) = inputs.split_first()?;
        let canonical = cwd.join(first).canonicalize().ok()?;
        let repo = crate::repo_root(directory(&canonical)?)?;
        let physical_repo = repo.canonicalize().ok()?;
        let mut checked = RepositoryKeys::new(&physical_repo);
        let mut direct = cwd == repo;
        let mut roots = HashMap::with_capacity(inputs.len());
        let remaining = rest
            .iter()
            .map(|input| (input, cwd.join(input).canonicalize()));
        for (input, target) in std::iter::once((first, Ok(canonical))).chain(remaining) {
            let spelling = cwd.join(input);
            if roots.contains_key(&spelling) {
                continue;
            }
            // The scanner walks canonical roots, then restores caller spellings.
            // Reverse that step once per root, including explicit symlinks.
            let target = target.ok()?;
            let prefix = target.strip_prefix(&physical_repo).ok()?;
            // Being below the same directory does not imply the same Git
            // worktree. A nested checkout or linked worktree has its own refs.
            if !roots.is_empty() {
                let dir = directory(&target)?.strip_prefix(&physical_repo).ok()?;
                if !checked.check_directory(dir) {
                    return None;
                }
            }
            direct &= spelling.strip_prefix(&repo).ok() == Some(prefix);
            roots.insert(spelling, prefix.to_owned());
        }
        Some(Self {
            repo,
            cwd: cwd.to_owned(),
            roots,
            direct,
        })
    }
    pub fn repo(&self) -> &Path {
        &self.repo
    }
    /// Resolve a scan label before checking repository boundaries using [RepositoryKeys].
    pub fn candidate_key<'a>(&self, label: &'a str, source: &Path) -> Option<Cow<'a, str>> {
        // Relative scans from a worktree root normally need no allocation.
        if self.direct && source.is_relative() && !label.split('/').any(|s| s == "..") {
            return Some(Cow::Borrowed(label));
        }
        let absolute = self.cwd.join(source);
        // The most specific explicit root owns this label. The remainder
        // came from the scanner's physical walk, never from user traversal.
        let (root, prefix) = absolute
            .ancestors()
            .find_map(|p| self.roots.get(p).map(|prefix| (p, prefix)))?;
        let rest = absolute.strip_prefix(root).ok()?;
        if rest
            .components()
            .any(|p| !matches!(p, std::path::Component::Normal(_)))
        {
            return None;
        }
        // Joining an empty suffix adds a slash to explicit file roots.
        let path = if rest.as_os_str().is_empty() {
            prefix.clone()
        } else {
            prefix.join(rest)
        };
        let key = path.into_os_string().into_string().ok()?;
        #[cfg(windows)]
        let name = key.replace('\\', "/");
        #[cfg(not(windows))]
        let name = key;
        Some(Cow::Owned(name))
    }
}

fn directory(path: &Path) -> Option<&Path> {
    if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    }
}

/// Validate repository-relative names before joining them to history.
/// This cache belongs to one worktree for the duration of one join.
pub struct RepositoryKeys<'a> {
    root: &'a Path,
    /// Whether each visited directory belongs to this worktree.
    checked_dirs: HashMap<PathBuf, bool>,
}

impl<'a> RepositoryKeys<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            checked_dirs: HashMap::new(),
        }
    }
    /// Return `None` for a name that cannot identify a worktree file, and
    /// `Some(false)` for one that this worktree's history must never describe:
    /// a file in a nested or indeterminate checkout, or in Git's own directory.
    pub fn check(&mut self, key: &str) -> Option<bool> {
        if key.contains('\0') || key.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return None;
        }
        #[cfg(windows)]
        if key.contains(['\\', ':']) {
            return None;
        }
        Some(self.check_directory(Path::new(key).parent()?))
    }

    fn check_directory(&mut self, directory: &Path) -> bool {
        let dirs = directory
            .ancestors()
            .take_while(|p| !p.as_os_str().is_empty());
        let mut owned = true;
        let mut visited = 0;
        for dir in dirs.clone() {
            if let Some(known) = self.checked_dirs.get(dir) {
                owned = *known;
                break;
            }
            visited += 1;
            owned = dir.file_name().is_some_and(|name| name != ".git")
                && matches!(
                    self.root.join(dir).join(".git").symlink_metadata(),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound
                );
            if !owned {
                break;
            }
        }
        // Each visited directory lies at or below the one that settled the
        // answer. The parents of a nested checkout remain unvisited.
        self.checked_dirs
            .extend(dirs.take(visited).map(|dir| (dir.to_owned(), owned)));
        owned
    }
}
