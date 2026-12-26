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

#[cfg(all(feature = "git", not(windows)))]
fn strip_repo_root<'a>(path: &'a Path, root: &Path) -> Option<&'a Path> {
    path.strip_prefix(root).ok()
}

// canonicalize() returns a verbatim Windows path. Compare equivalent drive
// and UNC prefixes without resolving the source itself through a symlink.
#[cfg(all(feature = "git", windows))]
fn strip_repo_root<'a>(path: &'a Path, root: &Path) -> Option<&'a Path> {
    use std::path::{Component, Prefix};

    fn split(path: &Path) -> Option<(Prefix<'_>, &Path)> {
        if !path.is_absolute() {
            return None;
        }
        let mut components = path.components();
        let Component::Prefix(part) = components.next()? else {
            return None;
        };
        let volume = match part.kind() {
            Prefix::VerbatimDisk(drive) => Prefix::Disk(drive),
            Prefix::VerbatimUNC(server, share) => Prefix::UNC(server, share),
            other => other,
        };
        // A UNC share can have an implicit root and no remaining tail.
        let tail = components.as_path();
        Some((
            volume,
            if tail.as_os_str().is_empty() {
                Path::new(r"\")
            } else {
                tail
            },
        ))
    }

    let (drive, path) = split(path)?;
    let (root_drive, root) = split(root)?;
    let same_volume = match (drive, root_drive) {
        (Prefix::UNC(host, share), Prefix::UNC(other_host, other_share)) => {
            host.eq_ignore_ascii_case(other_host) && share.eq_ignore_ascii_case(other_share)
        }
        (Prefix::Disk(a), Prefix::Disk(b)) => a.eq_ignore_ascii_case(&b),
        _ => drive == root_drive,
    };
    if !same_volume {
        return None;
    }
    path.strip_prefix(root).ok()
}

// An absolute SF path can reach the checkout through an alias that Git
// resolves when reporting its root. Stop at the first matching directory.
// Following a symlink below it, even one pointing back to the checkout,
// would transfer evidence to a different Git name.
#[cfg(feature = "git")]
fn strip_checkout_alias<'a>(path: &'a Path, canonical_root: &Path) -> Option<&'a Path> {
    use std::path::{Component, PathBuf};

    let mut prefix = PathBuf::new();
    for part in path.parent()?.components() {
        match part {
            Component::ParentDir => return None,
            // Do not probe an unrelated network share or device. Matching
            // UNC paths are already handled by the lexical prefix checks.
            #[cfg(windows)]
            Component::Prefix(volume)
                if !matches!(
                    volume.kind(),
                    std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                ) =>
            {
                return None;
            }
            _ => prefix.push(part),
        }
        if matches!(part, Component::Normal(_)) && prefix.canonicalize().ok()? == canonical_root {
            return path.strip_prefix(&prefix).ok();
        }
    }
    None
}

#[cfg(feature = "git")]
fn normalize_source_path(repo_root: &Path, raw: &str) -> String {
    // Match the repository name, even when an existing file is a symlink.
    // Relative records are rooted in the repository, never the process cwd.
    let path = Path::new(raw);
    let relative = if path.is_absolute() {
        strip_repo_root(path, repo_root).or_else(|| {
            let root = repo_root.canonicalize().ok()?;
            strip_repo_root(path, &root).or_else(|| strip_checkout_alias(path, &root))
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

    #[cfg(windows)]
    #[test]
    fn diff_coverage_matches_absolute_windows_roots_across_prefixes() -> anyhow::Result<()> {
        for (root, source) in [
            (r"\\?\C:\repo", r"C:\repo\src\a.rs"),
            (r"C:\repo", r"\\?\C:\repo\src\a.rs"),
            (r"C:\repo", r"c:\repo\src\a.rs"),
            (r"c:\repo", r"\\?\C:\repo\src\a.rs"),
            (r"\\?\UNC\host\share\repo", r"\\host\share\repo\src\a.rs"),
            (r"\\host\share", r"\\?\UNC\host\share\src\a.rs"),
        ] {
            assert_eq!(normalize_source_path(Path::new(root), source), "src/a.rs");
        }
        for (root, source) in [
            (r"\\?\C:\repo", r"D:\repo\src\a.rs"),
            (r"\\host\share", r"\\?\UNC\host\other\src\a.rs"),
            (r"C:repo", r"C:\repo\src\a.rs"),
            (r"C:\repo", r"C:repo\src\a.rs"),
            (r"C:\repo", r"\repo\src\a.rs"),
            (r"C:\repo", r"\\?\C:\repo2\src\a.rs"),
        ] {
            assert!(strip_repo_root(Path::new(source), Path::new(root)).is_none());
        }
        let source = std::env::current_dir()?.join("src").join("a.rs");
        assert_eq!(
            normalize_source_path(Path::new("."), &source.to_string_lossy()),
            "src/a.rs"
        );
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn diff_coverage_matches_checkout_aliases_without_resolving_git_names() -> anyhow::Result<()> {
        use std::os::unix::fs::symlink;

        let temp = tempfile::tempdir()?;
        let dir = temp.path().canonicalize()?;
        let root = dir.join("checkout");
        let alias = dir.join("alias");
        std::fs::create_dir_all(root.join("src"))?;
        std::fs::write(root.join("src/a.rs"), "fn a() {}\n")?;
        symlink(&root, &alias)?;
        symlink(&dir, dir.join("workspace"))?;
        symlink("src/a.rs", root.join("leaf.rs"))?;
        symlink("src", root.join("other"))?;
        symlink(".", root.join("back"))?;

        let relative = |path: &Path| normalize_source_path(&root, &path.to_string_lossy());
        for checkout in [&alias, &dir.join("workspace/checkout")] {
            for suffix in [
                "src/a.rs",
                "src/missing.rs",
                "leaf.rs",
                "other/a.rs",
                "back/src/a.rs",
                "other/../src/a.rs",
            ] {
                assert_eq!(relative(&checkout.join(suffix)), suffix);
            }
        }
        let unrelated = dir.join("unrelated");
        symlink(root.join("src"), &unrelated)?;
        assert_ne!(relative(&unrelated.join("a.rs")), "src/a.rs");
        Ok(())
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
