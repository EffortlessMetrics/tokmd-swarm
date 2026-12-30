//! Edge-case BDD tests for license detection.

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

// ── Scenario: pyproject.toml with both [project] and [tool.poetry] ──

#[test]
fn given_pyproject_with_both_sections_when_scanned_then_project_takes_precedence()
-> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"x\"\nlicense = \"MIT\"\n\n[tool.poetry]\nname = \"x\"\nlicense = \"Apache-2.0\"\n",
    )?;

    let files = vec![PathBuf::from("pyproject.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    // [project] section should be found first
    assert!(!report.findings.is_empty());
    assert_eq!(first.spdx, "MIT");
    Ok(())
}

// ── Scenario: Cargo.toml license-file pointing to missing file ──────

#[test]
fn given_cargo_toml_license_file_to_missing_file_when_scanned_then_returns_error()
-> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense-file = \"NONEXISTENT\"\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    // Missing referenced file propagates as an error
    let result = build_license_report(dir.path(), &files, &default_limits());
    assert!(
        result.is_err(),
        "missing license-file should propagate error"
    );
    Ok(())
}

// ── Scenario: invalid JSON in package.json ──────────────────────────

#[test]
fn given_invalid_json_in_package_json_when_scanned_then_no_panic() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("package.json"), "{ not valid json !!!")?;

    let files = vec![PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(report.findings.is_empty());
    Ok(())
}

// ── Scenario: license text with heavy whitespace ────────────────────

#[test]
fn given_mit_text_with_extra_whitespace_when_scanned_then_still_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "\n\n   Permission is hereby granted, free of charge   \n\n   The software is provided \"as is\"   \n\n",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(report.findings.iter().any(|f| f.spdx == "MIT"));
    Ok(())
}

// ── Scenario: BSD-2-Clause vs BSD-3-Clause disambiguation ───────────

#[test]
fn given_bsd2_text_without_third_clause_when_scanned_then_matches_bsd() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // BSD-2-Clause: has redistribution phrase + "as is" but NOT "neither the name of"
    fs::write(
        dir.path().join("LICENSE"),
        "Redistribution and use in source and binary forms, with or without modification, \
         are permitted.\n\
         This software is provided by the copyright holders and contributors \"as is\".",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let [finding] = report.findings.as_slice() else {
        anyhow::bail!("expected one BSD text finding, got {:?}", report.findings);
    };
    assert_eq!(finding.source_kind, LicenseSourceKind::Text);
    assert_eq!(finding.spdx, "BSD-2-Clause");
    assert_eq!(report.effective.as_deref(), Some("BSD-2-Clause"));
    Ok(())
}

// ── Scenario: Cargo.toml in a subdirectory ──────────────────────────

#[test]
fn given_cargo_toml_in_subdirectory_when_scanned_then_detected_with_forward_slash_path()
-> anyhow::Result<()> {
    let dir = tempdir()?;
    let sub = dir.path().join("crates").join("my-crate");
    fs::create_dir_all(&sub)?;
    fs::write(
        sub.join("Cargo.toml"),
        "[package]\nname = \"my-crate\"\nlicense = \"MIT\"\n",
    )?;

    let files = vec![PathBuf::from("crates").join("my-crate").join("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "MIT");
    assert!(
        first.source_path.contains('/'),
        "should use forward slashes"
    );
    assert!(
        !first.source_path.contains('\\'),
        "should not contain backslashes"
    );
    Ok(())
}

// ── Scenario: empty SPDX identifier in metadata ─────────────────────

#[test]
fn given_cargo_toml_with_empty_license_string_when_scanned_then_no_finding() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"\"\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    // Empty string should not produce a finding
    assert!(report.findings.is_empty());
    Ok(())
}

// ── Scenario: only non-license files provided ───────────────────────

#[test]
fn given_only_source_files_when_scanned_then_no_findings() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("main.rs"), "fn main() {}")?;
    fs::write(dir.path().join("lib.rs"), "pub fn hello() {}")?;

    let files = vec![PathBuf::from("main.rs"), PathBuf::from("lib.rs")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(report.findings.is_empty());
    assert!(report.effective.is_none());
    Ok(())
}

// ── Scenario: multiple LICENSE files with different licenses ─────────

#[test]
fn given_multiple_license_text_files_when_scanned_then_all_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE-MIT"),
        "Permission is hereby granted, free of charge.\nThe software is provided \"as is\".",
    )?;
    fs::write(
        dir.path().join("LICENSE-APACHE"),
        "Apache License\nVersion 2.0\nhttp://www.apache.org/licenses/\nlimitations under the License.",
    )?;

    let files = vec![
        PathBuf::from("LICENSE-MIT"),
        PathBuf::from("LICENSE-APACHE"),
    ];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.len() >= 2);
    let spdx_ids: Vec<&str> = report.findings.iter().map(|f| f.spdx.as_str()).collect();
    assert!(spdx_ids.contains(&"MIT"));
    assert!(spdx_ids.contains(&"Apache-2.0"));
    Ok(())
}

// ── Scenario: effective license comes from highest confidence ────────

#[test]
fn given_metadata_and_text_when_scanned_then_effective_is_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge.",
    )?;

    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    // Include a disagreement so the effective ID identifies the winning source.
    for manifest in ["MIT", "ISC"] {
        fs::write(
            dir.path().join("Cargo.toml"),
            format!("[package]\nname = \"x\"\nlicense = \"{manifest}\"\n"),
        )?;
        let report = build_license_report(dir.path(), &files, &default_limits())?;
        let [metadata, text] = report.findings.as_slice() else {
            anyhow::bail!("expected metadata and text, got {:?}", report.findings);
        };
        assert_eq!(metadata.source_kind, LicenseSourceKind::Metadata);
        assert_eq!(metadata.source_path, "Cargo.toml");
        assert_eq!(metadata.spdx, manifest);
        assert_eq!(text.source_kind, LicenseSourceKind::Text);
        assert_eq!(text.source_path, "LICENSE");
        assert_eq!(text.spdx, "MIT");
        assert!(metadata.confidence > text.confidence);
        assert_eq!(report.effective.as_deref(), Some(manifest));
    }
    Ok(())
}
