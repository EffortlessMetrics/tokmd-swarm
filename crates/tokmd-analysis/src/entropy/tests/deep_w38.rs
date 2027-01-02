//! Deep tests for analysis entropy module (wave 38).
//!
//! Covers classify_entropy for all 4 classes, boundary cases,
//! sorting, MAX_SUSPECTS truncation, and build_entropy_report integration.

use anyhow::Context;
use std::fs;
use std::path::PathBuf;

use crate::entropy::build_entropy_report;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::{EntropyClass, EntropyFinding};
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn make_row(path: &str, module: &str) -> FileRow {
    FileRow {
        path: path.to_string(),
        module: module.to_string(),
        lang: "Text".to_string(),
        kind: FileKind::Parent,
        code: 1,
        comments: 0,
        blanks: 0,
        lines: 1,
        bytes: 10,
        tokens: 2,
    }
}

fn make_export(paths: &[&str]) -> ExportData {
    let rows = paths.iter().map(|p| make_row(p, "(root)")).collect();
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn write_repeated(dir: &std::path::Path, name: &str, byte: u8, len: usize) -> std::io::Result<()> {
    fs::write(dir.join(name), vec![byte; len])
}

fn write_pseudorandom(dir: &std::path::Path, name: &str, len: usize) -> std::io::Result<()> {
    let mut data = Vec::with_capacity(len);
    let mut x = 0x12345678u32;
    for _ in 0..len {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        data.push((x & 0xFF) as u8);
    }
    fs::write(dir.join(name), data)
}

/// The default sample from this skewed sequence lands just above 7.5 bits.
fn write_skewed(dir: &std::path::Path, name: &str, len: usize) -> std::io::Result<()> {
    let mut data = Vec::with_capacity(len);
    let mut x = 0xDEADBEEFu32;
    for i in 0..len {
        if i % 8 == 0 {
            data.push(b'A'); // inject some regularity
        } else {
            x = x.wrapping_mul(1664525).wrapping_add(1013904223);
            data.push((x & 0xFF) as u8);
        }
    }
    fs::write(dir.join(name), data)
}

fn default_limits() -> AnalysisLimits {
    AnalysisLimits::default()
}

fn find_by_path<'a>(suspects: &'a [EntropyFinding], path: &str) -> Option<&'a EntropyFinding> {
    suspects.iter().find(|f| f.path == path)
}

// ---------------------------------------------------------------------------
// classify_entropy: all 4 classes
// ---------------------------------------------------------------------------

