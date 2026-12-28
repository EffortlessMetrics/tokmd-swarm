//! Single-pass Rust boundaries for function lengths, file scores and details.

use super::FunctionSpan;
use crate::source_complexity::boundary::Boundary;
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
/// Returns how many of the visited functions are declarations.
pub(crate) fn visit_rust_functions(
    lines: &[&str],
    mut visit: impl FnMut(usize, Option<usize>, &str),
) -> usize {
    let mut declarations = 0;
    let mut pending = None;
    let mut cursor = Boundary::default();

    for (index, &line) in lines.iter().enumerate() {
        if pending.is_none() {
            let Some(name) = rust_function_name(line) else {
                continue;
            };
            pending = Some((index, name));
        }

        let part = cursor.consume(line);
        if part.remainder.is_some()
            && let Some((start, name)) = pending.take()
        {
            declarations += usize::from(part.body.is_none());
            visit(start, part.body.is_some().then_some(index), name);
            cursor = Boundary::default();
        }
    }
    if let Some((start, name)) = pending {
        visit(start, None, name);
    }
    declarations
}
