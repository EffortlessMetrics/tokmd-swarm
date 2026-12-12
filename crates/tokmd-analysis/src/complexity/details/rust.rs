use crate::content::complexity::visit_rust_functions;

pub(in crate::complexity) fn detect_fn_spans_rust(lines: &[&str]) -> Vec<(usize, usize, String)> {
    let mut spans = Vec::new();
    visit_rust_functions(lines, |start, end, name| {
        if let Some(end) = end {
            spans.push((start, end, name.to_owned()));
        }
    });
    spans
}
