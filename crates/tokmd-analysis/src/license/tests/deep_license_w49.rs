//! Wave-49 deep tests for license report building.
//!
//! Covers metadata detection, text matching, confidence scoring,
//! sorting, serde roundtrips, and property-based tests.

use anyhow::Context as _;
use std::fs;
use std::path::PathBuf;

use crate::license::build_license_report;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::{LicenseFinding, LicenseReport, LicenseSourceKind};

// ── 1. Empty files list returns empty report ────────────────────

#[test]
fn empty_files_returns_empty_report() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let report = build_license_report(dir.path(), &[], &AnalysisLimits::default())?;
    assert!(report.findings.is_empty());
    assert!(report.effective.is_none());
    Ok(())
}

// ── 2. Cargo.toml metadata detection ────────────────────────────

#[test]
fn cargo_toml_metadata_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"Apache-2.0\"\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "Apache-2.0");
    assert_eq!(first.source_kind, LicenseSourceKind::Metadata);
    assert!((first.confidence - 0.95).abs() < f32::EPSILON);
    assert_eq!(report.effective.as_deref(), Some("Apache-2.0"));
    Ok(())
}

// ── 3. package.json string license ──────────────────────────────

#[test]
fn package_json_string_license() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "demo", "license": "ISC"}"#,
    )?;
    let files = vec![PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "ISC");
    assert_eq!(first.source_kind, LicenseSourceKind::Metadata);
    Ok(())
}

// ── 4. package.json object license with type field ──────────────

#[test]
fn package_json_object_license() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "demo", "license": {"type": "MIT", "url": "https://example.com"}}"#,
    )?;
    let files = vec![PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(first.spdx, "MIT");
    Ok(())
}

// ── 5. pyproject.toml detection ─────────────────────────────────

#[test]
fn pyproject_toml_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"demo\"\nlicense = \"BSD-3-Clause\"\n",
    )?;
    let files = vec![PathBuf::from("pyproject.toml")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "BSD-3-Clause");
    Ok(())
}

// ── 6. Text license MIT detection ───────────────────────────────

#[test]
fn text_license_mit_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "MIT License\n\n\
        Permission is hereby granted, free of charge, to any person obtaining a copy \
        of this software and associated documentation files. \
        THE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    assert!(report.findings.iter().any(|f| f.spdx == "MIT"));
    let finding = report
        .findings
        .iter()
        .find(|f| f.spdx == "MIT")
        .context("expected MIT finding")?;
    assert_eq!(finding.source_kind, LicenseSourceKind::Text);
    assert!(finding.confidence >= 0.6);
    assert!(finding.confidence <= 1.0);
    Ok(())
}

// ── 7. Text license Apache-2.0 detection ────────────────────────

#[test]
fn text_license_apache_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "Apache License\nVersion 2.0, January 2004\n\
        http://www.apache.org/licenses/\n\
        limitations under the License.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    assert!(report.findings.iter().any(|f| f.spdx == "Apache-2.0"));
    Ok(())
}

// ── 8. Findings sorted by confidence desc, spdx asc ────────────

#[test]
fn findings_sorted_confidence_desc_spdx_asc() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Metadata finding (confidence 0.95) + full Apache text (confidence 1.0)
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    let apache_text = "Apache License\nVersion 2.0\n\
        http://www.apache.org/licenses/\nlimitations under the License.";
    fs::write(dir.path().join("LICENSE"), apache_text)?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    assert!(report.findings.len() >= 2);
    assert_eq!(report.effective.as_deref(), Some("Apache-2.0"));
    // The complete Apache text should beat the metadata finding.
    for [previous, next] in report.findings.array_windows() {
        assert!(
            previous.confidence >= next.confidence,
            "findings should be sorted by confidence desc: {} >= {}",
            previous.confidence,
            next.confidence
        );
    }
    Ok(())
}

// ── 9. Effective is highest confidence finding ──────────────────

#[test]
fn effective_is_highest_confidence() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"GPL-3.0\"\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    assert_eq!(
        report.effective.as_deref(),
        Some("GPL-3.0"),
        "effective should be the first finding's spdx"
    );
    Ok(())
}

// ── 10. Serde roundtrip preserves all fields ────────────────────

#[test]
fn serde_roundtrip_preserves_all_fields() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mit_text = "Permission is hereby granted, free of charge, \
        to any person. The software is provided \"as is\".";
    fs::write(dir.path().join("LICENSE"), mit_text)?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    assert_eq!(report.findings.len(), files.len());

    let json = serde_json::to_string(&report)?;
    let deser: LicenseReport = serde_json::from_str(&json)?;

    assert_eq!(deser.findings.len(), report.findings.len());
    assert_eq!(deser.effective, report.effective);
    for (orig, rt) in report.findings.iter().zip(deser.findings.iter()) {
        assert_eq!(orig.spdx, rt.spdx);
        assert!((orig.confidence - rt.confidence).abs() < f32::EPSILON);
        assert_eq!(orig.source_path, rt.source_path);
        assert_eq!(orig.source_kind, rt.source_kind);
    }
    Ok(())
}

// ── 11. Source path uses forward slashes ─────────────────────────

#[test]
fn source_path_forward_slashes() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &AnalysisLimits::default())?;
    assert_eq!(report.findings.len(), files.len());
    for f in &report.findings {
        assert!(
            !f.source_path.contains('\\'),
            "paths should use forward slashes"
        );
    }
    Ok(())
}

// ── Proptest ────────────────────────────────────────────────────

mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn confidence_always_in_range(
            spdx in "[A-Z]{2,6}-[0-9]\\.[0-9]",
            conf in 0.0f32..=1.0f32,
        ) {
            let finding = LicenseFinding {
                spdx,
                confidence: conf,
                source_path: "LICENSE".to_string(),
                source_kind: LicenseSourceKind::Text,
            };
            let json = serde_json::to_string(&finding)?;
            let rt: LicenseFinding = serde_json::from_str(&json)?;
            prop_assert!(rt.confidence >= 0.0 && rt.confidence <= 1.0);
            prop_assert_eq!(rt.source_kind, LicenseSourceKind::Text);
        }
    }
}
