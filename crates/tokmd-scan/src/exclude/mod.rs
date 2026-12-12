//! Deterministic exclude-pattern normalization and dedupe helpers.

#![forbid(unsafe_code)]

use std::path::{Component, Path, PathBuf};

use crate::normalize_rel_path;

/// Normalize a portable exclusion spelling, where both slash styles are separators.
/// For paths obtained from the host filesystem, use [`output_exclusion`] to quote
/// literal backslashes and glob metacharacters in filenames.
///
/// Rules:
/// - if `path` is absolute and under `root`, strip the `root` prefix
/// - convert backslashes to `/`
/// - strip one leading `./`
///
/// # Examples
///
/// ```
/// use std::path::Path;
/// use tokmd_scan::normalize_exclude_pattern;
///
/// let root = Path::new("/project");
/// let relative = Path::new("./out/bundle.js");
/// assert_eq!(normalize_exclude_pattern(root, relative), "out/bundle.js");
/// ```
#[must_use]
pub fn normalize_exclude_pattern(root: &Path, path: &Path) -> String {
    let rel = if path.is_absolute() {
        path.strip_prefix(root).unwrap_or(path)
    } else {
        path
    };
    normalize_rel_path(&rel.to_string_lossy())
}

fn output_label(path: &Path) -> anyhow::Result<String> {
    let native = path.to_str().ok_or_else(|| {
        DestinationError(format!(
            "Output path is not valid UTF-8: {}",
            path.display()
        ))
    })?;
    Ok(if cfg!(windows) {
        native.replace('\\', "/")
    } else {
        native.to_owned()
    })
}

/// Identifies an output failure without interpreting words in the destination path.
#[derive(Debug)]
pub struct DestinationError(pub String);

impl std::fmt::Display for DestinationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for DestinationError {}

/// Resolve an output against the working directory, following existing aliases.
/// New files and directories keep their missing suffix. A `..` in that suffix
/// has no physical parent to resolve against, so reject it before writing.
pub fn destination_path(path: &Path) -> anyhow::Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    for ancestor in absolute.ancestors() {
        match ancestor.canonicalize() {
            Ok(resolved) if ancestor == absolute => return Ok(resolved),
            Ok(parent) => {
                let missing = absolute.strip_prefix(ancestor)?;
                anyhow::ensure!(
                    !missing
                        .components()
                        .any(|part| part == Component::ParentDir),
                    DestinationError(format!(
                        "Cannot resolve .. through a missing directory in {}. Use a direct output path",
                        path.display()
                    ))
                );
                return Ok(parent.join(missing));
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                anyhow::ensure!(
                    !ancestor.is_symlink(),
                    DestinationError(format!(
                        "Cannot write {} because {} is a symbolic link with a missing target. Choose a separate file",
                        path.display(),
                        ancestor.display()
                    ))
                );
            }
            Err(err) => {
                return Err(anyhow::Error::new(err).context(DestinationError(format!(
                    "Failed to resolve output path: {}",
                    path.display()
                ))));
            }
        }
    }
    Ok(absolute)
}

/// Render the scanner's physical destination as a receipt label and literal glob.
/// Anchor every relative label to the same directory. Mixing the scan root
/// and the working directory could silently collapse two different outputs.
pub fn output_exclusion(root: &Path, path: &Path) -> anyhow::Result<(String, String)> {
    let destination = destination_path(path)?;
    let root = crate::path::ValidatedRoot::new(root)?;
    let anchor = root.canonical();
    let anchor = if anchor.is_file() {
        anchor.parent().unwrap_or(anchor)
    } else {
        anchor
    };
    let mut prefix = PathBuf::new();
    let label = anchor
        .ancestors()
        .find_map(|parent| {
            if let Ok(suffix) = destination.strip_prefix(parent) {
                return Some(prefix.join(suffix));
            }
            prefix.push("..");
            None
        })
        // Different Windows volumes have no common ancestor.
        .unwrap_or(destination);
    let display = output_label(&label)?;
    let display = display.trim_start_matches("./");
    Ok((display.to_owned(), escape_literal_glob_path(display)))
}

