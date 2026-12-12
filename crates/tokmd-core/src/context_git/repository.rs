//! Map source labels to one worktree without changing receipt keys.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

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
    score_rows(root, rows, max_commits, max_commit_files, |label| {
        #[cfg(windows)]
        let key: Cow<'_, str> = Cow::Owned(tokmd_scan::normalize_rel_path(label));
        #[cfg(not(windows))]
        let key = Cow::Borrowed(label.trim_start_matches("./"));
        Some((key.clone(), key))
    })
}

/// Return counts under the original labels. Decline the whole join when a
/// parent cannot be located or two distinct labels claim the same Git name.
pub fn score(
    paths: &impl RepositoryPaths,
    rows: &[FileRow],
    max_commits: usize,
    max_commit_files: usize,
) -> Option<GitScores> {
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
) -> Option<GitScores> {
    let mut selected = BTreeMap::new();
    let mut checked_dirs = HashSet::new();
    for row in rows.iter().filter(|r| r.kind == FileKind::Parent) {
        let (key, label) = keys(&row.path)?;
        check_key(root, &key, &mut checked_dirs)?;
        if let Some((other, _, _)) = selected.get(&key)
            && other != &label
        {
            return None;
        }
        selected.insert(key, (label, row.lines, 0usize));
    }
    let commits =
        tokmd_git::collect_history(root, Some(max_commits), Some(max_commit_files)).ok()?;
    // Git can C-quote unusual names. Until the history adapter decodes these,
    // decline ambiguous joins through the ranking fallback.
    let mut quoted = false;
    for file in commits.iter().flat_map(|c| &c.files) {
        quoted |= file.starts_with('"');
        if let Some((_, _, count)) = selected.get_mut(file.as_str()) {
            *count += 1;
        }
    }
    if quoted
        && selected.keys().any(|key| {
            key.bytes()
                .any(|b| !b.is_ascii() || b.is_ascii_control() || matches!(b, b'\\' | b'"'))
        })
    {
        return None;
    }
    let mut hotspots = BTreeMap::new();
    let mut commit_counts = BTreeMap::new();
    for (label, lines, count) in selected.into_values().filter(|(_, _, count)| *count != 0) {
        hotspots.insert(label.to_string(), lines.saturating_mul(count));
        commit_counts.insert(label.into_owned(), count);
    }
    Some(GitScores {
        hotspots,
        commit_counts,
    })
}

// A row may cross into a nested checkout even if its top-level input didn't.
// Check each directory once for the whole join, regardless of the mapping policy.
fn check_key(root: &Path, key: &str, checked_dirs: &mut HashSet<PathBuf>) -> Option<()> {
    if key.contains('\0')
        || key
            .split('/')
            .any(|part| matches!(part, "" | "." | ".." | ".git"))
    {
        return None;
    }
    #[cfg(windows)]
    if key.contains(['\\', ':']) {
        return None;
    }
    for dir in Path::new(key).ancestors().skip(1) {
        if dir.as_os_str().is_empty() || checked_dirs.contains(dir) {
            break;
        }
        if root.join(dir).join(".git").try_exists().ok()? {
            return None;
        }
        checked_dirs.insert(dir.to_owned());
    }
    Some(())
}
