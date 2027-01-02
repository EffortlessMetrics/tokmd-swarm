use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::content::budget::ReadBudget;
use anyhow::{Context, Result};
use tokmd_analysis_types::{EntropyClass, EntropyFinding, EntropyReport};
use tokmd_types::{ExportData, FileKind, FileRow};

use tokmd_analysis_types::{AnalysisLimits, normalize_path};

const DEFAULT_SAMPLE_BYTES: usize = 1024;
const MAX_SUSPECTS: usize = 50;

pub(crate) fn build_entropy_report(
    root: &Path,
    files: &[PathBuf],
    export: &ExportData,
    limits: &AnalysisLimits,
) -> Result<EntropyReport> {
    let mut row_map: BTreeMap<String, &FileRow> = BTreeMap::new();
    for row in export.rows.iter().filter(|r| r.kind == FileKind::Parent) {
        row_map.insert(normalize_path(&row.path, root), row);
    }

    let mut suspects = Vec::new();
    let sample_bytes = limits.max_file_bytes.unwrap_or(DEFAULT_SAMPLE_BYTES as u64);
    let mut budget = ReadBudget::new(limits.max_bytes, sample_bytes);

    for rel in files {
        if budget.exhausted() {
            break;
        }
        let rel_str = crate::analysis::file_label(rel)?;
        let module = row_map
            .get(rel_str.as_ref())
            .map(|r| r.module.clone())
            .unwrap_or_else(|| "(unknown)".to_string());

        let path = root.join(rel);
        let limit = budget.limit();
        let bytes = crate::content::io::read_head_tail(&path, limit)?;
        budget.charge(bytes.len());
        if bytes.is_empty() {
            continue;
        }
        let entropy = crate::content::io::entropy_bits_per_byte(&bytes);
        let class = classify_entropy(entropy);
        // A few leftover bytes have low entropy whatever the file contains.
        if class == EntropyClass::Low
            && (limit as u64) < sample_bytes
            && path.metadata().is_ok_and(|m| m.len() > limit as u64)
        {
            continue;
        }
        if class != EntropyClass::Normal {
            suspects.push(EntropyFinding {
                path: rel_str.into_owned(),
                module,
                entropy_bits_per_byte: entropy,
                sample_bytes: u32::try_from(bytes.len())
                    .context("entropy sample exceeds receipt width")?,
                class,
            });
        }
    }

    suspects.sort_by(|a, b| {
        b.entropy_bits_per_byte
            .partial_cmp(&a.entropy_bits_per_byte)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.path.cmp(&b.path))
    });
    suspects.truncate(MAX_SUSPECTS);

    Ok(EntropyReport { suspects })
}

#[cfg(test)]
#[path = "tests.rs"]
mod moved_tests;

