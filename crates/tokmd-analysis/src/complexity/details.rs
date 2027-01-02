//! Function-level complexity detail extraction.

use tokmd_analysis_types::FunctionComplexityDetail;

use super::map_language_for_complexity;

mod c_style;
mod go;
mod javascript;
mod python;
mod rust;

pub(super) use c_style::detect_fn_spans_c_style;
pub(super) use go::detect_fn_spans_go;
pub(super) use javascript::detect_fn_spans_js;
pub(super) use python::detect_fn_spans_python;
pub(super) use rust::detect_fn_spans_rust;

pub(super) fn extract_function_details(lang: &str, text: &str) -> Vec<FunctionComplexityDetail> {
    let mapped_lang = map_language_for_complexity(lang);
    let source = crate::content::complexity::CodeLines::new(text, mapped_lang);
    let lines = source.lines();

    let fn_spans: Vec<(usize, usize, String)> = match mapped_lang {
        "rust" => detect_fn_spans_rust(&lines),
        "javascript" => detect_fn_spans_js(&lines),
        "typescript" | "jsx" | "tsx" => javascript::detect_js_spans(&lines, mapped_lang),
        "python" => detect_fn_spans_python(&lines),
        "go" => detect_fn_spans_go(&lines),
        "c" | "c++" | "java" | "c#" | "php" => detect_fn_spans_c_style(&lines),
        _ => Vec::new(),
    };

    fn_spans
        .into_iter()
        .filter_map(|(start, end, name)| {
            let body = lines.get(start..=end)?;
            let signature = *body.first()?;
            let length = body.len();
            let fn_text = body.join("\n");
            let (cyclomatic, cognitive) = if mapped_lang == "rust" {
                crate::content::complexity::rust_body_scores(body)
            } else {
                let cognitive = crate::content::complexity::estimate_cognitive_complexity(
                    &fn_text,
                    mapped_lang,
                );
                (
                    estimate_cyclomatic_inline(mapped_lang, &fn_text),
                    cognitive.total,
                )
            };
            let cognitive = Some(cognitive);

            let nesting_result =
                crate::content::complexity::analyze_nesting_depth(&fn_text, mapped_lang);
            let max_nesting = if nesting_result.max_depth > 0 {
                Some(nesting_result.max_depth)
            } else {
                None
            };

            let param_count = if mapped_lang == "rust" {
                rust::parameter_count(&fn_text, &name)
            } else {
                let count = if mapped_lang == "go" {
                    count_go_params(signature)
                } else {
                    count_params(signature)
                };
                (count > 0).then_some(count)
            };

            Some(FunctionComplexityDetail {
                name,
                line_start: start + 1,
                line_end: end + 1,
                length,
                cyclomatic,
                cognitive,
                max_nesting,
                param_count,
            })
        })
        .collect()
}

fn find_brace_end_at(lines: &[&str], start_line: usize) -> Option<usize> {
    let mut depth: usize = 0;
    let mut found_open = false;
    for (i, line) in lines.iter().enumerate().skip(start_line) {
        for ch in line.chars() {
            if ch == '{' {
                depth += 1;
                found_open = true;
            } else if ch == '}' {
                depth = depth.saturating_sub(1);
                if found_open && depth == 0 {
                    return Some(i);
                }
            }
        }
    }
    None
}

fn count_params(line: &str) -> usize {
    if let Some((_, rest)) = line.split_once('(')
        && let Some((params, _)) = rest.split_once(')')
        && !params.trim().is_empty()
    {
        return params.split(',').count();
    }
    0
}

fn count_go_params(line: &str) -> usize {
    let trimmed = line.trim_start();
    let after_func = trimmed.strip_prefix("func").unwrap_or(trimmed).trim_start();
    let after_receiver = if let Some(rest) = after_func.strip_prefix('(') {
        match rest.split_once(')') {
            Some((_, rest)) => rest.trim_start(),
            None => after_func,
        }
    } else {
        after_func
    };
    count_params(after_receiver)
}

fn estimate_cyclomatic_inline(lang: &str, text: &str) -> usize {
    let mut complexity = 1usize;
    let keywords: &[&str] = match lang {
        "javascript" | "typescript" | "jsx" | "tsx" => {
            &["if ", "case ", "while ", "for ", "?", "&&", "||", "catch "]
        }
        "python" => &["if ", "elif ", "while ", "for ", "except ", " and ", " or "],
        "go" => &["if ", "case ", "for ", "select ", "&&", "||"],
        "c" | "c++" | "java" | "c#" | "php" => {
            &["if ", "case ", "while ", "for ", "?", "&&", "||", "catch "]
        }
        _ => &[],
    };
    let lower = text.to_lowercase();
    for keyword in keywords {
        complexity += lower.matches(keyword).count();
    }
    complexity
}
