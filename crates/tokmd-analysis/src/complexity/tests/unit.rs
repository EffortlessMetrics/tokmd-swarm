use super::risk::estimate_cyclomatic;
use super::*;

#[test]
fn test_count_rust_functions() {
    let code = r#"
fn simple() {
    println!("hello");
}

pub fn public_fn() {
    let x = 1;
    let y = 2;
}

pub async fn async_fn() {
    todo!()
}
"#;
    let lines: Vec<&str> = code.lines().collect();
    let (count, _max_len, _) = count_rust_functions(&lines);
    assert_eq!(count, 3);
}

#[test]
fn test_count_python_functions() {
    let code = r#"
def foo():
    pass

async def bar():
    await something()

def baz():
    x = 1
    y = 2
    return x + y
"#;
    let lines: Vec<&str> = code.lines().collect();
    let (count, _max_len) = count_python_functions(&lines);
    assert_eq!(count, 3);
}

#[test]
fn test_estimate_cyclomatic_rust() {
    let code = r#"
fn complex(x: i32) -> i32 {
    if x > 0 {
        if x > 10 {
            x * 2
        } else {
            x + 1
        }
    } else {
        match x {
            -1 => 0,
            _ => x.abs(),
        }
    }
}
"#;
    let cyclo = estimate_cyclomatic("rust", code);
    // Base 1 + 2 ifs + 1 match = 4
    assert_eq!(cyclo, 4);
}

#[test]
fn test_estimate_cyclomatic_rust_no_else_if_double_count() {
    // "else if" should only count once (as "if"), not as both "if" and "else if"
    let code = r#"
fn branchy(x: i32) -> i32 {
    if x > 0 {
        1
    } else if x < 0 {
        -1
    } else if x == 0 {
        0
    } else {
        42
    }
}
"#;
    let cyclo = estimate_cyclomatic("rust", code);
    // Base 1 + 3 ifs (the initial "if" + 2 "else if" each matched by "if ")
    assert_eq!(cyclo, 4);
}

#[test]
fn test_estimate_cyclomatic_js_no_switch_double_count() {
    // "switch" removed; only "case" contributes
    let code = r#"
function classify(x) {
    switch (x) {
        case 1: return "one";
        case 2: return "two";
        case 3: return "three";
        default: return "other";
    }
}
"#;
    let cyclo = estimate_cyclomatic("javascript", code);
    // Base 1 + 3 cases = 4
    assert_eq!(cyclo, 4);
}

#[test]
fn test_classify_risk() {
    assert_eq!(
        classify_risk_extended(5, 10, 5, None, None),
        ComplexityRisk::Low
    );
    assert_eq!(
        classify_risk_extended(25, 30, 15, None, None),
        ComplexityRisk::Moderate
    );
    assert_eq!(
        classify_risk_extended(30, 60, 25, None, None),
        ComplexityRisk::High
    );
    assert_eq!(
        classify_risk_extended(60, 120, 60, None, None),
        ComplexityRisk::Critical
    );
}

#[test]
fn test_classify_risk_with_cognitive() {
    // Low cognitive should not change low risk
    assert_eq!(
        classify_risk_extended(5, 10, 5, Some(10), Some(2)),
        ComplexityRisk::Low
    );
    // High cognitive should increase risk
    assert!(matches!(
        classify_risk_extended(5, 10, 5, Some(60), Some(6)),
        ComplexityRisk::Moderate | ComplexityRisk::High
    ));
    // High nesting should increase risk
    assert!(matches!(
        classify_risk_extended(5, 10, 5, Some(10), Some(9)),
        ComplexityRisk::Moderate | ComplexityRisk::High
    ));
}

#[test]
fn test_is_complexity_lang() {
    assert!(is_complexity_lang("Rust"));
    assert!(is_complexity_lang("javascript"));
    assert!(is_complexity_lang("Python"));
    assert!(!is_complexity_lang("Markdown"));
    assert!(!is_complexity_lang("JSON"));
}

