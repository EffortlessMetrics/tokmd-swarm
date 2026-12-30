//! Deep coverage tests for analysis API surface module.

use super::write_file;
use anyhow::Context as _;
use std::path::PathBuf;

use crate::api_surface::build_api_surface_report;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn default_limits() -> AnalysisLimits {
    AnalysisLimits {
        max_files: None,
        max_bytes: None,
        max_file_bytes: None,
        max_commits: None,
        max_commit_files: None,
    }
}

fn make_row(path: &str, module: &str, lang: &str, kind: FileKind) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: module.to_string(),
        lang: lang.to_string(),
        kind,
        code: 100,
        comments: 10,
        blanks: 5,
        lines: 115,
        bytes: 2000,
        tokens: 500,
    }
}

fn make_export(rows: Vec<FileRow>) -> ExportData {
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::ParentsOnly,
    }
}

// ---------------------------------------------------------------------------
// Empty / no files
// ---------------------------------------------------------------------------

#[test]
fn empty_files_empty_report() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let export = make_export(vec![]);
    let report = build_api_surface_report(tmp.path(), &[], &export, &default_limits())?;
    assert_eq!(report.total_items, 0);
    assert_eq!(report.public_items, 0);
    assert_eq!(report.internal_items, 0);
    assert_eq!(report.public_ratio, 0.0);
    assert_eq!(report.documented_ratio, 0.0);
    assert!(report.by_language.is_empty());
    assert!(report.by_module.is_empty());
    assert!(report.top_exporters.is_empty());
    Ok(())
}

// ---------------------------------------------------------------------------
// Rust: public / internal detection
// ---------------------------------------------------------------------------

#[test]
fn rust_all_public() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn foo() {}\npub struct Bar;\npub enum Baz {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 3);
    assert_eq!(report.public_items, 3);
    assert_eq!(report.internal_items, 0);
    assert!((report.public_ratio - 1.0).abs() < f64::EPSILON);
    Ok(())
}

#[test]
fn rust_all_internal() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "fn foo() {}\nstruct Bar;\nenum Baz {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 3);
    assert_eq!(report.public_items, 0);
    assert_eq!(report.internal_items, 3);
    assert!((report.public_ratio - 0.0).abs() < f64::EPSILON);
    Ok(())
}

#[test]
fn rust_mixed_visibility() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn public_fn() {}\nfn private_fn() {}\npub struct MyType;\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 3);
    assert_eq!(report.public_items, 2);
    assert_eq!(report.internal_items, 1);
    Ok(())
}

#[test]
fn rust_documented_public() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "/// Documented\npub fn documented() {}\npub fn undocumented() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.public_items, 2);
    // 1 documented out of 2 public -> 0.5
    assert!((report.documented_ratio - 0.5).abs() < f64::EPSILON);
    Ok(())
}

// ---------------------------------------------------------------------------
// JavaScript / TypeScript
// ---------------------------------------------------------------------------

#[test]
fn js_export_detection() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "export function handler() {}\nfunction internal() {}\n";
    let rel = write_file(tmp.path(), "src/index.js", code)?;
    let rows = vec![make_row(
        "src/index.js",
        "src",
        "JavaScript",
        FileKind::Parent,
    )];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 2);
    assert_eq!(report.public_items, 1);
    assert_eq!(report.internal_items, 1);
    Ok(())
}

#[test]
fn ts_multiple_exports() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "export interface IFoo {}\nexport type Bar = string;\nexport class Baz {}\nconst internal = 1;\n";
    let rel = write_file(tmp.path(), "src/types.ts", code)?;
    let rows = vec![make_row(
        "src/types.ts",
        "src",
        "TypeScript",
        FileKind::Parent,
    )];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.public_items, 3);
    assert_eq!(report.internal_items, 1);
    assert_eq!(report.total_items, 4);
    Ok(())
}

// ---------------------------------------------------------------------------
// Python
// ---------------------------------------------------------------------------

#[test]
fn python_public_private() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "def public_func():\n    pass\n\ndef _private_func():\n    pass\n\nclass MyClass:\n    pass\n";
    let rel = write_file(tmp.path(), "lib/main.py", code)?;
    let rows = vec![make_row("lib/main.py", "lib", "Python", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 3);
    assert_eq!(report.public_items, 2);
    assert_eq!(report.internal_items, 1);
    Ok(())
}

