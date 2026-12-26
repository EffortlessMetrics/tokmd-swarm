//! Shared source-text predicates for content complexity analysis.

/// Get the indentation level (number of leading whitespace characters).
pub(super) fn get_indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Check if line is a comment.
pub(super) fn is_comment_line(trimmed: &str, lang: &str) -> bool {
    match lang {
        // Rust comments are already masked. A leading star is a dereference.
        "rust" | "rs" => false,
        "python" | "py" => trimmed.starts_with('#'),
        _ => {
            trimmed.starts_with("//")
                || trimmed.starts_with("/*")
                || trimmed.starts_with('*')
                || trimmed.starts_with("*/")
        }
    }
}

/// Count occurrences of keyword ensuring it's a word boundary.
pub(super) fn count_keyword(line: &str, keyword: &str) -> usize {
    line.match_indices(keyword)
        .filter(|(pos, _)| {
            // Check it's at word boundary (not part of larger identifier)
            line.get(..*pos)
                .and_then(|before| before.chars().next_back())
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
        })
        .count()
}