#[test]
fn test_is_rust_fn_start_extended() {
    // Standard cases
    assert!(is_rust_fn_start("fn foo()"));
    assert!(is_rust_fn_start("pub fn foo()"));
    assert!(is_rust_fn_start("pub(crate) fn foo()"));
    assert!(is_rust_fn_start("pub(super) fn foo()"));
    assert!(is_rust_fn_start("async fn foo()"));
    assert!(is_rust_fn_start("pub async fn foo()"));
    assert!(is_rust_fn_start("unsafe fn foo()"));
    assert!(is_rust_fn_start("const fn foo()"));

    // Extended: pub(in path) visibility
    assert!(is_rust_fn_start("pub(in crate::foo) fn bar()"));
    assert!(is_rust_fn_start("pub(in crate::foo::bar) fn baz()"));

    // Extended: extern "ABI" functions
    assert!(is_rust_fn_start(r#"extern "C" fn callback()"#));
    assert!(is_rust_fn_start(r#"pub extern "C" fn callback()"#));
    assert!(is_rust_fn_start(r#"pub unsafe extern "C" fn callback()"#));

    // Extended: multi-qualifier combos
    assert!(is_rust_fn_start("pub(crate) unsafe async fn baz()"));
    assert!(is_rust_fn_start("pub(super) const fn helper()"));

    // Negative cases
    assert!(!is_rust_fn_start("let fn_name = 5;"));
    assert!(!is_rust_fn_start("// fn foo()"));
    assert!(!is_rust_fn_start("struct Foo {"));
}

#[test]
fn test_detect_fn_rust_qualifiers() {
    let code = r#"
pub(crate) async fn crate_async() {
    todo!()
}

pub(super) async fn super_async() {
    todo!()
}

pub(crate) unsafe fn crate_unsafe() {
    todo!()
}

pub unsafe fn public_unsafe() {
    todo!()
}

pub(crate) const fn crate_const() -> u32 {
    42
}

pub const fn public_const() -> u32 {
    0
}
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_rust(&lines);
    let names: Vec<&str> = spans.iter().map(|(_, _, n)| n.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "crate_async",
            "super_async",
            "crate_unsafe",
            "public_unsafe",
            "crate_const",
            "public_const",
        ]
    );

    // Also verify count_rust_functions picks them all up
    let (count, _, _) = count_rust_functions(&lines);
    assert_eq!(count, 6);
}

#[test]
fn test_detect_fn_python_decorators() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let code = r#"
@staticmethod
def plain_static():
    pass

@app.route("/")
@login_required
def index():
    return "hello"

def no_decorator():
    pass
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_python(&lines);
    assert_eq!(spans.len(), 3);

    // First function: @staticmethod + def plain_static
    let (start, _, name) = spans.first().context("missing Python function span")?;
    assert_eq!(name, "plain_static");
    // The span should start at the decorator line
    assert!(
        lines
            .get(*start)
            .context("span starts outside the source")?
            .trim()
            .starts_with('@')
    );

    // Second function: two decorators + def index
    let (start2, _, name2) = spans.get(1).context("missing Python function span")?;
    assert_eq!(name2, "index");
    assert!(
        lines
            .get(*start2)
            .context("span starts outside the source")?
            .trim()
            .starts_with('@')
    );

    // Third function: no decorator
    let (start3, _, name3) = spans.get(2).context("missing Python function span")?;
    assert_eq!(name3, "no_decorator");
    assert!(
        lines
            .get(*start3)
            .context("span starts outside the source")?
            .trim()
            .starts_with("def ")
    );

    Ok(())
}

#[test]
fn test_detect_fn_c_style_no_preprocessor() {
    let code = r#"
#define THING(x) { }
#define MACRO(a, b) { a + b; }

int main(int argc, char** argv) {
    return 0;
}
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_c_style(&lines);
    // Should only detect main, not #define macros
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].2, "main");
}

#[test]
fn test_compute_technical_debt_ratio() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let export = ExportData {
        rows: vec![FileRow {
            path: "src/lib.rs".to_string(),
            module: "src".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 1000,
            comments: 0,
            blanks: 0,
            lines: 1000,
            bytes: 1000,
            tokens: 250,
        }],
        module_roots: vec![],
        module_depth: 1,
        children: tokmd_types::ChildIncludeMode::Separate,
    };

    let files = vec![FileComplexity {
        path: "src/lib.rs".to_string(),
        module: "src".to_string(),
        function_count: 3,
        max_function_length: 20,
        cyclomatic_complexity: 12,
        cognitive_complexity: Some(8),
        max_nesting: Some(2),
        risk_level: ComplexityRisk::Moderate,
        functions: None,
    }];

    let debt = compute_technical_debt_ratio(&export, &files).context("debt ratio")?;
    assert_eq!(debt.complexity_points, 20);
    assert!((debt.ratio - 20.0).abs() < f64::EPSILON);
    assert!((debt.code_kloc - 1.0).abs() < f64::EPSILON);
    assert_eq!(debt.level, TechnicalDebtLevel::Low);
    Ok(())
}

#[test]
fn test_compute_technical_debt_ratio_none_for_zero_code() {
    let export = ExportData {
        rows: vec![FileRow {
            path: "src/lib.rs".to_string(),
            module: "src".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 0,
            comments: 0,
            blanks: 0,
            lines: 0,
            bytes: 0,
            tokens: 0,
        }],
        module_roots: vec![],
        module_depth: 1,
        children: tokmd_types::ChildIncludeMode::Separate,
    };

    let files = vec![FileComplexity {
        path: "src/lib.rs".to_string(),
        module: "src".to_string(),
        function_count: 1,
        max_function_length: 1,
        cyclomatic_complexity: 1,
        cognitive_complexity: Some(1),
        max_nesting: Some(1),
        risk_level: ComplexityRisk::Low,
        functions: None,
    }];

    assert!(compute_technical_debt_ratio(&export, &files).is_none());
}

#[test]
fn bounded_complexity_warnings_report_default_file_cap() -> anyhow::Result<()> {
    // The bounded/partial signal is derived from real on-disk size (the bytes the
    // scan clips at the per-file cap), so write an actual oversized source file
    // rather than relying on the model's line-derived `row.bytes` estimate.
    let dir = tempfile::tempdir()?;
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir)?;
    let oversized = "// filler line to exceed the default complexity byte cap\n"
        .repeat((DEFAULT_MAX_FILE_BYTES as usize / 56) + 512);
    assert!(oversized.len() as u64 > DEFAULT_MAX_FILE_BYTES);
    std::fs::write(src_dir.join("lib.rs"), &oversized)?;

    let export = ExportData {
        rows: vec![FileRow {
            path: "src/lib.rs".to_string(),
            module: "src".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 40_000,
            comments: 0,
            blanks: 0,
            lines: 40_000,
            // Deliberately below the cap: the warning must ignore this estimate
            // and use the real file size instead.
            bytes: 1_024,
            tokens: 10_000,
        }],
        module_roots: vec![],
        module_depth: 1,
        children: tokmd_types::ChildIncludeMode::Separate,
    };
    let warnings = bounded_complexity_warnings(
        dir.path(),
        &[PathBuf::from("src/lib.rs")],
        &export,
        &AnalysisLimits::default(),
    );

    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("default max_file_bytes=131072")),
        "{warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|warning| warning.contains("complexity metrics are partial")),
        "{warnings:?}"
    );
    Ok(())
}