#[test]
fn python_docstring_detection() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "def documented():\n    \"\"\"Has docstring.\"\"\"\n    pass\n\ndef undocumented():\n    pass\n";
    let rel = write_file(tmp.path(), "lib/utils.py", code)?;
    let rows = vec![make_row("lib/utils.py", "lib", "Python", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.public_items, 2);
    // 1 out of 2 documented -> 0.5
    assert!((report.documented_ratio - 0.5).abs() < f64::EPSILON);
    Ok(())
}

// ---------------------------------------------------------------------------
// Go
// ---------------------------------------------------------------------------

#[test]
fn go_capitalization_visibility() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "func PublicFunc() {}\nfunc privateFunc() {}\ntype MyStruct struct {}\n";
    let rel = write_file(tmp.path(), "pkg/main.go", code)?;
    let rows = vec![make_row("pkg/main.go", "pkg", "Go", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 3);
    assert_eq!(report.public_items, 2);
    assert_eq!(report.internal_items, 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// Java
// ---------------------------------------------------------------------------

#[test]
fn java_public_private() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "public class MyClass {}\nprivate void helper() {}\n";
    let rel = write_file(tmp.path(), "src/MyClass.java", code)?;
    let rows = vec![make_row(
        "src/MyClass.java",
        "src",
        "Java",
        FileKind::Parent,
    )];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 2);
    assert_eq!(report.public_items, 1);
    assert_eq!(report.internal_items, 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// Unsupported language is ignored
// ---------------------------------------------------------------------------

#[test]
fn unsupported_language_excluded() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "# some markdown\n## heading\n";
    let rel = write_file(tmp.path(), "docs/readme.md", code)?;
    let rows = vec![make_row(
        "docs/readme.md",
        "docs",
        "Markdown",
        FileKind::Parent,
    )];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 0);
    Ok(())
}

// ---------------------------------------------------------------------------
// Child rows are skipped (only Parent kind is scanned)
// ---------------------------------------------------------------------------

#[test]
fn child_kind_rows_skipped() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn child_fn() {}\n";
    let rel = write_file(tmp.path(), "src/child.rs", code)?;
    let rows = vec![make_row("src/child.rs", "src", "Rust", FileKind::Child)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 0);
    Ok(())
}

// ---------------------------------------------------------------------------
// Per-language breakdown
// ---------------------------------------------------------------------------

#[test]
fn by_language_breakdown() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let rust_code = "pub fn rust_fn() {}\nfn internal_fn() {}\n";
    let js_code = "export function jsFunc() {}\n";
    let rust_rel = write_file(tmp.path(), "src/lib.rs", rust_code)?;
    let js_rel = write_file(tmp.path(), "src/index.js", js_code)?;
    let rows = vec![
        make_row("src/lib.rs", "src", "Rust", FileKind::Parent),
        make_row("src/index.js", "src", "JavaScript", FileKind::Parent),
    ];
    let export = make_export(rows);

    let report =
        build_api_surface_report(tmp.path(), &[rust_rel, js_rel], &export, &default_limits())?;

    assert!(report.by_language.contains_key("Rust"));
    assert!(report.by_language.contains_key("JavaScript"));

    let rust = report
        .by_language
        .get("Rust")
        .context("missing Rust breakdown")?;
    assert_eq!(rust.total_items, 2);
    assert_eq!(rust.public_items, 1);
    assert_eq!(rust.internal_items, 1);

    let js = report
        .by_language
        .get("JavaScript")
        .context("missing JavaScript breakdown")?;
    assert_eq!(js.total_items, 1);
    assert_eq!(js.public_items, 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// Per-module breakdown
// ---------------------------------------------------------------------------

#[test]
fn by_module_breakdown() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code_a = "pub fn a() {}\n";
    let code_b = "pub fn b() {}\nfn c() {}\n";
    let rel_a = write_file(tmp.path(), "mod_a/lib.rs", code_a)?;
    let rel_b = write_file(tmp.path(), "mod_b/lib.rs", code_b)?;
    let rows = vec![
        make_row("mod_a/lib.rs", "mod_a", "Rust", FileKind::Parent),
        make_row("mod_b/lib.rs", "mod_b", "Rust", FileKind::Parent),
    ];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel_a, rel_b], &export, &default_limits())?;

    assert_eq!(report.by_module.len(), 2);
    // Sorted by total_items descending
    assert_eq!(report.by_module[0].module, "mod_b");
    assert_eq!(report.by_module[0].total_items, 2);
    assert_eq!(report.by_module[1].module, "mod_a");
    assert_eq!(report.by_module[1].total_items, 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// Top exporters
// ---------------------------------------------------------------------------

#[test]
fn top_exporters_sorted_by_public_items() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code_few = "pub fn one() {}\n";
    let code_many = "pub fn a() {}\npub fn b() {}\npub fn c() {}\n";
    let rel_few = write_file(tmp.path(), "src/few.rs", code_few)?;
    let rel_many = write_file(tmp.path(), "src/many.rs", code_many)?;
    let rows = vec![
        make_row("src/few.rs", "src", "Rust", FileKind::Parent),
        make_row("src/many.rs", "src", "Rust", FileKind::Parent),
    ];
    let export = make_export(rows);

    let report =
        build_api_surface_report(tmp.path(), &[rel_few, rel_many], &export, &default_limits())?;

    assert!(!report.top_exporters.is_empty());
    // First exporter should have more public items
    assert!(
        report.top_exporters[0].public_items
            >= report
                .top_exporters
                .get(1)
                .context("expected second exporter")?
                .public_items
    );
    assert_eq!(report.top_exporters[0].public_items, 3);
    Ok(())
}