/// Tokei walks canonical paths and passes them to a gitignore matcher rooted
/// at ".". Its initial slash anchors the glob and is consumed by gitignore;
/// the rest must match the complete physical path, including its native root.
pub(crate) fn exact_output_patterns(
    roots: &mut Vec<crate::path::ValidatedRoot>,
    outputs: &[&Path],
) -> anyhow::Result<Vec<String>> {
    let mut patterns = Vec::new();
    for output in outputs {
        let path = destination_path(output)?;
        // The walker always visits explicitly supplied roots, even when a
        // glob would have pruned the same entry during directory traversal.
        roots.retain(|root| !root.canonical().starts_with(&path));
        let label = output_label(&path)?;
        patterns.push(format!("/{}", escape_literal_glob_path(&label)));
    }
    Ok(patterns)
}

/// Quote a literal path whose directory separators have already been rendered as `/`.
fn escape_literal_glob_path(display: &str) -> String {
    let mut pattern = String::with_capacity(display.len());
    for ch in display.chars() {
        match ch {
            '\\' => pattern.push_str(r"\\"),
            // Globset matches byte classes. Quote a multibyte space as one
            // literal alternative so gitignore cannot trim a trailing space.
            c if !c.is_ascii() && c.is_whitespace() => {
                pattern.push('{');
                pattern.push(c);
                pattern.push('}');
            }
            c if matches!(c, '*' | '?' | '[' | ']' | '{' | '}') || c.is_whitespace() => {
                pattern.push('[');
                pattern.push(ch);
                pattern.push(']');
            }
            _ => pattern.push(ch),
        }
    }
    pattern
}

/// Retain glob escapes when comparing patterns. Simple portable path spellings
/// can still use either directory separator.
fn pattern_key(pattern: &str) -> String {
    if pattern.contains(r"\\") || pattern.contains(['*', '?', '[', ']', '{', '}']) {
        pattern.trim_start_matches("./").to_owned()
    } else {
        normalize_rel_path(pattern)
    }
}

/// Return `true` when `existing` already contains `pattern` after normalization.
///
/// # Examples
///
/// ```
/// use tokmd_scan::has_exclude_pattern;
///
/// let existing = vec!["out/bundle".to_string()];
/// assert!(has_exclude_pattern(&existing, "./out/bundle"));
/// assert!(!has_exclude_pattern(&existing, "dist/app"));
/// ```
#[must_use]
pub fn has_exclude_pattern(existing: &[String], pattern: &str) -> bool {
    let normalized = pattern_key(pattern);
    existing
        .iter()
        .any(|candidate| pattern_key(candidate) == normalized)
}

