//! Single-pass Rust boundaries for function lengths, file scores and details.

use super::FunctionSpan;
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
    parameters: usize,
    generics: usize,
    const_braces: usize,
    body: usize,
}

impl Boundary {
    /// Some(false) is a terminating semicolon, Some(true) a complete body.
    fn consume(&mut self, line: &str) -> Option<bool> {
        let mut previous = None;
        for byte in line.bytes() {
            if self.body > 0 {
                match byte {
                    b'{' => self.body += 1,
                    b'}' => {
                        self.body -= 1;
                        if self.body == 0 {
                            return Some(true);
                        }
                    }
                    _ => {}
                }
            } else if self.const_braces > 0 {
                match byte {
                    b'{' => self.const_braces += 1,
                    b'}' => self.const_braces -= 1,
                    _ => {}
                }
            } else {
                match byte {
                    b'(' | b'[' => self.parameters += 1,
                    b')' | b']' => self.parameters = self.parameters.saturating_sub(1),
                    b'<' if self.parameters == 0 => self.generics += 1,
                    b'>' if self.parameters == 0 && previous != Some(b'-') => {
                        self.generics = self.generics.saturating_sub(1)
                    }
                    // Array lengths can contain semicolons. Const arguments can
                    // contain nested braces and comparisons inside the signature.
                    b'{' if self.parameters > 0 || self.generics > 0 => self.const_braces = 1,
                    b'{' => self.body = 1,
                    b';' if self.parameters == 0 && self.generics == 0 => return Some(false),
                    _ => {}
                }
            }
            previous = Some(byte);
        }
        None
    }
}