// ---------------------------------------------------------------------------
// Deterministic output
// ---------------------------------------------------------------------------

#[test]
fn deterministic_output() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn foo() {}\nfn bar() {}\npub struct S;\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let r1 = build_api_surface_report(
        tmp.path(),
        std::slice::from_ref(&rel),
        &export,
        &default_limits(),
    )?;
    let r2 = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(r1.total_items, r2.total_items);
    assert_eq!(r1.public_items, r2.public_items);
    assert_eq!(r1.internal_items, r2.internal_items);
    assert!((r1.public_ratio - r2.public_ratio).abs() < f64::EPSILON);
    assert!((r1.documented_ratio - r2.documented_ratio).abs() < f64::EPSILON);
    Ok(())
}

// ---------------------------------------------------------------------------
// Public ratio calculations
// ---------------------------------------------------------------------------

#[test]
fn public_ratio_zero_when_no_public() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "fn private_a() {}\nfn private_b() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert!((report.public_ratio - 0.0).abs() < f64::EPSILON);
    Ok(())
}

#[test]
fn public_ratio_one_when_all_public() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn a() {}\npub fn b() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert!((report.public_ratio - 1.0).abs() < f64::EPSILON);
    Ok(())
}

#[test]
fn documented_ratio_zero_when_no_docs() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn undoc() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert!((report.documented_ratio - 0.0).abs() < f64::EPSILON);
    Ok(())
}

#[test]
fn documented_ratio_one_when_all_documented() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "/// doc\npub fn a() {}\n/// doc\npub fn b() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert!((report.documented_ratio - 1.0).abs() < f64::EPSILON);
    Ok(())
}

// ---------------------------------------------------------------------------
// File not found is gracefully skipped
// ---------------------------------------------------------------------------

#[test]
fn missing_file_skipped_gracefully() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let rel = PathBuf::from("src/nonexistent.rs");
    let rows = vec![make_row(
        "src/nonexistent.rs",
        "src",
        "Rust",
        FileKind::Parent,
    )];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 0);
    Ok(())
}

// ---------------------------------------------------------------------------
// Multiple files across languages
// ---------------------------------------------------------------------------

#[test]
fn multi_language_report() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let rust_code = "pub fn rust_pub() {}\n";
    let py_code = "def py_pub():\n    pass\ndef _py_priv():\n    pass\n";
    let go_code = "func GoPublic() {}\nfunc goPrivate() {}\n";

    let rust_rel = write_file(tmp.path(), "src/lib.rs", rust_code)?;
    let py_rel = write_file(tmp.path(), "lib/main.py", py_code)?;
    let go_rel = write_file(tmp.path(), "pkg/main.go", go_code)?;

    let rows = vec![
        make_row("src/lib.rs", "src", "Rust", FileKind::Parent),
        make_row("lib/main.py", "lib", "Python", FileKind::Parent),
        make_row("pkg/main.go", "pkg", "Go", FileKind::Parent),
    ];
    let export = make_export(rows);

    let report = build_api_surface_report(
        tmp.path(),
        &[rust_rel, py_rel, go_rel],
        &export,
        &default_limits(),
    )?;

    assert_eq!(report.total_items, 5);
    assert_eq!(report.public_items, 3);
    assert_eq!(report.internal_items, 2);
    assert_eq!(report.by_language.len(), 3);
    Ok(())
}

