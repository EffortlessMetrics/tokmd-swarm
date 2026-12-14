//! Resolve exact native output paths for the CLI before scanning.

use std::path::{Component, Path, PathBuf};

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
        if !roots.is_empty() && !roots.iter().any(|root| path.starts_with(root.canonical())) {
            continue;
        }
        patterns.push(output_pattern(&path, roots)?);
    }
    Ok(patterns)
}

fn output_pattern(path: &Path, roots: &[crate::path::ValidatedRoot]) -> anyhow::Result<String> {
    #[cfg(not(unix))]
    let _ = roots;
    #[cfg(unix)]
    if path.to_str().is_none()
        && let Some(pattern) = non_unicode_ancestor_pattern(path, roots)
    {
        return Ok(pattern);
    }
    let label = output_label(path)?;
    Ok(format!("/{}", escape_literal_glob_path(&label)))
}

/// A valid caller path can acquire non-UTF-8 ancestors during canonicalization.
/// Generalize only those components, keeping depth and all visible names exact.
/// A second root is safe only if we can prove the pattern cannot match there.
#[cfg(unix)]
fn non_unicode_ancestor_pattern(
    path: &Path,
    roots: &[crate::path::ValidatedRoot],
) -> Option<String> {
    let prefix = path
        .ancestors()
        .find(|p| p.file_name().is_some_and(|name| name.to_str().is_none()))?;
    if !roots
        .iter()
        .any(|root| root.canonical().starts_with(prefix))
    {
        return None;
    }
    for root in roots {
        let input = root.canonical();
        if !input.starts_with(prefix)
            && !path
                .components()
                .zip(input.components())
                .any(|(dst, src)| dst != src && dst.as_os_str().to_str().is_some())
            && !(input.components().count() < path.components().count() && input.is_file())
        {
            return None;
        }
    }
    let mut pattern = String::from("/");
    for part in path.strip_prefix("/").ok()?.components() {
        pattern.push('/');
        match part.as_os_str().to_str() {
            Some(text) => pattern.push_str(&escape_literal_glob_path(text)),
            None => pattern.push('*'),
        }
    }
    Some(pattern)
}

/// Quote a literal path whose directory separators have already been rendered as `/`.
pub(crate) fn escape_literal_glob_path(display: &str) -> String {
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
}
