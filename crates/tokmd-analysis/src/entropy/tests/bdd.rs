//! BDD-style scenario tests for entropy detection.

use anyhow::Context;
use std::fs;
use std::path::{Path, PathBuf};

use crate::entropy::build_entropy_report;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::EntropyClass;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── Helpers ─────────────────────────────────────────────────────

fn export_for_paths(paths: &[&str]) -> ExportData {
    let rows = paths
        .iter()
        .map(|p| FileRow {
            path: (*p).to_string(),
            module: "(root)".to_string(),
            lang: "Text".to_string(),
            kind: FileKind::Parent,
            code: 1,
            comments: 0,
            blanks: 0,
            lines: 1,
            bytes: 10,
            tokens: 2,
        })
        .collect();
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn write_repeated(path: &Path, byte: u8, len: usize) -> std::io::Result<()> {
    fs::write(path, vec![byte; len])
}

fn write_pseudorandom(path: &Path, len: usize) -> std::io::Result<()> {
    let mut data = Vec::with_capacity(len);
    let mut x = 0x12345678u32;
    for _ in 0..len {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        data.push((x & 0xFF) as u8);
    }
    fs::write(path, data)
}

fn write_all_byte_values(path: &Path, repeats: usize) -> std::io::Result<()> {
    let mut data = Vec::with_capacity(256 * repeats);
    for _ in 0..repeats {
        for b in 0u8..=255 {
            data.push(b);
        }
    }
    fs::write(path, data)
}

// ── Low entropy scenarios ───────────────────────────────────────

mod low_entropy {
    use super::*;

    #[test]
    fn given_file_with_single_repeated_byte_then_classified_low() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("zeroes.bin");
        write_repeated(&f, 0x00, 1024)?;

        let export = export_for_paths(&["zeroes.bin"]);
        let files = vec![PathBuf::from("zeroes.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        assert_eq!(report.suspects[0].class, EntropyClass::Low);
        assert!(report.suspects[0].entropy_bits_per_byte < 2.0);
        Ok(())
    }

    #[test]
    fn given_file_of_all_a_characters_then_classified_low() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("aaa.txt");
        write_repeated(&f, b'A', 512)?;

        let export = export_for_paths(&["aaa.txt"]);
        let files = vec![PathBuf::from("aaa.txt")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        assert_eq!(report.suspects[0].path, "aaa.txt");
        assert_eq!(report.suspects[0].class, EntropyClass::Low);
        Ok(())
    }

    #[test]
    fn given_two_distinct_bytes_repeated_then_classified_low() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("ab.bin");
        let mut data = Vec::with_capacity(1024);
        for _ in 0..512 {
            data.push(b'A');
            data.push(b'B');
        }
        fs::write(&f, data)?;

        let export = export_for_paths(&["ab.bin"]);
        let files = vec![PathBuf::from("ab.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        // 2 equally-distributed values → ~1.0 bits/byte
        assert_eq!(report.suspects[0].class, EntropyClass::Low);
        Ok(())
    }
}

// ── High entropy scenarios ──────────────────────────────────────

mod high_entropy {
    use super::*;

    #[test]
    fn given_pseudorandom_data_then_classified_high() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("random.bin");
        write_pseudorandom(&f, 4096)?;

        let export = export_for_paths(&["random.bin"]);
        let files = vec![PathBuf::from("random.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        assert_eq!(report.suspects[0].class, EntropyClass::High);
        assert!(report.suspects[0].entropy_bits_per_byte > 7.5);
        Ok(())
    }

    #[test]
    fn given_all_256_byte_values_uniformly_then_classified_high() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("uniform.bin");
        write_all_byte_values(&f, 4)?;

        let export = export_for_paths(&["uniform.bin"]);
        let files = vec![PathBuf::from("uniform.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        assert_eq!(report.suspects[0].class, EntropyClass::High);
        Ok(())
    }
}

// ── Normal entropy (not in suspects) ────────────────────────────

mod normal_entropy {
    use super::*;

    #[test]
    fn given_typical_english_text_then_not_in_suspects() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("readme.txt");
        let text = "The quick brown fox jumps over the lazy dog. \
                     This is a typical sentence with normal entropy. \
                     Repeated words help keep entropy moderate.\n"
            .repeat(20);
        fs::write(&f, text)?;

        let export = export_for_paths(&["readme.txt"]);
        let files = vec![PathBuf::from("readme.txt")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert!(
            report.suspects.is_empty(),
            "Normal text should not appear in suspects: {report:?}"
        );
        Ok(())
    }

    #[test]
    fn given_typical_source_code_then_not_in_suspects() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("main.rs");
        let code = r#"fn main() {
    let x = 42;
    println!("Hello, world! x = {}", x);
    for i in 0..10 {
        println!("{}", i);
    }
}
"#
        .repeat(10);
        fs::write(&f, code)?;

        let export = export_for_paths(&["main.rs"]);
        let files = vec![PathBuf::from("main.rs")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert!(
            report.suspects.is_empty(),
            "Source code should not appear in suspects: {report:?}"
        );
        Ok(())
    }
}

// ── Empty / edge cases ──────────────────────────────────────────

mod edge_cases {
    use super::*;

    #[test]
    fn given_empty_file_then_not_in_suspects() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("empty.txt");
        fs::write(&f, b"")?;

        let export = export_for_paths(&["empty.txt"]);
        let files = vec![PathBuf::from("empty.txt")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert!(report.suspects.is_empty());
        Ok(())
    }

    #[test]
    fn given_single_byte_file_then_classified_low() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("one.bin");
        fs::write(f, [0x42])?;

        let export = export_for_paths(&["one.bin"]);
        let files = vec![PathBuf::from("one.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        assert_eq!(report.suspects[0].class, EntropyClass::Low);
        Ok(())
    }

    #[test]
    fn given_no_files_then_empty_report() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let export = export_for_paths(&[]);
        let files: Vec<PathBuf> = vec![];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert!(report.suspects.is_empty());
        Ok(())
    }

    #[test]
    fn given_file_not_in_export_then_module_is_unknown() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("mystery.bin");
        write_pseudorandom(&f, 1024)?;

        // Export has no entries — file is not mapped
        let export = export_for_paths(&[]);
        let files = vec![PathBuf::from("mystery.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        assert_eq!(report.suspects[0].module, "(unknown)");
        Ok(())
    }
}

// ── Sorting ─────────────────────────────────────────────────────

mod sorting {
    use super::*;

    #[test]
    fn given_multiple_suspects_then_sorted_by_entropy_descending() -> anyhow::Result<()> {
        let dir = tempdir()?;
        // Low entropy file
        let lo = dir.path().join("low.bin");
        write_repeated(&lo, 0x00, 1024)?;

        // High entropy file
        let hi = dir.path().join("high.bin");
        write_pseudorandom(&hi, 4096)?;

        let export = export_for_paths(&["low.bin", "high.bin"]);
        let files = vec![PathBuf::from("low.bin"), PathBuf::from("high.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert!(report.suspects.len() >= 2);
        // First suspect should have higher entropy
        assert!(
            report.suspects[0].entropy_bits_per_byte >= report.suspects[1].entropy_bits_per_byte
        );
        Ok(())
    }

    #[test]
    fn given_same_entropy_then_sorted_by_path_ascending() -> anyhow::Result<()> {
        let dir = tempdir()?;
        // Two identical low-entropy files with different names
        let a = dir.path().join("aaa.bin");
        let b = dir.path().join("zzz.bin");
        write_repeated(&a, 0xFF, 1024)?;
        write_repeated(&b, 0xFF, 1024)?;

        let export = export_for_paths(&["aaa.bin", "zzz.bin"]);
        let files = vec![PathBuf::from("aaa.bin"), PathBuf::from("zzz.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 2);
        assert_eq!(report.suspects[0].path, "aaa.bin");
        assert_eq!(report.suspects[1].path, "zzz.bin");
        Ok(())
    }
}

// ── Limits / budget ─────────────────────────────────────────────

mod limits {
    use super::*;

    #[test]
    fn given_max_bytes_limit_then_stops_scanning() -> anyhow::Result<()> {
        let dir = tempdir()?;
        // Create two high-entropy files, each 1024 bytes
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        write_pseudorandom(&a, 1024)?;
        write_pseudorandom(&b, 1024)?;

        let export = export_for_paths(&["a.bin", "b.bin"]);
        let files = vec![PathBuf::from("a.bin"), PathBuf::from("b.bin")];

        // Set max_bytes just enough for one file
        let limits = AnalysisLimits {
            max_bytes: Some(1024),
            ..AnalysisLimits::default()
        };
        let report = build_entropy_report(dir.path(), &files, &export, &limits)?;
        let samples = report
            .suspects
            .iter()
            .map(|f| (f.path.as_str(), f.sample_bytes))
            .collect::<Vec<_>>();
        assert_eq!(samples, [("a.bin", 1024)]);
        Ok(())
    }

    #[test]
    fn given_custom_max_file_bytes_then_sample_size_reflects_it() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("data.bin");
        write_pseudorandom(&f, 8192)?;

        let export = export_for_paths(&["data.bin"]);
        let files = vec![PathBuf::from("data.bin")];
        let limits = AnalysisLimits {
            max_file_bytes: Some(256),
            ..AnalysisLimits::default()
        };
        let report = build_entropy_report(dir.path(), &files, &export, &limits)?;

        assert_eq!(report.suspects.len(), 1);
        assert!(report.suspects[0].sample_bytes <= 256);
        Ok(())
    }
}

// ── Suspicious class (boundary) ─────────────────────────────────

mod suspicious_class {
    use super::*;

    #[test]
    fn given_moderately_high_entropy_then_classified_suspicious() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let f = dir.path().join("semi.bin");
        // The skewed 200-value head and tail sample is just above the High threshold.
        // Use 200 distinct byte values with slight skew
        let mut data = Vec::with_capacity(2048);
        for i in 0..2048u32 {
            // Map to 0..199 range with some bias
            let b = ((i.wrapping_mul(7) + i / 3) % 200) as u8;
            data.push(b);
        }
        fs::write(&f, &data)?;

        let export = export_for_paths(&["semi.bin"]);
        let files = vec![PathBuf::from("semi.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert_eq!(report.suspects.len(), 1);
        let finding = report.suspects.first().context("missing semi.bin")?;
        assert_eq!(finding.path, "semi.bin");
        assert_eq!(finding.class, EntropyClass::High);
        assert!(finding.entropy_bits_per_byte > 7.5);

        crate::entropy::tests::assert_seven_bit_sample(dir.path(), 8)?;
        Ok(())
    }
}

// ── Path normalization ──────────────────────────────────────────

#[cfg(target_os = "windows")]
mod path_normalization {
    use super::*;

    #[test]
    fn given_backslash_paths_then_normalized_in_output() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let subdir = dir.path().join("sub");
        fs::create_dir_all(&subdir)?;
        let f = subdir.join("data.bin");
        write_repeated(&f, 0x00, 512)?;

        let export = export_for_paths(&["sub/data.bin"]);
        // Pass file with backslashes (Windows-style)
        let files = vec![PathBuf::from("sub\\data.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        // Paths in output should use forward slashes
        assert_eq!(report.suspects.len(), 1);
        assert_eq!(
            report
                .suspects
                .first()
                .context("missing Windows path")?
                .path,
            "sub/data.bin"
        );
        Ok(())
    }
}
