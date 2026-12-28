//! Check both stages at which Tokei can omit selected input.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use anyhow::Result;
use ignore::{
    WalkBuilder, WalkState,
    overrides::{Override, OverrideBuilder},
};
use tokei::{Config, Languages};

use crate::{ignore_patterns, walk::PathSelector};

// Tokei 14 logs and discards walker errors before a language can be marked
// inaccurate. Validate the same selection first, then leave counting to Tokei.
// Analysis can keep the smallest N selected paths during this traversal,
// including assets without a language report. A plain inventory retains none.
// The two passes are not an atomic snapshot of a changing filesystem.
pub(super) fn ensure_complete_walk(
    paths: &[&Path],
    excluded: &[&str],
    config: &Config,
    max_files: Option<usize>,
) -> Result<Vec<PathBuf>> {
    let (overrides, subtrees) = walk_exclusions(excluded)?;
    // Walkers always enter explicit roots. Only a proven full-subtree CLI
    // override can omit that validation; a bare directory exclusion cannot.
    let mut paths = paths.iter().filter(|path| {
        subtrees.is_empty() || !path.is_dir() || !subtrees.matched(path, true).is_ignore()
    });
    let Some(first) = paths.next() else {
        return Ok(Vec::new());
    };
    let mut walker = WalkBuilder::new(first);
    for path in paths {
        walker.add(path);
    }
    if !excluded.is_empty() {
        walker.overrides(overrides.build()?);
    }
    apply_ignore_settings(&mut walker, config);
    check_access(&walker, max_files)
}

// Only full-subtree patterns may skip the validation of an explicit root.
fn walk_exclusions(excluded: &[&str]) -> Result<(OverrideBuilder, Override)> {
    let mut overrides = OverrideBuilder::new(".");
    let mut subtrees = OverrideBuilder::new(".");
    for pattern in excluded {
        // Match Tokei's existing handling: invalid individual patterns are
        // skipped, while valid patterns still constrain the walk.
        if overrides.add(&format!("!{pattern}")).is_err() {
            continue;
        }
        if let Some(directory) = ignore_patterns::subtree_directory_pattern(pattern)
            && subtrees.add(&format!("!{directory}")).is_err()
        {
            continue;
        }
    }
    Ok((overrides, subtrees.build()?))
}

fn apply_ignore_settings(walker: &mut WalkBuilder, config: &Config) {
    let ignore = !config.no_ignore.unwrap_or(false);
    let ignore_dot = ignore && !config.no_ignore_dot.unwrap_or(false);
    let ignore_vcs = ignore && !config.no_ignore_vcs.unwrap_or(false);
    if ignore_dot {
        walker.add_custom_ignore_filename(".tokeignore");
    }
    walker
        .git_exclude(ignore_vcs)
        .git_global(ignore_vcs)
        .git_ignore(ignore_vcs)
        .hidden(!config.hidden.unwrap_or(false))
        .ignore(ignore_dot)
        .parents(ignore && !config.no_ignore_parent.unwrap_or(false));
}

fn check_access(walker: &WalkBuilder, max_files: Option<usize>) -> Result<Vec<PathBuf>> {
    let selected = (max_files != Some(0)).then(|| Mutex::new(PathSelector::new(max_files)));
    // Keep Tokei's walker adapter as well as its selection settings. Parent
    // ignore-file parse errors have no entry depth; preserve their existing
    // best-effort handling rather than calling them directory read failures.
    let failure = OnceLock::new();
    walker.build_parallel().run(|| {
        Box::new(|entry| match entry {
            Err(error) if error.depth().is_some() && error.is_io() => {
                failure.get_or_init(|| error);
                WalkState::Quit
            }
            Ok(entry) => {
                if let Some(selected) = &selected
                    && entry.file_type().is_some_and(|kind| kind.is_file())
                {
                    selected
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(entry.into_path());
                }
                WalkState::Continue
            }
            _ => WalkState::Continue,
        })
    });
    if let Some(error) = failure.into_inner() {
        let message = format!(
            "Failed to access path during scan: {error}. Incomplete scan: resolve directory access permissions or explicitly exclude the entire directory, then retry"
        );
        return Err(match error.into_io_error() {
            Some(source) => anyhow::Error::new(source).context(message),
            None => anyhow::anyhow!(message),
        });
    }
    Ok(selected.map_or_else(Vec::new, |files| {
        files
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner)
            .finish()
    }))
}

/// Validate caller-facing names before a model can merge lossy labels. Choose the
/// same error independent of Tokei's parallel report order.
pub(super) fn ensure_source_encoding(languages: &Languages) -> Result<()> {
    let unsupported = languages
        .values()
        .flat_map(|lang| lang.reports.iter().chain(lang.children.values().flatten()))
        .map(|report| report.name.as_path())
        .filter(|path| path.to_str().is_none())
        .min();
    if let Some(path) = unsupported {
        crate::validate_source_path(path)?;
    }
    Ok(())
}

// Tokei retains successful reports but marks a language inaccurate when one of
// its selected files cannot be read. Downstream receipts must not label those
// incomplete counts as complete, including when no successful reports remain.
pub(super) fn ensure_complete_scan(languages: &Languages) -> Result<()> {
    let mut incomplete: Vec<_> = languages
        .iter()
        .filter(|(_, language)| language.inaccurate)
        .map(|(name, _)| name.to_string())
        .collect();
    incomplete.sort_unstable();
    anyhow::ensure!(
        incomplete.is_empty(),
        "Incomplete scan: failed to read selected files for: {}. Resolve source file read or decoding errors and retry",
        incomplete.join(", ")
    );
    Ok(())
}
