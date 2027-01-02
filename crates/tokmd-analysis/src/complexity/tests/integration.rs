//! Integration tests for `build_complexity_report`.
//!
//! Each test writes source files to a temp directory and feeds matching
//! `ExportData` rows to exercise the end-to-end complexity pipeline.

use std::fs;
use std::path::PathBuf;

use crate::complexity::build_complexity_report;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::ComplexityRisk;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn make_row(path: &str, module: &str, lang: &str, code: usize) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: module.to_string(),
        lang: lang.to_string(),
        kind: FileKind::Parent,
        code,
        comments: 0,
        blanks: 0,
        lines: code,
        bytes: code * 40,
        tokens: code * 8,
    }
}

fn make_export(rows: Vec<FileRow>) -> ExportData {
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn default_limits() -> AnalysisLimits {
    AnalysisLimits::default()
}

fn write_temp_files(files: &[(&str, &str)]) -> anyhow::Result<(tempfile::TempDir, Vec<PathBuf>)> {
    let dir = tempfile::tempdir()?;
    let mut paths = Vec::new();
    for (rel, content) in files {
        let full = dir.path().join(rel);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&full, content)?;
        paths.push(PathBuf::from(rel));
    }
    Ok((dir, paths))
}

// ===========================================================================
// Scenario: Empty input
// ===========================================================================

#[test]
fn given_no_files_report_has_zero_totals() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let export = make_export(vec![]);
    let report = build_complexity_report(dir.path(), &[], &export, &default_limits(), false)?;

    assert_eq!(report.total_functions, 0);
    assert_eq!(report.avg_cyclomatic, 0.0);
    assert_eq!(report.max_cyclomatic, 0);
    assert_eq!(report.high_risk_files, 0);
    assert!(report.files.is_empty());

    Ok(())
}

// ===========================================================================
// Scenario: Single Rust file with simple functions
// ===========================================================================

#[test]
fn given_rust_file_detects_functions_and_cyclomatic() -> anyhow::Result<()> {
    let code = "\
fn simple() {
    println!(\"hello\");
}

pub fn with_branch(x: i32) -> &'static str {
    if x > 0 {
        \"positive\"
    } else {
        \"non-positive\"
    }
}
";
    let (dir, paths) = write_temp_files(&[("src/lib.rs", code)])?;
    let export = make_export(vec![make_row("src/lib.rs", "src", "Rust", 12)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.total_functions, 2);
    assert!(
        report.max_cyclomatic >= 2,
        "branching should add complexity"
    );
    assert_eq!(report.files.len(), 1);
    assert_eq!(report.files[0].function_count, 2);

    Ok(())
}

// ===========================================================================
// Scenario: Function details when detail_functions=true
// ===========================================================================

#[test]
fn given_detail_flag_then_function_details_present() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let code = "\
fn alpha() {
    let x = 1;
}

fn beta(a: i32, b: i32) {
    if a > b {
        println!(\"a\");
    }
}
";
    let (dir, paths) = write_temp_files(&[("lib.rs", code)])?;
    let export = make_export(vec![make_row("lib.rs", ".", "Rust", 10)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), true)?;

    assert_eq!(report.files.len(), 1);
    let functions = report
        .files
        .first()
        .context("missing complexity file")?
        .functions
        .as_ref()
        .context("details present")?;
    assert_eq!(functions.len(), 2);

    let names: Vec<&str> = functions.iter().map(|f| f.name.as_str()).collect();
    assert!(names.contains(&"alpha"));
    assert!(names.contains(&"beta"));

    Ok(())
}

// ===========================================================================
// Scenario: detail_functions=false omits function details
// ===========================================================================