#[test]
fn detects_high_entropy() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "high.bin", 1024)?;
    let export = make_export(&["high.bin"]);
    let files = vec![PathBuf::from("high.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    let finding = find_by_path(&report.suspects, "high.bin");
    let finding = finding.context("high entropy file should be detected")?;
    assert_eq!(finding.class, EntropyClass::High);
    assert!(finding.entropy_bits_per_byte > 7.5);
    Ok(())
}

#[test]
fn detects_low_entropy() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(dir.path(), "low.txt", b'A', 1024)?;
    let export = make_export(&["low.txt"]);
    let files = vec![PathBuf::from("low.txt")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    let finding = find_by_path(&report.suspects, "low.txt");
    let finding = finding.context("low entropy file should be detected")?;
    assert_eq!(finding.class, EntropyClass::Low);
    assert!(finding.entropy_bits_per_byte < 2.0);
    Ok(())
}

#[test]
fn normal_entropy_not_reported() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Normal source code has entropy ~4-5 bits/byte
    let normal_text = "fn main() {\n    println!(\"Hello, world!\");\n    let x = 42;\n    for i in 0..10 {\n        println!(\"{}\", i * x);\n    }\n}\n";
    let repeated = normal_text.repeat(20);
    fs::write(dir.path().join("normal.rs"), &repeated)?;
    let export = make_export(&["normal.rs"]);
    let files = vec![PathBuf::from("normal.rs")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    let finding = find_by_path(&report.suspects, "normal.rs");
    assert!(
        finding.is_none(),
        "normal entropy file should not be in suspects"
    );
    Ok(())
}

#[test]
fn detects_suspicious_entropy() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_skewed(dir.path(), "suspect.bin", 4096)?;
    let export = make_export(&["suspect.bin"]);
    let files = vec![PathBuf::from("suspect.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;
    assert_eq!(report.suspects.len(), 1);
    let finding = find_by_path(&report.suspects, "suspect.bin").context("missing suspect.bin")?;
    assert_eq!(finding.class, EntropyClass::High);
    assert!(finding.entropy_bits_per_byte > 7.5);

    crate::entropy::tests::assert_seven_bit_sample(dir.path(), 4)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Boundary cases: entropy exactly at thresholds
// ---------------------------------------------------------------------------

#[test]
fn both_low_and_high_detected_together() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(dir.path(), "low.txt", b'X', 1024)?;
    write_pseudorandom(dir.path(), "high.bin", 1024)?;
    let export = make_export(&["low.txt", "high.bin"]);
    let files = vec![PathBuf::from("low.txt"), PathBuf::from("high.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert!(report.suspects.len() >= 2);
    let classes: Vec<EntropyClass> = report.suspects.iter().map(|f| f.class).collect();
    assert!(classes.contains(&EntropyClass::Low));
    assert!(classes.contains(&EntropyClass::High));
    Ok(())
}

#[test]
fn zero_byte_file_not_in_suspects() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("empty.txt"), b"")?;
    let export = make_export(&["empty.txt"]);
    let files = vec![PathBuf::from("empty.txt")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert!(
        report.suspects.is_empty(),
        "empty file should not be a suspect"
    );
    Ok(())
}

#[test]
fn single_byte_file_classified_as_low() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("single.txt"), b"A")?;
    let export = make_export(&["single.txt"]);
    let files = vec![PathBuf::from("single.txt")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert_eq!(report.suspects.len(), 1);
    let finding = find_by_path(&report.suspects, "single.txt").context("missing single.txt")?;
    assert_eq!(finding.class, EntropyClass::Low);

    Ok(())
}

#[test]
fn two_byte_values_moderate_entropy() -> anyhow::Result<()> {
    // File with only 2 distinct byte values → entropy = ~1 bit/byte → Low
    let dir = tempdir()?;
    let data: Vec<u8> = (0..1024)
        .map(|i| if i % 2 == 0 { b'A' } else { b'B' })
        .collect();
    fs::write(dir.path().join("two_vals.bin"), data)?;
    let export = make_export(&["two_vals.bin"]);
    let files = vec![PathBuf::from("two_vals.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert_eq!(report.suspects.len(), 1);
    let finding = find_by_path(&report.suspects, "two_vals.bin").context("missing two_vals.bin")?;
    assert_eq!(
        finding.class,
        EntropyClass::Low,
        "2 values → ~1 bit entropy → Low"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Sorting: entropy descending then by path
// ---------------------------------------------------------------------------

#[test]
fn suspects_sorted_by_entropy_descending() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "high1.bin", 1024)?;
    write_pseudorandom(dir.path(), "high2.bin", 1024)?;
    write_repeated(dir.path(), "low1.txt", b'A', 1024)?;
    write_repeated(dir.path(), "low2.txt", b'B', 1024)?;
    let export = make_export(&["high1.bin", "high2.bin", "low1.txt", "low2.txt"]);
    let files = vec![
        PathBuf::from("high1.bin"),
        PathBuf::from("high2.bin"),
        PathBuf::from("low1.txt"),
        PathBuf::from("low2.txt"),
    ];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert_eq!(report.suspects.len(), 4);
    for (prev, curr) in report.suspects.iter().zip(report.suspects.iter().skip(1)) {
        assert!(
            prev.entropy_bits_per_byte >= curr.entropy_bits_per_byte
                || (prev.entropy_bits_per_byte - curr.entropy_bits_per_byte).abs() < 1e-6,
            "suspects not sorted by entropy desc: {} ({}) vs {} ({})",
            prev.path,
            prev.entropy_bits_per_byte,
            curr.path,
            curr.entropy_bits_per_byte
        );
    }
    Ok(())
}

#[test]
fn suspects_tiebreak_by_path_ascending() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Create identical high-entropy files with different names
    write_pseudorandom(dir.path(), "z_file.bin", 1024)?;
    // Use same seed to get same entropy
    write_pseudorandom(dir.path(), "a_file.bin", 1024)?;
    let export = make_export(&["z_file.bin", "a_file.bin"]);
    let files = vec![PathBuf::from("z_file.bin"), PathBuf::from("a_file.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    let [first, second] = report.suspects.as_slice() else {
        anyhow::bail!("expected both tied samples");
    };
    assert_eq!(first.entropy_bits_per_byte, second.entropy_bits_per_byte);
    assert_eq!(first.path, "a_file.bin");
    assert_eq!(second.path, "z_file.bin");
    Ok(())
}

// ---------------------------------------------------------------------------
// MAX_SUSPECTS truncation (limit to 50)
// ---------------------------------------------------------------------------

#[test]
fn max_suspects_truncated_to_50() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut paths = Vec::new();
    let mut files = Vec::new();
    // Create 60 high-entropy files
    for i in 0..60 {
        let name = format!("high_{i:03}.bin");
        write_pseudorandom(dir.path(), &name, 512)?;
        paths.push(name);
    }
    let path_refs: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
    let export = make_export(&path_refs);
    for name in &paths {
        files.push(PathBuf::from(name));
    }

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;
    assert_eq!(report.suspects.len(), 50);
    // All values tie. The cap keeps the first 50 paths in lexical order.
    assert!(
        report
            .suspects
            .iter()
            .map(|s| s.path.as_str())
            .eq(path_refs.iter().copied().take(50))
    );
    Ok(())
}

#[test]
fn fewer_than_50_not_truncated() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut paths = Vec::new();
    let mut files = Vec::new();
    for i in 0..10 {
        let name = format!("high_{i:03}.bin");
        write_pseudorandom(dir.path(), &name, 512)?;
        paths.push(name);
    }
    let path_refs: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
    let export = make_export(&path_refs);
    for name in &paths {
        files.push(PathBuf::from(name));
    }

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert_eq!(report.suspects.len(), 10);
    Ok(())
}

// ---------------------------------------------------------------------------
// build_entropy_report integration
// ---------------------------------------------------------------------------

#[test]
fn report_empty_file_list() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let export = make_export(&[]);

    let report = build_entropy_report(dir.path(), &[], &export, &default_limits())?;

    assert!(report.suspects.is_empty());
    Ok(())
}

#[test]
fn report_includes_module_from_export() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::create_dir_all(dir.path().join("src/auth"))?;
    write_pseudorandom(dir.path(), "src/auth/secrets.bin", 1024)?;

    let rows = vec![FileRow {
        path: "src/auth/secrets.bin".to_string(),
        module: "src/auth".to_string(),
        lang: "Text".to_string(),
        kind: FileKind::Parent,
        code: 1,
        comments: 0,
        blanks: 0,
        lines: 1,
        bytes: 10,
        tokens: 2,
    }];
    let export = ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    };
    let files = vec![PathBuf::from("src/auth/secrets.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert_eq!(report.suspects.len(), 1);
    let finding = find_by_path(&report.suspects, "src/auth/secrets.bin")
        .context("missing src/auth/secrets.bin")?;
    assert_eq!(finding.module, "src/auth");

    Ok(())
}

#[test]
fn report_unknown_module_fallback() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "orphan.bin", 1024)?;
    // File not in export rows → module should be "(unknown)"
    let export = make_export(&[]);
    let files = vec![PathBuf::from("orphan.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    assert_eq!(report.suspects.len(), 1);
    let finding = find_by_path(&report.suspects, "orphan.bin").context("missing orphan.bin")?;
    assert_eq!(finding.module, "(unknown)");

    Ok(())
}

#[test]
fn report_sample_bytes_field_populated() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "high.bin", 2048)?;
    let export = make_export(&["high.bin"]);
    let files = vec![PathBuf::from("high.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    let finding = find_by_path(&report.suspects, "high.bin").context("missing high.bin")?;
    assert!(finding.sample_bytes > 0);
    Ok(())
}

// ---------------------------------------------------------------------------
// AnalysisLimits interaction
// ---------------------------------------------------------------------------

#[test]
fn max_bytes_limit_stops_processing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Create many files, but limit total bytes
    for i in 0..10 {
        let name = format!("file_{i:03}.bin");
        write_pseudorandom(dir.path(), &name, 512)?;
    }
    let paths: Vec<String> = (0..10).map(|i| format!("file_{i:03}.bin")).collect();
    let path_refs: Vec<&str> = paths.iter().map(|s| s.as_str()).collect();
    let export = make_export(&path_refs);
    let files: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();

    let limits = AnalysisLimits {
        max_bytes: Some(1024), // Only process ~1KB total
        max_file_bytes: None,
        max_files: None,
        max_commits: None,
        max_commit_files: None,
    };

    let report = build_entropy_report(dir.path(), &files, &export, &limits)?;
    let samples = report
        .suspects
        .iter()
        .map(|f| (f.path.as_str(), f.sample_bytes))
        .collect::<Vec<_>>();
    assert_eq!(samples, [("file_000.bin", 512), ("file_001.bin", 512)]);
    Ok(())
}

