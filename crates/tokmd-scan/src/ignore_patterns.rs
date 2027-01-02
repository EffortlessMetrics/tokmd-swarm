//! Tokei ignore-pattern expansion for canonicalized scan roots.
//!
//! Scan roots are validated and canonicalized before being passed to `tokei`.
//! Relative excludes therefore need canonical-root variants in addition to the
//! caller-provided and globbed forms so excludes keep matching after root
//! normalization.

use std::collections::BTreeSet;
use std::path::Path;

pub(crate) mod explain;
use tokmd_settings::ScanOptions;

use crate::path::{ValidatedRoot, normalize_slashes, normalize_slashes_cow};

pub(crate) fn ignored_patterns(args: &ScanOptions, roots: &[ValidatedRoot]) -> Vec<String> {
    let mut patterns = BTreeSet::new();

    for pattern in &args.excluded {
        expand_pattern(pattern, roots, &mut patterns);
    }
    add_subtree_directories(&mut patterns);
    patterns.into_iter().collect()
}

fn expand_pattern(pattern: &str, roots: &[ValidatedRoot], patterns: &mut BTreeSet<String>) {
    patterns.insert(pattern.to_owned());
    if is_absolute_pattern(pattern) {
        return;
    }
    // A leading recursive wildcard is already unanchored. Keep its native
    // separator semantics. On Unix, turning a following escape into '/' can
    // change a non-matching glob into a full directory exclusion, including
    // when a caller has prefixed it with one or more current directories.
    let unprefixed = strip_relative_prefix(pattern);
    if unprefixed.starts_with("**/") || unprefixed.starts_with(r"**\") {
        if unprefixed != pattern {
            patterns.insert(unprefixed.to_owned());
        }
        return;
    }
    let relative = normalize_relative_ignore_pattern(pattern);
    if relative.is_empty() {
        return;
    }
    if relative.starts_with("**/") {
        patterns.insert(relative);
        return;
    }
    patterns.insert(format!("**/{relative}"));
    for root in roots {
        // Only the user's pattern is glob syntax. The physical prefix may
        // itself contain metacharacters or a literal Unix backslash.
        if let Some(root) = root.canonical().to_str() {
            let prefix = if cfg!(windows) {
                crate::exclude::destinations::escape_literal_glob_path(&normalize_slashes(root))
            } else {
                crate::exclude::destinations::escape_literal_glob_path(root)
            };
            // The first slash is the gitignore anchor. The physical absolute
            // path, including its own leading slash, must follow the anchor.
            patterns.insert(format!("/{}/{relative}", prefix.trim_end_matches('/')));
        }
    }
}

fn add_subtree_directories(patterns: &mut BTreeSet<String>) {
    // CLI overrides take precedence over ignore-file re-inclusions. A glob
    // excluding every child can therefore prune the directory itself too.
    // Keep the slash: a regular file with the same basename remains eligible.
    let directories: Vec<_> = patterns
        .iter()
        .filter_map(|pattern| subtree_directory_pattern(pattern))
        .collect();
    patterns.extend(directories);
}

pub(crate) fn subtree_directory_pattern(pattern: &str) -> Option<String> {
    // Mirror the ignore parser's unescaped trailing-whitespace handling while
    // preserving raw glob escapes (especially absolute patterns).
    let pattern = if pattern.ends_with("\\ ") {
        pattern
    } else {
        pattern.trim_end()
    };
    if matches!(pattern, "*" | "**") {
        return Some("**/".to_string());
    }
    // Removing the star from **//* gives **//, which Gitignore treats as
    // matching every directory even though the child glob matches no files.
    // A recursive suffix such as **//** has different matching semantics.
    if pattern.ends_with("//*") {
        return None;
    }
    let mut directory = pattern
        .strip_suffix("/**")
        .or_else(|| pattern.strip_suffix("/*"))?;
    while let Some(parent) = directory.strip_suffix("/**") {
        directory = parent;
    }
    // Gitignore removes a trailing slash and its escape, then implicitly
    // prepends **/ to bare names. Derive the companion only if it stays
    // anchored or matches every directory. Relative names have a **/ variant.
    if directory != "**" && !directory.contains('/') {
        return None;
    }
    if directory.ends_with('\\') {
        let escapes = directory.len() - directory.trim_end_matches('\\').len();
        if !cfg!(unix) || !escapes.is_multiple_of(2) {
            return None;
        }
        // A paired escape names a literal terminal backslash. A character
        // class keeps gitignore from interpreting it as escaping the final /.
        let prefix = directory.strip_suffix(r"\\")?;
        return Some(format!(r"{prefix}[\\]/"));
    }
    Some(format!("{directory}/"))
}

fn is_absolute_pattern(pattern: &str) -> bool {
    let path = Path::new(pattern);
    path.is_absolute()
        || pattern.starts_with('/')
        // On Unix a doubled escape matches a literal leading backslash.
        || (pattern.starts_with('\\') && !(cfg!(unix) && pattern.starts_with(r"\\")))
        || pattern.as_bytes().get(1).is_some_and(|byte| *byte == b':')
}