#[test]
fn test_detect_fn_python_decorators_extended() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let code = r#"
@app.route("/")
# This is a comment between decorators
@login_required

# Another comment
def index():
    return "hello"

@nested_decorator
# Indented comment
def nested():
    pass
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_python(&lines);
    assert_eq!(spans.len(), 2);

    // First function: index
    let (start, _, name) = spans.first().context("missing Python function span")?;
    assert_eq!(name, "index");
    // Should start at @app.route
    assert!(
        lines
            .get(*start)
            .context("span starts outside the source")?
            .trim()
            .starts_with("@app.route")
    );

    // Second function: nested
    let (start2, _, name2) = spans.get(1).context("missing Python function span")?;
    assert_eq!(name2, "nested");
    // Should start at @nested_decorator
    assert!(
        lines
            .get(*start2)
            .context("span starts outside the source")?
            .trim()
            .starts_with("@nested_decorator")
    );

    Ok(())
}

#[test]
fn test_detect_fn_go_basic() {
    let code = r#"
package main

func main() {
    println("hello")
}

func add(a int, b int) int {
    return a + b
}
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_go(&lines);
    let names: Vec<&str> = spans.iter().map(|(_, _, n)| n.as_str()).collect();
    assert_eq!(names, vec!["main", "add"]);
}

#[test]
fn test_detect_fn_go_with_receiver() {
    let code = r#"
type T struct{}

func (t *T) Method() string {
    return "method"
}

func (T) ValueMethod() int {
    return 0
}
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_go(&lines);
    let names: Vec<&str> = spans.iter().map(|(_, _, n)| n.as_str()).collect();
    assert_eq!(names, vec!["Method", "ValueMethod"]);
}

