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
// Scenario: Detect MIT license from Cargo.toml metadata
// ---------------------------------------------------------------------------

#[test]
fn given_cargo_toml_with_mit_then_finds_mit_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "MIT");
    assert_eq!(first.source_kind, LicenseSourceKind::Metadata);
    assert_eq!(report.effective.as_deref(), Some("MIT"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Detect Apache-2.0 from Cargo.toml metadata
// ---------------------------------------------------------------------------

#[test]
fn given_cargo_toml_with_apache_then_finds_apache_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"Apache-2.0\"\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "Apache-2.0");
    assert_eq!(report.effective.as_deref(), Some("Apache-2.0"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Detect dual license expression from metadata
// ---------------------------------------------------------------------------

#[test]
fn given_dual_license_expression_then_finds_expression() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT OR Apache-2.0\"\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "MIT OR Apache-2.0");
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Detect MIT from LICENSE text file
// ---------------------------------------------------------------------------

#[test]
fn given_mit_license_text_then_finds_mit_text() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge, to any person obtaining a copy.\n\
         The software is provided \"as is\", without warranty of any kind.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "MIT");
    assert_eq!(first.source_kind, LicenseSourceKind::Text);
    assert!(first.confidence >= 0.6);
    assert_eq!(report.effective.as_deref(), Some("MIT"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Detect Apache-2.0 from LICENSE text file
// ---------------------------------------------------------------------------

#[test]
fn given_apache_license_text_then_finds_apache() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Apache License\nVersion 2.0, January 2004\n\
         http://www.apache.org/licenses/\n\
         Subject to the terms and limitations under the License.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.iter().any(|f| f.spdx == "Apache-2.0"));
    assert_eq!(report.effective.as_deref(), Some("Apache-2.0"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Detect GPL-3.0-or-later from LICENSE text
// ---------------------------------------------------------------------------

#[test]
fn given_gpl3_license_text_then_finds_gpl() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "GNU General Public License\nVersion 3, 29 June 2007\n\
         You can redistribute it and/or modify it under the terms of the GNU \
         General Public License as published by the Free Software Foundation, \
         either version 3 of the License, or (at your option) any later version.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.iter().any(|f| f.spdx == "GPL-3.0-or-later"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Detect BSD-3-Clause from text
// ---------------------------------------------------------------------------

#[test]
fn given_bsd3_license_text_then_finds_bsd3() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Redistribution and use in source and binary forms, with or without modification.\n\
         Neither the name of the copyright holder nor the names of its contributors \
         may be used to endorse or promote products.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.iter().any(|f| f.spdx == "BSD-3-Clause"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Detect MPL-2.0 from text
// ---------------------------------------------------------------------------

#[test]
fn given_mpl2_license_text_then_finds_mpl2() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Mozilla Public License Version 2.0\n\
         http://mozilla.org/MPL/2.0/\n\
         This Source Code Form is subject to the terms of the Mozilla Public License.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.iter().any(|f| f.spdx == "MPL-2.0"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: No license files → empty report
// ---------------------------------------------------------------------------

#[test]
fn given_no_license_files_then_empty_report() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Create a random source file that is not a license indicator
    fs::write(dir.path().join("main.rs"), "fn main() {}")?;

    let files = vec![PathBuf::from("main.rs")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.is_empty());
    assert!(report.effective.is_none());
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Empty LICENSE file → no findings
// ---------------------------------------------------------------------------

#[test]
fn given_empty_license_file_then_no_findings() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("LICENSE"), "")?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.is_empty());
    assert!(report.effective.is_none());
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: package.json string license field
// ---------------------------------------------------------------------------

#[test]
fn given_package_json_string_license_then_finds_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "x", "license": "ISC"}"#,
    )?;

    let files = vec![PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "ISC");
    assert_eq!(first.source_kind, LicenseSourceKind::Metadata);
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: package.json object license field
// ---------------------------------------------------------------------------

#[test]
fn given_package_json_object_license_then_finds_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "x", "license": {"type": "BSD-2-Clause", "url": "https://example.com"}}"#,
    )?;

    let files = vec![PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "BSD-2-Clause");
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: pyproject.toml [project] section
// ---------------------------------------------------------------------------

#[test]
fn given_pyproject_toml_project_section_then_finds_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;

    let files = vec![PathBuf::from("pyproject.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "MIT");
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: pyproject.toml [tool.poetry] fallback
// ---------------------------------------------------------------------------

#[test]
fn given_pyproject_toml_poetry_section_then_finds_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[tool.poetry]\nname = \"x\"\nlicense = \"GPL-3.0\"\n",
    )?;

    let files = vec![PathBuf::from("pyproject.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "GPL-3.0");
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Multiple sources — metadata + text file
// ---------------------------------------------------------------------------

#[test]
fn given_metadata_and_license_text_then_finds_both() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge, to any person obtaining a copy.\n\
         The software is provided \"as is\".",
    )?;

    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.len() >= 2);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.source_kind == LicenseSourceKind::Metadata)
    );
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.source_kind == LicenseSourceKind::Text)
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Findings are sorted by confidence descending
// ---------------------------------------------------------------------------

#[test]
fn findings_are_sorted_by_confidence_descending() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Metadata has 0.95 confidence, text usually lower
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge.",
    )?;

    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.findings.len(), files.len());

    for [previous, next] in report.findings.array_windows() {
        assert!(
            previous.confidence >= next.confidence,
            "findings not sorted: {} < {}",
            previous.confidence,
            next.confidence
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Effective license is the highest-confidence finding
// ---------------------------------------------------------------------------

#[test]
fn effective_is_highest_confidence() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"Apache-2.0\"\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert_eq!(report.effective.as_deref(), Some("Apache-2.0"));
    assert_eq!(
        report.effective,
        report.findings.first().map(|f| f.spdx.clone())
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: LICENSE-MIT variant filename
// ---------------------------------------------------------------------------

#[test]
fn given_license_mit_filename_then_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE-MIT"),
        "Permission is hereby granted, free of charge.\n\
         The software is provided \"as is\".",
    )?;

    let files = vec![PathBuf::from("LICENSE-MIT")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.iter().any(|f| f.spdx == "MIT"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: AGPL-3.0 detection
// ---------------------------------------------------------------------------

#[test]
fn given_agpl3_text_then_finds_agpl() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "GNU Affero General Public License\n\
         Version 3, 19 November 2007\n\
         This program is free software: you can redistribute it and/or modify \
         it under the terms of the GNU Affero General Public License as published by \
         the Free Software Foundation, either version 3 of the License, or \
         (at your option) any later version.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(
        report
            .findings
            .iter()
            .any(|f| f.spdx == "AGPL-3.0-or-later")
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Unrecognized license text → no findings
// ---------------------------------------------------------------------------

#[test]
fn given_unrecognized_license_text_then_no_findings() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "This is a proprietary license. All rights reserved. No copying.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.is_empty());
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Cargo.toml license-file field triggers text scan
// ---------------------------------------------------------------------------

#[test]
fn given_cargo_toml_license_file_field_then_scans_referenced_file() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense-file = \"CUSTOM-LICENSE\"\n",
    )?;
    fs::write(
        dir.path().join("CUSTOM-LICENSE"),
        "Permission is hereby granted, free of charge.\n\
         The software is provided \"as is\".",
    )?;

    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("CUSTOM-LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.iter().any(|f| f.spdx == "MIT"
        && f.source_kind == LicenseSourceKind::Text
        && f.source_path == "CUSTOM-LICENSE"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Source paths are forward-slash normalized
// ---------------------------------------------------------------------------

#[test]
fn source_paths_use_forward_slashes() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub)?;
    fs::write(
        sub.join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;

    let files = vec![PathBuf::from("sub").join("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.findings.len(), files.len());

    for f in &report.findings {
        assert!(
            !f.source_path.contains('\\'),
            "path should not contain backslash: {}",
            f.source_path
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario: Confidence range is always 0.0..=1.0
// ---------------------------------------------------------------------------

#[test]
fn confidence_in_valid_range() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge.\n\
         The software is provided \"as is\".",
    )?;

    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.findings.len(), files.len());

    for f in &report.findings {
        assert!(
            (0.0..=1.0).contains(&f.confidence),
            "confidence out of range: {}",
            f.confidence
        );
    }
    Ok(())
}