fn strip_relative_prefix(mut pattern: &str) -> &str {
    while let Some(rest) = pattern.strip_prefix("./") {
        pattern = rest.trim_start_matches('/');
    }
    pattern
}

fn normalize_relative_ignore_pattern(pattern: &str) -> String {
    // Preserve a doubled Unix glob escape. Expanding it into an additional
    // slash pattern could remove a different native source.
    let value = if cfg!(unix) && pattern.contains(r"\\") {
        std::borrow::Cow::Borrowed(pattern)
    } else {
        normalize_slashes_cow(pattern)
    };
    strip_relative_prefix(&value)
        .trim_start_matches('/')
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan_options(excluded: &[&str]) -> ScanOptions {
        ScanOptions {
            excluded: excluded.iter().map(|pattern| pattern.to_string()).collect(),
            ..ScanOptions::default()
        }
    }

    #[test]
    fn ignore_normalize_relative_pattern_strips_dot_and_slashes() {
        assert_eq!(
            normalize_relative_ignore_pattern("./generated/**"),
            "generated/**"
        );
        assert_eq!(
            normalize_relative_ignore_pattern(r".\generated\**"),
            "generated/**"
        );
        assert_eq!(normalize_relative_ignore_pattern("/target/**"), "target/**");
        assert_eq!(
            normalize_relative_ignore_pattern(r"./.\.//generated/**"),
            "generated/**"
        );
        assert_eq!(
            normalize_relative_ignore_pattern("./../src/**"),
            "../src/**"
        );
    }

    #[test]
    fn ignore_patterns_expand_relative_patterns_for_canonical_roots() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = ValidatedRoot::new(dir.path())?;
        let patterns = ignored_patterns(
            &scan_options(&["secret_folder/**"]),
            std::slice::from_ref(&root),
        );
        let prefix = root.canonical().to_string_lossy();
        let canonical = crate::exclude::destinations::escape_literal_glob_path(&if cfg!(windows) {
            normalize_slashes(&prefix)
        } else {
            prefix.into_owned()
        });

        assert!(patterns.contains(&"secret_folder/**".to_string()));
        assert!(patterns.contains(&"**/secret_folder/**".to_string()));
        assert!(patterns.contains(&format!("/{canonical}/secret_folder/**")));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn expanded_root_is_literal_glob_text() -> anyhow::Result<()> {
        use ignore::overrides::OverrideBuilder;
        let dir = tempfile::tempdir()?;
        let physical = dir.path().canonicalize()?.join(r"source[12]\leaf");
        std::fs::create_dir(&physical)?;
        let root = ValidatedRoot::new(&physical)?;
        let expanded = ignored_patterns(&scan_options(&["*.rs"]), &[root]);
        let rooted = expanded
            .iter()
            .find(|p| p.starts_with('/'))
            .ok_or_else(|| anyhow::anyhow!("missing canonical-root pattern"))?;
        let mut builder = OverrideBuilder::new(".");
        builder.add(&format!("!{rooted}"))?;
        let matcher = builder.build()?;
        assert!(
            matcher
                .matched(physical.join("selected.rs"), false)
                .is_ignore()
        );
        assert!(
            !matcher
                .matched(dir.path().join("source1/leaf/selected.rs"), false)
                .is_ignore()
        );
        Ok(())
    }

    #[test]
    fn ignore_patterns_keep_absolute_patterns_as_given() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = ValidatedRoot::new(dir.path())?;
        let absolute = normalize_slashes(&dir.path().join("target/**").to_string_lossy());
        let patterns = ignored_patterns(&scan_options(&[&absolute]), &[root]);

        let directory = normalize_slashes(&dir.path().join("target/").to_string_lossy());
        assert_eq!(patterns, vec![directory, absolute]);

        let raw = r"C:\root\target/**";
        assert_eq!(ignored_patterns(&scan_options(&[raw]), &[]), [raw]);
        Ok(())
    }

    #[test]
    fn subtree_companions_preserve_glob_escapes() {
        assert_eq!(subtree_directory_pattern("**//*"), None);
        assert_eq!(subtree_directory_pattern("**/**//* \t"), None);
        assert_eq!(subtree_directory_pattern(r"/tmp/blocked\**"), None);
        assert_eq!(subtree_directory_pattern(r"**/blocked\/**"), None);
        assert_eq!(subtree_directory_pattern(r"blo\cked/**"), None);
        assert_eq!(subtree_directory_pattern("blocked/**"), None);
        assert_eq!(subtree_directory_pattern("blocked/**\\ "), None);
        assert_eq!(
            subtree_directory_pattern("**/blocked/**/* \t"),
            Some("**/blocked/".to_string())
        );
        assert_eq!(subtree_directory_pattern("*"), Some("**/".to_string()));
    }
}
