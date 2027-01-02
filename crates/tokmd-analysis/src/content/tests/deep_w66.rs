//! W66 deep tests for `tokmd-analysis content module`.
//!
//! Exercises TODO detection, duplicate reporting, edge cases, and density calculations.

use std::path::PathBuf;

use crate::content::{ContentLimits, build_todo_report};
use tempfile::TempDir;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── Helpers ─────────────────────────────────────────────────────

fn make_row(path: &str, module: &str, lang: &str, bytes: usize) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: module.to_string(),
        lang: lang.to_string(),
        kind: FileKind::Parent,
        code: 100,
        comments: 10,
        blanks: 5,
        lines: 115,
        bytes,
        tokens: 200,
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

fn default_limits() -> ContentLimits {
    ContentLimits {
        max_bytes: None,
        max_file_bytes: None,
    }
}

fn write_file(dir: &std::path::Path, rel: &str, content: &[u8]) -> std::io::Result<PathBuf> {
    let full = dir.join(rel);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&full, content)?;
    Ok(PathBuf::from(rel))
}

// ── TODO density calculation ────────────────────────────────────

mod todo_density_w66 {
    use super::*;

    #[test]
    fn zero_code_lines_yields_zero_density() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "a.rs", b"// TODO: something\n")?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 0)?;
        assert_eq!(r.total, 1);
        assert_eq!(r.density_per_kloc, 0.0);
        Ok(())
    }

    #[test]
    fn single_todo_in_1000_lines() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "a.rs", b"// TODO: fix\nfn main() {}\n")?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;
        assert_eq!(r.total, 1);
        assert!((r.density_per_kloc - 1.0).abs() < 0.01);
        Ok(())
    }

    #[test]
    fn multiple_tags_in_same_file() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "// TODO: a\n// FIXME: b\n// HACK: c\n// XXX: d\nfn main() {}\n";
        let f = write_file(tmp.path(), "a.rs", content.as_bytes())?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;
        assert_eq!(r.total, 4);
        let tag_names: Vec<&str> = r.tags.iter().map(|t| t.tag.as_str()).collect();
        let mut sorted = tag_names.clone();
        sorted.sort();
        assert_eq!(tag_names, sorted, "tags should be in BTreeMap order");
        Ok(())
    }

    #[test]
    fn todo_density_across_multiple_files() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f1 = write_file(tmp.path(), "a.rs", b"// TODO: first\n")?;
        let f2 = write_file(tmp.path(), "b.rs", b"// TODO: second\n// FIXME: third\n")?;
        let r = build_todo_report(tmp.path(), &[f1, f2], &default_limits(), 2000)?;
        assert_eq!(r.total, 3);
        assert!((r.density_per_kloc - 1.5).abs() < 0.01);
        Ok(())
    }

    #[test]
    fn no_tags_produces_zero_total() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(
            tmp.path(),
            "clean.rs",
            b"fn main() { println!(\"hello\"); }\n",
        )?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 500)?;
        assert_eq!(r.total, 0);
        assert_eq!(r.density_per_kloc, 0.0);
        for tag in &r.tags {
            assert_eq!(tag.count, 0, "tag {} should have 0 count", tag.tag);
        }
        Ok(())
    }

    #[test]
    fn empty_file_list_produces_zero() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let r = build_todo_report(tmp.path(), &[], &default_limits(), 1000)?;
        assert_eq!(r.total, 0);
        Ok(())
    }

    #[test]
    fn binary_files_skipped() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let mut content = b"\x00\x01\x02\x03".to_vec();
        content.resize(512, 0);
        let f = write_file(tmp.path(), "binary.bin", &content)?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;
        assert_eq!(r.total, 0);
        let text = write_file(tmp.path(), "text.rs", b"// TODO: marker\n")?;
        let marked = write_file(
            tmp.path(),
            "marked.bin",
            b"\x00\x01\x02\x03// TODO: marker\n",
        )?;
        let visible = build_todo_report(tmp.path(), &[text], &default_limits(), 1000)?;
        let hidden = build_todo_report(tmp.path(), &[marked], &default_limits(), 1000)?;
        assert_eq!((visible.total, hidden.total), (1, 0));
        Ok(())
    }

    #[test]
    fn todo_in_string_literal_still_counted() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "let s = \"TODO: this is in a string\";\n";
        let f = write_file(tmp.path(), "a.rs", content.as_bytes())?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 100)?;
        assert_eq!(r.total, 1);
        Ok(())
    }

    #[test]
    fn todo_report_ignores_identifier_like_tag_substrings() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "\
let todo_app = 1;
let TODO1 = 2;
let methodTODO = 3;
let todos = [];
// TODO: real work
// FIXME(real issue)
";
        let f = write_file(tmp.path(), "a.rs", content.as_bytes())?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;

        assert_eq!(r.total, 2);
        assert!(r.tags.iter().any(|tag| tag.tag == "TODO" && tag.count == 1));
        assert!(
            r.tags
                .iter()
                .any(|tag| tag.tag == "FIXME" && tag.count == 1)
        );
        Ok(())
    }
}

// ── Content limits ──────────────────────────────────────────────

mod content_limits_w66 {
    use super::*;

