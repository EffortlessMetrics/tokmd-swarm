//! Scan selected manifests and license texts in deterministic order.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use tokmd_analysis_types::{AnalysisLimits, LicenseFinding, LicenseReport, LicenseSourceKind};
use tokmd_io_port::source_path_label;
use tokmd_scan::__cli::AnalysisSelection;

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
    scan_licenses(root, files, limits, &mut Vec::new(), None)
}

struct Samples<'a> {
    root: &'a Path,
    budget: ReadBudget,
    limited: bool,
    unreadable: usize,
}

impl Samples<'_> {
    fn visit<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a PathBuf>,
        mut inspect: impl FnMut(&Path, &str) -> Result<()>,
    ) -> Result<()> {
        for rel in paths {
            if self.budget.exhausted() {
                self.limited = true;
                break;
            }
            match self.budget.read_text(&self.root.join(rel)) {
                Ok((text, clipped)) => {
                    self.limited |= clipped;
                    inspect(rel, &text)?;
                }
                Err(_) => self.unreadable += 1,
            }
        }
        Ok(())
    }
}

pub(crate) fn scan_licenses(
    root: &Path,
    files: &[PathBuf],
    limits: &AnalysisLimits,
    warnings: &mut Vec<String>,
    selection: Option<&AnalysisSelection>,
) -> Result<LicenseReport> {
    let mut candidates = match selection {
        Some(scan) => scan.license_candidates(files),
        None => tokmd_scan::walk::license_candidates(files),
    };
    candidates.metadata_files.dedup();
    let per_file = limits.max_file_bytes.unwrap_or(DEFAULT_MAX_LICENSE_BYTES);
    let mut samples = Samples {
        root,
        budget: ReadBudget::new(limits.max_bytes, per_file),
        limited: false,
        unreadable: 0,
    };
    let mut findings = Vec::new();
    let mut references = BTreeSet::new();
    let mut unavailable = 0;

    samples.visit(&candidates.metadata_files, |rel, text| {
        let fields = metadata::parse(selection.map_or(rel, |scan| scan.original_name(rel)), text);
        if let Some(spdx) = fields.spdx {
            findings.push(LicenseFinding {
                spdx,
                confidence: 0.95,
                source_path: source_path_label(rel)?,
                source_kind: LicenseSourceKind::Metadata,
            });
        }
        if let Some(value) = fields.reference {
            if let Some(path) = metadata::relative_to_manifest(root, rel, &value) {
                references.insert(path);
            } else {
                unavailable += 1;
            }
        }
        Ok(())
    })?;

    let text_files = selected_texts(
        root,
        files,
        &candidates.metadata_files,
        candidates.license_files,
        &mut references,
        selection,
    );
    unavailable += references.len();
    samples.visit(&text_files, |rel, text| {
        if let Some((spdx, confidence)) = text::match_license_text(text) {
            findings.push(LicenseFinding {
                spdx,
                confidence,
                source_path: source_path_label(rel)?,
                source_kind: LicenseSourceKind::Text,
            });
        }
        Ok(())
    })?;

    if samples.limited {
        warnings.push("license scan reached a byte limit. Findings may be incomplete".into());
    }
    if samples.unreadable > 0 {
        warnings.push(format!(
            "license scan skipped {} unreadable file(s)",
            samples.unreadable
        ));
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

/// Match references against the caller's native paths. A reference never
/// expands the selection or causes a second read of a manifest.
fn selected_texts(
    root: &Path,
    files: &[PathBuf],
    manifests: &[PathBuf],
    direct: Vec<PathBuf>,
    references: &mut BTreeSet<PathBuf>,
    selection: Option<&AnalysisSelection>,
) -> BTreeSet<PathBuf> {
    let mut texts: BTreeSet<_> = direct.into_iter().collect();
    if let Some(scan) = selection
        && !references.is_empty()
    {
        // Only aliases which were selected can name a reference. Compare
        // their actual directory and literal leaf, then deduplicate by target.
        for (label, target) in scan.file_aliases() {
            let path = root.join(label);
            if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
                && let Ok(parent) = parent.canonicalize()
                && references.remove(&parent.join(name))
            {
                references.insert(target.to_path_buf());
            }
        }
    }
    // Avoid resolving unrelated source paths for a single custom license.
    let names: BTreeSet<_> = references
        .iter()
        .filter_map(|path| path.file_name().map(ToOwned::to_owned))
        .collect();
    for rel in files {
        if references.is_empty() {
            break;
        }
        let original = selection.map_or(rel.as_path(), |scan| scan.original_name(rel));
        if original
            .file_name()
            .is_some_and(|name| names.contains(name))
            && manifests.binary_search(rel).is_err()
            && let Ok(path) = root.join(rel).canonicalize()
            && references.remove(&path)
        {
            texts.insert(rel.clone());
        }
    }
    texts
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context as _;
    use std::fs;
    use tempfile::tempdir;

    // Check the complete result in rank order. Looking up one ID can hide
    // a duplicate, an incorrect path or an extra lower-ranked finding.
    #[track_caller]
    pub(super) fn assert_findings(
        report: &LicenseReport,
        expected: &[(&str, &str, LicenseSourceKind, f32)],
    ) {
        assert_eq!(report.findings.len(), expected.len(), "{report:?}");
        assert_eq!(
            report.effective.as_deref(),
            expected.first().map(|row| row.0)
        );
        for (finding, &(id, path, kind, confidence)) in report.findings.iter().zip(expected) {
            assert_eq!(
                (
                    finding.spdx.as_str(),
                    finding.source_path.as_str(),
                    finding.source_kind
                ),
                (id, path, kind)
            );
            assert!(
                (finding.confidence - confidence).abs() < f32::EPSILON,
                "expected confidence {confidence} for {path}, got {}",
                finding.confidence
            );
        }
    }

    #[test]
    fn detects_metadata_license() -> anyhow::Result<()> {
        let dir = tempdir().context("Failed to create tempdir for metadata test")?;
        let cargo = dir.path().join("Cargo.toml");
        fs::write(
            &cargo,
            r#"[package]
name = "demo"
license = "MIT"
"#,
        )
        .context("Failed to write mock Cargo.toml")?;

        let files = vec![PathBuf::from("Cargo.toml")];
        let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())
            .context("Failed to build license report for metadata")?;
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.spdx == "MIT" && f.source_kind == LicenseSourceKind::Metadata)
        );
        Ok(())
    }

    #[test]
    fn detects_text_license() -> anyhow::Result<()> {
        let dir = tempdir().context("Failed to create tempdir for text test")?;
        let license = dir.path().join("LICENSE");
        fs::write(
            &license,
            "Permission is hereby granted, free of charge, to any person obtaining a copy of this software. The software is provided \"as is\".",
        )
        .context("Failed to write mock LICENSE file")?;

        let files = vec![PathBuf::from("LICENSE")];
        let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())
            .context("Failed to build license report for text")?;
        assert!(
            report
                .findings
                .iter()
                .any(|f| f.spdx == "MIT" && f.source_kind == LicenseSourceKind::Text)
        );
        Ok(())
    }
}
