//! W76 deep tests for `tokmd-analysis content module`.
//!
//! Exercises TODO/FIXME detection edge cases, duplicate detection with
//! cross-module density, import report granularity, content limits
//! boundary conditions, and determinism invariants.

use anyhow::Context;
use std::path::PathBuf;

use crate::content::{
    ContentLimits, ImportGranularity, build_duplicate_report, build_import_report,
    build_todo_report,
};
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

// ═══════════════════════════════════════════════════════════════════
// § 1. TODO/FIXME detection
// ═══════════════════════════════════════════════════════════════════

mod todo_w76 {
    use super::*;

    #[test]
    fn density_zero_when_total_code_is_zero() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "a.rs", b"// TODO: something\n")?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 0)?;
        assert_eq!(r.total, 1);
        assert_eq!(
            r.density_per_kloc, 0.0,
            "density should be 0 when kloc is 0"
        );
        Ok(())
    }

    #[test]
    fn tags_in_multiline_comments_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "/* TODO: first */\n/* FIXME: second */\n/* HACK: third */\n";
        let f = write_file(tmp.path(), "a.rs", content.as_bytes())?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;
        assert_eq!(r.total, 3);
        Ok(())
    }

    #[test]
    fn binary_files_skipped() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        // Binary content with a TODO string embedded
        let mut content = vec![0u8; 100];
        content.extend_from_slice(b"TODO: hidden in binary");
        let f = write_file(tmp.path(), "a.bin", &content)?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;
        assert_eq!(r.total, 0, "binary files should be skipped");
        Ok(())
    }

    #[test]
    fn tags_sorted_by_count_then_alphabetically_in_btreemap() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "// XXX: z\n// FIXME: a\n// HACK: m\n// TODO: x\n// TODO: y\n";
        let f = write_file(tmp.path(), "a.rs", content.as_bytes())?;
        let r = build_todo_report(tmp.path(), &[f], &default_limits(), 1000)?;
        let tag_names: Vec<&str> = r.tags.iter().map(|t| t.tag.as_str()).collect();
        assert_eq!(
            tag_names,
            vec!["TODO", "FIXME", "HACK", "XXX"],
            "tags should be sorted by count then name"
        );
        Ok(())
    }

    #[test]
    fn max_bytes_limit_stops_scanning_across_files() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = b"// TODO: item\n";
        let f1 = write_file(tmp.path(), "a.rs", content)?;
        let f2 = write_file(tmp.path(), "b.rs", content)?;
        let f3 = write_file(tmp.path(), "c.rs", content)?;
        let limits = ContentLimits {
            max_bytes: Some(content.len() as u64),
            max_file_bytes: None,
        };
        let r = build_todo_report(tmp.path(), &[f1, f2, f3], &limits, 1000)?;
        // Only the first file should be scanned before budget is exhausted
        assert_eq!(r.total, 1, "the budget covers exactly one file");
        Ok(())
    }
}

// ═══════════════════════════════════════════════════════════════════
// § 2. Duplicate detection with cross-module density
// ═══════════════════════════════════════════════════════════════════

mod duplicate_w76 {
    use super::*;

