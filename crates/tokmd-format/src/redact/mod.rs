//! # tokmd-format::redact
//!
//! **Tier 0.5 (Utilities)**
//!
//! This module provides redaction utilities for `tokmd` receipts.
//! It's the canonical source for hashing functions used to redact sensitive
//! information (paths, patterns) in output while preserving useful structure.
//!
//! ## What belongs here
//! * Path redaction (hash while preserving extension)
//! * String hashing for redaction
//!
//! ## What does NOT belong here
//! * General-purpose file hashing (see `tokmd-analysis` content helpers)
//! * Integrity hashing (see `tokmd-analysis`)

use std::borrow::Cow;
use tokmd_types::RedactMode;

mod extensions;

/// Clean a path by normalizing separators and resolving `.` and `./` segments.
///
/// This ensures that logically identical paths produce the same hash.
/// For example, `./src/lib.rs` and `src/lib.rs` will produce the same hash.
fn clean_path(mut s: &str, backslash_separator: bool) -> Cow<'_, str> {
    let separator = |ch| ch == '/' || (backslash_separator && ch == '\\');

    // Consume prefixes as slices. Rebuilding the tail for each "./" would
    // copy quadratic amounts of data for long relative paths.
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.trim_start_matches(separator);
    }
    let translate = backslash_separator && s.contains('\\');
    if !translate && !s.contains("//") && !s.contains("/./") {
        return Cow::Borrowed(s.strip_suffix("/.").unwrap_or(s));
    }

    // Keep the separator following each name. This preserves trailing slashes
    // and leaves ".." intact, since removing a parent can cross a symlink.
    let mut normalized = String::with_capacity(s.len());
    if s.starts_with(separator) {
        normalized.push('/');
    }
    for part in s.split_inclusive(separator) {
        match part.strip_suffix(separator) {
            Some("" | ".") => {}
            Some(name) => {
                normalized.push_str(name);
                normalized.push('/');
            }
            None if part == "." && !normalized.is_empty() => {
                // A final "/." removes its slash, even at the root.
                normalized.pop();
            }
            None => normalized.push_str(part),
        }
    }
    Cow::Owned(normalized)
}

/// Compute a short (16-character) BLAKE3 hash of a string.
///
/// This is used for redacting sensitive strings like excluded patterns
/// or module names in receipts.
///
/// Path separators are normalized to forward slashes before hashing
/// to ensure consistent hashes across operating systems. Redundant `.`
/// segments are also resolved so that logically identical paths hash
/// identically.
///
/// # Example
///
/// ```
/// use tokmd_format::redact::short_hash;
///
/// let hash = short_hash("my-secret-path");
/// assert_eq!(hash.len(), 16);
///
/// // Cross-platform consistency: same hash regardless of separator
/// assert_eq!(short_hash("src\\lib"), short_hash("src/lib"));
/// ```
///
/// Dot-prefix and interior-dot normalization:
///
/// ```
/// use tokmd_format::redact::short_hash;
///
/// // Leading "./" is stripped before hashing
/// assert_eq!(short_hash("./src/lib"), short_hash("src/lib"));
///
/// // Interior "/." segments are resolved
/// assert_eq!(short_hash("crates/./foo"), short_hash("crates/foo"));
///
/// // These two inputs produce different hashes
/// assert_ne!(short_hash("alpha"), short_hash("beta"));
/// ```
pub fn short_hash(s: &str) -> String {
    hash_bytes(&clean_path(s, true))
}

/// Hash a receipt path or module key. Its directory separator is already `/`.
pub fn receipt_path_hash(path: &str) -> String {
    hash_bytes(&clean_path(path, false))
}

/// Apply receipt path hashing to module-root keys when all identifiers are redacted.
pub fn redact_module_roots(roots: &[String], redact: RedactMode) -> Vec<String> {
    if redact == RedactMode::All {
        roots.iter().map(|r| receipt_path_hash(r)).collect()
    } else {
        roots.to_vec()
    }
}

pub(crate) fn hash_bytes(s: &str) -> String {
    let mut hex = blake3::hash(s.as_bytes()).to_hex().to_string();
    hex.truncate(16);
    hex
}

