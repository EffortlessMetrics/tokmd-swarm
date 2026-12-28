//! Rust source masking for lightweight function-complexity analysis.

use std::borrow::Cow;

#[derive(Default)]
enum Span {
    #[default]
    Code,
    BlockComment(usize),
    RawString(usize),
    Quoted(char),
}

/// Tracks the one span that can continue across a line boundary.
#[derive(Default)]
pub(crate) struct RustCodeMask {
    span: Span,
}

impl RustCodeMask {
    /// Borrow plain lines. Replace each comment or literal with a space to
    /// keep neighboring tokens from forming a new comment or operator.
    pub(crate) fn code_only_line<'a>(&mut self, line: &'a str) -> Cow<'a, str> {
        if matches!(self.span, Span::Code) && !line.contains(['"', '\'', '/']) {
            return Cow::Borrowed(line);
        }

        let mut code = String::with_capacity(line.len());
        let mut chars = line.chars();
        while let Some(ch) = chars.next() {
            let rest = chars.as_str();
            match self.span {
                Span::Code => {
                    self.span = match ch {
                        // Keep escaped delimiters in incomplete source snippets.
                        '\\' if rest.starts_with(['\\', '\'', '"']) => {
                            code.push(ch);
                            if let Some(escaped) = chars.next() {
                                code.push(escaped);
                            }
                            continue;
                        }
                        '/' if rest.starts_with('/') => break,
                        '/' if rest.starts_with('*') => {
                            chars.next();
                            Span::BlockComment(1)
                        }
                        '"' => Span::Quoted(ch),
                        // Lifetimes have no closing quote. An escape can be
                        // longer than one character, as in '\u{7b}'.
                        '\'' if rest.starts_with('\\') || chars.clone().nth(1) == Some('\'') => {
                            Span::Quoted(ch)
                        }
                        'r' | 'b' => {
                            let Some((hashes, tail)) = raw_string_start(ch, rest) else {
                                code.push(ch);
                                continue;
                            };
                            chars = tail.chars();
                            Span::RawString(hashes)
                        }
                        _ => {
                            code.push(ch);
                            continue;
                        }
                    };
                    code.push(' ');
                }
                Span::BlockComment(depth) => {
                    if ch == '/' && rest.starts_with('*') {
                        chars.next();
                        self.span = Span::BlockComment(depth + 1);
                    } else if ch == '*' && rest.starts_with('/') {
                        chars.next();
                        self.span = if depth == 1 {
                            Span::Code
                        } else {
                            Span::BlockComment(depth - 1)
                        };
                    }
                }
                Span::Quoted(quote) => {
                    if ch == '\\' {
                        chars.next();
                    } else if ch == quote {
                        self.span = Span::Code;
                    }
                }
                Span::RawString(hashes) => {
                    if ch == '"' {
                        let mut suffix = chars.clone();
                        if (0..hashes).all(|_| suffix.next() == Some('#')) {
                            chars = suffix;
                            self.span = Span::Code;
                        }
                    }
                }
            }
        }
        Cow::Owned(code)
    }
}

fn raw_string_start(first: char, rest: &str) -> Option<(usize, &str)> {
    let prefix = if first == 'b' {
        rest.strip_prefix('r')?
    } else {
        rest
    };
    let quoted = prefix.trim_start_matches('#');
    Some((prefix.len() - quoted.len(), quoted.strip_prefix('"')?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_code_is_borrowed_without_buffering_characters() {
        let mut mask = RustCodeMask::default();
        assert!(matches!(
            mask.code_only_line("let λ = 7;"),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn nested_comments_and_partial_raw_terminators_preserve_following_code() {
        let mut mask = RustCodeMask::default();
        assert_eq!(mask.code_only_line("x/* a /* b */"), "x ");
        assert_eq!(mask.code_only_line(r###" */y = br##"λ"#"###), "y =  ");
        assert_eq!(mask.code_only_line(r###"*/ { "##; next();"###), "; next();");
        assert!(matches!(mask.code_only_line("plain();"), Cow::Borrowed(_)));
    }

    #[test]
    fn escaped_quotes_and_unicode_characters_do_not_consume_real_blocks() {
        let mut mask = RustCodeMask::default();
        let code = r#"fn f<'a>() { let _ = ('🦀', '\u{7d}', '\'', "\\\"", "\\"); }"#;
        assert_eq!(
            mask.code_only_line(code),
            "fn f<'a>() { let _ = ( ,  ,  ,  ,  ); }"
        );
    }
}
