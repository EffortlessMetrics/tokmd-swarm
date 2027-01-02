//! Brace-delimited function span helpers.

use super::patterns::LinePattern;

use super::FunctionSpan;

/// Detect Go functions using brace-delimited bodies.
pub(super) fn detect_brace_functions(lines: &[&str], pattern: &LinePattern) -> Vec<FunctionSpan> {
    let mut spans = Vec::new();
    let mut i = 0;

    while let Some(line) = lines.get(i) {
        if pattern.is_match(line) {
            let start = i;
            if let Some(end) = find_go_brace_end(lines, i) {
                spans.push(FunctionSpan {
                    start_line: start,
                    end_line: end,
                });
                i = end + 1;
            } else {
                // No body found (declaration-only function, malformed header) -- skip.
                i += 1;
            }
        } else {
            i += 1;
        }
    }

    spans
}

/// Find the closing brace for a Go function starting at `start_line`.
///
/// A declaration without a body must not borrow the next declaration's body.
pub(super) fn find_go_brace_end(lines: &[&str], start_line: usize) -> Option<usize> {
    let mut brace_count: usize = 0;
    let mut found_open = false;

    for (i, line) in lines.iter().enumerate().skip(start_line) {
        if i > start_line && !found_open && starts_go_declaration(line) {
            return None;
        }
        for ch in line.chars() {
            if ch == '{' {
                brace_count += 1;
                found_open = true;
            } else if ch == '}' {
                brace_count = brace_count.saturating_sub(1);
                if found_open && brace_count == 0 {
                    return Some(i);
                }
            }
        }
    }

    None
}

fn starts_go_declaration(line: &str) -> bool {
    let trimmed = line.trim_start();
    ["func ", "type ", "var ", "const ", "package ", "import "]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

/// Find the closing brace for a function starting at `start_line`.
///
/// Returns `None` if no opening brace is found, such as trait method
/// signatures, extern declarations, or abstract methods.
pub(super) fn find_brace_end(lines: &[&str], start_line: usize) -> Option<usize> {
    let mut brace_count: usize = 0;
    let mut found_open = false;

    for (i, line) in lines.iter().enumerate().skip(start_line) {
        for ch in line.chars() {
            if ch == '{' {
                brace_count += 1;
                found_open = true;
            } else if ch == '}' {
                brace_count = brace_count.saturating_sub(1);
                if found_open && brace_count == 0 {
                    return Some(i);
                }
            }
        }
    }

    None
}