fn classify_entropy(entropy: f32) -> EntropyClass {
    if entropy > 7.5 {
        EntropyClass::High
    } else if entropy >= 6.5 {
        EntropyClass::Suspicious
    } else if entropy < 2.0 {
        EntropyClass::Low
    } else {
        EntropyClass::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;
    use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

    pub(super) fn assert_same_findings(
        first: &EntropyReport,
        second: &EntropyReport,
        count: usize,
    ) {
        assert_eq!(first.suspects.len(), count);
        assert_eq!(second.suspects.len(), count);
        for (a, b) in first.suspects.iter().zip(&second.suspects) {
            assert_eq!(a.path, b.path);
            assert_eq!(a.module, b.module);
            assert_eq!(a.class, b.class);
            assert_eq!(a.entropy_bits_per_byte, b.entropy_bits_per_byte);
            assert_eq!(a.sample_bytes, b.sample_bytes);
        }
    }

    pub(super) fn assert_seven_bit_sample(root: &Path, repeats: usize) -> Result<()> {
        let name = "seven-bit.bin";
        let sample = (0..128u8).collect::<Vec<_>>().repeat(repeats);
        fs::write(root.join(name), &sample)?;
        let report = build_entropy_report(
            root,
            &[PathBuf::from(name)],
            &export_for_paths(&[name]),
            &AnalysisLimits::default(),
        )?;
        assert_eq!(report.suspects.len(), 1);
        let finding = report
            .suspects
            .first()
            .context("missing seven-bit sample")?;
        assert_eq!(finding.path, name);
        assert_eq!(finding.sample_bytes as usize, sample.len());
        assert_eq!(finding.class, EntropyClass::Suspicious);
        assert_eq!(finding.entropy_bits_per_byte, 7.0);
        Ok(())
    }

    // The generated files are nonempty. Reconstruct the default sample from the input
    // so a dropped finding cannot make the property pass via an empty iterator.
    pub(super) fn check_default_sample(
        report: &EntropyReport,
        path: &str,
        data: &[u8],
    ) -> proptest::test_runner::TestCaseResult {
        use proptest::prop_assert_eq;

        let tail_start = 512.max(data.len().saturating_sub(512));
        let sample: Vec<_> = data
            .iter()
            .take(512)
            .chain(data.iter().skip(tail_start))
            .copied()
            .collect();
        let score = crate::content::io::entropy_bits_per_byte(&sample);
        let expected = match score {
            ..2.0 => EntropyClass::Low,
            2.0..6.5 => EntropyClass::Normal,
            6.5..=7.5 => EntropyClass::Suspicious,
            _ => EntropyClass::High,
        };
        prop_assert_eq!(
            report.suspects.len(),
            usize::from(expected != EntropyClass::Normal)
        );
        if let Some(finding) = report.suspects.first() {
            prop_assert_eq!(finding.path.as_str(), path);
            prop_assert_eq!(finding.class, expected);
            prop_assert_eq!(finding.sample_bytes as usize, sample.len());
            prop_assert_eq!(finding.entropy_bits_per_byte, score);
        }
        Ok(())
    }

    #[test]
    fn classification_edges_match_receipt_thresholds() {
        use EntropyClass::{High, Low, Normal, Suspicious};
        for (bits, expected) in [
            (2.0_f32.next_down(), Low),
            (2.0, Normal),
            (6.5_f32.next_down(), Normal),
            (6.5, Suspicious),
            (7.5, Suspicious),
            (7.5_f32.next_up(), High),
        ] {
            assert_eq!(classify_entropy(bits), expected, "{bits} bits per byte");
        }
    }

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
        let data = vec![byte; len];
        fs::write(path, data)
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

    #[test]
    fn entropy_receipt_uses_the_effective_sample_length() -> Result<()> {
        let dir = tempdir()?;
        let path = "all-bytes.bin";
        let bytes = (0..=u8::MAX).collect::<Vec<_>>().repeat(2);
        fs::write(dir.path().join(path), bytes)?;
        let files = [PathBuf::from(path)];
        let export = export_for_paths(&[path]);
        for (total, expected) in [(Some(256), 256), (None, 512)] {
            let limits = AnalysisLimits {
                max_file_bytes: Some(u64::MAX),
                max_bytes: total,
                ..Default::default()
            };
            let report = build_entropy_report(dir.path(), &files, &export, &limits)?;
            let finding = report
                .suspects
                .first()
                .context("missing high-entropy sample")?;
            assert_eq!(finding.sample_bytes, expected);
            assert_eq!(finding.class, EntropyClass::High);
            assert_eq!(finding.entropy_bits_per_byte, 8.0);
        }
        Ok(())
    }

    #[test]
    fn detects_low_and_high_entropy() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let low = dir.path().join("low.txt");
        let high = dir.path().join("high.bin");
        write_repeated(&low, b'A', 1024)?;
        write_pseudorandom(&high, 1024)?;

        let export = export_for_paths(&["low.txt", "high.bin"]);
        let files = vec![PathBuf::from("low.txt"), PathBuf::from("high.bin")];
        let report = build_entropy_report(dir.path(), &files, &export, &AnalysisLimits::default())?;

        assert!(
            report
                .suspects
                .iter()
                .any(|f| f.path == "low.txt" && f.class == EntropyClass::Low)
        );
        assert!(
            report
                .suspects
                .iter()
                .any(|f| f.path == "high.bin" && f.class == EntropyClass::High)
        );
        Ok(())
    }
}
