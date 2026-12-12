//! Cyclomatic scoring and risk classification for complexity reports.

use tokmd_analysis_types::ComplexityRisk;

pub(super) fn estimate_cyclomatic(lang: &str, text: &str) -> usize {
    let mut complexity = 1usize;

    let keywords: &[&str] = match lang.to_lowercase().as_str() {
        "rust" => return rust_file_estimate(text),
        "javascript" | "typescript" => {
            &["if ", "case ", "while ", "for ", "?", "&&", "||", "catch "]
        }
        "python" => &["if ", "elif ", "while ", "for ", "except ", " and ", " or "],
        "go" => &["if ", "case ", "for ", "select ", "&&", "||"],
        "c" | "c++" | "java" | "c#" | "php" => {
            &["if ", "case ", "while ", "for ", "?", "&&", "||", "catch "]
        }
        "ruby" => &[
            "if ", "elsif ", "unless ", "while ", "until ", "for ", "when ", "rescue ", " and ",
            " or ",
        ],
        _ => &[],
    };

    let lower = text.to_lowercase();
    for keyword in keywords {
        complexity += lower.matches(keyword).count();
    }

    complexity
}

/// Used only when there are declarations or a clipped body but no complete
/// function spans. Keep the file-level base and keyword weights while
/// masking literals and comments in the same order as the function scorer.
fn rust_file_estimate(text: &str) -> usize {
    use crate::content::complexity::{CodeLines, rust_control_flow, rust_try_operators};

    let source = CodeLines::new(text, "rust");
    let lines = source.lines();
    let mut lines = lines.iter();
    let mut score = 1;
    while let Some(code) = lines.next() {
        score += rust_control_flow(code, lines.as_slice());
        score += code.matches("&&").count();
        score += code.matches("||").count();
        score += rust_try_operators(code, lines.as_slice());
    }
    score
}

pub(super) fn classify_risk_extended(
    function_count: usize,
    max_function_length: usize,
    cyclomatic: usize,
    cognitive: Option<usize>,
    max_nesting: Option<usize>,
) -> ComplexityRisk {
    let mut score = 0;

    if function_count > 50 {
        score += 2;
    } else if function_count > 20 {
        score += 1;
    }

    if max_function_length > 100 {
        score += 3;
    } else if max_function_length > 50 {
        score += 2;
    } else if max_function_length > 25 {
        score += 1;
    }

    if cyclomatic > 50 {
        score += 3;
    } else if cyclomatic > 20 {
        score += 2;
    } else if cyclomatic > 10 {
        score += 1;
    }

    if let Some(cog) = cognitive {
        if cog > 100 {
            score += 3;
        } else if cog > 50 {
            score += 2;
        } else if cog > 25 {
            score += 1;
        }
    }

    if let Some(nesting) = max_nesting {
        if nesting > 8 {
            score += 3;
        } else if nesting > 5 {
            score += 2;
        } else if nesting > 4 {
            score += 1;
        }
    }

    match score {
        0..=1 => ComplexityRisk::Low,
        2..=4 => ComplexityRisk::Moderate,
        5..=7 => ComplexityRisk::High,
        _ => ComplexityRisk::Critical,
    }
}
