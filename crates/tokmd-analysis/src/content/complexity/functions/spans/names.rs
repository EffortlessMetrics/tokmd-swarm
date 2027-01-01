//! Function name extraction helpers.

/// Extract function name from the line where function starts.
pub(in crate::content::complexity) fn extract_function_name(
    lines: &[&str],
    start_line: usize,
    lang: &str,
) -> String {
    let line = lines.get(start_line).unwrap_or(&"");

    match lang {
        "rust" | "rs" => {
            if let Some(name) = crate::source_complexity::rust_function_name(line) {
                return name.to_owned();
            }
        }
        "python" | "py" => {
            if let Some((_, after_def)) = line.split_once("def ") {
                return extract_identifier(after_def);
            }
        }
        "javascript" | "js" | "typescript" | "ts" | "jsx" | "tsx" => {
            if let Some(name) = crate::content::complexity::js_exports::export_name(line) {
                return name.to_owned();
            }
            if let Some((_, after_func)) = line.split_once("function ") {
                return extract_identifier(after_func);
            }
            if let Some((_, after_const)) = line.split_once("const ") {
                return extract_identifier(after_const);
            }
            if let Some((_, after_let)) = line.split_once("let ") {
                return extract_identifier(after_let);
            }
            let trimmed = line.trim();
            if let Some((before_paren, _)) = trimmed.split_once('(') {
                let words: Vec<&str> = before_paren.split_whitespace().collect();
                if let Some(last) = words.last() {
                    return (*last).to_string();
                }
            }
        }
        "go" => {
            if let Some((_, after_func)) = line.split_once("func ") {
                return extract_identifier(after_func);
            }
        }
        _ => {}
    }

    "unknown".to_string()
}

/// Extract identifier from start of string.
fn extract_identifier(s: &str) -> String {
    let mut name = String::new();
    let mut started = false;

    for ch in s.chars() {
        if !started {
            if ch.is_alphabetic() || ch == '_' {
                started = true;
                name.push(ch);
            }
        } else if ch.is_alphanumeric() || ch == '_' {
            name.push(ch);
        } else {
            break;
        }
    }

    if name.is_empty() {
        "unknown".to_string()
    } else {
        name
    }
}
