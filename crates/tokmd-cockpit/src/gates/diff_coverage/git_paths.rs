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
    regular_files: &BTreeSet<String>,
    tracked: impl FnOnce() -> Option<Vec<String>>,
) -> LcovData {
    let changed: BTreeSet<String> = added_lines
        .keys()
        .map(|path| evidence_path_key(&path.to_string_lossy()))
        .collect();
    let (mut attributed, others): (LcovData, LcovData) = records
        .into_iter()
        .partition(|(key, _)| changed.contains(key));
    if others.is_empty() {
        return attributed;
    }
    let mut spellings: BTreeMap<String, Vec<String>> = changed
        .iter()
        .map(|path| (fold(path), Vec::new()))
        .collect();
    let mut candidates: BTreeMap<_, _> = others
        .into_iter()
        .filter_map(|(key, hits)| {
            let portable = portable_spelling(repo_root, &key)?;
            spellings
                .contains_key(&fold(&portable))
                .then_some((key, (portable, hits)))
        })
        .collect();
    if candidates.is_empty() {
        return attributed;
    }
    let Some(tracked) = tracked() else {
        return attributed;
    };

    // Group the tracked names once. An unchanged literal name still owns
    // its record, even if interpreting separators would change its group.
    for name in tracked {
        candidates.remove(&name);
        if let Some(group) = spellings.get_mut(&fold(&name)) {
            group.push(name);
        }
    }
    for (portable, hits) in candidates.into_values() {
        let same_file = |a: &str, b: &str| same_regular_file(repo_root, a, b);
        // Keep links in the ambiguity check, but never transfer hits to
        // one. The raw diff knows its mode even in a different checkout.
        if let Some(group) = spellings.get(&fold(&portable))
            && let Some(name) = tracked_name(&portable, group, same_file)
            && regular_files.contains(name)
        {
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
    regular_path(repo_root, reported)
        .is_some_and(|actual| regular_path(repo_root, tracked).is_some_and(|known| known == actual))
}

fn regular_path(repo_root: &Path, name: &str) -> Option<PathBuf> {
    let mut path = repo_root.to_path_buf();
    let mut parts = Path::new(name).components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(part) = part else {
            return None;
        };
        path.push(part);
        let kind = path.symlink_metadata().ok()?.file_type();
        if parts.peek().is_none() {
            return if kind.is_file() {
                path.canonicalize().ok()
            } else {
                None
            };
        }
        if !kind.is_dir() {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn diff_coverage_keeps_literal_owners_across_spelling_groups() -> anyhow::Result<()> {
        // A different checkout can lack the literal name in the Git tree.
        let repo = tempfile::tempdir()?;
        let hits = BTreeMap::from([(1, 1)]);
        let records = [r".\src\a.rs", r"src\b.rs", r".\src\b.rs", r"src\c.rs"]
            .map(|path| (path.to_owned(), hits.clone()))
            .into();
        let changed = ["src/a.rs", "src/b.rs", "src/c.rs"];
        let lines = changed
            .map(|path| (PathBuf::from(path), BTreeSet::from([1])))
            .into();
        let regular = changed.map(str::to_owned).into();
        let attributed = attribute_records(repo.path(), records, &lines, &regular, || {
            Some(
                [
                    r".\src\a.rs",
                    "src/a.rs",
                    "src/b.rs",
                    "src/c.rs",
                    "src/C.rs",
                ]
                .map(str::to_owned)
                .into(),
            )
        });
        // Only a is blocked. Both aliases of b contribute, and the exact
        // portable spelling of c wins despite the differently cased twin.
        assert_eq!(
            attributed,
            BTreeMap::from([
                ("src/b.rs".to_owned(), BTreeMap::from([(1, 2)])),
                ("src/c.rs".to_owned(), hits),
            ])
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn diff_coverage_checks_both_names_before_comparing_files() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::create_dir(root.join("src"))?;
        std::fs::write(root.join("src/app.rs"), "one line\n")?;
        std::os::unix::fs::symlink("src/app.rs", root.join("alias.rs"))?;
        std::os::unix::fs::symlink("src", root.join("linked"))?;
        assert!(same_regular_file(root, "src/app.rs", "src/app.rs"));
        for alias in ["alias.rs", "linked/app.rs"] {
            assert!(!same_regular_file(root, alias, "src/app.rs"));
            assert!(!same_regular_file(root, "src/app.rs", alias));
        }
        assert!(!same_regular_file(root, "src", "src"));
        Ok(())
    }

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
