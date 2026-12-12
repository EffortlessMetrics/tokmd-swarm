//! Rust function boundaries for the file summary and optional detail rows.

use crate::source_complexity::{RustCodeMask, is_rust_fn_start};

pub(in crate::complexity) fn count_rust_functions(lines: &[&str]) -> (usize, usize) {
    let mut count = 0;
    let mut max_len = 0;
    visit_rust_functions(lines, |start, end, _| {
        count += 1;
        if let Some(end) = end {
            max_len = max_len.max(end - start + 1);
        }
    });
    (count, max_len)
}

/// Visit each outer function once. A declaration or a truncated body contributes
/// to the count but has no complete span from which to compute detail metrics.
pub(in crate::complexity) fn visit_rust_functions(
    lines: &[&str],
    mut visit: impl FnMut(usize, Option<usize>, &str),
) {
    let mut mask = RustCodeMask::default();
    let mut pending = None;
    let mut depth = 0usize;
    let mut header_depth = 0usize;

    for (index, line) in lines.iter().enumerate() {
        let code = mask.code_only_line(line);
        if pending.is_none() {
            if !is_rust_fn_start(code.trim()) {
                continue;
            }
            pending = Some((index, code.clone()));
        }
        for byte in code.bytes() {
            match byte {
                // A semicolon in an array type belongs to the signature.
                b'(' | b'[' if depth == 0 => header_depth += 1,
                b')' | b']' if depth == 0 => header_depth = header_depth.saturating_sub(1),
                b';' if depth == 0 && header_depth == 0 => {
                    if let Some((start, signature)) = pending.take() {
                        visit(start, None, &signature);
                    }
                    break;
                }
                b'{' if header_depth == 0 => depth += 1,
                b'}' if depth > 0 => {
                    depth -= 1;
                    if depth == 0 {
                        if let Some((start, signature)) = pending.take() {
                            visit(start, Some(index), &signature);
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    if let Some((start, signature)) = pending {
        visit(start, None, &signature);
    }
}
