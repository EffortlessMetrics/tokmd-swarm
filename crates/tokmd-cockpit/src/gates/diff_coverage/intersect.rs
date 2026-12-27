//! Intersection of git-added lines with parsed LCOV coverage.
//!
//! Given the set of lines a diff introduced and a parsed LCOV map, produces
//! the totals plus the contiguous runs of *uncovered* lines (hunks) we want
//! to report.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use tokmd_types::cockpit::UncoveredHunk;

#[cfg(feature = "git")]
use super::lcov::LcovData;

/// Per-file totals and uncovered hunks for the diff under inspection.
#[cfg(feature = "git")]
pub(super) struct Intersection {
    pub total_added: usize,
    pub total_covered: usize,
    pub relevant_files: BTreeSet<String>,
    pub tested_files: BTreeSet<String>,
    pub uncovered_hunks: Vec<UncoveredHunk>,
}

/// Intersect each file's added lines with its LCOV record.
///
/// Source files missing from LCOV contribute all their added lines as
/// uncovered. Documents and data files count only when LCOV records them.
#[cfg(feature = "git")]
pub(super) fn intersect(
    added_lines: &BTreeMap<PathBuf, BTreeSet<usize>>,
    lcov_data: &LcovData,
) -> Intersection {
    let mut total_added = 0usize;
    let mut total_covered = 0usize;
    let mut uncovered_hunks: Vec<UncoveredHunk> = Vec::new();
    let mut relevant_files = BTreeSet::new();
    let mut tested_files: BTreeSet<String> = BTreeSet::new();

    for (file_path, lines) in added_lines {
        if lines.is_empty() {
            continue;
        }
        let file_path_str = crate::file_stat::evidence_path_key(&file_path.to_string_lossy());
        let record = lcov_data.get(&file_path_str);
        if record.is_none() && is_never_instrumented(&file_path_str) {
            continue;
        }
        total_added += lines.len();

        let (uncovered_in_file, observed) = partition_file(lines, record, &mut total_covered);
        if observed {
            tested_files.insert(file_path_str.clone());
        }

        flush_uncovered_hunks(&file_path_str, &uncovered_in_file, &mut uncovered_hunks);
        relevant_files.insert(file_path_str);
    }

    Intersection {
        total_added,
        total_covered,
        relevant_files,
        tested_files,
        uncovered_hunks,
    }
}

/// Documents, configuration, data and lockfiles have no executable lines.
///
/// Anything unrecognized may be source and still needs evidence.
#[cfg(feature = "git")]
fn is_never_instrumented(path: &str) -> bool {
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    let name = name.to_ascii_lowercase();
    let extension = name.rsplit_once('.').map_or("", |(_, extension)| extension);
    matches!(
        extension,
        // Documents.
        "md" | "markdown" | "txt" | "rst" | "adoc"
            // Configuration, data and lockfiles.
            | "json" | "jsonc" | "json5" | "toml" | "yaml" | "yml" | "xml" | "ini" | "csv" | "tsv" | "lock"
    ) || matches!(
        name.as_str(),
        "license" | "go.mod" | "go.sum" | ".gitignore" | ".gitattributes" | ".editorconfig"
    )
}

/// Split a file's added lines into covered vs. uncovered.
///
/// Increments `total_covered` for each line with a hit > 0; returns the
/// uncovered set in ascending order. A zero count is still an observation,
/// but a record for an unchanged line tells us nothing about the diff.
#[cfg(feature = "git")]
fn partition_file(
    added: &BTreeSet<usize>,
    file_lcov: Option<&BTreeMap<usize, usize>>,
    total_covered: &mut usize,
) -> (Vec<usize>, bool) {
    let Some(file_lcov) = file_lcov else {
        // Whole file is absent from LCOV → every added line is uncovered.
        return (added.iter().copied().collect(), false);
    };

    let mut uncovered = Vec::new();
    let mut observed = false;
    for &line in added {
        if let Some(&count) = file_lcov.get(&line) {
            observed = true;
            if count > 0 {
                *total_covered += 1;
                continue;
            }
        }
        uncovered.push(line);
    }
    (uncovered, observed)
}

/// Coalesce consecutive uncovered line numbers into hunks and append them.
#[cfg(feature = "git")]
pub(super) fn flush_uncovered_hunks(
    file: &str,
    uncovered: &[usize],
    hunks: &mut Vec<UncoveredHunk>,
) {
    if uncovered.is_empty() || file.is_empty() {
        return;
    }
    let mut sorted = uncovered.to_vec();
    sorted.sort_unstable();
    let Some((&first, rest)) = sorted.split_first() else {
        return;
    };
    let mut start = first;
    let mut end = first;
    for &line in rest {
        if end.checked_add(1) == Some(line) {
            end = line;
        } else {
            hunks.push(UncoveredHunk {
                file: file.to_string(),
                start_line: start,
                end_line: end,
            });
            start = line;
            end = line;
        }
    }
    hunks.push(UncoveredHunk {
        file: file.to_string(),
        start_line: start,
        end_line: end,
    });
}

#[cfg(all(test, feature = "git"))]
mod tests {
    use super::*;