    #[test]
    fn max_bytes_limit_stops_scanning() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let mut files = Vec::new();
        for i in 0..100 {
            files.push(write_file(
                tmp.path(),
                &format!("f{i}.rs"),
                b"// TODO: item\nfn main() {}\n",
            )?);
        }
        let limits = ContentLimits {
            max_bytes: Some(50),
            max_file_bytes: None,
        };
        let r = build_todo_report(tmp.path(), &files, &limits, 10000)?;
        assert_eq!(r.total, 2, "the second sample still contains its TODO");
        Ok(())
    }

    #[test]
    fn zero_max_bytes_scans_nothing() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "a.rs", b"// TODO: x\n")?;
        let limits = ContentLimits {
            max_bytes: Some(0),
            max_file_bytes: None,
        };
        let r = build_todo_report(tmp.path(), std::slice::from_ref(&f), &limits, 1000)?;
        assert_eq!(r.total, 0);
        let full = build_todo_report(tmp.path(), &[f], &ContentLimits::default(), 1000)?;
        assert_eq!(full.total, 1);
        Ok(())
    }
}

// ── Duplicate detection helpers ─────────────────────────────────

mod duplicate_detection_w66 {
    use super::*;
    use crate::content::build_duplicate_report;

    #[test]
    fn no_duplicates_when_all_unique() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f1 = write_file(tmp.path(), "a.rs", b"fn a() {}")?;
        let f2 = write_file(tmp.path(), "b.rs", b"fn b() {}")?;
        let export = make_export(vec![
            make_row("a.rs", "src", "Rust", 9),
            make_row("b.rs", "src", "Rust", 9),
        ]);
        let r = build_duplicate_report(tmp.path(), &[f1, f2], &export, &default_limits())?;
        assert_eq!(r.wasted_bytes, 0);
        assert!(r.groups.is_empty());
        Ok(())
    }

    #[test]
    fn exact_duplicates_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = b"fn shared() { println!(\"hello\"); }\n";
        let f1 = write_file(tmp.path(), "a.rs", content)?;
        let f2 = write_file(tmp.path(), "b.rs", content)?;
        let export = make_export(vec![
            make_row("a.rs", "src", "Rust", content.len()),
            make_row("b.rs", "src", "Rust", content.len()),
        ]);
        let r = build_duplicate_report(tmp.path(), &[f1, f2], &export, &default_limits())?;
        assert_eq!(r.groups.len(), 1);
        assert_eq!(r.groups[0].files.len(), 2);
        assert_eq!(r.wasted_bytes, content.len() as u64);
        Ok(())
    }

    #[test]
    fn empty_files_not_counted_as_duplicates() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f1 = write_file(tmp.path(), "a.rs", b"")?;
        let f2 = write_file(tmp.path(), "b.rs", b"")?;
        let export = make_export(vec![
            make_row("a.rs", "src", "Rust", 0),
            make_row("b.rs", "src", "Rust", 0),
        ]);
        let r = build_duplicate_report(tmp.path(), &[f1, f2], &export, &default_limits())?;
        assert_eq!(r.wasted_bytes, 0);
        Ok(())
    }

    #[test]
    fn duplicate_groups_sorted_by_bytes_desc() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let small = b"small";
        let big = b"a much bigger duplicated file content here";
        let f1 = write_file(tmp.path(), "s1.rs", small)?;
        let f2 = write_file(tmp.path(), "s2.rs", small)?;
        let f3 = write_file(tmp.path(), "b1.rs", big)?;
        let f4 = write_file(tmp.path(), "b2.rs", big)?;
        let export = make_export(vec![
            make_row("s1.rs", "src", "Rust", small.len()),
            make_row("s2.rs", "src", "Rust", small.len()),
            make_row("b1.rs", "src", "Rust", big.len()),
            make_row("b2.rs", "src", "Rust", big.len()),
        ]);
        let r = build_duplicate_report(tmp.path(), &[f1, f2, f3, f4], &export, &default_limits())?;
        assert_eq!(r.groups.len(), 2);
        assert!(r.groups[0].bytes >= r.groups[1].bytes);
        Ok(())
    }

    #[test]
    fn strategy_is_exact_blake3() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let r = build_duplicate_report(tmp.path(), &[], &make_export(vec![]), &default_limits())?;
        assert_eq!(r.strategy, "exact-blake3");
        Ok(())
    }
}

// ── Determinism ─────────────────────────────────────────────────

mod determinism_w66 {
    use super::*;

    #[test]
    fn todo_report_deterministic() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "a.rs", b"// TODO: x\n// FIXME: y\n")?;
        let r1 = build_todo_report(
            tmp.path(),
            std::slice::from_ref(&f),
            &default_limits(),
            1000,
        )?;
        let r2 = build_todo_report(
            tmp.path(),
            std::slice::from_ref(&f),
            &default_limits(),
            1000,
        )?;
        assert_eq!(r1.total, 2);
        assert_eq!(serde_json::to_string(&r1)?, serde_json::to_string(&r2)?,);
        Ok(())
    }

    #[test]
    fn todo_tags_sorted_by_count_then_alphabetically() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "// XXX: z\n// FIXME: f\n// FIXME: f2\n// TODO: t\n// HACK: h\n// HACK: h2\n";
        let f = write_file(tmp.path(), "a.rs", content.as_bytes())?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;
        let names: Vec<&str> = r.tags.iter().map(|t| t.tag.as_str()).collect();
        assert_eq!(names, vec!["FIXME", "HACK", "TODO", "XXX"]);
        Ok(())
    }
}
