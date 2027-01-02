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

#[cfg(all(feature = "git", windows))]
fn same_unc_share(a: std::path::Prefix<'_>, b: std::path::Prefix<'_>) -> bool {
    use std::path::Prefix::{UNC, VerbatimUNC};
    matches!(
        (a, b),
        (UNC(host, share) | VerbatimUNC(host, share),
         UNC(other_host, other_share) | VerbatimUNC(other_host, other_share))
        if host.eq_ignore_ascii_case(other_host) && share.eq_ignore_ascii_case(other_share)
    )
}

// UNC shares may preserve case or distinguish it. Probe only a case variant
// of an actual checkout component under its known parent. Never walk the SF
// path below the checkout, or query a host/share supplied by the report.
#[cfg(all(feature = "git", any(test, windows)))]
fn strip_checkout_case_alias<'a>(
    path: &'a Path,
    canonical_root: &Path,
    mut same_directory: impl FnMut(&Path, &Path) -> bool,
) -> Option<&'a Path> {
    use std::path::{Component, PathBuf};

    let mut tail = path.components();
    let mut parent = PathBuf::new();
    let mut differences = Vec::new();
    for expected in canonical_root.components() {
        match (expected, tail.next()?) {
            #[cfg(windows)]
            (Component::Prefix(a), Component::Prefix(b)) if same_unc_share(a.kind(), b.kind()) => {}
            (Component::RootDir, Component::RootDir) => {}
            (Component::Normal(a), Component::Normal(b)) if a.eq_ignore_ascii_case(b) => {
                if a != b {
                    differences.push((parent.join(b), parent.join(a)));
                }
            }
            _ => return None,
        }
        parent.push(expected);
    }
    // Check the entire prefix before the first filesystem operation.
    if differences.is_empty()
        || !differences
            .iter()
            .all(|(candidate, known)| same_directory(candidate, known))
    {
        return None;
    }
    Some(tail.as_path())
}

#[cfg(all(feature = "git", windows))]
fn same_checkout_directory(candidate: &Path, known: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    candidate.symlink_metadata().is_ok_and(|meta| {
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
    }) && candidate.canonicalize().is_ok_and(|actual| actual == known)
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
        (Prefix::UNC(..), Prefix::UNC(..)) => same_unc_share(drive, root_drive),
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
            // Never walk arbitrary UNC paths or device prefixes.
            #[cfg(windows)]
            Component::Prefix(volume)
                if !matches!(
                    volume.kind(),
                    std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                ) =>
            {
                return strip_checkout_case_alias(path, canonical_root, same_checkout_directory);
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
fn strip_checkout<'a>(path: &'a Path, repo_root: &Path) -> Option<&'a Path> {
    if !path.is_absolute() {
        return None;
    }
    strip_repo_root(path, repo_root).or_else(|| {
        let root = repo_root.canonicalize().ok()?;
        strip_repo_root(path, &root).or_else(|| strip_checkout_alias(path, &root))
    })
}

// Resolve each ".." only when it leaves a real directory. The parent of a
// symlink's target has another name, and a missing directory might have been
// a symlink where the report was written.
#[cfg(feature = "git")]
fn resolve_parents(repo_root: &Path, path: &Path) -> Option<std::path::PathBuf> {
    use std::path::{Component, PathBuf};

    let mut resolved = if path.is_absolute() {
        // Never walk arbitrary UNC paths or device prefixes.
        #[cfg(windows)]
        if !matches!(
            path.components().next(),
            Some(Component::Prefix(volume)) if matches!(
                volume.kind(),
                std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
            )
        ) {
            return None;
        }
        PathBuf::new()
    } else if matches!(
        path.components().next(),
        Some(Component::Prefix(_) | Component::RootDir)
    ) {
        return None;
    } else {
        repo_root.canonicalize().ok()?
    };
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if !resolved.symlink_metadata().ok()?.is_dir() || !resolved.pop() {
                    return None;
                }
            }
            _ => resolved.push(part),
        }
    }
    Some(resolved)
}

