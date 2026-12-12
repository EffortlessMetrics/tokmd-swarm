//! Brace- and indentation-based nesting depth heuristics.

use super::super::shared::{get_indent, is_comment_line};
use super::NestingAnalysis;
use crate::source_complexity::RustCodeMask;

/// Analyze brace-based nesting depth.
pub(super) fn analyze_brace_depth(lines: &[&str], lang: &str) -> NestingAnalysis {
    let mut current_depth = 0usize;
    let mut max_depth = 0usize;
    let mut max_depth_lines: Vec<usize> = Vec::new();
    let mut total_depth = 0usize;
    let mut counted_lines = 0usize;

    let mut rust = matches!(lang, "rust" | "rs").then(RustCodeMask::default);
    for (i, line) in lines.iter().enumerate() {
        let masked;
        let code = if let Some(mask) = &mut rust {
            masked = mask.code_only_line(line);
            if masked.trim().is_empty() && !line.trim().is_empty() {
                continue;
            }
            masked.as_ref()
        } else if is_comment_line(line.trim(), lang) {
            continue;
        } else {
            line
        };

        // Include the depth on entry, then follow braces in source order.
        // Sibling blocks on a single line never nest inside one another.
        let mut peak = current_depth;
        for byte in code.bytes() {
            match byte {
                b'{' => {
                    current_depth += 1;
                    peak = peak.max(current_depth);
                }
                b'}' => current_depth = current_depth.saturating_sub(1),
                _ => {}
            }
        }
        record_depth(peak, i + 1, &mut max_depth, &mut max_depth_lines);
        total_depth += current_depth;
        counted_lines += 1;
    }

    let avg_depth = if counted_lines > 0 {
        total_depth as f64 / counted_lines as f64
    } else {
        0.0
    };

    NestingAnalysis {
        max_depth,
        avg_depth,
        max_depth_lines,
    }
}

/// Analyze indentation-based nesting depth (Python).
pub(super) fn analyze_indentation_depth(lines: &[&str]) -> NestingAnalysis {
    let mut max_depth = 0usize;
    let mut max_depth_lines: Vec<usize> = Vec::new();
    let mut total_depth = 0usize;
    let mut counted_lines = 0usize;

    // Detect indentation unit (2 or 4 spaces, or tab)
    let indent_unit = detect_indent_unit(lines);

    for (i, line) in lines.iter().enumerate() {
        if line.trim().is_empty() || line.trim().starts_with('#') {
            continue;
        }

        let indent = get_indent(line);
        let depth = indent.checked_div(indent_unit).unwrap_or(0);

        record_depth(depth, i + 1, &mut max_depth, &mut max_depth_lines);
        total_depth += depth;
        counted_lines += 1;
    }

    let avg_depth = if counted_lines > 0 {
        total_depth as f64 / counted_lines as f64
    } else {
        0.0
    };

    NestingAnalysis {
        max_depth,
        avg_depth,
        max_depth_lines,
    }
}

/// Both callers visit each line exactly once, so ties are already unique and ordered.
fn record_depth(depth: usize, line: usize, maximum: &mut usize, lines: &mut Vec<usize>) {
    if depth > *maximum {
        *maximum = depth;
        lines.clear();
    }
    if depth == *maximum {
        lines.push(line);
    }
}

/// Detect the indentation unit used in Python code.
fn detect_indent_unit(lines: &[&str]) -> usize {
    for line in lines {
        if line.starts_with('\t') {
            // Tab-based indentation; treat as 1 unit
            return 1;
        }
        let indent = get_indent(line);
        if indent > 0 && indent <= 8 {
            return indent;
        }
    }
    4 // Default to 4 spaces
}
