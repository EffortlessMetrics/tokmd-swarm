//! Safe extension policy for redacted path output.

const SAFE_PATH_EXTENSIONS: &[&str] = &[
    "astro", "bash", "c", "cc", "cjs", "clj", "cljs", "cpp", "cs", "css", "csv", "cxx", "dart",
    "erl", "ex", "exs", "fish", "fs", "fsx", "gif", "go", "gz", "h", "hpp", "hrl", "htm", "html",
    "java", "jpeg", "jpg", "js", "json", "jsonl", "jsx", "kt", "kts", "lock", "lua", "md", "mjs",
    "otf", "pdf", "php", "pl", "pm", "png", "ps1", "py", "pyi", "r", "rb", "rs", "scala", "scss",
    "sh", "sql", "svelte", "svg", "swift", "toml", "ts", "tsv", "tsx", "ttf", "txt", "vue", "wasm",
    "webp", "woff", "woff2", "xml", "yaml", "yml", "zsh",
];

const SAFE_PATH_EXTENSION_SUFFIXES: &[&[&str]] = &[&["tar", "gz"]];

pub(super) fn safe_path_extension(ext: &str) -> Option<&'static str> {
    let lower = ext.to_ascii_lowercase();
    SAFE_PATH_EXTENSIONS
        .binary_search(&lower.as_str())
        .ok()
        .and_then(|idx| SAFE_PATH_EXTENSIONS.get(idx).copied())
}

pub(super) fn safe_path_extension_suffix<'a>(parts: &'a [&'a str]) -> Option<Vec<&'static str>> {
    for suffix in SAFE_PATH_EXTENSION_SUFFIXES {
        let Some(candidate) = parts
            .len()
            .checked_sub(suffix.len())
            .and_then(|start| parts.get(start..))
        else {
            continue;
        };

        if candidate
            .iter()
            .zip(*suffix)
            .all(|(actual, expected)| actual.eq_ignore_ascii_case(expected))
        {
            return Some(suffix.to_vec());
        }
    }

    parts
        .last()
        .and_then(|ext| safe_path_extension(ext))
        .map(|ext| vec![ext])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_path_extensions_are_strictly_sorted() {
        for w in SAFE_PATH_EXTENSIONS.windows(2) {
            assert!(
                w[0] < w[1],
                "SAFE_PATH_EXTENSIONS must be strictly sorted alphabetically. Out of order: {:?} >= {:?}",
                w[0],
                w[1]
            );
        }
    }

    #[test]
    fn all_safe_path_extensions_are_preserved() {
        for &ext in SAFE_PATH_EXTENSIONS {
            let path = format!("file.{}", ext);
            let redacted = super::super::redact_path(&path);
            assert!(
                redacted.ends_with(&format!(".{}", ext)),
                "Extension {:?} was not preserved during redaction! Redacted: {}",
                ext,
                redacted
            );
        }
    }

    #[test]
    fn safe_path_extension_matches_first_last_and_unknown_entries() {
        assert_eq!(safe_path_extension("ASTRO"), Some("astro"));
        assert_eq!(safe_path_extension("zsh"), Some("zsh"));
        assert_eq!(safe_path_extension("aaa"), None);
        assert_eq!(safe_path_extension("zzz"), None);
        assert_eq!(safe_path_extension(""), None);
    }

    #[test]
    fn safe_path_extension_suffix_handles_short_and_exact_parts() {
        assert_eq!(safe_path_extension_suffix(&[]), None);
        assert_eq!(safe_path_extension_suffix(&["tar"]), None);
        assert_eq!(safe_path_extension_suffix(&["gz"]), Some(vec!["gz"]));
        assert_eq!(
            safe_path_extension_suffix(&["TAR", "gz"]),
            Some(vec!["tar", "gz"])
        );
        assert_eq!(
            safe_path_extension_suffix(&["backup", "tar", "GZ"]),
            Some(vec!["tar", "gz"])
        );
        assert_eq!(
            safe_path_extension_suffix(&["tar", "gz", "rs"]),
            Some(vec!["rs"])
        );
    }

    #[test]
    fn safe_compound_suffixes_are_preserved() {
        let redacted = super::super::redact_path("archive.tar.gz");
        assert!(redacted.ends_with(".tar.gz"));
    }
}
