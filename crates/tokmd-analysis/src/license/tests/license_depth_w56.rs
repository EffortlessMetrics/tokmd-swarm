//! Wave-56 depth tests for license discovery.
//!
//! Covers license file detection, type classification, SPDX parsing,
//! edge cases for dual licenses, no licenses, and unusual license files.

use anyhow::Context as _;
use std::fs;
use std::path::PathBuf;

use crate::license::build_license_report;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::{LicenseReport, LicenseSourceKind};

fn default_limits() -> AnalysisLimits {
    AnalysisLimits::default()
}

// ── 1. GPL-3.0 text detection ───────────────────────────────────

#[test]
fn text_license_gpl3_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "GNU General Public License\n\
        Version 3, 29 June 2007\n\
        Everyone is permitted to copy and distribute verbatim copies of this \
        license document, but changing it is not allowed.\n\
        You may convey the Program under any later version.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.iter().any(|f| f.spdx.contains("GPL")),
        "should detect GPL license"
    );
    Ok(())
}

// ── 2. BSD-3-Clause text detection ──────────────────────────────

#[test]
fn text_license_bsd3_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "Redistribution and use in source and binary forms, with or without \
        modification, are permitted provided that the following conditions are met:\n\
        Neither the name of the copyright holder nor the names of its \
        contributors may be used to endorse or promote products derived from this software.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let [finding] = report.findings.as_slice() else {
        anyhow::bail!("expected one BSD text finding, got {:?}", report.findings);
    };
    assert_eq!(finding.source_kind, LicenseSourceKind::Text);
    assert_eq!(finding.spdx, "BSD-3-Clause");
    assert_eq!(report.effective.as_deref(), Some("BSD-3-Clause"));
    Ok(())
}

// ── 3. Apache-2.0 text with all phrases ─────────────────────────

#[test]
fn text_license_apache_full_confidence() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "Apache License\n\
        Version 2.0, January 2004\n\
        http://www.apache.org/licenses/\n\
        Unless required by applicable law or agreed to in writing, software \
        distributed under the License is distributed on an \"AS IS\" BASIS.\n\
        limitations under the License.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let apache = report
        .findings
        .iter()
        .find(|f| f.spdx == "Apache-2.0")
        .context("should detect Apache-2.0")?;
    // All 4 phrases matched → confidence = 0.6 + 0.4 * (4/4) = 1.0
    assert!(
        apache.confidence > 0.9,
        "full match should yield high confidence: {}",
        apache.confidence
    );
    Ok(())
}

// ── 4. MPL-2.0 text detection ───────────────────────────────────

#[test]
fn text_license_mpl2_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "Mozilla Public License\n\
        Version 2.0\n\
        http://mozilla.org/MPL/2.0/\n\
        If a copy of the MPL was not distributed with this file.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(report.findings.iter().any(|f| f.spdx == "MPL-2.0"));
    Ok(())
}

// ── 5. Empty LICENSE file: no findings ──────────────────────────

#[test]
fn empty_license_file_no_findings() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("LICENSE"), "")?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.is_empty(),
        "empty LICENSE should yield no findings"
    );
    assert!(report.effective.is_none());
    Ok(())
}

// ── 6. Non-license content: no match ────────────────────────────

#[test]
fn non_license_content_no_match() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "This is a README file.\nIt describes the project.\nNothing about licenses here.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.is_empty(),
        "non-license content should yield no findings"
    );
    Ok(())
}

// ── 7. Dual license: metadata + text both detected ──────────────

#[test]
fn dual_license_metadata_and_text() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT OR Apache-2.0\"\n",
    )?;
    let mit_text = "Permission is hereby granted, free of charge, to any person \
        obtaining a copy. The software is provided \"as is\".";
    fs::write(dir.path().join("LICENSE-MIT"), mit_text)?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE-MIT")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.len() >= 2,
        "should find both metadata and text licenses"
    );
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

// ── 8. Cargo.toml license-file reference ────────────────────────

#[test]
fn cargo_toml_license_file_reference() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense-file = \"CUSTOM-LICENSE\"\n",
    )?;
    let custom_text = "Permission is hereby granted, free of charge. \
        The software is provided \"as is\".";
    fs::write(dir.path().join("CUSTOM-LICENSE"), custom_text)?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("CUSTOM-LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.iter().any(|f| f.spdx == "MIT"),
        "should find MIT in custom license file"
    );
    Ok(())
}

// ── 9. pyproject.toml with tool.poetry section ──────────────────

#[test]
fn pyproject_toml_poetry_section() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[tool.poetry]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    let files = vec![PathBuf::from("pyproject.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(report.findings.iter().any(|f| f.spdx == "MIT"));
    Ok(())
}

// ── 10. package.json with no license field ──────────────────────

#[test]
fn package_json_no_license_field() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "demo", "version": "1.0.0"}"#,
    )?;
    let files = vec![PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.is_empty(),
        "package.json without license should yield no findings"
    );
    Ok(())
}

