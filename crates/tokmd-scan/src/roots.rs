//! Validated scan root handling and caller-facing report path rebasing.

use anyhow::Result;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokei::Languages;

use crate::path::ValidatedRoot;

pub(crate) fn validated_scan_roots(paths: &[PathBuf]) -> Result<Vec<ValidatedRoot>> {
    anyhow::ensure!(!paths.is_empty(), "At least one scan root is required");
    paths
        .iter()
        .map(ValidatedRoot::new)
        .collect::<std::result::Result<_, _>>()
        .map_err(Into::into)
}

/// Walk duplicate aliases once. Keep the original root list intact for
/// exclusions and for rebasing to the last of equally specific caller paths.
pub(super) fn canonical_scan_paths(roots: &[ValidatedRoot]) -> Vec<&Path> {
    let mut paths: Vec<_> = roots.iter().map(ValidatedRoot::canonical).collect();
    paths.sort_unstable();
    paths.dedup();
    paths
}

/// A saved inventory can be replayed from the worktree root. Keep the
/// worktree prefix on nested files so sub/a.rs cannot match the history
/// of a.rs on replay. Only the explicitly selected scopes are walked.
pub(super) fn analysis_root(scopes: &[PathBuf]) -> Result<PathBuf> {
    let Some((first, rest)) = scopes.split_first() else {
        anyhow::bail!("At least one scan root is required");
    };
    let mut prefix = if first.is_dir() {
        first.as_path()
    } else {
        first.parent().unwrap_or(first)
    };
    for path in rest {
        while !path.starts_with(prefix) {
            let Some(parent) = prefix.parent() else {
                anyhow::bail!("Cannot analyze inputs on different volumes as one inventory");
            };
            prefix = parent;
        }
    }
    // Relative labels must not expose the bytes of an implicit ancestor
    // reached through a valid Unicode alias.
    let representable = |base: &Path| {
        scopes.iter().all(|path| {
            path.strip_prefix(base)
                .is_ok_and(|rel| rel.to_str().is_some())
        })
    };
    if let Some(worktree) = prefix.ancestors().find(|dir| dir.join(".git").exists())
        && representable(worktree)
    {
        return Ok(worktree.to_path_buf());
    }
    let cwd = std::env::current_dir()?.canonicalize()?;
    if representable(&cwd) {
        return Ok(cwd);
    }
    Ok(prefix.to_path_buf())
}

/// An explicit descendant can select files hidden or ignored from its parent.
/// Keep both walks, then reconcile their reports before any display conversion.
pub(super) fn coalesce_overlapping_reports(
    languages: &mut Languages,
    paths: &[&Path],
) -> Result<()> {
    // Canonical paths are sorted by component, so any ancestor precedes
    // its first descendant. Single and disjoint roots need no report work.
    if !paths.array_windows().any(|[a, b]| b.starts_with(a)) {
        return Ok(());
    }
    // Compare native names and complete statistics, including embedded code.
    // Borrow the reports so the index never copies file names or contents.
    let mut seen = HashMap::new();
    let mut affected = Vec::new();
    for (&kind, language) in languages.iter() {
        let mut keep = Vec::with_capacity(language.reports.len());
        for report in &language.reports {
            let observed = (kind, &report.stats);
            let prior = seen.insert(report.name.as_os_str(), observed);
            anyhow::ensure!(
                prior.is_none_or(|previous| previous == observed),
                "Incomplete scan: a file returned different reports under overlapping roots. Retry with stable inputs"
            );
            keep.push(prior.is_none());
        }
        if keep.contains(&false) {
            affected.push((kind, keep));
        }
    }
    drop(seen);

    // Tokei indexes embedded languages in add_report and aggregates in total.
    // Rebuild only the affected languages, preserving report order and flags.
    for (kind, keep) in affected {
        if let Some(language) = languages.get_mut(&kind) {
            let reports = std::mem::take(&mut language.reports);
            language.children.clear();
            for (report, retain) in reports.into_iter().zip(keep) {
                if retain {
                    language.add_report(report);
                }
            }
            language.total();
        }
    }
    Ok(())
}

pub(crate) fn rebase_report_paths(languages: &mut Languages, roots: &[ValidatedRoot]) {
    // Canonical inputs already have caller-facing report paths. Compare raw
    // spelling: Path equality would also treat an input ending in `/.` as equal.
    if roots
        .iter()
        .all(|root| root.input().as_os_str() == root.canonical().as_os_str())
    {
        return;
    }

    for language in languages.values_mut() {
        for report in &mut language.reports {
            report.name = rebase_report_path(&report.name, roots);
        }
        for reports in language.children.values_mut() {
            for report in reports {
                report.name = rebase_report_path(&report.name, roots);
            }
        }
    }
}

