//! Map the scanned inventory to a single Git worktree for context ranking.
use std::path::PathBuf;
#[cfg(feature = "git")]
use std::{borrow::Cow, path::Path};
#[cfg(feature = "git")]
use tokmd_git::__scan::Worktree;
pub(crate) use tokmd_scan::__cli::{AmbiguousSource, SourcePaths};

pub(crate) fn git_scores(
    sources: &SourcePaths<'_>,
    roots: &[PathBuf],
    rows: &[tokmd_types::FileRow],
    max_commits: usize,
    max_commit_files: usize,
) -> Option<tokmd_core::context_git::GitScores> {
    #[cfg(not(feature = "git"))]
    {
        let _ = (sources, roots, rows, max_commits, max_commit_files);
        None
    }
    #[cfg(feature = "git")]
    {
        let paths = ScanPaths {
            worktree: Worktree::from_roots(&std::env::current_dir().ok()?, roots)?,
            sources,
        };
        tokmd_core::context_git::__repository::score(&paths, rows, max_commits, max_commit_files)
    }
}

#[cfg(feature = "git")]
struct ScanPaths<'a> {
    worktree: Worktree,
    sources: &'a SourcePaths<'a>,
}

#[cfg(feature = "git")]
impl tokmd_core::context_git::__repository::RepositoryPaths for ScanPaths<'_> {
    fn root(&self) -> &Path {
        self.worktree.repo()
    }

    fn repository_key<'a>(&self, label: &'a str) -> Option<Cow<'a, str>> {
        self.worktree
            .candidate_key(label, &self.sources.resolve(label).ok()?)
    }
}