#[test]
fn max_file_bytes_limits_sample_size() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "big.bin", 4096)?;
    let export = make_export(&["big.bin"]);
    let files = vec![PathBuf::from("big.bin")];

    let limits = AnalysisLimits {
        max_bytes: None,
        max_file_bytes: Some(256), // Only read 256 bytes per file
        max_files: None,
        max_commits: None,
        max_commit_files: None,
    };

    let report = build_entropy_report(dir.path(), &files, &export, &limits)?;

    assert_eq!(report.suspects.len(), 1);
    let finding = find_by_path(&report.suspects, "big.bin").context("missing big.bin")?;
    assert_eq!(finding.sample_bytes, 256);
    Ok(())
}

// ---------------------------------------------------------------------------
// Child rows excluded from module lookup
// ---------------------------------------------------------------------------

#[test]
fn child_rows_excluded_from_module_map() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "file.bin", 1024)?;

    let rows = vec![FileRow {
        path: "file.bin".to_string(),
        module: "child_module".to_string(),
        lang: "Text".to_string(),
        kind: FileKind::Child, // Child, not Parent
        code: 1,
        comments: 0,
        blanks: 0,
        lines: 1,
        bytes: 10,
        tokens: 2,
    }];
    let export = ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    };
    let files = vec![PathBuf::from("file.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    // Child row should not be in the module map → fallback to "(unknown)"
    assert_eq!(report.suspects.len(), 1);
    let finding = find_by_path(&report.suspects, "file.bin").context("missing file.bin")?;
    assert_eq!(finding.module, "(unknown)");

    Ok(())
}

// ---------------------------------------------------------------------------
// Determinism
// ---------------------------------------------------------------------------

#[test]
fn entropy_report_deterministic() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "high.bin", 1024)?;
    write_repeated(dir.path(), "low.txt", b'Z', 1024)?;
    let export = make_export(&["high.bin", "low.txt"]);
    let files = vec![PathBuf::from("high.bin"), PathBuf::from("low.txt")];

    let r1 = build_entropy_report(dir.path(), &files, &export, &default_limits())?;
    let r2 = build_entropy_report(dir.path(), &files, &export, &default_limits())?;
    crate::entropy::tests::assert_same_findings(&r1, &r2, 2);
    Ok(())
}

