//! Scan selected manifests and license texts in deterministic order.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use tokmd_analysis_types::{AnalysisLimits, LicenseFinding, LicenseReport, LicenseSourceKind};
use tokmd_io_port::source_path_label;

use crate::content::budget::ReadBudget;

mod metadata;
mod text;

#[cfg(test)]
#[path = "tests.rs"]
mod moved_tests;

const DEFAULT_MAX_LICENSE_BYTES: u64 = 256 * 1024;

#[cfg(test)]
fn build_license_report(
    root: &Path,
    files: &[PathBuf],
    limits: &AnalysisLimits,
) -> Result<LicenseReport> {
    scan_licenses(root, files, limits, &mut Vec::new())
}

pub(crate) fn scan_licenses(
    root: &Path,
    files: &[PathBuf],
    limits: &AnalysisLimits,
    warnings: &mut Vec<String>,
) -> Result<LicenseReport> {
    let mut candidates = tokmd_scan::walk::license_candidates(files);
    candidates.metadata_files.dedup();
    let per_file = limits.max_file_bytes.unwrap_or(DEFAULT_MAX_LICENSE_BYTES);
    let mut budget = ReadBudget::new(limits.max_bytes, per_file);
    let mut limited = false;
    let mut findings = Vec::new();
    let mut references = BTreeSet::new();
    let mut unavailable = 0;

    for rel in &candidates.metadata_files {
        if budget.exhausted() {
            limited = true;
            break;
        }
        let (text, clipped) = budget.read_text(&root.join(rel))?;
        limited |= clipped;
        let fields = metadata::parse(rel, &text);
        if let Some(spdx) = fields.spdx {
            findings.push(LicenseFinding {
                spdx,
                confidence: 0.95,
                source_path: source_path_label(rel)?,
                source_kind: LicenseSourceKind::Metadata,
            });
        }
        if let Some(value) = fields.reference {
            if let Some(path) = metadata::relative_to_manifest(rel, &value) {
                references.insert(path);
            } else {
                unavailable += 1;
            }
        }
    }

    let mut text_files: BTreeSet<_> = candidates.license_files.into_iter().collect();
    if !references.is_empty() {
        // Selection is authoritative, including exclusions and the file cap.
        // Use the selected path, even if multiple manifests refer to it.
        for rel in files {
            if references.is_empty() {
                break;
            }
            if references.remove(rel) {
                if candidates.metadata_files.binary_search(rel).is_ok() {
                    unavailable += 1;
                    continue;
                }
                text_files.insert(rel.clone());
            }
        }
        unavailable += references.len();
    }

    for rel in text_files {
        if budget.exhausted() {
            limited = true;
            break;
        }
        let (text, clipped) = budget.read_text(&root.join(&rel))?;
        limited |= clipped;
        if let Some((spdx, confidence)) = text::match_license_text(&text) {
            findings.push(LicenseFinding {
                spdx,
                confidence,
                source_path: source_path_label(&rel)?,
                source_kind: LicenseSourceKind::Text,
            });
        }
    }

    if limited {
        warnings.push("license scan reached a byte limit. Findings may be incomplete".into());
    }
    if unavailable > 0 {
        let msg = format!(
            "{unavailable} Cargo license-file reference(s) did not match a selected license text"
        );
        // Preserve an explicit failure for a missing license file, but never
        // discard independent findings from other packages.
        ensure!(!findings.is_empty(), "{msg}");
        warnings.push(msg);
    }
    findings.sort_by(|a, b| {
        b.confidence
            .total_cmp(&a.confidence)
            .then_with(|| a.spdx.cmp(&b.spdx))
            .then_with(|| a.source_path.cmp(&b.source_path))
    });
    Ok(LicenseReport {
        effective: findings.first().map(|f| f.spdx.clone()),
        findings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn detects_metadata_license() {
        let dir = tempdir().expect("Failed to create tempdir for metadata test");
        let cargo = dir.path().join("Cargo.toml");
        fs::write(
            &cargo,
            r#"[package]
name = "demo"
license = "MIT"
"#,
        )
        .expect("Failed to write mock Cargo.toml");

        let files = vec![PathBuf::from("Cargo.toml")];
        let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())
            .expect("Failed to build license report for metadata");
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.spdx == "MIT" && f.source_kind == LicenseSourceKind::Metadata)
        );
    }

    #[test]
    fn detects_text_license() {
        let dir = tempdir().expect("Failed to create tempdir for text test");
        let license = dir.path().join("LICENSE");
        fs::write(
            &license,
            "Permission is hereby granted, free of charge, to any person obtaining a copy of this software. The software is provided \"as is\".",
        )
        .expect("Failed to write mock LICENSE file");

        let files = vec![PathBuf::from("LICENSE")];
        let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())
            .expect("Failed to build license report for text");
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.spdx == "MIT" && f.source_kind == LicenseSourceKind::Text)
        );
    }
}
