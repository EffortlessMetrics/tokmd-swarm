//! JavaScript and TypeScript function span detection for complexity details.

use super::find_brace_end_at;
use crate::content::complexity::js_exports::Exports;

pub(in crate::complexity) fn detect_fn_spans_js(lines: &[&str]) -> Vec<(usize, usize, String)> {
    detect_js_spans(lines, "javascript")
}

pub(super) fn detect_js_spans(lines: &[&str], language: &str) -> Vec<(usize, usize, String)> {
    let mut spans = Vec::new();
    let mut exports = Exports::new(language, lines);
    let mut i = 0;
    while let Some(line) = lines.get(i) {
        let trimmed = line.trim();
        if let Some(export) = exports.at(lines, i) {
            if let Some(name) = export.name {
                spans.push((i, export.end, name.to_owned()));
            }
            i = export.end + 1;
            continue;
        }
        let is_fn = trimmed.starts_with("function ")
            || trimmed.starts_with("async function ")
            || trimmed.starts_with("export function ")
            || trimmed.starts_with("export async function ")
            || trimmed.contains("=> {");
        if is_fn && !trimmed.starts_with("//") {
            let name = extract_js_fn_name(trimmed);
            let start = i;
            if let Some(end) = find_brace_end_at(lines, i) {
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

fn extract_js_fn_name(line: &str) -> String {
    if let Some((_, after)) = line.split_once("function ") {
        let name: String = after
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
            .collect();
        if !name.is_empty() {
            return name;
        }
    }
    if let Some((before, _)) = line.split_once('(') {
        let name: String = before
            .trim()
            .chars()
            .rev()
            .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if !name.is_empty() {
            return name;
        }
    }
    "<anonymous>".to_string()
}