    #[test]
    fn cross_module_density_tracks_separate_modules() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = b"shared code content for duplication\n";
        let f1 = write_file(tmp.path(), "src/a.rs", content)?;
        let f2 = write_file(tmp.path(), "lib/a.rs", content)?;
        let e = make_export(vec![
            make_row("src/a.rs", "src", "Rust", content.len()),
            make_row("lib/a.rs", "lib", "Rust", content.len()),
        ]);
        let r = build_duplicate_report(tmp.path(), &[f1, f2], &e, &default_limits())?;
        let density = r.density.as_ref().context("expected duplicate density")?;
        assert!(
            density.by_module.len() >= 2,
            "density should track both modules"
        );
        Ok(())
    }

    #[test]
    fn file_size_limit_excludes_large_files() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let big = vec![0u8; 200];
        let small = b"tiny\n";
        let f1 = write_file(tmp.path(), "big1.rs", &big)?;
        let f2 = write_file(tmp.path(), "big2.rs", &big)?;
        let f3 = write_file(tmp.path(), "sm1.rs", small)?;
        let f4 = write_file(tmp.path(), "sm2.rs", small)?;
        let e = make_export(vec![
            make_row("big1.rs", "src", "Rust", 200),
            make_row("big2.rs", "src", "Rust", 200),
            make_row("sm1.rs", "src", "Rust", 5),
            make_row("sm2.rs", "src", "Rust", 5),
        ]);
        let limits = ContentLimits {
            max_bytes: None,
            max_file_bytes: Some(100),
        };
        let r = build_duplicate_report(tmp.path(), &[f1, f2, f3, f4], &e, &limits)?;
        // Big files should be excluded; only small files considered
        assert_eq!(r.groups.len(), 1);
        assert_eq!(r.groups[0].bytes, small.len() as u64);
        Ok(())
    }

    #[test]
    fn single_file_never_duplicate() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "only.rs", b"unique\n")?;
        let e = make_export(vec![make_row("only.rs", "src", "Rust", 7)]);
        let r = build_duplicate_report(tmp.path(), &[f], &e, &default_limits())?;
        assert!(r.groups.is_empty());
        assert_eq!(r.wasted_bytes, 0);
        Ok(())
    }

    #[test]
    fn different_sizes_same_content_prefix_not_duplicate() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f1 = write_file(tmp.path(), "a.rs", b"prefix content\n")?;
        let f2 = write_file(tmp.path(), "b.rs", b"prefix content\nextra line\n")?;
        let e = make_export(vec![
            make_row("a.rs", "src", "Rust", 15),
            make_row("b.rs", "src", "Rust", 27),
        ]);
        let r = build_duplicate_report(tmp.path(), &[f1, f2], &e, &default_limits())?;
        assert!(r.groups.is_empty(), "different-size files should not match");
        Ok(())
    }

    #[test]
    fn wasted_pct_of_codebase_correct() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = b"exactly 10 b\n";
        let f1 = write_file(tmp.path(), "a.rs", content)?;
        let f2 = write_file(tmp.path(), "b.rs", content)?;
        let e = make_export(vec![
            make_row("a.rs", "src", "Rust", content.len()),
            make_row("b.rs", "src", "Rust", content.len()),
        ]);
        let r = build_duplicate_report(tmp.path(), &[f1, f2], &e, &default_limits())?;
        let density = r.density.as_ref().context("expected duplicate density")?;
        assert!(density.wasted_pct_of_codebase > 0.0);
        assert!(density.wasted_pct_of_codebase <= 1.0);
        Ok(())
    }
}

// ═══════════════════════════════════════════════════════════════════
// § 3. Import report
// ═══════════════════════════════════════════════════════════════════

mod import_w76 {
    use super::*;

    #[test]
    fn module_granularity_aggregates_by_module() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "use std::collections::HashMap;\nuse std::io;\n";
        let f = write_file(tmp.path(), "src/lib.rs", content.as_bytes())?;
        let e = make_export(vec![make_row("src/lib.rs", "src", "Rust", content.len())]);
        let r = build_import_report(
            tmp.path(),
            &[f],
            &e,
            ImportGranularity::Module,
            &default_limits(),
        )?;
        assert_eq!(r.granularity, "module");
        assert_eq!(r.edges.len(), 1);
        assert_eq!(
            r.edges.first().map(|edge| (edge.to.as_str(), edge.count)),
            Some(("std", 2))
        );
        for edge in &r.edges {
            assert_eq!(
                edge.from, "src",
                "module granularity should use module name"
            );
        }
        Ok(())
    }

    #[test]
    fn file_granularity_uses_file_path() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "use std::collections::HashMap;\n";
        let f = write_file(tmp.path(), "src/lib.rs", content.as_bytes())?;
        let e = make_export(vec![make_row("src/lib.rs", "src", "Rust", content.len())]);
        let r = build_import_report(
            tmp.path(),
            &[f],
            &e,
            ImportGranularity::File,
            &default_limits(),
        )?;
        assert_eq!(r.granularity, "file");
        let sources: Vec<_> = r
            .edges
            .iter()
            .map(|edge| (edge.from.as_str(), edge.to.as_str()))
            .collect();
        assert_eq!(sources, [("src/lib.rs", "std")]);
        Ok(())
    }

    #[test]
    fn no_imports_produce_empty_edges() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "fn main() { println!(\"hello\"); }\n";
        let f = write_file(tmp.path(), "src/main.rs", content.as_bytes())?;
        let e = make_export(vec![make_row("src/main.rs", "src", "Rust", content.len())]);
        let r = build_import_report(
            tmp.path(),
            &[f],
            &e,
            ImportGranularity::Module,
            &default_limits(),
        )?;
        assert!(r.edges.is_empty());
        Ok(())
    }

    #[test]
    fn edges_sorted_by_count_descending() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "use anyhow::Result;\nuse std::io;\nuse std::io::Read;\n";
        let f = write_file(tmp.path(), "src/lib.rs", content.as_bytes())?;
        let e = make_export(vec![make_row("src/lib.rs", "src", "Rust", content.len())]);
        let r = build_import_report(
            tmp.path(),
            &[f],
            &e,
            ImportGranularity::Module,
            &default_limits(),
        )?;
        let edges: Vec<_> = r
            .edges
            .iter()
            .map(|edge| (edge.to.as_str(), edge.count))
            .collect();
        assert_eq!(edges, [("std", 2), ("anyhow", 1)]);
        Ok(())
    }

    #[test]
    fn unsupported_language_produces_no_edges() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "some random text with import statements\n";
        let f = write_file(tmp.path(), "data.txt", content.as_bytes())?;
        let e = make_export(vec![make_row("data.txt", "root", "Text", content.len())]);
        let r = build_import_report(
            tmp.path(),
            &[f],
            &e,
            ImportGranularity::Module,
            &default_limits(),
        )?;
        assert!(r.edges.is_empty());
        Ok(())
    }
}

