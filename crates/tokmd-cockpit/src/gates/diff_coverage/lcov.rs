//! LCOV report parsing.
//!
//! Parses the `lcov.info` line-coverage format into a per-file lookup of
//! `line number → hit count`. Records are normalised to repo-relative paths
//! and merged when the same `SF:` reappears (a quirk some tools emit).

use std::collections::BTreeMap;
use std::path::Path;

/// `file path → { line number → hit count }`.
#[cfg(feature = "git")]
pub(super) type LcovData = BTreeMap<String, BTreeMap<usize, usize>>;

/// Parse the textual contents of an `lcov.info` file.
///
/// `repo_root` is used to make absolute `SF:` paths repo-relative.
#[cfg(feature = "git")]
pub(super) fn parse_lcov(repo_root: &Path, content: &str) -> LcovData {
    let mut lcov_data: LcovData = BTreeMap::new();
    let mut lines = content.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(sf) = line.strip_prefix("SF:").filter(|path| !path.is_empty()) else {
            continue;
        };
        let file = normalize_source_path(repo_root, sf);
        let hits = lcov_data.entry(file).or_default();
        // The next SF also starts a record if a producer omitted the terminator.
        while let Some(record) = lines.next_if(|line| !line.starts_with("SF:")) {
            if record == "end_of_record" {
                break;
            }
            if let Some((line_no, count)) = record.strip_prefix("DA:").and_then(parse_da_record) {
                let total = hits.entry(line_no).or_default();
                *total = total.saturating_add(count);
            }
        }
    }
    lcov_data
}

#[cfg(feature = "git")]
fn normalize_source_path(repo_root: &Path, raw: &str) -> String {
    // Match the repository name, even when an existing file is a symlink.
    // Relative records are rooted in the repository, never the process cwd.
    let path = Path::new(raw);
    let relative = if path.is_absolute() {
        path.strip_prefix(repo_root).ok().or_else(|| {
            let root = repo_root.canonicalize().ok()?;
            path.strip_prefix(root).ok()
        })
    } else {
        Some(path)
    };
    // Components remove redundant separators and interior dots. Keep ".."
    // because resolving a parent through a symlink can change the Git name.
    let key: std::path::PathBuf = relative
        .unwrap_or(path)
        .components()
        .filter(|c| *c != std::path::Component::CurDir)
        .collect();
    crate::file_stat::evidence_path_key(&key.to_string_lossy())
}

#[cfg(feature = "git")]
fn parse_da_record(da: &str) -> Option<(usize, usize)> {
    // LCOV permits an optional third field containing a line checksum.
    let mut fields = da.split(',');
    let line = fields.next()?.parse().ok()?;
    let hits = fields.next()?.parse().ok()?;
    if line == 0 || fields.next().is_some_and(str::is_empty) || fields.next().is_some() {
        return None;
    }
    Some((line, hits))
}

#[cfg(all(test, feature = "git"))]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        std::path::PathBuf::from("/__tokmd_lcov_test_nonexistent_root__")
    }

    const FAKE_PATH: &str = "__tokmd_lcov_test_nonexistent_src__/lib.rs";

    #[test]
    fn parses_single_record() {
        let content = format!("SF:{FAKE_PATH}\nDA:1,1\nDA:2,0\nend_of_record\n");
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).expect("file present");
        assert_eq!(file.get(&1), Some(&1));
        assert_eq!(file.get(&2), Some(&0));
    }

    #[test]
    fn flushes_unterminated_final_record() {
        let content = format!("SF:{FAKE_PATH}\nDA:2,1\n");
        let data = parse_lcov(&root(), &content);
        assert_eq!(data.get(FAKE_PATH).and_then(|m| m.get(&2)), Some(&1));
    }

    #[test]
    fn merges_duplicate_records_for_same_file() {
        let content = format!(
            "SF:{FAKE_PATH}\nDA:1,1\nend_of_record\nSF:{FAKE_PATH}\nDA:2,3\nend_of_record\n"
        );
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).expect("file present");
        assert_eq!(file.get(&1), Some(&1));
        assert_eq!(file.get(&2), Some(&3));
    }

    #[test]
    fn skips_malformed_da_lines() {
        let content = format!("SF:{FAKE_PATH}\nDA:abc\nDA:1,xyz\nDA:3,7\nend_of_record\n");
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).expect("file present");
        assert_eq!(file.len(), 1);
        assert_eq!(file.get(&3), Some(&7));
    }

    #[test]
    fn ignores_da_before_sf() {
        let content = format!("DA:1,1\nSF:{FAKE_PATH}\nDA:2,1\nend_of_record\n");
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).expect("file present");
        assert_eq!(file.len(), 1);
        assert_eq!(file.get(&2), Some(&1));
    }

    #[test]
    fn diff_coverage_keeps_hits_across_repeated_lines_and_optional_checksums() {
        for body in [
            "DA:1,7\nDA:1,0",
            "DA:1,0\nDA:1,7",
            "DA:1,7\nend_of_record\nSF:src/a.rs\nDA:1,0",
            "DA:1,7\nSF:src/a.rs\nDA:1,0",
            "DA:1,7,OYDZpuc1Bv+guUUC4pUYQw",
        ] {
            let data = parse_lcov(&root(), &format!("SF:src/a.rs\n{body}\n"));
            assert_eq!(
                data.get("src/a.rs").and_then(|m| m.get(&1)),
                Some(&7),
                "{body}"
            );
        }
    }

    #[test]
    fn diff_coverage_rejects_malformed_records_and_bounds_hit_sums() {
        let data = parse_lcov(
            &root(),
            &format!(
                "SF:./src/a.rs\nDA:1,{}\nDA:1,1\nDA:0,4\nDA:2,1,\nDA:3,4,c,d\nDA:4,fail\nDA:5,-1\nend_of_record\n",
                usize::MAX
            ),
        );
        assert_eq!(
            data.get("src/a.rs"),
            Some(&BTreeMap::from([(1, usize::MAX)]))
        );
    }

    #[cfg(unix)]
    #[test]
    fn diff_coverage_does_not_follow_a_symlink_into_another_git_name() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        std::fs::write(temp.path().join("real.rs"), "fn real() {}\n")?;
        let alias = temp.path().join("alias.rs");
        std::os::unix::fs::symlink("real.rs", &alias)?;
        let data = parse_lcov(temp.path(), &format!("SF:{}\nDA:1,1\n", alias.display()));
        assert!(data.contains_key("alias.rs"));
        assert!(!data.contains_key("real.rs"));
        Ok(())
    }

    #[test]
    fn diff_coverage_handles_dot_components_without_collapsing_parents() {
        let data = parse_lcov(
            &root(),
            "SF:././src/./a.rs\nDA:1,1\nSF:src//a.rs\nDA:1,2\nSF:elsewhere/../src/a.rs\nDA:1,4\n",
        );
        assert_eq!(data.get("src/a.rs").and_then(|hits| hits.get(&1)), Some(&3));
        assert_eq!(data.len(), 2);
    }
}
