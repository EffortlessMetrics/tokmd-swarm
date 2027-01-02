//! Language compatibility helpers for complexity analysis.

// Keep the markup dialects distinct for the JS-family span detector.
const LANGUAGES: &[&str] = &[
    "rust",
    "javascript",
    "typescript",
    "jsx",
    "tsx",
    "python",
    "go",
    "c",
    "c++",
    "java",
    "c#",
    "php",
    "ruby",
];

/// Map language strings to complexity-compatible names.
pub(super) fn map_language_for_complexity(lang: &str) -> &str {
    match lang.to_lowercase().as_str() {
        "cpp" => "c++",
        "csharp" => "c#",
        name => LANGUAGES
            .iter()
            .copied()
            .find(|&known| known == name)
            .unwrap_or(lang),
    }
}

/// Languages that support complexity analysis.
pub(super) fn is_complexity_lang(lang: &str) -> bool {
    LANGUAGES.contains(&lang.to_lowercase().as_str())
}
