//! Deep tests for analysis license module (w68).

use crate::license::build_license_report;
use anyhow::Context as _;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::LicenseSourceKind;

fn default_limits() -> AnalysisLimits {
    AnalysisLimits::default()
}

// ---------------------------------------------------------------------------
// Metadata detection – Cargo.toml
// ---------------------------------------------------------------------------

#[test]
fn cargo_toml_mit_license() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("Cargo.toml")],
        &default_limits(),
    )?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "MIT");
    assert_eq!(first.source_kind, LicenseSourceKind::Metadata);
    assert_eq!(report.effective, Some("MIT".to_string()));
    Ok(())
}

#[test]
fn cargo_toml_apache2_license() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"y\"\nlicense = \"Apache-2.0\"\n",
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("Cargo.toml")],
        &default_limits(),
    )?;
    assert!(report.findings.iter().any(|f| f.spdx == "Apache-2.0"));
    Ok(())
}

#[test]
fn cargo_toml_dual_license_expression() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"z\"\nlicense = \"MIT OR Apache-2.0\"\n",
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("Cargo.toml")],
        &default_limits(),
    )?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "MIT OR Apache-2.0");
    Ok(())
}

#[test]
fn cargo_toml_single_quoted_license() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"q\"\nlicense = 'BSD-3-Clause'\n",
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("Cargo.toml")],
        &default_limits(),
    )?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(first.spdx, "BSD-3-Clause");
    Ok(())
}

// ---------------------------------------------------------------------------
// Metadata detection – package.json
// ---------------------------------------------------------------------------

#[test]
fn package_json_string_license() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name":"x","license":"ISC"}"#,
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("package.json")],
        &default_limits(),
    )?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "ISC");
    assert_eq!(first.source_kind, LicenseSourceKind::Metadata);
    Ok(())
}

#[test]
fn package_json_object_license() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name":"x","license":{"type":"MIT","url":"https://mit.example"}}"#,
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("package.json")],
        &default_limits(),
    )?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(first.spdx, "MIT");
    Ok(())
}

// ---------------------------------------------------------------------------
// Metadata detection – pyproject.toml
// ---------------------------------------------------------------------------

#[test]
fn pyproject_toml_project_section() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"pkg\"\nlicense = \"GPL-3.0-or-later\"\n",
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("pyproject.toml")],
        &default_limits(),
    )?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(first.spdx, "GPL-3.0-or-later");
    Ok(())
}

#[test]
fn pyproject_toml_poetry_section() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[tool.poetry]\nname = \"pkg\"\nlicense = \"MIT\"\n",
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("pyproject.toml")],
        &default_limits(),
    )?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(first.spdx, "MIT");
    Ok(())
}

// ---------------------------------------------------------------------------
// Text-based license detection
// ---------------------------------------------------------------------------

#[test]
fn license_text_mit() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge, to any person obtaining \
         a copy of this software. THE SOFTWARE IS PROVIDED \"AS IS\".",
    )?;
    let report = build_license_report(dir.path(), &[PathBuf::from("LICENSE")], &default_limits())?;
    let text_finding = report
        .findings
        .iter()
        .find(|f| f.source_kind == LicenseSourceKind::Text)
        .context("expected license text finding")?;
    assert_eq!(text_finding.spdx, "MIT");
    assert!(text_finding.confidence >= 0.6);
    Ok(())
}

#[test]
fn license_text_apache2() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Apache License\nVersion 2.0\nhttp://www.apache.org/licenses/\n\
         limitations under the license",
    )?;
    let report = build_license_report(dir.path(), &[PathBuf::from("LICENSE")], &default_limits())?;
    assert!(report.findings.iter().any(|f| f.spdx == "Apache-2.0"));
    Ok(())
}

#[test]
fn license_text_gpl3() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "GNU General Public License\nVersion 3\nany later version",
    )?;
    let report = build_license_report(dir.path(), &[PathBuf::from("LICENSE")], &default_limits())?;
    assert!(report.findings.iter().any(|f| f.spdx == "GPL-3.0-or-later"));
    Ok(())
}

