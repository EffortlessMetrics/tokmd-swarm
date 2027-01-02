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

/// Count written parameters on the same masked span used for Rust scores.
/// A method receiver occupies one slot. Leave cfg and macros unexpanded.
pub(super) fn parameter_count(source: &str, name: &str) -> Option<usize> {
    let signature = crate::source_complexity::rust_signature(source)?;
    let tail = signature.strip_prefix(name)?.trim_start_matches(rust_space);
    let mut input = tail.chars();
    let mut stack = Vec::new();

    // Bounds such as F: Fn(A, B) may precede the parameter list.
    if tail.starts_with('<') {
        skip_group(input.next()?, &mut input, &mut stack)?;
    }
    if input.find(|&c| !rust_space(c))? != '(' {
        return None;
    }
    count_list(input, &mut stack)
}

// Rust follows Unicode Pattern_White_Space. In particular, the two
// directional marks are whitespace in source but not for str::trim.
fn rust_space(ch: char) -> bool {
    matches!(
        ch,
        '\t'..='\r' | ' ' | '\u{85}' | '\u{200e}' | '\u{200f}' | '\u{2028}' | '\u{2029}'
    )
}

fn count_list(mut input: std::str::Chars<'_>, stack: &mut Vec<char>) -> Option<usize> {
    let mut count = 0;
    let mut occupied = false;
    while let Some(ch) = input.next() {
        match ch {
            ')' => return (count != 0).then_some(count),
            ',' if occupied => occupied = false,
            ',' | ';' | ']' | '}' => return None,
            _ if rust_space(ch) => {}
            _ => {
                count += usize::from(!occupied);
                occupied = true;
                skip_group(ch, &mut input, stack)?;
            }
        }
    }
    None
}

fn closing(ch: char, angles: bool) -> Option<char> {
    match ch {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '<' if angles => Some('>'),
        _ => None,
    }
}

/// Consume a tuple, attribute, type argument list or macro group as one unit.
/// Inside (), [] and {} all commas are already hidden, so < may be a shift
/// or comparison. Balance angle brackets only at the type argument level.
fn skip_group(start: char, input: &mut std::str::Chars<'_>, stack: &mut Vec<char>) -> Option<()> {
    stack.extend(closing(start, true));
    let mut previous = None;
    while let Some(&expected) = stack.last() {
        let ch = input.next()?;
        match (ch, previous.replace(ch)) {
            ('>', Some('-')) => {}
            _ if ch == expected => {
                stack.pop();
            }
            (')' | ']' | '}', _) => return None,
            _ => stack.extend(closing(ch, expected == '>')),
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::super::extract_function_details;

    fn counts(source: &str) -> Vec<(String, Option<usize>)> {
        extract_function_details("Rust", source)
            .into_iter()
            .map(|f| (f.name, f.param_count))
            .collect()
    }

    #[test]
    fn rust_pattern_whitespace_does_not_supply_parameters() {
        let source = concat!(
            "fn two\u{200e}(a: u8, b: u8) {}\n",
            "fn empty(\u{200f}) {}\n",
            "fn one(x: u8,\u{200e}) {}\n",
            "fn generic<T>\u{200f}(value: T,) {}\n",
        );
        assert_eq!(
            counts(source),
            [
                ("two".into(), Some(2)),
                ("empty".into(), None),
                ("one".into(), Some(1)),
                ("generic".into(), Some(1)),
            ]
        );
    }

    #[test]
    fn incomplete_or_mismatched_parameter_lists_have_no_count() {
        for signature in [
            "fn f(a: u8",
            "fn f(x: (u8, u8])",
            "fn f(x: Pair<A, B)",
            "fn f<T: Fn(u8) -> u8(x: T) {}",
            "fn f(,x: u8) {}",
            "fn f(x: u8,,) {}",
        ] {
            assert_eq!(super::parameter_count(signature, "f"), None, "{signature}");
        }
    }

    #[test]
    fn formatting_does_not_change_the_number_of_written_parameters() {
        for code in [
            "fn sample(a: i32, b: i32) {}",
            "fn sample(a: i32, b: i32,) {}",
            "fn sample(\n a: i32,\n b: i32,\n) {}",
            "fn sample\n(\n a: i32,\n b: i32\n) {}",
            "fn sample(/* x, ) */ a: i32, // ),\n b: i32, /* , */) {}",
        ] {
            assert_eq!(counts(code), [("sample".into(), Some(2))], "{code}");
        }
    }

    #[test]
    fn commas_in_patterns_types_and_callback_bounds_stay_in_one_parameter() {
        let code = r#"
fn error(err: String, inputs: &[(&str, &str, &Path)]) -> String { err }
pub(super) fn call<F: Fn(u8, u8) -> (u8, u8), T>(
    (a, b): (u8, u8),
    values: Result<Vec<(T, T)>, Box<dyn Fn(T, T) -> Result<T, T>>>,
    f: F,
    callback: fn(u8, u8) -> u8,
) {}
fn token<'a, T>(x: <T as Trait<'a, T>>::Item, y: &'a T) {}
"#;
        assert_eq!(
            counts(code),
            [
                ("error".into(), Some(2)),
                ("call".into(), Some(4)),
                ("token".into(), Some(2)),
            ],
        );
    }

    #[test]
    fn macro_inputs_constants_and_attributes_do_not_supply_separators() {
        let code = r##"
fn mixed<const N: usize>(
    #[doc = "not ), a, parameter"] items: [u8; 1 << 2],
    values: Table<{ if N > 1 { N } else { 1 } }, u8>,
    item: pair!(A, B),
    last: u8,
) {}
"##;
        assert_eq!(counts(code), [("mixed".into(), Some(4))]);
    }

    #[test]
    fn receiver_is_counted_and_empty_or_declared_lists_stay_distinct() {
        let code = r#"
trait Example {
    fn declared(a: i32, b: i32);
    fn r#match(
        &self,
        f: impl FnOnce() -> Result<(), ()>,
    ) {}
    fn empty<T: Fn(u8, u8)>() -> (u8, u8) { (1, 2) }
}
pub(crate)fn café() { let _ = call(1, 2); }
"#;
        assert_eq!(
            counts(code),
            [
                ("r#match".into(), Some(2)),
                ("empty".into(), None),
                ("café".into(), None),
            ],
        );
    }
}