#[test]
fn test_detect_fn_go_unknown_name() {
    // Malformed: func keyword with no identifier; brace-end search still skips it.
    let code = "func\n";
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_go(&lines);
    assert!(spans.is_empty(), "no brace, no span");
}

#[test]
fn test_go_bodyless_declaration_does_not_capture_next_function() {
    let code =
        "package demo\n\nfunc native(x int) int\nfunc Value(x int) int {\n    return x + 1\n}\n";
    let lines: Vec<&str> = code.lines().collect();
    assert_eq!(detect_fn_spans_go(&lines), [(3, 5, "Value".to_owned())]);

    let details = extract_function_details("go", code);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].name, "Value");
    assert_eq!(details[0].line_start, 4);
    assert_eq!(details[0].line_end, 6);
    assert_eq!(details[0].param_count, Some(1));
}

#[test]
fn test_go_method_detail_skips_receiver_for_parameter_count() {
    let code = "func (t *T) Method(a int, b string) int {\n    return a\n}\n";
    let details = extract_function_details("go", code);
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].name, "Method");
    assert_eq!(details[0].param_count, Some(2));
}

#[test]
fn test_detect_fn_go_open_brace_only_advances() {
    // Function header with no matching close brace should be skipped without
    // advancing into an infinite loop.
    let code = r#"
func incomplete() {
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_go(&lines);
    assert!(spans.is_empty());
}

#[test]
fn test_detect_fn_js_basic() {
    let code = r#"
function foo() {
    return 1;
}

async function bar() {
    return 2;
}

export function baz() {
    return 3;
}

export async function qux() {
    return 4;
}
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_js(&lines);
    let names: Vec<&str> = spans.iter().map(|(_, _, n)| n.as_str()).collect();
    assert_eq!(names, vec!["foo", "bar", "baz", "qux"]);
}

#[test]
fn test_detect_fn_js_arrow_with_brace() {
    let code = r#"
const greet = (name) => {
    return "hi " + name;
};

const noop = () => {};
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_js(&lines);
    // Both arrow functions should be detected; names come from text before '('.
    assert_eq!(spans.len(), 2);
}

#[test]
fn test_detect_fn_js_skips_line_comment() {
    let code = r#"
// function commentedOut() { return 1; }
function real() {
    return 1;
}
"#;
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_js(&lines);
    let names: Vec<&str> = spans.iter().map(|(_, _, n)| n.as_str()).collect();
    assert_eq!(names, vec!["real"]);
}

#[test]
fn test_detect_fn_js_anonymous_fallback() {
    // `(...) => { ... }` with no identifier before `(` is anonymous.
    let code = "((x) => {\n  return x;\n})(1);\n";
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_js(&lines);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].2, "<anonymous>");
}

#[test]
fn test_detect_fn_js_dollar_underscore_names() {
    let code = "function $foo_bar() {\n  return 1;\n}\n";
    let lines: Vec<&str> = code.lines().collect();
    let spans = detect_fn_spans_js(&lines);
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].2, "$foo_bar");
}

#[test]
fn test_extract_function_details_dispatches_languages() {
    use super::details::extract_function_details;

    // Each language should produce at least one detail entry, exercising the
    // language-specific dispatcher in extract_function_details.
    let rust_code = "pub fn foo() -> i32 {\n  if true { 1 } else { 2 }\n}\n";
    assert!(!extract_function_details("rust", rust_code).is_empty());

    let js_code = "function foo() {\n  return 1;\n}\n";
    assert!(!extract_function_details("javascript", js_code).is_empty());
    assert!(!extract_function_details("typescript", js_code).is_empty());

    let py_code = "def foo():\n    return 1\n";
    assert!(!extract_function_details("python", py_code).is_empty());

    let go_code = "func main() {\n  println(\"hi\")\n}\n";
    assert!(!extract_function_details("go", go_code).is_empty());

    let c_code = "int main() {\n  return 0;\n}\n";
    assert!(!extract_function_details("c", c_code).is_empty());

    // Unknown language returns no details (matches the `_ => Vec::new()` arm).
    assert!(extract_function_details("brainfuck", "+++.\n").is_empty());
}

#[test]
fn rust_detail_uses_parameters_after_a_leading_comment() {
    let functions = extract_function_details("Rust", "/* ) */ pub(crate) fn f(a: u8, b: u8) {}");
    let result: Vec<_> = functions
        .iter()
        .map(|f| (f.name.as_str(), f.param_count))
        .collect();
    assert_eq!(result, [("f", Some(2))]);
}

