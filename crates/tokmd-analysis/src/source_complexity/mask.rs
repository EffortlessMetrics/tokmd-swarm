//! Rust source masking for lightweight function-complexity analysis.

use std::borrow::Cow;

/// Masks Rust source spans that should not contribute to complexity.
#[derive(Default)]
pub(crate) struct RustCodeMask {
    in_string: bool,
    in_char: bool,
    block_comment_depth: usize,
    raw_string_hashes: Option<usize>,
}

impl RustCodeMask {
    /// Borrow lines without any delimiters when outside a multiline span.
    /// Replace comments and literals with a space so adjacent tokens cannot
    /// turn into comments or operators when the code is analyzed again.
    pub(crate) fn code_only_line<'a>(&mut self, line: &'a str) -> Cow<'a, str> {
        if !self.in_string
            && !self.in_char
            && self.block_comment_depth == 0
            && self.raw_string_hashes.is_none()
            && !line.contains(['"', '\'', '/'])
        {
            return Cow::Borrowed(line);
        }

        let chars: Vec<char> = line.chars().collect();
        let mut code = String::with_capacity(line.len());
        let mut i = 0;

        while let Some(&c) = chars.get(i) {
            if let Some(hashes) = self.raw_string_hashes {
                if raw_string_closes_at(&chars, i, hashes) {
                    self.raw_string_hashes = None;
                    i += 1 + hashes;
                } else {
                    i += 1;
                }
                continue;
            }

            if self.block_comment_depth > 0 {
                if starts_pair(&chars, i, '/', '*') {
                    self.block_comment_depth += 1;
                    i += 2;
                    continue;
                }
                if starts_pair(&chars, i, '*', '/') {
                    self.block_comment_depth -= 1;
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }

            if !self.in_string && !self.in_char {
                if starts_pair(&chars, i, '/', '/') {
                    break;
                }
                if starts_pair(&chars, i, '/', '*') {
                    // A comment separates tokens even without surrounding spaces.
                    code.push(' ');
                    self.block_comment_depth = 1;
                    i += 2;
                    continue;
                }
                if let Some((opening_len, hashes)) = raw_string_opens_at(&chars, i) {
                    code.push(' ');
                    self.raw_string_hashes = Some(hashes);
                    i += opening_len;
                    continue;
                }
            }

            if !self.in_char && c == '"' && !is_escaped(&chars, i) {
                if !self.in_string {
                    code.push(' ');
                }
                self.in_string = !self.in_string;
                i += 1;
                continue;
            }

            if !self.in_string && c == '\'' && !is_escaped(&chars, i) {
                if self.in_char {
                    self.in_char = false;
                    i += 1;
                    continue;
                }
                if starts_char_literal(&chars, i) {
                    code.push(' ');
                    self.in_char = true;
                    i += 1;
                    continue;
                }
            }

            if self.in_string || self.in_char {
                i += 1;
                continue;
            }

            code.push(c);
            i += 1;
        }

        Cow::Owned(code)
    }
}

fn starts_pair(chars: &[char], i: usize, first: char, second: char) -> bool {
    chars.get(i) == Some(&first) && chars.get(i + 1) == Some(&second)
}

fn is_escaped(chars: &[char], i: usize) -> bool {
    chars
        .iter()
        .take(i)
        .rev()
        .take_while(|&&ch| ch == '\\')
        .count()
        % 2
        == 1
}

fn starts_char_literal(chars: &[char], i: usize) -> bool {
    // A backslash introduces an escape of variable width, including
    // Unicode escapes with braces. A lifetime cannot begin this way.
    chars.get(i + 1) == Some(&'\\') || chars.get(i + 2) == Some(&'\'')
}

fn raw_string_opens_at(chars: &[char], i: usize) -> Option<(usize, usize)> {
    let mut cursor = match (chars.get(i), chars.get(i + 1)) {
        (Some('b'), Some('r')) => i + 2,
        (Some('r'), _) => i + 1,
        _ => return None,
    };

    let hash_start = cursor;
    while chars.get(cursor) == Some(&'#') {
        cursor += 1;
    }

    if chars.get(cursor) == Some(&'"') {
        let hashes = cursor - hash_start;
        Some((cursor - i + 1, hashes))
    } else {
        None
    }
}

fn raw_string_closes_at(chars: &[char], i: usize, hashes: usize) -> bool {
    chars.get(i) == Some(&'"') && (0..hashes).all(|offset| chars.get(i + 1 + offset) == Some(&'#'))
}