// ── 11. Confidence in range [0.6, 1.0] for text matches ────────

#[test]
fn text_confidence_bounded() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Minimal MIT match: just one phrase
    let text = "Permission is hereby granted, free of charge, to all.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.findings.len(), files.len());
    for f in &report.findings {
        assert_eq!(f.source_kind, LicenseSourceKind::Text);
        assert!(
            f.confidence >= 0.6 && f.confidence <= 1.0,
            "text confidence should be in [0.6, 1.0], got {}",
            f.confidence
        );
    }
    Ok(())
}

// ── 12. Metadata confidence is always 0.95 ──────────────────────

#[test]
fn metadata_confidence_fixed() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"LGPL-2.1\"\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let metadata = report
        .findings
        .iter()
        .find(|f| f.source_kind == LicenseSourceKind::Metadata)
        .context("expected metadata finding")?;
    assert!(
        (metadata.confidence - 0.95).abs() < f32::EPSILON,
        "metadata confidence should be exactly 0.95"
    );
    Ok(())
}

// ── 13. Effective license is highest confidence ─────────────────

#[test]
fn effective_is_highest_confidence_finding() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Metadata (0.95) should win over text
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"Apache-2.0\"\n",
    )?;
    // Only one MIT phrase → text confidence = 0.6 + 0.4*(1/2) = 0.8 < metadata 0.95
    let mit_text = "Permission is hereby granted, free of charge.";
    fs::write(dir.path().join("LICENSE"), mit_text)?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    // Metadata has 0.95 > text 0.8, so metadata effective wins
    assert_eq!(report.effective.as_deref(), Some("Apache-2.0"));
    Ok(())
}

// ── 14. Findings sorted: confidence desc, spdx asc, path asc ───

#[test]
fn findings_sort_order() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    let apache_text = "Apache License\nVersion 2.0\n\
        http://www.apache.org/licenses/\nlimitations under the License.";
    fs::write(dir.path().join("LICENSE"), apache_text)?;
    // Add a second metadata finding whose SPDX sorts before MIT.
    fs::write(dir.path().join("package.json"), r#"{"license":"ISC"}"#)?;
    let files = vec![
        PathBuf::from("Cargo.toml"),
        PathBuf::from("LICENSE"),
        PathBuf::from("package.json"),
    ];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.findings.len(), files.len());
    assert_eq!(
        report
            .findings
            .iter()
            .map(|f| f.spdx.as_str())
            .collect::<Vec<_>>(),
        ["Apache-2.0", "ISC", "MIT"]
    );
    for [previous, next] in report.findings.array_windows() {
        assert!(
            previous.confidence >= next.confidence,
            "confidence should be descending"
        );
        if (previous.confidence - next.confidence).abs() < f32::EPSILON {
            assert!(
                previous.spdx <= next.spdx,
                "tied confidence should sort by spdx asc"
            );
        }
    }
    Ok(())
}

// ── 15. Source paths use forward slashes ─────────────────────────

#[test]
fn source_paths_forward_slashes() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.findings.len(), files.len());
    for f in &report.findings {
        assert!(
            !f.source_path.contains('\\'),
            "paths must use forward slashes"
        );
    }
    Ok(())
}

// ── 16. Serde roundtrip: LicenseSourceKind variants ─────────────

#[test]
fn license_source_kind_serde_variants() -> anyhow::Result<()> {
    let kinds = [
        (LicenseSourceKind::Metadata, "\"metadata\""),
        (LicenseSourceKind::Text, "\"text\""),
    ];
    for (kind, expected) in &kinds {
        let json = serde_json::to_string(kind)?;
        assert_eq!(&json, *expected);
        let rt: LicenseSourceKind = serde_json::from_str(&json)?;
        assert_eq!(&rt, kind);
    }
    Ok(())
}

// ── 17. Serde roundtrip: full report ────────────────────────────

#[test]
fn serde_roundtrip_full_report() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    let mit_text = "Permission is hereby granted, free of charge. \
        The software is provided \"as is\".";
    fs::write(dir.path().join("LICENSE"), mit_text)?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.findings.len(), files.len());

    let json = serde_json::to_string(&report)?;
    let rt: LicenseReport = serde_json::from_str(&json)?;
    assert_eq!(rt.findings.len(), report.findings.len());
    assert_eq!(rt.effective, report.effective);
    assert_eq!(serde_json::to_string(&rt)?, json);
    Ok(())
}

// ── 18. Deterministic across calls ──────────────────────────────

#[test]
fn deterministic_across_calls() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mit_text = "Permission is hereby granted, free of charge. \
        The software is provided \"as is\".";
    fs::write(dir.path().join("LICENSE"), mit_text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let r1 = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(r1.findings.len(), files.len());
    let r2 = build_license_report(dir.path(), &files, &default_limits())?;
    let j1 = serde_json::to_string(&r1)?;
    let j2 = serde_json::to_string(&r2)?;
    assert_eq!(j1, j2, "license report must be deterministic");
    Ok(())
}

