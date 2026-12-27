//! Attribution of LCOV records whose spelling differs from the Git name.
//!
//! A report written on another host can use other separators, and a
//! case-insensitive host accepts any letter case. A record moves to a changed
//! file only when exactly one tracked file can carry it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use super::lcov::{LcovData, normalize_source_path};
use crate::file_stat::evidence_path_key;

/// Rename records that do not spell a changed path exactly.
///
/// `tracked` lists every path at the head revision. It runs only when a
/// record resembles a changed path, and no record moves without it.
pub(super) fn attribute_records(
    repo_root: &Path,
    records: LcovData,
    added_lines: &BTreeMap<PathBuf, BTreeSet<usize>>,
    tracked: impl FnOnce() -> Option<Vec<String>>,
) -> LcovData {
    let changed: BTreeSet<String> = added_lines
        .keys()
        .map(|path| evidence_path_key(&path.to_string_lossy()))
        .collect();
    let changed_folds: BTreeSet<String> = changed.iter().map(|path| fold(path)).collect();
    let (mut attributed, others): (LcovData, LcovData) = records
        .into_iter()
        .partition(|(key, _)| changed.contains(key));
    let candidates: Vec<_> = others
        .into_iter()
        .filter_map(|(key, hits)| Some((portable_spelling(repo_root, &key)?, key, hits)))
        .filter(|(portable, ..)| changed_folds.contains(&fold(portable)))
        .collect();
    if candidates.is_empty() {
        return attributed;
    }
    let Some(tracked) = tracked() else {
        return attributed;
    };

    for (portable, key, hits) in candidates {
        // The report names this tracked file, even though the diff does not.
        if tracked.contains(&key) {
            continue;
        }
        let same_file = |a: &str, b: &str| same_regular_file(repo_root, a, b);
        if let Some(name) = tracked_name(&portable, &tracked, same_file) {
            let merged = attributed.entry(name.to_owned()).or_default();
            for (line, count) in hits {
                let total = merged.entry(line).or_default();
                *total = total.saturating_add(count);
            }
        }
    }
    attributed
}

fn fold(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

/// Read backslashes as separators unless the name exists literally on disk.
fn portable_spelling(repo_root: &Path, key: &str) -> Option<String> {
    if !key.contains('\\') {
        return Some(key.to_owned());
    }
    let has_windows_root = key.starts_with('\\') || key.chars().nth(1) == Some(':');
    if has_windows_root || repo_root.join(key).symlink_metadata().is_ok() {
        return None;
    }
    Some(normalize_source_path(repo_root, &key.replace('\\', "/")))
}

/// Find the only tracked file that `portable` can name.
fn tracked_name<'a>(
    portable: &str,
    tracked: &'a [String],
    same_file: impl Fn(&str, &str) -> bool,
) -> Option<&'a str> {
    let only = |matches: &dyn Fn(&str) -> bool| {
        let mut names = tracked.iter().map(String::as_str).filter(|p| matches(p));
        let first = names.next()?;
        Some((first, names.next().is_none()))
    };
    if let Some((name, unique)) = only(&|path| path.replace('\\', "/") == portable) {
        return (unique && name == portable).then_some(name);
    }
    let folded = fold(portable);
    let (name, unique) = only(&|path| fold(path) == folded)?;
    (unique && same_file(portable, name)).then_some(name)
}

/// Whether the host opens the same file for both repository-relative names.
///
/// A symlink has its own Git name, so it never stands in for its target.
fn same_regular_file(repo_root: &Path, reported: &str, tracked: &str) -> bool {
    let mut path = repo_root.to_path_buf();
    for part in Path::new(reported).components() {
        if !matches!(part, Component::Normal(_)) {
            return false;
        }
        path.push(part);
        if !path
            .symlink_metadata()
            .is_ok_and(|meta| !meta.file_type().is_symlink())
        {
            return false;
        }
    }
    path.canonicalize().is_ok_and(|actual| {
        repo_root
            .join(tracked)
            .canonicalize()
            .is_ok_and(|known| known == actual)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_coverage_case_match_needs_one_tracked_name_and_file_identity() {
        let tracked = ["src/foo.ts", "src/bar.ts", "src/BAR.ts"].map(str::to_owned);
        let name = |reported: &str, same: bool| {
            tracked_name(reported, &tracked, |a, b| {
                assert_eq!((a, b), ("SRC/Foo.ts", "src/foo.ts"));
                same
            })
        };
        assert_eq!(name("SRC/Foo.ts", true), Some("src/foo.ts"));
        assert_eq!(name("SRC/Foo.ts", false), None);
        // An exact name wins. Any other case of a twin is ambiguous, and is
        // rejected before the filesystem is asked.
        assert_eq!(name("src/BAR.ts", true), Some("src/BAR.ts"));
        assert_eq!(name("src/Bar.ts", true), None);
        assert_eq!(name("src/baz.ts", true), None);
    }
}