fn rebase_report_path(path: &Path, roots: &[ValidatedRoot]) -> PathBuf {
    roots
        .iter()
        .filter_map(|root| {
            path.strip_prefix(root.canonical())
                .ok()
                .map(|relative| (root, relative))
        })
        .max_by_key(|(root, _)| root.canonical().components().count())
        .map_or_else(
            || path.to_path_buf(),
            |(root, relative)| {
                if relative.as_os_str().is_empty() {
                    root.input().to_path_buf()
                } else {
                    root.input().join(relative)
                }
            },
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tokei::{LanguageType, Report};

    #[test]
    fn overlapping_roots_reject_inconsistent_reports() {
        let src = Path::new("repo/src");
        let paths = [Path::new("repo"), src];
        let file = src.join("source");
        for (kind, code) in [(LanguageType::Rust, 2), (LanguageType::Python, 1)] {
            let mut languages = Languages::new();
            for (kind, code) in [(LanguageType::Rust, 1), (kind, code)] {
                let mut report = Report::new(file.clone());
                report.stats.code = code;
                languages.entry(kind).or_default().add_report(report);
            }
            let error = coalesce_overlapping_reports(&mut languages, &paths)
                .expect_err("conflicting observations must not become a complete inventory");
            assert!(error.to_string().contains("Incomplete scan"));
        }
    }

    #[test]
    fn canonical_rebase_retains_parent_and_embedded_path_storage() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("index.html"),
            "<html><script>const answer = 42;</script></html>\n",
        )?;
        let canonical = fs::canonicalize(dir.path())?;
        let roots = validated_scan_roots(std::slice::from_ref(&canonical))?;
        let mut languages = Languages::new();
        languages.get_statistics(
            std::slice::from_ref(&canonical),
            &[],
            &tokei::Config::default(),
        );
        let before: Vec<_> = languages
            .values()
            .flat_map(|language| {
                language
                    .reports
                    .iter()
                    .chain(language.children.values().flatten())
            })
            .map(|report| report.name.as_os_str().as_encoded_bytes().as_ptr())
            .collect();
        assert!(before.len() >= 2, "fixture must include an embedded report");

        rebase_report_paths(&mut languages, &roots);

        for (report, original_storage) in languages
            .values()
            .flat_map(|language| {
                language
                    .reports
                    .iter()
                    .chain(language.children.values().flatten())
            })
            .zip(before)
        {
            assert_eq!(
                report.name.as_os_str(),
                canonical.join("index.html").as_os_str()
            );
            assert_eq!(
                report.name.as_os_str().as_encoded_bytes().as_ptr(),
                original_storage,
                "canonical reports should retain their existing path allocation"
            );
        }
        Ok(())
    }

    #[test]
    fn rebase_preserves_dot_spelling() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("lib.rs"), "pub fn lib() {}\n")?;
        let canonical = fs::canonicalize(dir.path())?;
        // Windows canonical paths use a verbatim prefix, whose joins normalize
        // dot segments. Keep the caller's ordinary path spelling there.
        #[cfg(windows)]
        let input = dir.path().join(".");
        #[cfg(not(windows))]
        let input = canonical.join(".");
        #[cfg(not(windows))]
        assert_eq!(input, canonical);
        assert_ne!(input.as_os_str(), canonical.as_os_str());
        let roots = validated_scan_roots(std::slice::from_ref(&input))?;
        let mut languages = Languages::new();
        languages.get_statistics(&[canonical], &[], &tokei::Config::default());

        rebase_report_paths(&mut languages, &roots);

        let report = languages
            .get(&tokei::LanguageType::Rust)
            .and_then(|language| language.reports.first())
            .ok_or_else(|| anyhow::anyhow!("fixture must provide a Rust report"))?;
        assert_eq!(report.name.as_os_str(), input.join("lib.rs").as_os_str());
        Ok(())
    }

    #[test]
    fn rebase_mixed_roots_preserves_last_equal_depth_alias() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("nested"))?;
        fs::write(dir.path().join("lib.rs"), "pub fn lib() {}\n")?;
        let canonical = fs::canonicalize(dir.path())?;
        let alias = dir.path().join("nested").join("..");
        let roots = validated_scan_roots(&[canonical.clone(), alias.clone()])?;
        let mut languages = Languages::new();
        languages.get_statistics(&[canonical], &[], &tokei::Config::default());

        rebase_report_paths(&mut languages, &roots);

        let report = languages
            .get(&tokei::LanguageType::Rust)
            .and_then(|language| language.reports.first())
            .ok_or_else(|| anyhow::anyhow!("fixture must provide a Rust report"))?;
        assert_eq!(report.name.as_os_str(), alias.join("lib.rs").as_os_str());
        Ok(())
    }

    #[test]
    fn validated_scan_roots_resolve_parent_segments_before_walking() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("repo");
        let src = root.join("src");
        fs::create_dir_all(&src)?;
        fs::write(src.join("lib.rs"), "pub fn lib() {}\n")?;

        let aliased_root = src.join("..");
        let roots = validated_scan_roots(&[aliased_root])?;

        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].canonical(), fs::canonicalize(&root)?);
        Ok(())
    }
}
