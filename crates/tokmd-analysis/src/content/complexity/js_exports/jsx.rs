//! Skip JSX text, including apostrophes, URLs and comment-like prose.
//! Embedded expressions return to the normal JS token scanner.

use std::collections::HashSet;

pub(super) struct Markup<'a> {
    stack: Vec<Part>,
    closings: HashSet<&'a [u8]>,
}

enum Part {
    Tag(usize),
    Text,
    Closing,
    Expr(usize),
}

impl<'a> Markup<'a> {
    pub(super) fn new(lines: &[&'a str]) -> Self {
        // In TSX even a bare <T> can introduce a generic call signature.
        // Index possible closing names once, without copying source text.
        let closings = lines
            .iter()
            .flat_map(|line| line.split("</").skip(1))
            .map(|s| tag_name(s.as_bytes()))
            .collect();
        Self {
            stack: Vec::new(),
            closings,
        }
    }

    pub(super) fn outside_code(&self) -> bool {
        matches!(
            self.stack.last(),
            Some(Part::Tag(_) | Part::Text | Part::Closing)
        )
    }

    // Consume only markup. Keep the braces around embedded JS visible
    // to the enclosing function, and let the caller process quotes in tags.
    pub(super) fn skip(&mut self, ch: u8, tail: &[u8], expression: bool) -> bool {
        match self.stack.last_mut() {
            Some(Part::Closing) => {
                if ch == b'>' {
                    self.stack.pop();
                }
            }
            // A component can take type arguments, as in <Select<Item> />.
            Some(Part::Tag(depth)) if ch == b'<' => *depth += 1,
            Some(Part::Tag(depth)) if ch == b'>' && *depth > 0 => *depth -= 1,
            Some(part @ Part::Tag(_)) => match ch {
                b'/' if tail.starts_with(b">") => *part = Part::Closing,
                b'>' => *part = Part::Text,
                b'{' => return self.begin_expression(),
                b'\'' | b'"' => return false,
                _ => {}
            },
            Some(part @ Part::Text) => match ch {
                b'<' if tail.starts_with(b"/") => *part = Part::Closing,
                b'<' => self.stack.push(Part::Tag(0)),
                b'{' => return self.begin_expression(),
                _ => {}
            },
            Some(Part::Expr(depth)) if ch == b'{' => {
                *depth += 1;
                return false;
            }
            Some(Part::Expr(depth)) if ch == b'}' => {
                *depth -= 1;
                if *depth == 0 {
                    self.stack.pop();
                }
                return false;
            }
            _ if ch == b'<' && expression && starts_tag(tail, &self.closings) => {
                self.stack.push(Part::Tag(0))
            }
            _ => return false,
        }
        true
    }

    fn begin_expression(&mut self) -> bool {
        self.stack.push(Part::Expr(1));
        false
    }
}

fn tag_name(tail: &[u8]) -> &[u8] {
    tail.split(|ch| {
        !ch.is_ascii_alphanumeric() && !matches!(*ch, b'_' | b'$' | b'.' | b':' | b'-' | 128..)
    })
    .next()
    .unwrap_or_default()
}

fn starts_tag(tail: &[u8], closings: &HashSet<&[u8]>) -> bool {
    if tail.starts_with(b">") {
        return true;
    }
    let name = tag_name(tail);
    if name.is_empty() {
        return false;
    }
    let rest = tail
        .strip_prefix(name)
        .unwrap_or_default()
        .trim_ascii_start();
    // Generic arrows can use <T,>, <T = U> or <T extends U>.
    if rest.starts_with(b",") || rest.starts_with(b"=") || rest.starts_with(b"extends ") {
        return false;
    }
    !rest.starts_with(b">") || closings.contains(name)
}
