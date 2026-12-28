//! Shared Rust signature and body boundaries over masked source lines.

use super::control_flow::Header;

#[derive(Default)]
pub(crate) struct Boundary {
    header: Header,
    depth: usize,
}

/// The body includes its braces. A terminal semicolon has a remainder
/// but no body. An unfinished header has neither.
pub(crate) struct Fragment<'a> {
    pub(crate) body: Option<&'a str>,
    pub(crate) remainder: Option<&'a str>,
}

impl Boundary {
    pub(super) fn in_body(&self) -> bool {
        self.depth != 0
    }

    pub(crate) fn consume<'a>(&mut self, line: &'a str) -> Fragment<'a> {
        let mut start = self.in_body().then_some(0);
        let mut previous = None;
        for (offset, ch) in line.char_indices() {
            if self.in_body() {
                match ch {
                    '{' => self.depth += 1,
                    '}' => self.depth -= 1,
                    _ => {}
                }
            } else if self.header.ends_at(ch, previous) {
                if ch == ';' {
                    return Fragment {
                        body: None,
                        remainder: line.get(offset + 1..),
                    };
                }
                start = Some(offset);
                self.depth = 1;
            }
            if let Some(first) = start
                && !self.in_body()
            {
                // The closing brace is a single ASCII byte.
                let (end, remainder) = line.split_at(offset + 1);
                return Fragment {
                    body: end.get(first..),
                    remainder: Some(remainder),
                };
            }
            previous = Some(ch);
        }
        Fragment {
            body: start.and_then(|first| line.get(first..)),
            remainder: None,
        }
    }
}