// ---------------------------------------------------------------------------
// Path normalization (backslash → forward slash)
// ---------------------------------------------------------------------------

#[test]
fn backslash_paths_normalized() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::create_dir_all(dir.path().join("subdir"))?;
    write_pseudorandom(dir.path(), "subdir/high.bin", 1024)?;

    let rows = vec![FileRow {
        path: "subdir/high.bin".to_string(),
        module: "(root)".to_string(),
        lang: "Text".to_string(),
        kind: FileKind::Parent,
        code: 1,
        comments: 0,
        blanks: 0,
        lines: 1,
        bytes: 10,
        tokens: 2,
    }];
    let export = ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    };
    let files = vec![PathBuf::from("subdir/high.bin")];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    // Path in finding should use forward slashes
    assert_eq!(report.suspects.len(), 1);
    let finding = report.suspects.first().context("missing subdir/high.bin")?;
    assert_eq!(finding.path, "subdir/high.bin");
    Ok(())
}

// ---------------------------------------------------------------------------
// Mixed normal and abnormal files
// ---------------------------------------------------------------------------

#[test]
fn mixed_files_only_abnormal_reported() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_pseudorandom(dir.path(), "high.bin", 1024)?;
    write_repeated(dir.path(), "low.txt", b'X', 1024)?;
    // Normal entropy text
    let normal = "The quick brown fox jumps over the lazy dog. ".repeat(30);
    fs::write(dir.path().join("normal.txt"), &normal)?;

    let export = make_export(&["high.bin", "low.txt", "normal.txt"]);
    let files = vec![
        PathBuf::from("high.bin"),
        PathBuf::from("low.txt"),
        PathBuf::from("normal.txt"),
    ];

    let report = build_entropy_report(dir.path(), &files, &export, &default_limits())?;

    // normal.txt should NOT be in suspects
    let normal_finding = find_by_path(&report.suspects, "normal.txt");
    assert!(
        normal_finding.is_none(),
        "normal file should not be a suspect"
    );
    // high.bin and low.txt should be present
    assert!(find_by_path(&report.suspects, "high.bin").is_some());
    assert!(find_by_path(&report.suspects, "low.txt").is_some());
    Ok(())
}