/// Redact a path by hashing it while preserving a safe file suffix.
///
/// This allows redacted paths to still be recognizable by file type
/// while hiding the actual path structure. A known safe compound suffix
/// such as `.tar.gz` is preserved as a unit; otherwise only the final
/// extension is preserved when it is in a small allowlist of common file
/// types.
///
/// Path separators are normalized to forward slashes before hashing
/// to ensure consistent hashes across operating systems.
///
/// # Example
///
/// ```
/// use tokmd_format::redact::redact_path;
///
/// let redacted = redact_path("src/secrets/config.json");
/// assert!(redacted.ends_with(".json"));
/// assert_eq!(redacted.len(), 16 + 1 + 4); // hash + dot + "json"
///
/// // Cross-platform consistency: same hash regardless of separator
/// assert_eq!(redact_path("src\\main.rs"), redact_path("src/main.rs"));
/// ```
///
/// Files without an extension produce a bare 16-character hash:
///
/// ```
/// use tokmd_format::redact::redact_path;
///
/// let bare = redact_path("Makefile");
/// assert_eq!(bare.len(), 16);
/// assert!(!bare.contains('.'));
///
/// // Known safe compound suffixes are preserved as a unit.
/// let gz = redact_path("archive.tar.gz");
/// assert!(gz.ends_with(".tar.gz"));
/// ```
pub fn redact_path(path: &str) -> String {
    redact_cleaned_path(&clean_path(path, true))
}

/// Redact an already modeled receipt path, preserving literal backslashes in names.
pub fn redact_receipt_path(path: &str) -> String {
    redact_cleaned_path(&clean_path(path, false))
}

