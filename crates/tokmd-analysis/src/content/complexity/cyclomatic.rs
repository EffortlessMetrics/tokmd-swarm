//! Cyclomatic complexity estimation.
//!
//! This module owns decision-point scoring while sharing function span
//! detection and low-level source predicates with the parent complexity module.

mod scoring;

use super::functions;

/// Result of cyclomatic complexity analysis.
#[derive(Debug, Clone, PartialEq)]
pub struct CyclomaticComplexity {
    /// Sum of complexity across all detected functions.
    pub total_cc: usize,
    /// Maximum complexity of any single function.
    pub max_cc: usize,
    /// Average complexity per function.
    pub avg_cc: f64,
    /// Functions with complexity > 10 (considered high complexity).
    pub high_complexity_functions: Vec<HighComplexityFunction>,
    /// Number of functions detected.
    pub function_count: usize,
}

/// A function identified as having high cyclomatic complexity (CC > 10).
#[derive(Debug, Clone, PartialEq)]
pub struct HighComplexityFunction {
    /// Approximate name or identifier of the function.
    pub name: String,
    /// Line number where the function starts (1-indexed).
    pub line: usize,
    /// Cyclomatic complexity value.
    pub complexity: usize,
}

impl Default for CyclomaticComplexity {
    fn default() -> Self {
        Self {
            total_cc: 0,
            max_cc: 0,
            avg_cc: 0.0,
            high_complexity_functions: Vec::new(),
            function_count: 0,
        }
    }
}

/// Threshold for high complexity functions.
const HIGH_COMPLEXITY_THRESHOLD: usize = 10;

/// Estimate cyclomatic complexity of code content using pattern matching.
///
/// This is a heuristic approach that:
/// 1. Identifies functions via pattern matching
/// 2. Counts decision points within each function
/// 3. Calculates CC = 1 + decision_points for each function
///
/// # Arguments
/// * `content` - Source code as a string
/// * `language` - Language name (case-insensitive): "rust", "python", "javascript", etc.
///
/// # Returns
/// Cyclomatic complexity analysis results. Returns default (empty) results for
/// unsupported languages.
///
/// # Example
/// ```ignore
/// use crate::content::complexity::estimate_cyclomatic_complexity;
///
/// let rust_code = r#"
/// fn simple() {
///     println!("hello");
/// }
///
/// fn complex(x: i32) -> i32 {
///     if x > 0 {
///         if x > 10 {
///             return x * 2;
///         }
///         return x;
///     } else {
///         return 0;
///     }
/// }
/// "#;
///
/// let result = estimate_cyclomatic_complexity(rust_code, "rust");
/// assert_eq!(result.function_count, 2);
/// assert!(result.max_cc >= 2); // complex() has at least 2 decision points
/// ```
pub fn estimate_cyclomatic_complexity(content: &str, language: &str) -> CyclomaticComplexity {
    let summary = functions::summarize(
        content,
        language,
        functions::function_spans_for_language,
        scoring::calculate_cyclomatic_complexity,
        HIGH_COMPLEXITY_THRESHOLD,
        |name, line, complexity| HighComplexityFunction {
            name,
            line,
            complexity,
        },
    );
    CyclomaticComplexity {
        total_cc: summary.total,
        max_cc: summary.max,
        avg_cc: summary.avg,
        function_count: summary.function_count,
        high_complexity_functions: summary.high,
    }
}