#[cfg(feature = "git")]
pub(super) fn normalize_source_path(repo_root: &Path, raw: &str) -> String {
    // Match the repository name, even when an existing file is a symlink.
    // Relative records are rooted in the repository, never the process cwd.
    let path = Path::new(raw);
    let mut path = strip_checkout(path, repo_root).unwrap_or(path);
    let resolved;
    if path
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        resolved = resolve_parents(repo_root, path);
        path = resolved
            .as_deref()
            .and_then(|resolved| strip_checkout(resolved, repo_root))
            .unwrap_or(path);
    }
    // Components remove redundant separators and interior dots.
    let key: std::path::PathBuf = path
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
    use anyhow::Context;

    fn root() -> std::path::PathBuf {
        std::path::PathBuf::from("/__tokmd_lcov_test_nonexistent_root__")
    }

    const FAKE_PATH: &str = "__tokmd_lcov_test_nonexistent_src__/lib.rs";

    #[test]
    fn parses_single_record() -> anyhow::Result<()> {
        let content = format!("SF:{FAKE_PATH}\nDA:1,1\nDA:2,0\nend_of_record\n");
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).context("file present")?;
        assert_eq!(file.get(&1), Some(&1));
        assert_eq!(file.get(&2), Some(&0));
        Ok(())
    }

    #[test]
    fn flushes_unterminated_final_record() {
        let content = format!("SF:{FAKE_PATH}\nDA:2,1\n");
        let data = parse_lcov(&root(), &content);
        assert_eq!(data.get(FAKE_PATH).and_then(|m| m.get(&2)), Some(&1));
    }

    #[test]
    fn merges_duplicate_records_for_same_file() -> anyhow::Result<()> {
        let content = format!(
            "SF:{FAKE_PATH}\nDA:1,1\nend_of_record\nSF:{FAKE_PATH}\nDA:2,3\nend_of_record\n"
        );
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).context("file present")?;
        assert_eq!(file.get(&1), Some(&1));
        assert_eq!(file.get(&2), Some(&3));
        Ok(())
    }

    #[test]
    fn skips_malformed_da_lines() -> anyhow::Result<()> {
        let content = format!("SF:{FAKE_PATH}\nDA:abc\nDA:1,xyz\nDA:3,7\nend_of_record\n");
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).context("file present")?;
        assert_eq!(file.len(), 1);
        assert_eq!(file.get(&3), Some(&7));
        Ok(())
    }

    #[test]
    fn ignores_da_before_sf() -> anyhow::Result<()> {
        let content = format!("DA:1,1\nSF:{FAKE_PATH}\nDA:2,1\nend_of_record\n");
        let data = parse_lcov(&root(), &content);
        let file = data.get(FAKE_PATH).context("file present")?;
        assert_eq!(file.len(), 1);
        assert_eq!(file.get(&2), Some(&1));
        Ok(())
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

    #[test]
    fn diff_coverage_checkout_case_requires_identity_and_preserves_git_suffix() {
        let root = Path::new("/Work/Repo");
        let path = Path::new("/work/repo/ALIAS/Missing.rs");
        let mut probes = Vec::new();
        let suffix = strip_checkout_case_alias(path, root, |candidate, known| {
            probes.push((candidate.to_owned(), known.to_owned()));
            true
        });
        assert_eq!(suffix, Some(Path::new("ALIAS/Missing.rs")));
        assert_eq!(
            probes,
            [
                (Path::new("/work").to_owned(), Path::new("/Work").to_owned()),
                (
                    Path::new("/Work/repo").to_owned(),
                    Path::new("/Work/Repo").to_owned()
                ),
            ]
        );
        assert!(strip_checkout_case_alias(path, root, |_, _| false).is_none());
        assert!(strip_checkout_case_alias(path, root, |_, known| known != root).is_none());
        for other in ["/work/Other/a", "/work/../a", "/work", "/Work/Repo/a"] {
            let mut count = 0;
            let result = strip_checkout_case_alias(Path::new(other), root, |_, _| {
                count += 1;
                true
            });
            assert!(result.is_none());
            assert_eq!(count, 0);
        }
    }

    #[cfg(windows)]
    #[test]
    fn diff_coverage_unc_cases_use_only_the_known_share() {
        let root = Path::new(r"\\?\UNC\Host\Share\Repo");
        for source in [
            r"\\host\share\repo\src\A.rs",
            r"\\?\UNC\HOST\SHARE\repo\src\A.rs",
        ] {
            let suffix = strip_checkout_case_alias(Path::new(source), root, |candidate, known| {
                assert_eq!(candidate, Path::new(r"\\?\UNC\Host\Share\repo"));
                assert_eq!(known, root);
                true
            });
            assert_eq!(suffix, Some(Path::new(r"src\A.rs")));
        }
        for source in [
            r"\\other\share\repo\a",
            r"\\host\other\repo\a",
            r"\\.\Device\repo\a",
            r"C:\repo\a",
        ] {
            let mut count = 0;
            let rejected = strip_checkout_case_alias(Path::new(source), root, |_, _| {
                count += 1;
                true
            });
            assert!(rejected.is_none());
            assert_eq!(count, 0);
        }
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
