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

/// Rust can use "for" both to introduce a loop and to name the target
/// of a trait implementation. The latter can span several source lines.
#[derive(Default)]
pub(crate) struct RustControlFlow {
    impl_header: bool,
}

impl RustControlFlow {
    /// Count whole words on a masked line. A literal or a comment may leave
    /// a keyword as the last token, and whitespace after it is optional.
    pub(crate) fn count(&mut self, line: &str, following: &[&str]) -> usize {
        let mut count = 0;
        let mut chars = line.char_indices().peekable();
        while let Some((start, ch)) = chars.next() {
            if matches!(ch, '{' | '}' | ';') {
                self.impl_header = false;
            }
            if !unicode_ident::is_xid_continue(ch) {
                continue;
            }

            while chars
                .next_if(|&(_, c)| unicode_ident::is_xid_continue(c))
                .is_some()
            {}
            let end = chars.peek().map_or(line.len(), |&(offset, _)| offset);
            let (before, tail) = line.split_at(start);
            let (word, after) = tail.split_at(end - start);
            if before.ends_with("r#") {
                continue;
            }
            match word {
                "impl" => self.impl_header = true,
                // Higher-ranked trait bounds also use for<'a>.
                "for" if self.impl_header || next_code(after, following).starts_with('<') => {}
                "if" | "while" | "match" | "for" | "loop" => {
                    // A bare token such as the input to stringify!(if) has no body.
                    if !after.trim_start().starts_with([')', ']', '}', ',', ';']) {
                        count += 1;
                    }
                }
                _ => {}
            }
        }
        count
    }

    /// The clipped-file fallback has the same weights except for match arms.
    pub(crate) fn decisions(&mut self, line: &str, following: &[&str]) -> usize {
        self.count(line, following)
            + line.matches("&&").count()
            + line.matches("||").count()
            + rust_try_operators(line, following)
    }
}

/// Rust's postfix `?` can precede a method, an index, another try or an
/// operator. Skip relaxed bounds such as `T: ?Sized` and `T: Send + ? Sized`.
fn rust_try_operators(line: &str, following: &[&str]) -> usize {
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
