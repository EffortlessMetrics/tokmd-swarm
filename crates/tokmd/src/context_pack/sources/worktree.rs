//! Join Git history to the physical files below each caller-supplied root.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub(super) struct Worktree {
    repo: PathBuf,
    cwd: PathBuf,
    /// Absolute caller spellings mapped to physical repository-relative prefixes.
    roots: HashMap<PathBuf, PathBuf>,
    checked_dirs: HashSet<PathBuf>,
    direct: bool,
}

impl Worktree {
    pub(super) fn from_roots(inputs: &[PathBuf]) -> Option<Self> {
        let cwd = std::env::current_dir().ok()?;
        let (first, rest) = inputs.split_first()?;
        let canonical = first.canonicalize().ok()?;
        let repo = tokmd_git::repo_root(directory(&canonical)?)?;
        let physical_repo = repo.canonicalize().ok()?;
        let mut direct = cwd == repo;
        let mut roots = HashMap::with_capacity(inputs.len());
        let remaining = rest.iter().map(|input| (input, input.canonicalize()));
        for (input, target) in std::iter::once((first, Ok(canonical))).chain(remaining) {
            let spelling = cwd.join(input);
            if roots.contains_key(&spelling) {
                continue;
            }
            // The scanner walks canonical roots, then restores caller spellings.
            // Reverse that step once per root, including explicit symlinks.
            let target = target.ok()?;
            let prefix = target.strip_prefix(&physical_repo).ok()?;
            direct &= spelling.strip_prefix(&repo).ok() == Some(prefix);
            roots.insert(spelling, prefix.to_owned());
        }
        Some(Self {
            repo,
            cwd,
            roots,
            checked_dirs: HashSet::new(),
            direct,
        })
    }

    pub(super) fn repo(&self) -> &Path {
        &self.repo
    }

    pub(super) fn key<'a>(&mut self, label: &'a str, source: &Path) -> Option<Cow<'a, str>> {
        let key = self.physical_key(label, source)?;
        // A walk can enter a nested checkout even when only "." was requested.
        // Check each directory once, before joining any outer repository history.
        for dir in Path::new(key.as_ref()).ancestors().skip(1) {
            if dir.as_os_str().is_empty() || self.checked_dirs.contains(dir) {
                break;
            }
            if self.repo.join(dir).join(".git").try_exists().ok()? {
                return None;
            }
            self.checked_dirs.insert(dir.to_owned());
        }
        Some(key)
    }

    fn physical_key<'a>(&self, label: &'a str, source: &Path) -> Option<Cow<'a, str>> {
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
        Some(Cow::Owned(
            tokmd_model::native_report_path(&prefix.join(rest), None).ok()?,
        ))
    }
}

fn directory(path: &Path) -> Option<&Path> {
    if path.is_dir() {
        Some(path)
    } else {
        path.parent()
    }
}