#[test]
fn rust_declarations_and_multiline_array_signatures_are_distinct() {
    let code = "trait T {\n    fn declared();\n    fn f(x: [u8;\n        2]) {\n    }\n}";
    let lines: Vec<_> = code.lines().collect();
    assert_eq!(count_rust_functions(&lines), (2, 3, 1));
    assert_eq!(detect_fn_spans_rust(&lines), [(2, 4, "f".to_owned())]);
}

#[test]
fn rust_detail_keeps_multiline_comment_context() {
    let text = "/*\n    { */ fn f() {}";
    let functions = extract_function_details("rust", text);
    let result: Vec<_> = functions
        .iter()
        .map(|f| (f.name.as_str(), f.line_start, f.max_nesting))
        .collect();
    assert_eq!(result, [("f", 2, Some(1))]);
}

#[test]
fn rust_masked_literals_separate_operators_in_details() {
    for source in [
        r#"fn f() { let _ = stringify!(/"x"/); }"#,
        r###"fn f() { let _ = stringify!(/r##"x"##/); }"###,
        "fn f(c: char) -> bool { matches!(c, 'a'|'b'|'c') }",
    ] {
        let functions = extract_function_details("Rust", source);
        let metrics = functions
            .iter()
            .map(|f| (f.cyclomatic, f.cognitive, f.max_nesting))
            .collect::<Vec<_>>();
        assert_eq!(metrics, [(1, Some(0), Some(1))], "{source}");
    }
}

fn assert_single_rust_branch(text: &str) {
    use crate::content::complexity::{
        estimate_cognitive_complexity, estimate_cyclomatic_complexity,
    };

    let details = extract_function_details("Rust", text);
    let metrics: Vec<_> = details
        .iter()
        .map(|f| (f.name.as_str(), f.cyclomatic, f.cognitive))
        .collect();
    assert_eq!(metrics, [("branch", 2, Some(2))], "{text}");
    let cyclomatic = estimate_cyclomatic_complexity(text, "rust");
    let cognitive = estimate_cognitive_complexity(text, "rs");
    assert_eq!(
        (cyclomatic.function_count, cyclomatic.total_cc),
        (1, 2),
        "{text}"
    );
    assert_eq!(
        (cognitive.function_count, cognitive.total),
        (1, 2),
        "{text}"
    );
}

#[test]
fn rust_branch_after_extern_abi_remains_visible() {
    for abi in [r#"extern "C""#, "extern"] {
        assert_single_rust_branch(&format!(
            "pub {abi} fn branch(x: i32) -> i32 {{\n    if x > 0 {{ 1 }} else {{ 0 }}\n}}"
        ));
    }
}

#[test]
fn rust_branch_after_literal_braces_remains_visible() {
    for prefix in [
        r#"let _ = "}";"#,
        r###"let _ = r##"if { || }"##;"###,
        "/* } */",
        "// }",
    ] {
        assert_single_rust_branch(&format!(
            "fn branch(x: bool) {{\n    {prefix}\n    if x {{ return; }}\n}}"
        ));
    }
}

#[test]
fn rust_branch_inside_trait_body_skips_prior_signatures() {
    let text = "trait T {\n    fn declared(&self);\n    fn branch(&self, x: bool) {\n        if x { return; }\n    }\n}";
    assert_single_rust_branch(text);
    let summary = crate::content::complexity::estimate_cognitive_complexity(
        "trait T {\n fn only();\n}",
        "rust",
    );
    assert_eq!(summary.function_count, 0);
}

#[test]
fn rust_branch_after_const_generic_return_type() {
    assert_single_rust_branch(
        "fn branch(x: bool) -> Size<{ 1 + 1 }> {\n    if x { return Size; }\n    Size\n}",
    );
}

#[test]
fn array_length_operators_do_not_hide_later_functions() {
    for first in [
        "fn first(_: [u8; 1 << 2]) {}",
        "fn first() -> [u8; 1 << 3] { [0; 8] }",
        "fn first<T: Fn() -> [u8; 1 << 3]>() -> Size<{ 2 << 1 }> { Size }",
    ] {
        let text = format!("{first}\nfn second() {{}}");
        assert_eq!(count_functions("Rust", &text), (2, 1, 0), "{first}");
        let details = extract_function_details("Rust", &text);
        assert_eq!(
            details.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["first", "second"]
        );
    }
}