#[test]
fn license_text_bsd3() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Redistribution and use in source and binary forms, with or without modification.\n\
         Neither the name of\n\
         contributors may be used",
    )?;
    let report = build_license_report(dir.path(), &[PathBuf::from("LICENSE")], &default_limits())?;
    assert!(report.findings.iter().any(|f| f.spdx == "BSD-3-Clause"));
    Ok(())
}

#[test]
fn license_text_mpl2() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Mozilla Public License\nVersion 2.0\nhttp://mozilla.org/MPL/2.0/",
    )?;
    let report = build_license_report(dir.path(), &[PathBuf::from("LICENSE")], &default_limits())?;
    assert!(report.findings.iter().any(|f| f.spdx == "MPL-2.0"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Empty / missing / edge cases
// ---------------------------------------------------------------------------

#[test]
fn empty_license_file_no_findings() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("LICENSE"), "")?;
    let report = build_license_report(dir.path(), &[PathBuf::from("LICENSE")], &default_limits())?;
    assert!(report.findings.is_empty());
    assert_eq!(report.effective, None);
    Ok(())
}

#[test]
fn no_files_yields_empty_report() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let report = build_license_report(dir.path(), &[], &default_limits())?;
    assert!(report.findings.is_empty());
    assert_eq!(report.effective, None);
    Ok(())
}

#[test]
fn unrecognized_text_no_finding() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "This is a custom proprietary license with no matching phrases.",
    )?;
    let report = build_license_report(dir.path(), &[PathBuf::from("LICENSE")], &default_limits())?;
    assert!(
        report
            .findings
            .iter()
            .all(|f| f.source_kind != LicenseSourceKind::Text)
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Sorting / determinism
// ---------------------------------------------------------------------------

#[test]
fn findings_sorted_by_confidence_desc() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Metadata findings have 0.95 confidence; text findings vary.
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge, to any person. \
         THE SOFTWARE IS PROVIDED \"AS IS\".",
    )?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(report.findings.len() >= 2);
    for [previous, next] in report.findings.array_windows() {
        assert!(previous.confidence >= next.confidence);
    }
    Ok(())
}

#[test]
fn effective_is_highest_confidence() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    let report = build_license_report(
        dir.path(),
        &[PathBuf::from("Cargo.toml")],
        &default_limits(),
    )?;
    assert_eq!(report.effective, Some("MIT".to_string()));
    Ok(())
}

#[test]
fn deterministic_across_runs() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge. \
         The software is provided \"as is\".",
    )?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let r1 = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(r1.findings.len(), files.len());
    let r2 = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(r1.findings.len(), r2.findings.len());
    for (a, b) in r1.findings.iter().zip(&r2.findings) {
        assert_eq!(a.spdx, b.spdx);
        assert_eq!(a.confidence, b.confidence);
        assert_eq!(a.source_path, b.source_path);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Confidence scoring
// ---------------------------------------------------------------------------

#[test]
fn confidence_increases_with_more_phrase_hits() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // One-phrase MIT hit
    fs::write(
        dir.path().join("LICENSE-A"),
        "Permission is hereby granted, free of charge.",
    )?;
    // Two-phrase MIT hit (higher confidence)
    fs::write(
        dir.path().join("LICENSE-B"),
        "Permission is hereby granted, free of charge. The software is provided \"as is\".",
    )?;
    let r_a = build_license_report(dir.path(), &[PathBuf::from("LICENSE-A")], &default_limits())?;
    let r_b = build_license_report(dir.path(), &[PathBuf::from("LICENSE-B")], &default_limits())?;
    let conf_a = r_a
        .findings
        .iter()
        .find(|f| f.spdx == "MIT")
        .context("expected MIT finding")?
        .confidence;
    let conf_b = r_b
        .findings
        .iter()
        .find(|f| f.spdx == "MIT")
        .context("expected MIT finding")?
        .confidence;
    assert!(conf_b > conf_a);
    Ok(())
}