/// Add a pattern only when non-empty and not already present (after normalization).
///
/// Returns `true` when the pattern was inserted.
///
/// # Examples
///
/// ```
/// use tokmd_scan::add_exclude_pattern;
///
/// let mut patterns = vec![];
/// assert!(add_exclude_pattern(&mut patterns, "out/bundle".to_string()));
/// assert!(!add_exclude_pattern(&mut patterns, "./out/bundle".to_string())); // duplicate
/// assert!(!add_exclude_pattern(&mut patterns, String::new())); // empty
/// assert_eq!(patterns.len(), 1);
/// ```
pub fn add_exclude_pattern(existing: &mut Vec<String>, pattern: String) -> bool {
    if pattern.is_empty() || has_exclude_pattern(existing, &pattern) {
        return false;
    }
    existing.push(pattern);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn output_aliases_keep_one_label_before_and_after_creation() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("repo");
        let scan = dir.path().join("scan");
        let alias = dir.path().join("out");
        std::fs::create_dir_all(root.join("generated"))?;
        std::os::unix::fs::symlink(&root, &scan)?;
        std::os::unix::fs::symlink(root.join("generated"), &alias)?;
        let output = alias.join("new/[f]ile.rs");
        let physical = root.join("generated/new/[f]ile.rs");
        for created in [false, true] {
            if created {
                std::fs::create_dir(root.join("generated/new"))?;
                std::fs::write(&physical, "fn generated() {}\n")?;
            }
            let (label, pattern) = output_exclusion(&scan, &output)?;
            assert_eq!(label, "generated/new/[f]ile.rs");
            assert_eq!(pattern, "generated/new/[[]f[]]ile.rs");
            assert_eq!(output_exclusion(&root, &physical)?, (label, pattern));
        }
        // The literal file and its glob lookalike must remain distinct.
        let sibling = scan.join("generated/new/file.rs");
        std::fs::write(&sibling, "fn keep() {}\n")?;
        let options = tokmd_settings::ScanOptions {
            config: tokmd_types::ConfigMode::None,
            ..Default::default()
        };
        let languages = crate::scan_excluding_outputs(&[scan], &options, &[&output])?;
        let paths: Vec<_> = languages
            .values()
            .flat_map(|lang| lang.reports.iter().map(|report| &report.name))
            .collect();
        assert_eq!(paths, [&sibling]);
        Ok(())
    }

    #[test]
    fn exact_outputs_match_multibyte_whitespace_without_hiding_siblings() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let outputs = [root.join("out\u{a0}pack"), root.join("packet\u{2007}")];
        let siblings = [root.join("out pack"), root.join("packet")];
        for path in outputs.iter().chain(&siblings) {
            std::fs::create_dir(path)?;
            std::fs::write(path.join("sample.rs"), "fn sample() {}\n")?;
        }
        let options = tokmd_settings::ScanOptions {
            config: tokmd_types::ConfigMode::None,
            ..Default::default()
        };
        let scan = crate::scan_excluding_outputs(
            &[root.to_path_buf()],
            &options,
            &outputs.each_ref().map(PathBuf::as_path),
        )?;
        let mut selected: Vec<_> = scan
            .values()
            .flat_map(|language| language.reports.iter().map(|report| report.name.clone()))
            .collect();
        selected.sort();
        assert_eq!(selected, siblings.map(|path| path.join("sample.rs")));
        Ok(())
    }

    #[test]
    fn output_patterns_resolve_existing_prefix_before_missing_directories() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::create_dir(root.join("old"))?;
        let path = root.join("old/../new/packet/out.rs");
        let (label, pattern) = output_exclusion(root, &path)?;
        assert_eq!(label, "new/packet/out.rs");
        assert_eq!(pattern, label);
        let physical = root.canonicalize()?.join(&label);
        let expected = escape_literal_glob_path(&output_label(&physical)?);
        assert_eq!(
            exact_output_patterns(&mut Vec::new(), &[&path])?,
            [format!("/{expected}")]
        );
        assert!(!root.join("new").exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn ambiguous_output_paths_fail_before_labeling_or_scanning() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::os::unix::fs::symlink("missing", root.join("dangling"))?;
        for (name, cause) in [
            ("missing/../out.rs", "Use a direct output path"),
            ("dangling", "symbolic link"),
        ] {
            let path = root.join(name);
            let label = output_exclusion(root, &path);
            let scan = exact_output_patterns(&mut Vec::new(), &[&path]);
            assert!(label.is_err_and(|err| err.to_string().contains(cause)));
            assert!(scan.is_err_and(|err| err.to_string().contains(cause)));
        }
        assert!(!root.join("missing").exists());
        Ok(())
    }

    #[test]
    fn normalize_exclude_pattern_strips_root_for_absolute_paths() {
        let root = std::env::temp_dir().join("tokmd-exclude-lib-root");
        let path = root.join(".handoff").join("manifest.json");
        let got = normalize_exclude_pattern(&root, &path);
        assert_eq!(got, ".handoff/manifest.json");
    }

    #[test]
    fn normalize_exclude_pattern_keeps_outside_absolute_paths() {
        let root = std::env::temp_dir().join("tokmd-exclude-lib-root");
        let outside = std::env::temp_dir()
            .join("tokmd-exclude-lib-outside")
            .join("bundle.txt");
        let got = normalize_exclude_pattern(&root, &outside);
        let expected = crate::normalize_rel_path(&outside.to_string_lossy());
        assert_eq!(got, expected);
    }

    #[test]
    fn add_exclude_pattern_dedupes_after_normalization() {
        let mut existing = vec!["./out\\bundle".to_string()];
        assert!(!add_exclude_pattern(
            &mut existing,
            "out/bundle".to_string()
        ));
        assert_eq!(existing.len(), 1);
    }

    #[test]
    fn escaped_globs_are_not_deduplicated_as_portable_separators() {
        let mut patterns = vec![r"one\\two".to_string(), r"one\*.rs".to_string()];
        assert!(add_exclude_pattern(&mut patterns, "one//two".into()));
        assert!(add_exclude_pattern(&mut patterns, "one/*.rs".into()));
        assert!(!add_exclude_pattern(&mut patterns, r"./one\\two".into()));
    }

    #[test]
    fn add_exclude_pattern_rejects_empty_patterns() {
        let mut existing = vec![];
        assert!(!add_exclude_pattern(&mut existing, String::new()));
        assert!(existing.is_empty());
    }
}
