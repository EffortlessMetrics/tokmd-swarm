use crate::complexity::functions::visit_rust_functions;

pub(in crate::complexity) fn detect_fn_spans_rust(lines: &[&str]) -> Vec<(usize, usize, String)> {
    let mut spans = Vec::new();
    visit_rust_functions(lines, |start, end, signature| {
        if let Some(end) = end {
            spans.push((start, end, extract_rust_fn_name(signature)));
        }
    });
    spans
}

fn extract_rust_fn_name(line: &str) -> String {
    if let Some((_, after)) = line.split_once("fn ") {
        let name: String = after
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            return name;
        }
    }
    "<unknown>".to_string()
}