// ---------------------------------------------------------------------------
// LangApiSurface public_ratio
// ---------------------------------------------------------------------------

#[test]
fn lang_surface_public_ratio_accurate() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn a() {}\npub fn b() {}\nfn c() {}\nfn d() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    let rust = report
        .by_language
        .get("Rust")
        .context("missing Rust breakdown")?;
    // 2 public out of 4 total = 0.5
    assert!((rust.public_ratio - 0.5).abs() < f64::EPSILON);
    Ok(())
}

// ---------------------------------------------------------------------------
// ModuleApiRow public_ratio
// ---------------------------------------------------------------------------

#[test]
fn module_row_public_ratio() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub fn a() {}\nfn b() {}\nfn c() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.by_module.len(), 1);
    let m = report
        .by_module
        .first()
        .context("expected a row in by_module")?;
    // 1 public out of 3 total ≈ 0.3333
    assert!((m.public_ratio - 0.3333).abs() < 0.001);
    Ok(())
}

// ---------------------------------------------------------------------------
// Files with no symbols are excluded from report
// ---------------------------------------------------------------------------

#[test]
fn file_with_no_symbols_excluded() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "// just a comment\n\n";
    let rel = write_file(tmp.path(), "src/empty.rs", code)?;
    let rows = vec![make_row("src/empty.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 0);
    assert!(report.top_exporters.is_empty());
    Ok(())
}

// ---------------------------------------------------------------------------
// Limits: max_bytes stops scanning
// ---------------------------------------------------------------------------

#[test]
fn max_bytes_limit_stops_scanning() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    // Write enough content to exceed a small byte limit
    let code = "pub fn a() {}\npub fn b() {}\n";
    let rel_a = write_file(tmp.path(), "src/a.rs", code)?;
    let rel_b = write_file(tmp.path(), "src/b.rs", code)?;
    let rows = vec![
        make_row("src/a.rs", "src", "Rust", FileKind::Parent),
        make_row("src/b.rs", "src", "Rust", FileKind::Parent),
    ];
    let export = make_export(rows);

    let limits = AnalysisLimits {
        max_bytes: Some(1), // Only 1 byte budget -> stop after first file
        ..default_limits()
    };

    let report = build_api_surface_report(tmp.path(), &[rel_a, rel_b], &export, &limits)?;

    // Should have processed at most the first file
    assert!(report.total_items <= 2);
    Ok(())
}

// ---------------------------------------------------------------------------
// Rust pub(crate) treated as public for API surface
// ---------------------------------------------------------------------------

#[test]
fn rust_pub_crate_counted_as_public() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "pub(crate) fn internal_but_pub() {}\nfn truly_private() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.total_items, 2);
    assert_eq!(report.public_items, 1);
    assert_eq!(report.internal_items, 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// Documented ratio is 0 when no public items exist
// ---------------------------------------------------------------------------

#[test]
fn documented_ratio_zero_when_no_public_items() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "/// documented\nfn private_fn() {}\n";
    let rel = write_file(tmp.path(), "src/lib.rs", code)?;
    let rows = vec![make_row("src/lib.rs", "src", "Rust", FileKind::Parent)];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.public_items, 0);
    assert!((report.documented_ratio - 0.0).abs() < f64::EPSILON);
    Ok(())
}

// ---------------------------------------------------------------------------
// Export abstract class in TypeScript
// ---------------------------------------------------------------------------

#[test]
fn ts_export_abstract_class() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let code = "export abstract class Base {}\n";
    let rel = write_file(tmp.path(), "src/base.ts", code)?;
    let rows = vec![make_row(
        "src/base.ts",
        "src",
        "TypeScript",
        FileKind::Parent,
    )];
    let export = make_export(rows);

    let report = build_api_surface_report(tmp.path(), &[rel], &export, &default_limits())?;

    assert_eq!(report.public_items, 1);
    assert_eq!(report.total_items, 1);
    Ok(())
}
