//! Streaming Rust summaries for review gates, without the content preset.

use super::{
    RustCodeMask, RustControlFlow, RustFunctionComplexitySummary, boundary::Boundary,
    is_rust_fn_start,
};

struct Function {
    start_line: usize,
    boundary: Boundary,
    flow: RustControlFlow,
    complexity: u32,
}

impl Function {
    fn new(start_line: usize) -> Self {
        Self {
            start_line,
            boundary: Boundary::default(),
            flow: RustControlFlow::default(),
            complexity: 1,
        }
    }

    fn record(self, summary: &mut RustFunctionComplexitySummary, end_line: Option<usize>) {
        summary.function_count += 1;
        summary.total_complexity = summary.total_complexity.saturating_add(self.complexity);
        summary.max_complexity = summary.max_complexity.max(self.complexity);
        if let Some(end) = end_line {
            summary.max_function_length =
                summary.max_function_length.max(end - self.start_line + 1);
        }
    }
}

/// A signature may follow an opening impl block or a complete item on the
/// same line. Search only for a separate fn token with a valid name.
fn next_signature(line: &str) -> Option<&str> {
    line.match_indices("fn").find_map(|(offset, _)| {
        let (prefix, tail) = line.split_at(offset);
        let separate = prefix.is_empty()
            || prefix.ends_with(|ch: char| {
                ch.is_whitespace() || matches!(ch, '{' | '}' | ';' | ']' | ')')
            });
        (separate
            && tail.strip_prefix("fn")?.starts_with(char::is_whitespace)
            && is_rust_fn_start(tail))
        .then_some(tail)
    })
}

pub(super) fn analyze(content: &str) -> RustFunctionComplexitySummary {
    let mut summary = RustFunctionComplexitySummary {
        total_complexity: 0,
        max_complexity: 0,
        function_count: 0,
        max_function_length: 0,
    };
    let mut mask = RustCodeMask::default();
    let mut lines = content
        .lines()
        .enumerate()
        .map(|(index, line)| (index, mask.code_only_line(line)))
        .filter(|(_, code)| !code.trim().is_empty())
        .peekable();
    let mut pending = None;

    while let Some((index, code)) = lines.next() {
        let mut rest = code.as_ref();
        while !rest.is_empty() {
            let mut function = if let Some(function) = pending.take() {
                function
            } else {
                let Some(signature) = next_signature(rest) else {
                    break;
                };
                rest = signature;
                Function::new(index)
            };

            let part = function.boundary.consume(rest);
            if let Some(body) = part.body {
                // A masked comment or blank line must not hide the token
                // following a line-ending operator. Buffer at most one line.
                let next = lines.peek().map_or("", |(_, next)| next.as_ref());
                let decisions = function.flow.cyclomatic(body, &[next]);
                function.complexity = function
                    .complexity
                    .saturating_add(u32::try_from(decisions).unwrap_or(u32::MAX));
            }
            let Some(remainder) = part.remainder else {
                pending = Some(function);
                break;
            };
            if part.body.is_some() {
                function.record(&mut summary, Some(index));
            }
            rest = remainder;
        }
    }
    if let Some(function) = pending
        && function.boundary.in_body()
    {
        function.record(&mut summary, None);
    }
    summary
}
