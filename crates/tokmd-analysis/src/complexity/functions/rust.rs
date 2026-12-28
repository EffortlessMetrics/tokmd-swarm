//! Rust function boundaries for the file summary and optional detail rows.

use crate::content::complexity::visit_rust_functions;

/// Returns the function count, the longest body and the declarations without a body.
pub(in crate::complexity) fn count_rust_functions(lines: &[&str]) -> (usize, usize, usize) {
    let mut count = 0;
    let mut max_len = 0;
    let declarations = visit_rust_functions(lines, |start, end, _| {
        count += 1;
        if let Some(end) = end {
            max_len = max_len.max(end - start + 1);
        }
    });
    (count, max_len, declarations)
}