#[test]
fn rust_identifiers_keep_their_spelling_in_details() {
    let text =
        "pub(crate)fn first() {}\nfn\tcafé() {}\npub(in crate::m) fn r#match(a: i32, b: i32) {}";
    let functions = extract_function_details("Rust", text);
    assert_eq!(
        functions
            .iter()
            .map(|f| (f.name.as_str(), f.param_count))
            .collect::<Vec<_>>(),
        [("first", None), ("café", None), ("r#match", Some(2))]
    );
}

#[test]
fn rust_match_decisions_agree_in_file_and_detail_scores() {
    let text = "fn branch(x: bool) { match x { true => (), false => () } }";
    let functions = extract_function_details("Rust", text);
    let summary = crate::content::complexity::estimate_cyclomatic_complexity(text, "rust");
    assert_eq!(summary.total_cc, 4);
    assert_eq!(
        functions.iter().map(|f| f.cyclomatic).sum::<usize>(),
        summary.total_cc
    );
}

#[test]
fn rust_branch_assigning_through_a_reference_counts_as_code() {
    assert_single_rust_branch(
        "fn branch(out: &mut u8, flag: bool) {\n    *out = if flag { 1 } else { 2 };\n}",
    );
}

#[test]
fn raw_rust_keywords_are_identifiers_and_not_decisions() {
    let text = "fn r#match() {\n    let r#if = 1;\n    let r#loop = r#if + 2;\n}";
    let details = extract_function_details("Rust", text);
    assert_eq!(
        details
            .iter()
            .map(|f| (f.name.as_str(), f.cyclomatic, f.cognitive))
            .collect::<Vec<_>>(),
        [("r#match", 1, Some(0))],
    );
}

#[test]
fn rust_visibility_can_be_separated_by_comments() {
    let text = "pub (crate) fn f() {}\npub/*comment*/(crate) fn e\u{301}() {}";
    let details = extract_function_details("Rust", text);
    assert_eq!(
        details.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["f", "e\u{301}"],
    );
}

#[test]
fn rust_controls_can_end_a_masked_line() {
    for source in [
        "fn branch() {\n    if \"abc\"\n        .is_empty() {}\n}",
        "fn branch(flag: bool) {\n    if /* explanation */\n        flag {}\n}",
        "fn branch(flag: bool) {\n    if\tflag {}\n}",
        "fn branch(flag: bool) {\n    if(flag) {}\n}",
        "fn branch() {\n    loop{break;}\n}",
        "fn branch(flag: bool) {\n    while\n        flag { break; }\n}",
        "fn branch() {\n    for\n        _ in 0..3 {}\n}",
        "fn branch() {\n    for(x,y) in [(0,1)] {}\n}",
    ] {
        assert_single_rust_branch(source);
    }
}

#[test]
fn rust_try_operators_count_before_postfix_and_binary_operators() {
    use crate::content::complexity::estimate_cyclomatic_complexity;
    for (source, expected) in [
        (
            "fn f(x: Option<&str>) -> Option<usize> { Some(x?.len()) }",
            2,
        ),
        ("fn f(x: Option<Option<u8>>) -> Option<u8> { Some(x??) }", 3),
        ("fn f(x: Option<usize>) -> Option<u8> { Some([0][x?]) }", 2),
        ("fn f(x: Option<u8>) -> Option<u8> { Some(x?+1) }", 2),
        ("fn f(x: Option<fn()>) -> Option<()> { x?(); Some(()) }", 2),
        ("fn f(x: Option<&[u8]>) -> Option<u8> { Some(x?[0]) }", 2),
        ("fn f<T: ?Sized>(_: &T) { let _ = \"?.\"; /* ?? */ }", 1),
        ("fn f<T: ? Sized>(_: &T) {}", 1),
        ("fn f<T:\n    ? Sized>(_: &T) {}", 1),
        ("fn f(x: Option<u8>) -> Option<u16> { Some(x?as u16) }", 2),
        (
            "fn f(x: Option<u8>) -> Option<u8> { Some(x?/* value */) }",
            2,
        ),
    ] {
        let details = extract_function_details("Rust", source);
        let summary = estimate_cyclomatic_complexity(source, "rust");
        assert_eq!(
            details.iter().map(|f| f.cyclomatic).collect::<Vec<_>>(),
            [expected],
            "{source}"
        );
        assert_eq!(summary.total_cc, expected, "{source}");
    }
}

