//! Map source labels to one worktree without changing receipt keys.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;

use tokmd_types::{FileKind, FileRow};

use super::GitScores;

/// Relate the parent rows of a single scan to the same physical worktree.
/// Return a slash-separated Git path, or `None` if the label has no unambiguous
/// location. The caller decides how to resolve its original scan roots and links.
pub trait RepositoryPaths {
    fn root(&self) -> &Path;
    fn repository_key<'a>(&self, label: &'a str) -> Option<Cow<'a, str>>;
}

// The original API both looks up and returns normalized worktree keys.
pub(super) fn score_relative(
    root: &Path,
    rows: &[FileRow],
    max_commits: usize,
    max_commit_files: usize,
) -> Option<GitScores> {
    let (scores, _) = score_rows(root, rows, max_commits, max_commit_files, |label| {
        #[cfg(windows)]
        let key: Cow<'_, str> = Cow::Owned(tokmd_scan::normalize_rel_path(label));
        #[cfg(not(windows))]
        let key = Cow::Borrowed(label.trim_start_matches("./"));
        Some((key.clone(), key))
    })?;
    Some(scores)
}

/// Return counts under the original labels. Decline the whole join when a
/// parent cannot be located or two distinct labels claim the same Git name.
/// Files in nested checkouts have no score here. Also return their number, and
/// decline the join when no other file remains.
pub fn score(
    paths: &impl RepositoryPaths,
    rows: &[FileRow],
    max_commits: usize,
    max_commit_files: usize,
) -> Option<(GitScores, usize)> {
    score_rows(paths.root(), rows, max_commits, max_commit_files, |label| {
        Some((paths.repository_key(label)?, Cow::Borrowed(label)))
    })
}

fn score_rows<'a>(
    root: &Path,
    rows: &'a [FileRow],
    max_commits: usize,
    max_commit_files: usize,
    mut keys: impl FnMut(&'a str) -> Option<(Cow<'a, str>, Cow<'a, str>)>,
) -> Option<(GitScores, usize)> {
    let mut selected = BTreeMap::new();
    let mut unmapped = 0;
    let mut checked_keys = tokmd_git::__scan::RepositoryKeys::new(root);
    for row in rows.iter().filter(|r| r.kind == FileKind::Parent) {
        let (key, label) = keys(&row.path)?;
        if !checked_keys.check(&key)? {
            unmapped += 1;
            continue;
        }
        if let Some((other, _, _)) = selected.get(&key)
            && other != &label
        {
            return None;
        }
        selected.insert(key, (label, row.lines, 0usize));
    }
    if unmapped != 0 && selected.is_empty() {
        return None;
    }
    let commits =
        tokmd_git::collect_history(root, Some(max_commits), Some(max_commit_files)).ok()?;
    // The history reader returns unquoted, repository-relative names.
    for file in commits.iter().flat_map(|c| &c.files) {
        if let Some((_, _, count)) = selected.get_mut(file.as_str()) {
            *count += 1;
        }
    }
    let mut hotspots = BTreeMap::new();
    let mut commit_counts = BTreeMap::new();
    for (label, lines, count) in selected.into_values().filter(|(_, _, count)| *count != 0) {
        hotspots.insert(label.to_string(), lines.saturating_mul(count));
        commit_counts.insert(label.into_owned(), count);
    }
    let scores = GitScores {
        hotspots,
        commit_counts,
    };
    Some((scores, unmapped))
}
