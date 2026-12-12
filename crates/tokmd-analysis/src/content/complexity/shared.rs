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
    let mut count = 0;
    let mut pos = 0;

    while let Some(idx) = line[pos..].find(keyword) {
        let abs_pos = pos + idx;
        // Check it's at word boundary (not part of larger identifier)
        let before_ok = abs_pos == 0
            || !line[..abs_pos]
                .chars()
                .last()
                .map(|c| c.is_alphanumeric() || c == '_')
                .unwrap_or(false);

        if before_ok {
            count += 1;
        }
        pos = abs_pos + keyword.len();
    }

    count
}

/// Inspect the next token even if a line break or a masked comment
/// separates it from the operator. Only a line's last token looks ahead.
fn next_code<'a>(rest: &'a str, following: &[&'a str]) -> &'a str {
    std::iter::once(rest)
        .chain(following.iter().copied())
        .map(str::trim_start)
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn starts_with_word(text: &str, word: &str) -> bool {
    text.strip_prefix(word)
        .is_some_and(|tail| !tail.starts_with(unicode_ident::is_xid_continue))
}

/// A masked literal or comment can leave a control keyword at the end of
/// a line. Match token boundaries, including punctuation, on both sides.
pub(crate) fn rust_control_flow(line: &str, following: &[&str]) -> usize {
    ["if", "match", "for", "while", "loop"]
        .into_iter()
        .map(|keyword| {
            line.match_indices(keyword)
                .filter(|&(offset, _)| {
                    let (before, rest) = line.split_at(offset);
                    let (_, after) = rest.split_at(keyword.len());
                    // A higher-ranked trait bound such as for<'a> is not a loop.
                    let binder = keyword == "for" && next_code(after, following).starts_with('<');
                    !binder
                        && !before.ends_with("r#")
                        && !before.ends_with(unicode_ident::is_xid_continue)
                        && !after.starts_with(unicode_ident::is_xid_continue)
                })
                .count()
        })
        .sum()
}

/// Rust's postfix `?` can precede a method, an index, another try or an
/// operator. Skip relaxed bounds such as `T: ?Sized` and `T: Send + ? Sized`.
pub(crate) fn rust_try_operators(line: &str, following: &[&str]) -> usize {
    line.match_indices('?')
        .filter(|&(offset, _)| {
            let (before, rest) = line.split_at(offset);
            let (_, after) = rest.split_at(1);
            // A cast can be adjacent to the operator, as in x?as u16.
            !before.trim_end().ends_with([':', '#', '+'])
                && !starts_with_word(next_code(after, following), "Sized")
                && (!after.starts_with(unicode_ident::is_xid_continue)
                    || starts_with_word(after, "as")
                    || starts_with_word(after, "else"))
        })
        .count()
}