// ── 19. SPDX expression preserved as-is ─────────────────────────

#[test]
fn spdx_expression_preserved() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT OR Apache-2.0\"\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;
    assert_eq!(
        first.spdx, "MIT OR Apache-2.0",
        "SPDX expression should be preserved verbatim"
    );
    Ok(())
}

// ── 20. BSD-2-Clause text detection ─────────────────────────────

#[test]
fn text_license_bsd2_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "Redistribution and use in source and binary forms, with or without \
        modification, are permitted.\n\
        This software is provided by the copyright holders and contributors \"as is\" \
        and any express or implied warranties.";
    fs::write(dir.path().join("LICENSE"), text)?;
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

// ── 21. Multiple metadata files ─────────────────────────────────

#[test]
fn multiple_metadata_files() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"demo\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "demo", "license": "ISC"}"#,
    )?;
    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.len() >= 2,
        "should detect licenses from multiple metadata files"
    );
    assert!(report.findings.iter().any(|f| f.spdx == "MIT"));
    assert!(report.findings.iter().any(|f| f.spdx == "ISC"));
    Ok(())
}

// ── 22. AGPL-3.0 text detection ────────────────────────────────

#[test]
fn text_license_agpl3_detection() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "GNU Affero General Public License\n\
        Version 3, 19 November 2007\n\
        Everyone is permitted to copy. You may convey under any later version.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.iter().any(|f| f.spdx.contains("AGPL")),
        "should detect AGPL license"
    );
    Ok(())
}

// ── 23. No license files at all: empty report ───────────────────

#[test]
fn no_license_files_empty_report() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Create a non-license file
    fs::write(dir.path().join("README.md"), "# Hello")?;
    let files = vec![PathBuf::from("README.md")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(report.findings.is_empty());
    assert!(report.effective.is_none());
    Ok(())
}

// ── 24. Confidence increases with more phrase matches ───────────

#[test]
fn confidence_increases_with_phrases() -> anyhow::Result<()> {
    let dir1 = tempdir()?;
    // Apache with 2 phrases
    let text_min = "Apache License\nVersion 2.0";
    fs::write(dir1.path().join("LICENSE"), text_min)?;
    let files1 = vec![PathBuf::from("LICENSE")];
    let r1 = build_license_report(dir1.path(), &files1, &default_limits())?;

    let dir2 = tempdir()?;
    // Apache with all 4 phrases
    let text_full = "Apache License\nVersion 2.0\n\
        http://www.apache.org/licenses/\nlimitations under the License.";
    fs::write(dir2.path().join("LICENSE"), text_full)?;
    let files2 = vec![PathBuf::from("LICENSE")];
    let r2 = build_license_report(dir2.path(), &files2, &default_limits())?;

    let c1 = r1
        .findings
        .iter()
        .find(|f| f.spdx == "Apache-2.0")
        .context("expected Apache-2.0 finding")?
        .confidence;
    let c2 = r2
        .findings
        .iter()
        .find(|f| f.spdx == "Apache-2.0")
        .context("expected Apache-2.0 finding")?
        .confidence;
    assert!(
        c2 > c1,
        "more phrase matches should yield higher confidence: {} > {}",
        c2,
        c1
    );
    Ok(())
}

// ── 25. Cargo.toml with single quotes ───────────────────────────

#[test]
fn cargo_toml_single_quotes() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = 'demo'\nlicense = 'MIT'\n",
    )?;
    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(
        report.findings.iter().any(|f| f.spdx == "MIT"),
        "should handle single-quoted values"
    );
    Ok(())
}

// ── 26. Unrecognized license text: no match ─────────────────────

#[test]
fn unrecognized_license_text_no_match() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "This software is released under the Beerware License. \
        As long as you retain this notice you can do whatever you want with this stuff.";
    fs::write(dir.path().join("LICENSE"), text)?;
    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    // Beerware is not in our pattern list
    assert!(
        report.findings.is_empty(),
        "unrecognized license should not produce findings"
    );
    Ok(())
}

// ── Proptest ────────────────────────────────────────────────────

mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #[test]
        fn effective_always_from_findings(
            spdx in "[A-Z]{2,5}(-[0-9]\\.[0-9])?",
        ) {
            let dir = tempdir()?;
            let content = format!("[package]\nname = \"test\"\nlicense = \"{spdx}\"\n");
            fs::write(dir.path().join("Cargo.toml"), &content)?;
            let files = vec![PathBuf::from("Cargo.toml")];
            let report = build_license_report(dir.path(), &files, &default_limits())
                .map_err(|err| TestCaseError::fail(err.to_string()))?;
            prop_assert_eq!(report.findings.len(), files.len());
            prop_assert_eq!(report.effective.as_deref(), Some(spdx.as_str()));
            if let Some(eff) = &report.effective {
                prop_assert!(
                    report.findings.iter().any(|f| &f.spdx == eff),
                    "effective must come from findings"
                );
            }
        }
    }
}
