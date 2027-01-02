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
            if let Some(name) = js_function_name(line) {
                return name;
            }
        }
        "go" => {
            if let Some((_, after_func)) = line.split_once("func ") {
                let after_func = after_func.trim_start();
                let after_func = if let Some(rest) = after_func.strip_prefix('(') {
                    match rest.split_once(')') {
                        Some((_, rest)) => rest.trim_start(),
                        None => after_func,
                    }
                } else {
                    after_func
                };
                return extract_identifier(after_func);
            }
        }
        _ => {}
    }

    "unknown".to_string()
}

fn js_function_name(line: &str) -> Option<String> {
    if let Some(name) = crate::content::complexity::js_exports::export_name(line) {
        return Some(name.to_owned());
    }
    for prefix in ["function ", "const ", "let "] {
        if let Some((_, rest)) = line.split_once(prefix) {
            return Some(extract_identifier(rest));
        }
    }
    let (before, _) = line.split_once('(')?;
    before.split_whitespace().next_back().map(str::to_owned)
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