#[test]
fn given_no_detail_flag_then_function_details_none() -> anyhow::Result<()> {
    let code = "fn foo() { let x = 1; }\n";
    let (dir, paths) = write_temp_files(&[("lib.rs", code)])?;
    let export = make_export(vec![make_row("lib.rs", ".", "Rust", 1)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert!(report.files[0].functions.is_none());

    Ok(())
}

// ===========================================================================
// Scenario: Unsupported language is skipped
// ===========================================================================

#[test]
fn given_unsupported_lang_file_is_skipped() -> anyhow::Result<()> {
    let code = "# Markdown heading\nSome text.\n";
    let (dir, paths) = write_temp_files(&[("README.md", code)])?;
    let export = make_export(vec![make_row("README.md", ".", "Markdown", 2)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.total_functions, 0);
    assert!(report.files.is_empty());

    Ok(())
}

// ===========================================================================
// Scenario: Child rows are excluded
// ===========================================================================

#[test]
fn given_child_rows_they_are_excluded() -> anyhow::Result<()> {
    let code = "pub fn visible() {}\n";
    let (dir, paths) = write_temp_files(&[("lib.rs", code)])?;
    let mut row = make_row("lib.rs", ".", "Rust", 1);
    row.kind = FileKind::Child;
    let export = make_export(vec![row]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.total_functions, 0);
    assert!(report.files.is_empty());

    Ok(())
}

// ===========================================================================
// Scenario: Multiple files sorted by complexity descending
// ===========================================================================

#[test]
fn given_multiple_files_sorted_by_complexity_desc() -> anyhow::Result<()> {
    let simple = "fn a() { let x = 1; }\n";
    let complex = "\
fn branchy(x: i32) -> i32 {
    if x > 0 {
        if x > 10 {
            for i in 0..x {
                if i % 2 == 0 {
                    println!(\"{}\", i);
                }
            }
            42
        } else {
            x
        }
    } else {
        0
    }
}
";
    let (dir, paths) = write_temp_files(&[("src/simple.rs", simple), ("src/complex.rs", complex)])?;
    let export = make_export(vec![
        make_row("src/simple.rs", "src", "Rust", 1),
        make_row("src/complex.rs", "src", "Rust", 18),
    ]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.files.len(), 2);
    // First file should have higher complexity
    assert!(
        report.files[0].cyclomatic_complexity >= report.files[1].cyclomatic_complexity,
        "files should be sorted by cyclomatic desc"
    );

    Ok(())
}

// ===========================================================================
// Scenario: Histogram is included
// ===========================================================================

#[test]
fn given_files_then_histogram_is_present() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let code = "fn f() { let x = 1; }\n";
    let (dir, paths) = write_temp_files(&[("lib.rs", code)])?;
    let export = make_export(vec![make_row("lib.rs", ".", "Rust", 1)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    let hist = report.histogram.as_ref().context("histogram present")?;
    assert_eq!(hist.total, 1);
    assert_eq!(hist.counts.iter().sum::<u32>(), 1);

    Ok(())
}

// ===========================================================================
// Scenario: Python file analysis
// ===========================================================================

#[test]
fn given_python_file_detects_functions() -> anyhow::Result<()> {
    let code = "\
def greet(name):
    if name:
        print(f'Hello, {name}!')
    else:
        print('Hello!')

def add(a, b):
    return a + b
";
    let (dir, paths) = write_temp_files(&[("main.py", code)])?;
    let export = make_export(vec![make_row("main.py", ".", "Python", 8)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.total_functions, 2);
    assert!(report.max_cyclomatic >= 2);

    Ok(())
}

// ===========================================================================
// Scenario: Go file analysis
// ===========================================================================

#[test]
fn given_go_file_detects_functions() -> anyhow::Result<()> {
    let code = "\
package main

func hello() {
    fmt.Println(\"hello\")
}

func decide(x int) int {
    if x > 0 {
        return x
    }
    return 0
}
";
    let (dir, paths) = write_temp_files(&[("main.go", code)])?;
    let export = make_export(vec![make_row("main.go", ".", "Go", 12)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.total_functions, 2);
    assert!(report.max_cyclomatic >= 2);

    Ok(())
}

// ===========================================================================
// Scenario: Max bytes limit stops scanning early
// ===========================================================================

#[test]
fn given_max_bytes_limit_scanning_stops() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let code_a = "fn a() { let x = 1; }\n";
    let code_b = "fn b() { let y = 2; }\nfn c() { let z = 3; }\n";
    let (dir, paths) = write_temp_files(&[("a.rs", code_a), ("b.rs", code_b)])?;
    let export = make_export(vec![
        make_row("a.rs", ".", "Rust", 1),
        make_row("b.rs", ".", "Rust", 2),
    ]);
    let limits = AnalysisLimits {
        max_bytes: Some(code_a.len() as u64),
        ..Default::default()
    };
    let report = build_complexity_report(dir.path(), &paths, &export, &limits, false)?;

    // The budget is exhausted exactly at the end of a.rs.
    assert_eq!((report.files.len(), report.total_functions), (1, 1));
    let file = report.files.first().context("missing first file")?;
    assert_eq!((file.path.as_str(), file.function_count), ("a.rs", 1));
    let full = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;
    assert_eq!((full.files.len(), full.total_functions), (2, 3));
    Ok(())
}

// ===========================================================================
// Scenario: Aggregates are consistent
// ===========================================================================

#[test]
fn given_files_then_aggregates_are_consistent() -> anyhow::Result<()> {
    let code_a = "\
fn one() {
    if true { println!(\"a\"); }
}
";
    let code_b = "\
fn two() {
    for i in 0..10 {
        if i > 5 {
            println!(\"{}\", i);
        }
    }
}

fn three() {
    match 1 {
        1 => println!(\"one\"),
        _ => println!(\"other\"),
    }
}
";
    let (dir, paths) = write_temp_files(&[("a.rs", code_a), ("b.rs", code_b)])?;
    let export = make_export(vec![
        make_row("a.rs", ".", "Rust", 3),
        make_row("b.rs", ".", "Rust", 16),
    ]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    // total_functions is sum across files
    let fn_sum: usize = report.files.iter().map(|f| f.function_count).sum();
    assert_eq!(report.total_functions, fn_sum);

    // max_cyclomatic >= avg_cyclomatic
    assert!(report.max_cyclomatic as f64 >= report.avg_cyclomatic);

    // high_risk_files <= files.len()
    assert!(report.high_risk_files <= report.files.len());

    Ok(())
}

// ===========================================================================
// Scenario: Risk classification
// ===========================================================================

#[test]
fn given_simple_function_risk_is_low() -> anyhow::Result<()> {
    let code = "fn simple() { let x = 1; }\n";
    let (dir, paths) = write_temp_files(&[("lib.rs", code)])?;
    let export = make_export(vec![make_row("lib.rs", ".", "Rust", 1)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.files[0].risk_level, ComplexityRisk::Low);

    Ok(())
}

// ===========================================================================
// Scenario: Technical debt ratio
// ===========================================================================

#[test]
fn given_files_with_code_then_technical_debt_present() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let code = "\
fn complex(x: i32) -> i32 {
    if x > 0 {
        if x > 10 {
            for i in 0..x {
                if i % 2 == 0 {
                    return i;
                }
            }
        }
    }
    0
}
";
    let (dir, paths) = write_temp_files(&[("lib.rs", code)])?;
    let export = make_export(vec![make_row("lib.rs", ".", "Rust", 12)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    let debt = report
        .technical_debt
        .as_ref()
        .context("debt should be present")?;
    assert!(debt.ratio > 0.0);
    assert!(debt.complexity_points > 0);
    assert!(debt.code_kloc > 0.0);

    Ok(())
}

// ===========================================================================
// Scenario: Cognitive complexity is populated
// ===========================================================================

#[test]
fn given_branchy_code_cognitive_complexity_populated() -> anyhow::Result<()> {
    let code = "\
fn branchy(x: i32) -> i32 {
    if x > 0 {
        if x > 10 {
            42
        } else {
            x
        }
    } else {
        0
    }
}
";
    let (dir, paths) = write_temp_files(&[("lib.rs", code)])?;
    let export = make_export(vec![make_row("lib.rs", ".", "Rust", 12)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert!(
        report.files[0].cognitive_complexity.is_some(),
        "cognitive complexity should be populated for branchy code"
    );

    Ok(())
}

// ===========================================================================
// Scenario: JavaScript file analysis
// ===========================================================================

#[test]
fn given_javascript_file_detects_functions() -> anyhow::Result<()> {
    let code = "\
function greet(name) {
    if (name) {
        console.log('Hello, ' + name);
    }
}

function add(a, b) {
    return a + b;
}
";
    let (dir, paths) = write_temp_files(&[("index.js", code)])?;
    let export = make_export(vec![make_row("index.js", ".", "JavaScript", 10)]);
    let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)?;

    assert_eq!(report.total_functions, 2);
    assert!(report.avg_cyclomatic > 0.0);

    Ok(())
}

// ===========================================================================
// Regression: issue #219 avg/max cyclomatic share per-function units
// ===========================================================================

#[test]
#[expect(
    clippy::assertions_on_constants,
    reason = "test failure path when build_complexity_report returns Err"
)]
fn given_many_functions_and_one_branchy_fn_avg_le_max_cyclomatic() -> anyhow::Result<()> {
    let mut code = String::from(
        r#"
fn branchy(x: i32, y: bool) -> i32 {
    if x > 0 {
        if y {
            for i in 0..x {
                if i % 2 == 0 {
                    return i;
                }
            }
        }
    }
    match x {
        0 => 0,
        1 => 1,
        _ => x,
    }
}
"#,
    );
    for idx in 0..40 {
        code.push_str(&format!("fn trivial_{idx}() {{ let _ = {idx}; }}\n"));
    }

    let (dir, paths) = write_temp_files(&[("src/main.rs", &code)])?;
    let export = make_export(vec![make_row(
        "src/main.rs",
        "src",
        "Rust",
        code.lines().count(),
    )]);
    if let Ok(report) =
        build_complexity_report(dir.path(), &paths, &export, &default_limits(), false)
    {
        assert!(
            report.total_functions > 10,
            "fixture should detect many functions"
        );
        if let Some(file) = report
            .files
            .iter()
            .max_by_key(|entry| entry.cyclomatic_complexity)
        {
            assert!(
                file.cyclomatic_complexity > file.function_count,
                "file total cyclomatic should exceed per-function max for this fixture"
            );
        }

        assert!(
            report.avg_cyclomatic <= report.max_cyclomatic as f64,
            "avg ({}) must be <= max ({}) in shared per-function units",
            report.avg_cyclomatic,
            report.max_cyclomatic
        );
        assert!(
            report.avg_cyclomatic < report.max_cyclomatic as f64 * 2.0,
            "avg should stay near per-function scale, not file-total scale"
        );
    } else {
        assert!(false, "build_complexity_report failed");
    }
    Ok(())
}

#[test]
fn rust_strings_and_comments_preserve_function_boundaries_and_nesting() -> anyhow::Result<()> {
    use anyhow::Context;
    let code = r##"fn first() {
    let marker = '{';
    let close = "}";
    if flag {
        run(); // {
    } else {
        other();
    }
}
fn second() {
    let message = r#"
fn fake() { {
"#;
    /* { /* { */ } */
}"##;
    let (dir, paths) = write_temp_files(&[("src/lib.rs", code)])?;
    let export = make_export(vec![make_row(
        "src/lib.rs",
        "src",
        "Rust",
        code.lines().count(),
    )]);
    for detail in [false, true] {
        let report =
            build_complexity_report(dir.path(), &paths, &export, &default_limits(), detail)?;
        assert_eq!(report.total_functions, 2);
        assert_eq!(report.max_function_length, 9);
        assert_eq!(report.max_nesting_depth, Some(2));
        let [file] = report.files.as_slice() else {
            anyhow::bail!("expected exactly one file");
        };
        assert_eq!(file.max_nesting, Some(2));
        if detail {
            let functions = file.functions.as_ref().context("details requested")?;
            let spans = functions
                .iter()
                .map(|f| (f.name.as_str(), f.line_start, f.line_end, f.max_nesting))
                .collect::<Vec<_>>();
            assert_eq!(
                spans,
                [("first", 1, 9, Some(2)), ("second", 10, 15, Some(1))]
            );
        } else {
            assert!(file.functions.is_none());
        }
    }
    Ok(())
}

#[test]
fn rust_declarations_do_not_lower_average_complexity() -> anyhow::Result<()> {
    let mixed = "trait T {
    fn a(&self);
    fn b(&self);
    fn c(&self, x: bool) {
        if x { return; }
    }
    fn d(&self);
}";
    let only = "extern \"C\" {\n    fn a();\n    fn b();\n}";
    // The clipped body keeps its place in the average.
    let clipped = "fn a(x: bool) {\n    if x {}\n}\nfn b() {";
    for (sources, functions, average) in [
        (vec![("a.rs", mixed)], 4, 2.0),
        (vec![("a.rs", only)], 2, 1.0),
        (vec![("a.rs", clipped)], 2, 1.0),
        (vec![("a.rs", mixed), ("b.rs", only)], 6, 1.5),
    ] {
        let (dir, paths) = write_temp_files(&sources)?;
        let rows = sources
            .iter()
            .map(|(path, code)| make_row(path, ".", "Rust", code.lines().count()))
            .collect();
        let report = build_complexity_report(
            dir.path(),
            &paths,
            &make_export(rows),
            &default_limits(),
            false,
        )?;
        assert_eq!(report.total_functions, functions);
        assert_eq!(report.avg_cyclomatic, average, "{sources:?}");
    }
    Ok(())
}

#[test]
fn rust_file_fallback_counts_only_visible_decisions() -> anyhow::Result<()> {
    // A declaration or clipped function is inventoried, but has no complete
    // span to score. Preserve the file-level estimate for visible code.
    for (source, expected) in [
        ("trait T {\n    /// if for && ?\n    fn method();\n}", 1),
        ("impl Trait for\n    Type {\n    fn f(&self) {", 1),
        (
            "trait T {\n    fn method(_: impl for\n        <'a> Fn(&'a str));\n}",
            1,
        ),
        (
            "fn f<T:\n    ? Sized>(_: &T) {\n    if /* condition */\n        call()?.is_ok() {",
            3,
        ),
        (
            r##"fn branch(flag: bool) {
    /* while
       if && */ let r#if = r#"for ? ||"#;
    if flag { call()?; } // loop &&"##,
            3,
        ),
    ] {
        let (dir, paths) = write_temp_files(&[("lib.rs", source)])?;
        let export = make_export(vec![make_row(
            "lib.rs",
            ".",
            "Rust",
            source.lines().count(),
        )]);
        let report = build_complexity_report(dir.path(), &paths, &export, &default_limits(), true)?;
        let [file] = report.files.as_slice() else {
            anyhow::bail!("expected one Rust file");
        };
        assert_eq!(file.function_count, 1);
        assert_eq!(file.cyclomatic_complexity, expected, "{source}");
        assert_eq!(report.max_cyclomatic, expected);
        assert!(file.functions.as_ref().is_some_and(Vec::is_empty));
    }
    Ok(())
}