#[test]
fn rust_for_binders_are_not_loops() {
    use crate::content::complexity::{
        estimate_cognitive_complexity, estimate_cyclomatic_complexity,
    };
    for gap in ["", "\n    ", "\n    /* bound */\n    "] {
        let text = format!("fn f(_: impl for{gap}<'a> Fn(&'a str)) {{}}");
        assert_eq!(
            estimate_cyclomatic_complexity(&text, "Rust").total_cc,
            1,
            "{text}"
        );
        assert_eq!(
            estimate_cognitive_complexity(&text, "rs").total,
            0,
            "{text}"
        );
    }
}

#[test]
fn rust_trait_implementations_can_span_lines_and_precede_loops() {
    use crate::content::complexity::{
        estimate_cognitive_complexity, estimate_cyclomatic_complexity,
    };
    for header in [
        "impl T for S",
        "impl T for\n    S",
        "impl\n    T\n    for\n    S",
    ] {
        let source = format!(
            "fn f() {{\n    struct S; trait T {{}}\n    {header} {{}} for _ in 0..2 {{}}\n}}"
        );
        assert_eq!(
            estimate_cyclomatic_complexity(&source, "rust").total_cc,
            2,
            "{source}"
        );
        assert_eq!(
            estimate_cognitive_complexity(&source, "rs").total,
            2,
            "{source}"
        );
    }
}

#[test]
fn rust_keyword_prefixes_in_names_are_not_decisions() {
    use crate::content::complexity::{
        estimate_cognitive_complexity, estimate_cyclomatic_complexity,
    };
    let code = "fn r#match() {\n    let iffy = 1;\n    let λif = 0;\n    let ifλ = 0;\n    let r#loop = iffy;\n    let r#while = λif;\n    let _ = stringify!(if);\n}";
    assert_eq!(estimate_cyclomatic_complexity(code, "Rust").total_cc, 1);
    assert_eq!(estimate_cognitive_complexity(code, "rs").total, 0);
}

#[test]
fn rust_bare_macro_words_and_const_impls_preserve_following_loops() {
    for body in [
        "let _ = (stringify!(impl), for _ in 0..2 {});",
        "let _ = stringify!(if\n); for _ in 0..2 {}",
        "struct S; trait T<const N: usize> {} impl T<{1}> for S {} for _ in 0..2 {}",
    ] {
        assert_single_rust_branch(&format!("fn branch() {{\n    {body}\n}}"));
    }
}

#[test]
fn function_names_fall_back_at_missing_delimiters() {
    let go = [
        "func (t *T {}",
        "func (t T)Tight() {}",
        "func (界 T) 世() {}",
        "func {}",
    ];
    assert_eq!(
        detect_fn_spans_go(&go),
        [
            (0, 0, "<unknown>".to_owned()),
            (1, 1, "Tight".to_owned()),
            (2, 2, "世".to_owned()),
            (3, 3, "<unknown>".to_owned()),
        ]
    );
    let js = ["x => {}", "export function (a) {}", "界.on(x => {})"];
    assert_eq!(
        detect_fn_spans_js(&js),
        [
            (0, 0, "<anonymous>".to_owned()),
            (1, 1, "function".to_owned()),
            (2, 2, "on".to_owned()),
        ]
    );
    let c = ["x) {}", "x) {", "}", "int 界(void) {", "}", "(void) {", "}"];
    assert_eq!(
        detect_fn_spans_c_style(&c),
        [
            (1, 2, "<unknown>".to_owned()),
            (3, 4, "界".to_owned()),
            (5, 6, "<unknown>".to_owned()),
        ]
    );
}

#[test]
fn python_spans_reach_the_first_and_last_lines() {
    let lines = [
        "@first",
        "",
        "async def 界():",
        "    pass",
        "# note",
        "",
        "  @other",
        "def ():",
    ];
    assert_eq!(
        detect_fn_spans_python(&lines),
        [(0, 6, "界".to_owned()), (7, 7, "<unknown>".to_owned())]
    );
}

#[test]
fn c_style_counts_need_a_brace_after_a_final_signature() {
    assert_eq!(count_functions("c", "int f(void)"), (0, 0, 0));
    assert_eq!(count_functions("c", "int f(void)\n{\n}"), (1, 3, 0));
}
