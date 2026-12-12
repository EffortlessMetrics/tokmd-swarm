//! Explain native path exclusions with the same rule syntax and pruning as scans.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use ignore::{
    Match,
    gitignore::{Gitignore, GitignoreBuilder},
    overrides::OverrideBuilder,
};

use super::{add_subtree_directories, expand_pattern};
use crate::path::ValidatedRoot;

/// Compare real ancestor directories, keeping the selected leaf's name even
/// when it is a symbolic link. A lexical .. can follow a directory link.
fn candidate(path: &Path) -> std::io::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    match (absolute.parent(), absolute.file_name()) {
        (Some(parent), Some(name)) => Ok(parent.canonicalize()?.join(name)),
        _ => absolute.canonicalize(),
    }
}

fn has_io_error(error: &ignore::Error) -> bool {
    match error {
        ignore::Error::Partial(errors) => errors.iter().any(has_io_error),
        ignore::Error::WithLineNumber { err, .. }
        | ignore::Error::WithPath { err, .. }
        | ignore::Error::WithDepth { err, .. } => has_io_error(err),
        _ => error.is_io(),
    }
}

/// Explain which explicit exclusions match a candidate in a scan from the cwd.
/// Match the same expanded overrides and ancestor directories as the tokei walk.
pub fn matching_exclude_flags(path: &Path, patterns: &[String]) -> Result<Vec<String>> {
    let mut reasons = Vec::new();
    if patterns.is_empty() {
        return Ok(reasons);
    }
    let root = ValidatedRoot::new(".")?;
    let absolute = candidate(path)?;
    let is_dir = absolute.is_dir();
    for pattern in patterns {
        let mut expanded = BTreeSet::new();
        expand_pattern(pattern, std::slice::from_ref(&root), &mut expanded);
        add_subtree_directories(&mut expanded);
        let mut builder = OverrideBuilder::new(".");
        for glob in expanded {
            // The scanner skips invalid individual overrides. An adjacent
            // valid override can still exclude the same path.
            let _ = builder.add(&format!("!{glob}"));
        }
        let matcher = builder.build()?;
        if absolute
            .ancestors()
            .take_while(|p| *p != root.canonical())
            .any(|candidate| {
                matcher
                    .matched(candidate, candidate != absolute || is_dir)
                    .is_ignore()
            })
        {
            reasons.push(pattern.clone());
        }
    }
    Ok(reasons)
}

/// Find the effective .tokeignore rule for a native path and its source file.
pub fn matching_tokeignore(
    path: &Path,
    include_parents: bool,
) -> Result<Option<(PathBuf, String)>> {
    let path = candidate(path)?;
    let cwd = Path::new(".").canonicalize()?;
    let levels: Vec<_> = path.ancestors().collect();
    let is_dir = path.is_dir();
    let mut active = Vec::new();
    for entry in levels.into_iter().rev() {
        // The walker enters its explicit root without applying ignore rules.
        // Ancestor rule files can still govern entries below that root.
        let above_root = cwd.starts_with(entry) && path.starts_with(&cwd);
        if !above_root
            && let Some(reason) = active_rule(&active, &cwd, entry, entry != path || is_dir)
        {
            return Ok(Some(reason));
        }
        // Read a child's rules only after its parent rules allowed the walk to
        // enter that directory. A file-level whitelist cannot undo pruning.
        if entry == path || (above_root && entry != cwd && !include_parents) {
            continue;
        }
        if let Some(rules) = read_tokeignore(entry)? {
            active.push(rules);
        }
    }
    Ok(None)
}

// The closest matching rule wins. A whitelist permits this entry only.
fn active_rule(
    active: &[(PathBuf, Gitignore)],
    cwd: &Path,
    entry: &Path,
    is_dir: bool,
) -> Option<(PathBuf, String)> {
    for (source, matcher) in active.iter().rev() {
        match matcher.matched(entry, is_dir) {
            Match::Ignore(rule) => {
                let source = source.strip_prefix(cwd).unwrap_or(source);
                return Some((source.to_owned(), rule.original().into()));
            }
            Match::Whitelist(_) => return None,
            Match::None => {}
        }
    }
    None
}

fn read_tokeignore(entry: &Path) -> Result<Option<(PathBuf, Gitignore)>> {
    let source = entry.join(".tokeignore");
    if !source.try_exists()? {
        return Ok(None);
    }
    let mut builder = GitignoreBuilder::new(entry);
    // Keep valid lines even when adjacent globs fail.
    if let Some(error) = builder.add(&source)
        && has_io_error(&error)
    {
        return Err(error.into());
    }
    Ok(Some((source, builder.build()?)))
}