// ═══════════════════════════════════════════════════════════════════
// § 4. Determinism and structural invariants
// ═══════════════════════════════════════════════════════════════════

mod invariants_w76 {
    use super::*;

    #[test]
    fn todo_report_stable_across_runs() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(
            tmp.path(),
            "a.rs",
            b"// TODO: a\n// FIXME: b\n// HACK: c\n// XXX: d\n",
        )?;
        let files = vec![f];
        let r1 = build_todo_report(tmp.path(), &files, &default_limits(), 2000)?;
        let r2 = build_todo_report(tmp.path(), &files, &default_limits(), 2000)?;
        assert_eq!(r1.total, 4);
        assert_eq!(serde_json::to_string(&r1)?, serde_json::to_string(&r2)?,);
        Ok(())
    }

    #[test]
    fn duplicate_density_by_module_sorted_by_wasted_bytes() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        // Three copies of three bytes waste six. A pair of five-byte files
        // wastes five despite using more bytes in total. Reverse the module
        // names so a BTreeMap traversal cannot stand in for the sort.
        let mut files = Vec::new();
        let mut rows = Vec::new();
        for (path, module, content) in [
            ("s1.rs", "z_short", b"sm\n".as_slice()),
            ("s2.rs", "z_short", b"sm\n"),
            ("s3.rs", "z_short", b"sm\n"),
            ("b1.rs", "a_long", b"long\n"),
            ("b2.rs", "a_long", b"long\n"),
            ("t1.rs", "m_tied", b"also\n"),
            ("t2.rs", "m_tied", b"also\n"),
        ] {
            files.push(write_file(tmp.path(), path, content)?);
            rows.push(make_row(path, module, "Rust", content.len()));
        }
        let r = build_duplicate_report(tmp.path(), &files, &make_export(rows), &default_limits())?;
        let density = r.density.as_ref().context("expected duplicate density")?;
        assert_eq!(density.duplicate_groups, 3);
        let ordered: Vec<_> = density
            .by_module
            .iter()
            .map(|row| (row.module.as_str(), row.wasted_bytes, row.duplicated_bytes))
            .collect();
        assert_eq!(
            ordered,
            [("z_short", 6, 9), ("a_long", 5, 10), ("m_tied", 5, 10)]
        );
        Ok(())
    }

    #[test]
    fn import_report_deterministic() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "use std::io;\nuse std::collections::HashMap;\n";
        let f = write_file(tmp.path(), "src/lib.rs", content.as_bytes())?;
        let e = make_export(vec![make_row("src/lib.rs", "src", "Rust", content.len())]);
        let files = vec![f];
        let r1 = build_import_report(
            tmp.path(),
            &files,
            &e,
            ImportGranularity::Module,
            &default_limits(),
        )?;
        let r2 = build_import_report(
            tmp.path(),
            &files,
            &e,
            ImportGranularity::Module,
            &default_limits(),
        )?;
        assert_eq!(r1.edges.len(), 1);
        assert_eq!(
            r1.edges.first().map(|edge| (edge.to.as_str(), edge.count)),
            Some(("std", 2))
        );
        assert_eq!(serde_json::to_string(&r1)?, serde_json::to_string(&r2)?,);
        Ok(())
    }

    #[test]
    fn empty_file_list_produces_zero_todo_report() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let r = build_todo_report(tmp.path(), &[], &default_limits(), 5000)?;
        assert_eq!(r.total, 0);
        assert!(r.tags.is_empty());
        assert_eq!(r.density_per_kloc, 0.0);
        Ok(())
    }
}