    #[test]
    fn flush_uncovered_hunks_consecutive() {
        let mut hunks = Vec::new();
        flush_uncovered_hunks("test.rs", &[1, 2, 3, 5, 6, 10], &mut hunks);
        assert_eq!(hunks.len(), 3);
        assert_eq!(hunks[0].start_line, 1);
        assert_eq!(hunks[0].end_line, 3);
        assert_eq!(hunks[1].start_line, 5);
        assert_eq!(hunks[1].end_line, 6);
        assert_eq!(hunks[2].start_line, 10);
        assert_eq!(hunks[2].end_line, 10);
    }

    #[test]
    fn flush_uncovered_hunks_empty() {
        let mut hunks = Vec::new();
        flush_uncovered_hunks("test.rs", &[], &mut hunks);
        assert!(hunks.is_empty());
    }

    #[test]
    fn flush_uncovered_hunks_empty_file() {
        let mut hunks = Vec::new();
        flush_uncovered_hunks("", &[1, 2], &mut hunks);
        assert!(hunks.is_empty());
    }

    #[test]
    fn flush_uncovered_hunks_single_line() {
        let mut hunks = Vec::new();
        flush_uncovered_hunks("test.rs", &[42], &mut hunks);
        assert_eq!(hunks.len(), 1);
        assert_eq!(hunks[0].start_line, 42);
        assert_eq!(hunks[0].end_line, 42);
    }

    #[test]
    fn intersect_marks_missing_files_as_uncovered() {
        let mut added = BTreeMap::new();
        added.insert(PathBuf::from("src/lib.rs"), BTreeSet::from([1, 2, 3]));
        let lcov: LcovData = BTreeMap::new();

        let result = intersect(&added, &lcov);
        assert_eq!(result.total_added, 3);
        assert_eq!(result.total_covered, 0);
        assert!(result.tested_files.is_empty());
        assert_eq!(result.uncovered_hunks.len(), 1);
        assert_eq!(result.uncovered_hunks[0].file, "src/lib.rs");
        assert_eq!(result.uncovered_hunks[0].start_line, 1);
        assert_eq!(result.uncovered_hunks[0].end_line, 3);
    }

    #[test]
    fn intersect_splits_covered_and_uncovered() {
        let mut added = BTreeMap::new();
        added.insert(PathBuf::from("src/lib.rs"), BTreeSet::from([1, 2, 3, 4]));
        let mut file_cov: BTreeMap<usize, usize> = BTreeMap::new();
        file_cov.insert(1, 1);
        file_cov.insert(2, 0); // present but unhit → uncovered
        file_cov.insert(3, 5);
        // line 4 absent → uncovered, non-adjacent to line 2 → separate hunk
        let mut lcov: LcovData = BTreeMap::new();
        lcov.insert("src/lib.rs".to_string(), file_cov);

        let result = intersect(&added, &lcov);
        assert_eq!(result.total_added, 4);
        assert_eq!(result.total_covered, 2);
        assert_eq!(result.tested_files.len(), 1);
        assert_eq!(result.uncovered_hunks.len(), 2);
        assert_eq!(result.uncovered_hunks[0].start_line, 2);
        assert_eq!(result.uncovered_hunks[0].end_line, 2);
        assert_eq!(result.uncovered_hunks[1].start_line, 4);
        assert_eq!(result.uncovered_hunks[1].end_line, 4);
    }

    #[cfg(unix)]
    #[test]
    fn diff_coverage_keeps_both_git_paths_distinct() {
        let files = ["a/b.rs", r"a\b.rs"];
        let added = BTreeMap::from(files.map(|name| (PathBuf::from(name), BTreeSet::from([1]))));
        for path in files {
            let lcov = super::super::lcov::parse_lcov(
                std::path::Path::new("."),
                &format!("SF:{path}\nDA:1,1\n"),
            );
            let result = intersect(&added, &lcov);
            assert_eq!((result.total_added, result.total_covered), (2, 1));
            assert_eq!(result.tested_files, BTreeSet::from([path.to_owned()]));
            let missing: Vec<_> = result
                .uncovered_hunks
                .iter()
                .map(|h| h.file.as_str())
                .collect();
            assert_eq!(
                missing,
                files
                    .into_iter()
                    .filter(|name| *name != path)
                    .collect::<Vec<_>>()
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn diff_coverage_matches_native_separators_to_git_paths() {
        let added = BTreeMap::from([(PathBuf::from("a/b.rs"), BTreeSet::from([1]))]);
        let lcov =
            super::super::lcov::parse_lcov(std::path::Path::new("."), "SF:a\\b.rs\nDA:1,1\n");
        assert_eq!(intersect(&added, &lcov).total_covered, 1);
    }

    #[test]
    fn diff_coverage_only_reports_observed_added_lines_as_tested() {
        let file = "src/a.rs";
        let added = BTreeMap::from([(PathBuf::from(file), BTreeSet::from([3]))]);
        for (records, observed, hits) in [
            (BTreeMap::new(), false, 0),
            (BTreeMap::from([(2, 9)]), false, 0),
            (BTreeMap::from([(3, 0)]), true, 0),
            (BTreeMap::from([(3, 9)]), true, 1),
        ] {
            let lcov = BTreeMap::from([(file.to_owned(), records)]);
            let result = intersect(&added, &lcov);
            assert!(result.relevant_files.contains(file));
            assert_eq!(result.tested_files.contains(file), observed);
            assert_eq!((result.total_covered, result.total_added), (hits, 1));
            assert_eq!(result.uncovered_hunks.len(), 1 - hits);
        }
    }
}
