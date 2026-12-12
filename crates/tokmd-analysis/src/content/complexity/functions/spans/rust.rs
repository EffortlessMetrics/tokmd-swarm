//! Single-pass Rust boundaries for function lengths, file scores and details.

use super::FunctionSpan;
use crate::content::complexity::rust::Header;
use crate::source_complexity::rust_function_name;

pub(super) fn detect_rust_functions(lines: &[&str]) -> Vec<FunctionSpan> {
    let mut spans = Vec::new();
    visit_rust_functions(lines, |start_line, end, _| {
        if let Some(end_line) = end {
            spans.push(FunctionSpan {
                start_line,
                end_line,
            });
        }
    });
    spans
}

/// Lines have already been masked in source order by CodeLines. A declaration
/// or truncated body contributes to the inventory, but has no complete span
/// to score. Never restart a search at every declaration in a long trait.
pub(crate) fn visit_rust_functions(
    lines: &[&str],
    mut visit: impl FnMut(usize, Option<usize>, &str),
) {
    let mut pending = None;
    let mut cursor = Boundary::default();

    for (index, &line) in lines.iter().enumerate() {
        if pending.is_none() {
            let Some(name) = rust_function_name(line) else {
                continue;
            };
            pending = Some((index, name));
        }

        if let Some(complete) = cursor.consume(line)
            && let Some((start, name)) = pending.take()
        {
            visit(start, complete.then_some(index), name);
            cursor = Boundary::default();
        }
    }
    if let Some((start, name)) = pending {
        visit(start, None, name);
    }
}

#[derive(Default)]
struct Boundary {
    header: Header,
    body: usize,
}

impl Boundary {
    /// Some(false) is a terminating semicolon, Some(true) a complete body.
    fn consume(&mut self, line: &str) -> Option<bool> {
        let mut previous = None;
        for ch in line.chars() {
            if self.body > 0 {
                match ch {
                    '{' => self.body += 1,
                    '}' => {
                        self.body -= 1;
                        if self.body == 0 {
                            return Some(true);
                        }
                    }
                    _ => {}
                }
            } else if self.header.ends_at(ch, previous) {
                if ch == ';' {
                    return Some(false);
                }
                self.body = 1;
            }
            previous = Some(ch);
        }
        None
    }
}
