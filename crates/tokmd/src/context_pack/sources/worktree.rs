//! Join Git history to the physical files below each caller-supplied root.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use tokmd_core::context_git::__repository::RepositoryPaths;

pub(super) struct Worktree<'a> {
    sources: &'a super::SourcePaths<'a>,
    repo: PathBuf,
    cwd: PathBuf,
    /// Absolute caller spellings mapped to physical repository-relative prefixes.
    roots: HashMap<PathBuf, PathBuf>,
    direct: bool,
}

impl<'a> Worktree<'a> {
    pub(super) fn from_roots(
        inputs: &[PathBuf],
        sources: &'a super::SourcePaths<'a>,
    ) -> Option<Self> {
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
            sources,
            direct,
        })
    }
}

impl RepositoryPaths for Worktree<'_> {
    fn root(&self) -> &Path {
        &self.repo
    }

    fn repository_key<'a>(&self, label: &'a str) -> Option<Cow<'a, str>> {
        let source = self.sources.resolve(label).ok()?;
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
