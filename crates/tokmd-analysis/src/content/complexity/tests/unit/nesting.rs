use super::super::analyze_nesting_depth;

// ============================================================================
// Nesting Depth Tests
// ============================================================================

#[test]
fn nesting_empty_content() {
    let result = analyze_nesting_depth("", "rust");
    assert_eq!(result.max_depth, 0);
    assert_eq!(result.avg_depth, 0.0);
    assert!(result.max_depth_lines.is_empty());
}

#[test]
fn nesting_rust_no_braces() {
    let code = "let x = 5;";
    let result = analyze_nesting_depth(code, "rust");
    assert_eq!(result.max_depth, 0);
}

#[test]
fn nesting_rust_simple_function() {
    let code = r#"
fn main() {
    println!("Hello");
}
"#;
    let result = analyze_nesting_depth(code, "rust");
    assert_eq!(result.max_depth, 1);
}

#[test]
fn nesting_rust_nested_blocks() {
    let code = include_str!("../../examples/nesting.rs");
    let result = analyze_nesting_depth(code, "rust");
    assert_eq!(result.max_depth, 3);
    assert_eq!(result.max_depth_lines, [3, 4, 5]);
    assert_eq!(result.avg_depth, 12.0 / 7.0);
}

#[test]
fn nesting_braces_follow_source_order() {
    for lang in ["rust", "go", "javascript", "c++"] {
        let result = analyze_nesting_depth("{\n    if (ok) {\n    } else {\n    }\n}", lang);
        assert_eq!(result.max_depth, 2, "{lang}");
        assert_eq!(result.max_depth_lines, [2, 3, 4]);
        assert_eq!(result.avg_depth, 6.0 / 5.0);
        let adjacent = analyze_nesting_depth("{ { one(); } { two(); } }", lang);
        assert_eq!(adjacent.max_depth, 2, "{lang}");
        assert_eq!(adjacent.avg_depth, 0.0);
    }
}

#[test]
fn nesting_rust_masks_multiline_literals_and_nested_comments() {
    let code = r###"fn demo<'a>(s: &'a str) {
    let left = '{';
    let text = r##"start
        { "#
    "##;
    let bytes = br#"}"#;
    let quoted = "escaped \" {{{";
    /* { /* } */ { */ *p = if flag {
        call(); // {
    };
}"###;
    for lang in ["Rust", "rs"] {
        let result = analyze_nesting_depth(code, lang);
        assert_eq!(result.max_depth, 2);
        assert_eq!(result.max_depth_lines, [8, 9, 10]);
    }
}

#[test]
fn nesting_rust_recognizes_code_after_comments_and_dereferences() {
    let code = "fn f() {\n    /* note */ if ok {\n        *p = { x() };\n    }\n}";
    let result = analyze_nesting_depth(code, "rust");
    assert_eq!(result.max_depth, 3);
    assert_eq!(result.max_depth_lines, [3]);
}

#[test]
fn nesting_rust_deeply_nested() {
    let code = r#"
fn deep() {
    if true {
        if true {
            if true {
                if true {
                    if true {
                        println!("deep");
                    }
                }
            }
        }
    }
}
"#;
    let result = analyze_nesting_depth(code, "rust");
    assert_eq!(result.max_depth, 6);
    assert!(!result.max_depth_lines.is_empty());
}

#[test]
fn nesting_python_simple() {
    let code = r#"
def main():
    print("Hello")
"#;
    let result = analyze_nesting_depth(code, "python");
    assert_eq!(result.max_depth, 1);
}

#[test]
fn nesting_python_nested() {
    let code = r#"
def main():
    if True:
        for i in range(10):
            print(i)
"#;
    let result = analyze_nesting_depth(code, "python");
    assert_eq!(result.max_depth, 3);
}

#[test]
fn nesting_js_nested() {
    let code = r#"
function main() {
    if (true) {
        for (let i = 0; i < 10; i++) {
            console.log(i);
        }
    }
}
"#;
    let result = analyze_nesting_depth(code, "javascript");
    assert_eq!(result.max_depth, 3);
}

#[test]
fn nesting_go_nested() {
    let code = r#"
func main() {
    if true {
        for i := 0; i < 10; i++ {
            fmt.Println(i)
        }
    }
}
"#;
    let result = analyze_nesting_depth(code, "go");
    assert_eq!(result.max_depth, 3);
}

#[test]
fn nesting_average_calculation() {
    let code = r#"
fn main() {
    let a = 1;
    if true {
        let b = 2;
    }
}
"#;
    let result = analyze_nesting_depth(code, "rust");
    // Lines have varying depths, avg should be > 0
    assert!(result.avg_depth > 0.0);
}

#[test]
fn nesting_max_depth_lines_tracked() {
    let count = 8192;
    let expected: Vec<_> = (2..=count + 1).collect();
    for (lang, prefix) in [("python", "def main():\n"), ("rust", "fn main() {\n")] {
        let code = format!("{prefix}{}", "    work();\n".repeat(count));
        let result = analyze_nesting_depth(&code, lang);
        assert_eq!(result.max_depth, 1);
        if lang == "rust" {
            assert_eq!(result.max_depth_lines, (1..=count + 1).collect::<Vec<_>>());
        } else {
            assert_eq!(result.max_depth_lines, expected);
        }
    }
}

#[test]
fn nesting_rust_distinguishes_unicode_escapes_from_lifetimes() {
    let result = analyze_nesting_depth(r"fn f<'a>(v: &'a str) { let _ = '\u{7b}'; }", "Rust");
    assert_eq!(result.max_depth, 1);
}