fn redact_cleaned_path(cleaned: &str) -> String {
    let mut out = hash_bytes(cleaned);

    let filename = cleaned.rsplit('/').next().unwrap_or(cleaned);
    // A leading dot belongs to the basename (e.g. .env), not its suffix.
    let basename = filename.strip_prefix('.').unwrap_or(filename);
    if let Some((_, extensions)) = basename.split_once('.') {
        let extension_parts: Vec<_> = extensions.split('.').collect();
        if let Some(suffix) = extensions::safe_path_extension_suffix(&extension_parts) {
            for ext in suffix {
                out.push('.');
                out.push_str(ext);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_short_hash_length() {
        let hash = short_hash("test");
        assert_eq!(hash.len(), 16);
    }

    #[test]
    fn test_short_hash_deterministic() {
        let h1 = short_hash("same input");
        let h2 = short_hash("same input");
        assert_eq!(h1, h2);
    }

    #[test]
    fn test_short_hash_different_inputs() {
        let h1 = short_hash("input1");
        let h2 = short_hash("input2");
        assert_ne!(h1, h2);
    }

    #[test]
    fn test_redact_path_preserves_extension() {
        let redacted = redact_path("src/lib.rs");
        assert!(redacted.ends_with(".rs"));
    }

    #[test]
    fn test_redact_path_strips_untrusted_short_extensions() {
        for path in ["file.secret", "file.passwd", "file.pass1234"] {
            let redacted = redact_path(path);
            assert_eq!(redacted.len(), 16);
            assert!(!redacted.contains('.'));
        }
    }

    #[test]
    fn test_redact_path_no_extension() {
        let redacted = redact_path("Makefile");
        assert_eq!(redacted.len(), 16);
        assert!(!redacted.contains('.'));
    }

    #[test]
    fn test_redact_path_double_extension() {
        // Preserves known safe compound suffixes as a unit.
        let redacted = redact_path("archive.tar.gz");
        assert!(redacted.ends_with(".tar.gz"));
    }

    #[test]
    fn test_redact_path_preserves_only_known_compound_suffixes() {
        let redacted = redact_path("fixture.json.rs");
        assert!(redacted.ends_with(".rs"));
        assert!(!redacted.ends_with(".json.rs"));
    }

    #[test]
    fn test_redact_path_drops_unsafe_final_extension() {
        let redacted = redact_path("secret.rs.bak");
        assert_eq!(redacted.len(), 16);
        assert!(!redacted.contains(".rs"));
        assert!(!redacted.contains(".bak"));
    }

    #[test]
    fn test_redact_path_deterministic() {
        let r1 = redact_path("src/main.rs");
        let r2 = redact_path("src/main.rs");
        assert_eq!(r1, r2);
    }

    #[test]
    fn test_short_hash_normalizes_separators() {
        // Same logical path with different separators should hash identically
        let h1 = short_hash("src/lib");
        let h2 = short_hash("src\\lib");
        assert_eq!(h1, h2);
    }

    #[test]
    fn test_short_hash_normalizes_mixed_separators() {
        let h1 = short_hash("crates/foo/src/lib");
        let h2 = short_hash("crates\\foo\\src\\lib");
        let h3 = short_hash("crates/foo\\src/lib");
        assert_eq!(h1, h2);
        assert_eq!(h2, h3);
    }

    #[test]
    fn test_short_hash_normalizes_double_slashes() {
        assert_eq!(short_hash("src/lib.rs"), short_hash("src//lib.rs"));
        assert_eq!(short_hash("src/lib.rs"), short_hash("src///lib.rs"));
        assert_eq!(short_hash("src/lib.rs"), short_hash("src\\\\lib.rs"));
        assert_eq!(short_hash("src/lib.rs"), short_hash("src\\\\/lib.rs"));
    }

    #[test]
    fn test_redact_path_normalizes_double_slashes() {
        assert_eq!(redact_path("src/main.rs"), redact_path("src//main.rs"));
        assert_eq!(redact_path("src/main.rs"), redact_path("src///main.rs"));
        assert_eq!(redact_path("src/main.rs"), redact_path("src\\\\main.rs"));
        assert_eq!(redact_path("src/main.rs"), redact_path("src\\\\/main.rs"));
    }

    #[test]
    fn test_redact_path_normalizes_separators() {
        let r1 = redact_path("src/main.rs");
        let r2 = redact_path("src\\main.rs");
        assert_eq!(r1, r2);
    }

    #[test]
    fn test_redact_path_normalizes_deep_paths() {
        let r1 = redact_path("crates/tokmd/src/commands/run.rs");
        let r2 = redact_path("crates\\tokmd\\src\\commands\\run.rs");
        assert_eq!(r1, r2);
        assert!(r1.ends_with(".rs"));
    }

    #[test]
    fn test_short_hash_normalizes_dot_prefix() {
        assert_eq!(short_hash("src/lib.rs"), short_hash("./src/lib.rs"));
    }

    #[test]
    fn test_short_hash_normalizes_interior_dot_segments() {
        assert_eq!(
            short_hash("crates/foo/./src/lib.rs"),
            short_hash("crates/foo/src/lib.rs")
        );
    }

    #[test]
    fn test_redact_path_normalizes_dot_prefix() {
        assert_eq!(redact_path("src/main.rs"), redact_path("./src/main.rs"));
    }

    #[test]
    fn borrows_clean_paths_and_long_relative_prefixes() {
        for path in ["src/lib.rs", "é/名前", "a/../b.rs", "file...", "/dir/"] {
            assert!(matches!(clean_path(path, true), Cow::Borrowed(p) if p == path));
        }
        let input = format!("{}src/lib.rs/.", ".//".repeat(4096));
        assert!(matches!(
            clean_path(&input, true),
            Cow::Borrowed("src/lib.rs")
        ));
        assert!(matches!(
            clean_path(r"src\lib.rs", false),
            Cow::Borrowed(r"src\lib.rs")
        ));
    }

    #[test]
    fn preserves_root_trailing_dot_and_literal_backslash_rules() {
        for (input, portable, receipt) in [
            ("", "", ""),
            (".", ".", "."),
            ("./", "", ""),
            ("./.", ".", "."),
            ("/.", "", ""),
            ("/./", "/", "/"),
            ("//./.", "", ""),
            ("a/.//.", "a", "a"),
            ("././//a/./", "a/", "a/"),
            ("../.env/../", "../.env/../", "../.env/../"),
            (r".\\./a", "a", r".\\./a"),
            (r"./\a\\b", "a/b", r"\a\\b"),
            (r"\/./", "/", r"\/"),
            (r"src\.\lib.rs", "src/lib.rs", r"src\.\lib.rs"),
        ] {
            assert_eq!(clean_path(input, true), portable, "{input:?}");
            assert_eq!(clean_path(input, false), receipt, "{input:?}");
        }
    }

    #[test]
    fn preserves_existing_hashes_and_safe_suffixes() {
        assert_eq!(short_hash(r"./src\lib.rs"), "e3f85dfb5b619eeb");
        assert_eq!(receipt_path_hash(r"./src\lib.rs"), "d213f094e121ffb4");
        assert_eq!(redact_path(r"src\lib.rs"), "e3f85dfb5b619eeb.rs");
        assert_eq!(redact_receipt_path(r"src\lib.rs"), "d213f094e121ffb4.rs");
        assert_eq!(redact_path("秘密//./名.TAR.GZ"), "f4be6e05ee4e1deb.tar.gz");
        assert_eq!(redact_path("a/../b.rs"), "3c8ebcf781fdf351.rs");
    }
}
