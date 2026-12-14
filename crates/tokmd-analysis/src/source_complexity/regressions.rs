//! Regressions for the Rust summary used by cockpit with content disabled.

use super::{RustFunctionComplexitySummary, analyze_rust_function_complexity as analyze};

fn check(code: &str, functions: usize, total: u32, highest: u32, longest: usize) {
    assert_eq!(
        analyze(code),
        RustFunctionComplexitySummary {
            function_count: functions,
            total_complexity: total,
            max_complexity: highest,
            max_function_length: longest,
        },
        "{code}"
    );
}

#[test]
fn branches_on_the_last_line_belong_to_the_closing_function() {
    check("fn one(a: bool, b: bool) { if a && b {} }", 1, 3, 3, 1);
    check("fn later() {\n if ready() { return } }", 1, 2, 2, 2);
    check(
        "fn yes() { if true {} } fn no() { while false {} }",
        2,
        4,
        2,
        1,
    );
    check(
        "fn small() {} const VALUE: bool = true || false;",
        1,
        1,
        1,
        1,
    );
}

#[test]
fn declarations_cannot_own_subsequent_implementations() {
    check("trait T {\n fn no_body(&self);\n}", 0, 0, 0, 0);
    check(
        "trait T {\n fn f();\n fn g() { if ready() {} }\n}\nfn following() {}",
        2,
        3,
        2,
        1,
    );
    check("trait T { fn f(); fn g() { if true {} } }", 1, 2, 2, 1);
}

#[test]
fn signature_expressions_and_bounds_are_not_executable_branches() {
    let source = "fn sized<T: ?Sized>(\n    x: &T, flags: &[bool; { 2 + 2 }],\n) -> [bool; { 4 }]\nwhere T: for<'a> Fn(&'a str),\n{\n    if flags[0] { x(\"ok\"); }\n    *flags\n}";
    check(source, 1, 2, 2, 8);
    check(
        "fn f() -> Wrapper<{ if true { 1 } else { 2 } }> {\n Wrapper\n}",
        1,
        1,
        1,
        3,
    );
}

#[test]
fn count_only_rust_control_flow_tokens_and_postfix_try() {
    check(
        "fn f<T: ?Sized>(_: &T) {\n let r#if = false;\n let λif = false;\n if(r#if || λif) {}\n}",
        1,
        3,
        3,
        5,
    );
    check("fn f() -> Option<()> { x()?.y()?; Some(()) }", 1, 3, 3, 1);
    check("fn f() { match x { Some(n) => n, None => 0 } }", 1, 4, 4, 1);
    check(
        "fn f() {\n if /* separate */\n // condition\n true {} }",
        1,
        2,
        2,
        4,
    );
}

#[test]
fn preserve_incomplete_body_scores_and_exclude_masked_text() {
    check(
        "/* fn fake() {\n} */\nfn f() {\n let _ = r#\"} ? if\"#;\n if true {}",
        1,
        2,
        2,
        0,
    );
    check("fn f() { /* } */ if true {} } // fn fake() {", 1, 2, 2, 1);
}

#[cfg(feature = "content")]
#[test]
fn complete_bodies_agree_with_the_content_scorer() {
    use crate::content::complexity::estimate_cyclomatic_complexity;

    let source = "fn a() { if x && y {} }\r\nfn b() {\r\n match x { Ok(y) => y, Err(e) => return } }\r\nfn c() { v?.f()?; }";
    let summary = analyze(source);
    let full = estimate_cyclomatic_complexity(source, "rust");
    assert_eq!(summary.function_count, full.function_count);
    assert_eq!(summary.total_complexity as usize, full.total_cc);
    assert_eq!(summary.max_complexity as usize, full.max_cc);
}

#[test]
fn return_type_macros_do_not_end_the_signature() {
    check(
        "fn numeric(x: bool) -> ty! { u8 } {\n if x { 1 } else { 0 }\n}",
        1,
        2,
        2,
        3,
    );
    check(
        "fn numeric(x: bool) -> m::ty!\n{ u8 }\n{ if x { 1 } else { 0 } }",
        1,
        2,
        2,
        3,
    );
    check("fn never() -> ! { loop {} }", 1, 2, 2, 1);
}

#[test]
fn empty_closure_arguments_are_not_logical_branches() {
    check(
        "fn one(x: Option<u8>) -> u8 { x.unwrap_or_else(|| 1) }",
        1,
        1,
        1,
        1,
    );
    check(
        "fn two(x: Option<bool>, y: bool) -> bool {\n x.unwrap_or_else(move || y || !y) && y\n}",
        1,
        3,
        3,
        3,
    );
    check(
        "fn three(x: bool) { let c = || x; if c() || !x {} }",
        1,
        3,
        3,
        1,
    );
    check("fn four(x: bool) -> bool { x\n || !x }", 1, 2, 2, 2);
}

#[test]
fn a_masked_literal_after_a_comparison_is_an_operand() {
    for condition in [
        r#"x == "ok" || y"#,
        r#"x != r"no" || y"#,
        "x == \"ok\"\n || y",
        "x <= 'a' || y",
        "x >= 'b' || y",
    ] {
        let source = format!("fn f() {{ if {condition} {{}} }}");
        check(&source, 1, 3, 3, source.lines().count());
    }
}

#[cfg(feature = "content")]
#[test]
fn logical_or_and_empty_closures_agree_across_rust_scores() {
    use crate::content::complexity::{
        estimate_cognitive_complexity as cognitive, estimate_cyclomatic_complexity as cyclomatic,
    };
    for (source, branches) in [
        (r#"fn f() { x == "ok" || y }"#, 1),
        ("fn f() { x == \"ok\"\n || y }", 1),
        ("fn f() { x.unwrap_or_else(|| true) }", 0),
        ("fn f() { x.unwrap_or_else(\n || true) }", 0),
        ("fn f() { x.unwrap_or_else(move || x || y) }", 1),
        ("fn f() { r#move || y }", 1),
        ("fn f() { remove || y }", 1),
        ("fn f() { λmove || y }", 1),
        ("fn f() { let c =\n // comment\n || x; c()\n || y }", 1),
        ("fn f() { x || (|| y)() }", 1),
        ("fn f() { let maker = || || 1; }", 0),
    ] {
        assert_eq!(
            analyze(source).max_complexity as usize,
            1 + branches,
            "{source}"
        );
        assert_eq!(
            cyclomatic(source, "rust").total_cc,
            1 + branches,
            "{source}"
        );
        assert_eq!(cognitive(source, "rust").total, branches, "{source}");
    }
}
