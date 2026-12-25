//! Budgets are per scan. Count bytes from the reader, never export estimates or
//! parsed string lengths.

use std::{fs, path::PathBuf};

use anyhow::Result;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

use crate::content::{ContentLimits, ImportGranularity, build_import_report, build_todo_report};

fn fixture() -> ([PathBuf; 2], ExportData) {
    let files = [PathBuf::from("a.rs"), PathBuf::from("b.rs")];
    let rows = files
        .iter()
        .map(|path| FileRow {
            path: path.display().to_string(),
            module: "src".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 1,
            comments: 0,
            blanks: 0,
            lines: 1,
            bytes: 99, // Deliberately stale.
            tokens: 5,
        })
        .collect();
    (
        files,
        ExportData {
            rows,
            module_roots: vec![],
            module_depth: 1,
            children: ChildIncludeMode::Separate,
        },
    )
}

#[test]
fn todo_charges_binary_files_and_caps_the_last_read() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (files, _) = fixture();
    let [a, b] = &files;
    fs::write(root.join(a), b"\0\0")?;
    fs::write(root.join(b), b"TODO FIXME")?;
    for (total, per_file, expected) in [
        (0, u64::MAX, 0),
        (1, u64::MAX, 0),
        (2, 10, 0),
        (3, 10, 0),
        (7, 10, 1),
        (12, 5, 1),
        (12, 0, 0),
        (u64::MAX, u64::MAX, 2),
    ] {
        let limits = ContentLimits {
            max_bytes: Some(total),
            max_file_bytes: Some(per_file),
        };
        assert_eq!(
            build_todo_report(root, &files, &limits, 2)?.total,
            expected,
            "total {total}, per file {per_file}"
        );
    }
    Ok(())
}

#[test]
fn imports_count_raw_bytes_and_never_parse_a_cut_target() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (files, export) = fixture();
    let [a, b] = &files;
    let last = "use serde_json::Value;";
    fs::write(root.join(b), last)?;
    for first in [
        b"\r\n\r\n".as_slice(),
        b"\n\n",
        b"\xff\n",
        b"// \xc3\xa9\r\n",
    ] {
        fs::write(root.join(a), first)?;
        let exact = first.len() + last.len();
        for (limit, expected) in [(0, 0), (first.len() + 9, 0), (exact - 1, 0), (exact, 1)] {
            let limits = ContentLimits {
                max_bytes: Some(limit as u64),
                max_file_bytes: None,
            };
            let report =
                build_import_report(root, &files, &export, ImportGranularity::File, &limits)?;
            assert_eq!(
                report.edges.len(),
                expected,
                "prefix {first:?}, limit {limit}"
            );
            if let Some(edge) = report.edges.first() {
                assert_eq!(edge.to, "serde_json");
            }
        }
    }
    Ok(())
}

#[cfg(feature = "walk")]
#[test]
fn source_metrics_use_only_the_remaining_bytes() -> Result<()> {
    use tokmd_analysis_types::AnalysisLimits;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (files, export) = fixture();
    let [a, b] = &files;
    let first = "pub fn kept() { let a = 1; }\n";
    fs::write(root.join(a), first)?;
    fs::write(root.join(b), "    pub fn ignored() { let b = 2; }\n")?;
    let limits = AnalysisLimits {
        max_bytes: Some(first.len() as u64 + 1),
        ..Default::default()
    };
    let cc = crate::complexity::build_complexity_report(root, &files, &export, &limits, false)?;
    assert_eq!(cc.total_functions, 1);
    let api = crate::api_surface::build_api_surface_report(root, &files, &export, &limits)?;
    assert_eq!(api.public_items, 1);
    #[cfg(feature = "halstead")]
    {
        use crate::halstead::build_halstead_report;
        let first = build_halstead_report(root, std::slice::from_ref(a), &export, &limits)?;
        let both = build_halstead_report(root, &files, &export, &limits)?;
        assert!(first.length > 0);
        assert_eq!(both.length, first.length);
    }
    Ok(())
}

#[cfg(feature = "walk")]
#[test]
fn entropy_divides_remaining_bytes_between_head_and_tail() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (files, export) = fixture();
    let [a, b] = &files;
    fs::write(root.join(a), "aaaa")?;
    // High entropy stays reportable when the total cuts the sample short.
    fs::write(root.join(b), (0..=u8::MAX).collect::<Vec<_>>())?;
    let limits = tokmd_analysis_types::AnalysisLimits {
        max_bytes: Some(204),
        max_file_bytes: Some(250),
        ..Default::default()
    };
    let entropy = crate::entropy::build_entropy_report(root, &files, &export, &limits)?;
    let samples: Vec<_> = entropy.suspects.iter().map(|s| s.sample_bytes).collect();
    assert_eq!(samples, [200, 4]);
    Ok(())
}

#[test]
fn cache_hits_spend_the_same_budget_and_exhaustion_skips_missing_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let files = ["a", "b", "missing"].map(PathBuf::from);
    let [a, b, _] = &files;
    fs::write(root.join(a), b"\n")?;
    fs::write(root.join(b), b"TODO FIXME")?;
    let limits = ContentLimits {
        max_bytes: Some(6),
        max_file_bytes: None,
    };
    let scan = || build_todo_report(root, &files, &limits, 1);
    assert_eq!(scan()?.total, 1);
    let ((first, second), cache) = crate::io_cache::scope(|| (scan(), scan()));
    assert_eq!((first?.total, second?.total), (1, 1));
    assert_eq!(cache.hits, 2);
    assert_eq!(cache.bytes_served, 6);
    Ok(())
}

#[test]
fn clipped_identifiers_do_not_create_new_tags() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let files = [PathBuf::from("sample.rs")];
    let path = root.join("sample.rs");
    for (source, expected) in [("// TODO_app", 0), ("// TODOé", 0), ("// TODO", 1)] {
        fs::write(&path, source)?;
        for cap in 7..=source.len() {
            let limits = ContentLimits {
                max_bytes: Some(cap as u64),
                max_file_bytes: None,
            };
            assert_eq!(
                build_todo_report(root, &files, &limits, 1)?.total,
                expected,
                "source {source:?} with cap {cap}"
            );
        }
    }
    Ok(())
}

#[test]
fn split_utf8_keeps_complete_source_but_invalid_text_is_still_skipped() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let (files, export) = fixture();
    #[cfg(not(feature = "walk"))]
    let _ = export;
    let [a, _] = &files;
    let path = root.join(a);
    let files = std::slice::from_ref(a);
    let prefix = "pub fn ok() {}\n// TODO\n";
    let cap = prefix.len() as u64 + 1;
    let limits = ContentLimits {
        max_bytes: Some(cap),
        max_file_bytes: None,
    };
    for (tail, expected) in [
        ("é\n".as_bytes(), 1),
        (b"\xc3".as_slice(), 0),
        (b"\xff\n", 0),
        (b"\0\n", 0),
    ] {
        fs::write(&path, [prefix.as_bytes(), tail].concat())?;
        assert_eq!(build_todo_report(root, files, &limits, 1)?.total, expected);
        #[cfg(feature = "walk")]
        {
            let limits = tokmd_analysis_types::AnalysisLimits {
                max_file_bytes: Some(cap),
                ..Default::default()
            };
            let cc =
                crate::complexity::build_complexity_report(root, files, &export, &limits, false)?;
            assert_eq!(cc.total_functions, expected);
            let api = crate::api_surface::build_api_surface_report(root, files, &export, &limits)?;
            assert_eq!(api.public_items, expected);
        }
    }
    Ok(())
}
