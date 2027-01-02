//! Go function span detection for complexity details.

pub(in crate::complexity) fn detect_fn_spans_go(lines: &[&str]) -> Vec<(usize, usize, String)> {
    let mut spans = Vec::new();
    let mut i = 0;
    while let Some(line) = lines.get(i) {
        let trimmed = line.trim();
        if trimmed.starts_with("func ") {
            let name = extract_go_fn_name(trimmed);
            let start = i;
            if let Some(end) = find_go_brace_end_at(lines, i) {
                spans.push((start, end, name));
                i = end + 1;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    spans
}

fn find_go_brace_end_at(lines: &[&str], start_line: usize) -> Option<usize> {
    let mut depth: usize = 0;
    let mut found_open = false;
    for (i, line) in lines.iter().enumerate().skip(start_line) {
        if i > start_line && !found_open && starts_go_declaration(line) {
            return None;
        }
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

fn starts_go_declaration(line: &str) -> bool {
    let trimmed = line.trim_start();
    ["func ", "type ", "var ", "const ", "package ", "import "]
        .iter()
        .any(|prefix| trimmed.starts_with(prefix))
}

fn extract_go_fn_name(line: &str) -> String {
    if let Some((_, after)) = line.split_once("func ") {
        let after = if after.starts_with('(') {
            after
                .split_once(')')
                .map_or(after, |(_, rest)| rest.trim_start())
        } else {
            after
        };
        let name: String = after
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            return name;
        }
    }
    "<unknown>".to_string()
}
