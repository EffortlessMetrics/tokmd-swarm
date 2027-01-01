//! Deep integration tests for license radar scanning.
//!
//! Targets gaps not covered by existing unit/bdd/edge/property/identity suites:
//! - AGPL-3.0 text detection with all phrases
//! - BSD-3-Clause full detection with third-clause phrase
//! - Sort tiebreaking: same confidence orders by spdx then source_path
//! - Serde round-trip of complete LicenseReport
//! - LicenseFinding serde JSON shape validation
//! - TOML parsing: inline comments after value, extra whitespace around =
//! - pyproject.toml with tool.poetry fallback when [project] is absent
//! - Cargo.toml license-file pointing to text that matches a license
//! - Confidence monotonicity: more phrase hits → higher confidence
//! - BSD-2-Clause distinct from BSD-3-Clause
//! - Mixed Cargo.toml + pyproject.toml + package.json all present
//! - Unknown metadata file types ignored
//! - LICENSE-APACHE with full Apache text yields Apache-2.0
//! - Effective is None when no findings
//! - Findings with same confidence sorted by spdx ascending

use crate::license::build_license_report;
use crate::license::tests::assert_findings;
use anyhow::Context as _;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::{LicenseFinding, LicenseReport, LicenseSourceKind};

fn default_limits() -> AnalysisLimits {
    AnalysisLimits::default()
}

// ===========================================================================
// 1. AGPL-3.0 text detection with all three phrases
// ===========================================================================

#[test]
fn agpl3_text_with_all_phrases_detected_at_high_confidence() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "GNU Affero General Public License\n\
         Version 3, 19 November 2007\n\
         This program is free software: you can redistribute it and/or modify it \
         under the terms of the GNU Affero General Public License as published by \
         the Free Software Foundation, either version 3 of the License, or \
         (at your option) any later version.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    let agpl = report
        .findings
        .iter()
        .find(|f| f.spdx == "AGPL-3.0-or-later");
    assert!(agpl.is_some(), "should detect AGPL-3.0-or-later");
    assert!(
        agpl.context("expected an AGPL finding")?.confidence > 0.9,
        "all three phrases should yield high confidence"
    );
    Ok(())
}

// ===========================================================================
// 2. BSD-3-Clause full detection with "neither the name of" phrase
// ===========================================================================

#[test]
fn bsd3_clause_with_all_phrases_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Redistribution and use in source and binary forms, with or without \
         modification, are permitted.\n\
         Neither the name of the copyright holder nor the names of its \
         contributors may be used to endorse or promote products.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(
        report.findings.iter().any(|f| f.spdx == "BSD-3-Clause"),
        "should detect BSD-3-Clause with all phrases: {:?}",
        report.findings
    );
    Ok(())
}

// ===========================================================================
// 3. Sort tiebreaking: same confidence, same spdx → sort by source_path
// ===========================================================================

#[test]
fn findings_with_same_confidence_and_spdx_sorted_by_source_path() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // Native components put a before a-crate. The normalized labels put
    // a-crate/ before a/ because a hyphen sorts before a slash.
    let first_dir = dir.path().join("a");
    let second_dir = dir.path().join("a-crate");
    fs::create_dir_all(&first_dir)?;
    fs::create_dir_all(&second_dir)?;
    fs::write(
        first_dir.join("Cargo.toml"),
        "[package]\nname = \"b\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        second_dir.join("Cargo.toml"),
        "[package]\nname = \"a\"\nlicense = \"MIT\"\n",
    )?;

    let files = vec![
        PathBuf::from("a").join("Cargo.toml"),
        PathBuf::from("a-crate").join("Cargo.toml"),
    ];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_findings(
        &report,
        &[
            (
                "MIT",
                "a-crate/Cargo.toml",
                LicenseSourceKind::Metadata,
                0.95,
            ),
            ("MIT", "a/Cargo.toml", LicenseSourceKind::Metadata, 0.95),
        ],
    );
    Ok(())
}

// ===========================================================================
// 4. Serde round-trip of complete LicenseReport
// ===========================================================================

#[test]
fn license_report_serde_round_trip() -> anyhow::Result<()> {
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
    let original = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(original.findings.len(), files.len());

    let json = serde_json::to_string(&original).context("serialize")?;
    let deserialized: LicenseReport = serde_json::from_str(&json).context("deserialize")?;

    assert_eq!(original.effective, deserialized.effective);
    assert_eq!(original.findings.len(), deserialized.findings.len());
    for (a, b) in original.findings.iter().zip(deserialized.findings.iter()) {
        assert_eq!(a.spdx, b.spdx);
        assert_eq!(a.source_path, b.source_path);
        assert_eq!(a.source_kind, b.source_kind);
        assert!((a.confidence - b.confidence).abs() < f32::EPSILON);
    }
    Ok(())
}

// ===========================================================================
// 5. LicenseFinding JSON shape validation
// ===========================================================================

#[test]
fn license_finding_json_shape() -> anyhow::Result<()> {
    let finding = LicenseFinding {
        spdx: "MIT".to_string(),
        confidence: 0.95,
        source_path: "Cargo.toml".to_string(),
        source_kind: LicenseSourceKind::Metadata,
    };
    let v: serde_json::Value = serde_json::to_value(finding)?;
    assert!(v.is_object());
    assert_eq!(v["spdx"], "MIT");
    let conf = v
        .get("confidence")
        .and_then(serde_json::Value::as_f64)
        .context("expected numeric confidence")?;
    assert!((conf - 0.95).abs() < 0.001, "expected ~0.95, got {conf}");
    assert_eq!(v["source_path"], "Cargo.toml");
    assert_eq!(v["source_kind"], "metadata");
    Ok(())
}

#[test]
fn license_source_kind_text_serializes_as_snake_case() -> anyhow::Result<()> {
    let finding = LicenseFinding {
        spdx: "MIT".to_string(),
        confidence: 0.8,
        source_path: "LICENSE".to_string(),
        source_kind: LicenseSourceKind::Text,
    };
    let v: serde_json::Value = serde_json::to_value(finding)?;
    assert_eq!(v["source_kind"], "text");
    Ok(())
}

// ===========================================================================
// 6. TOML parsing: extra whitespace around = sign
// ===========================================================================

#[test]
fn cargo_toml_with_extra_whitespace_around_equals() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname   =   \"x\"\nlicense   =   \"Apache-2.0\"\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    let first = report
        .findings
        .first()
        .context("expected a license finding")?;

    assert_eq!(report.findings.len(), 1);
    assert_eq!(first.spdx, "Apache-2.0");
    Ok(())
}

// ===========================================================================
// 7. Confidence monotonicity: Apache with 2 vs 4 phrases
// ===========================================================================

#[test]
fn apache_confidence_increases_with_more_phrase_hits() -> anyhow::Result<()> {
    let dir_two = tempdir()?;
    fs::write(
        dir_two.path().join("LICENSE"),
        "Apache License\nVersion 2.0",
    )?;
    let report_two = build_license_report(
        dir_two.path(),
        &[PathBuf::from("LICENSE")],
        &default_limits(),
    )?;

    let dir_four = tempdir()?;
    fs::write(
        dir_four.path().join("LICENSE"),
        "Apache License\nVersion 2.0\n\
         http://www.apache.org/licenses/\n\
         limitations under the License.",
    )?;
    let report_four = build_license_report(
        dir_four.path(),
        &[PathBuf::from("LICENSE")],
        &default_limits(),
    )?;

    let conf_two = report_two
        .findings
        .iter()
        .find(|f| f.spdx == "Apache-2.0")
        .context("expected Apache-2.0 finding")?
        .confidence;
    let conf_four = report_four
        .findings
        .iter()
        .find(|f| f.spdx == "Apache-2.0")
        .context("expected Apache-2.0 finding")?
        .confidence;

    assert!(
        conf_four > conf_two,
        "4 phrase hits ({conf_four}) should beat 2 phrase hits ({conf_two})"
    );
    Ok(())
}

// ===========================================================================
// 8. Mixed metadata from all three ecosystems
// ===========================================================================

#[test]
fn all_three_metadata_ecosystems_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"MIT\"\n",
    )?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "x", "license": "ISC"}"#,
    )?;
    fs::write(
        dir.path().join("pyproject.toml"),
        "[project]\nname = \"x\"\nlicense = \"Apache-2.0\"\n",
    )?;

    let files = vec![
        PathBuf::from("Cargo.toml"),
        PathBuf::from("package.json"),
        PathBuf::from("pyproject.toml"),
    ];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_findings(
        &report,
        &[
            (
                "Apache-2.0",
                "pyproject.toml",
                LicenseSourceKind::Metadata,
                0.95,
            ),
            ("ISC", "package.json", LicenseSourceKind::Metadata, 0.95),
            ("MIT", "Cargo.toml", LicenseSourceKind::Metadata, 0.95),
        ],
    );
    Ok(())
}

// ===========================================================================
// 9. Unknown file types are not scanned as metadata
// ===========================================================================

#[test]
fn unknown_file_types_not_scanned_as_metadata() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("build.gradle"), "license = 'MIT'\n")?;

    let files = vec![PathBuf::from("build.gradle")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.source_kind == LicenseSourceKind::Metadata),
        "build.gradle should not be parsed as metadata"
    );
    Ok(())
}

// ===========================================================================
// 10. Effective is None when no findings
// ===========================================================================

#[test]
fn effective_is_none_with_empty_findings() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("README.md"), "Hello World")?;

    let files = vec![PathBuf::from("README.md")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.is_empty());
    assert!(report.effective.is_none());
    Ok(())
}

// ===========================================================================
// 11. LICENSE-APACHE with full Apache text yields Apache-2.0
// ===========================================================================

#[test]
fn license_apache_filename_with_full_text_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE-APACHE"),
        "Apache License\n\
         Version 2.0, January 2004\n\
         http://www.apache.org/licenses/LICENSE-2.0\n\
         Unless required by applicable law or agreed to in writing, software \
         distributed under the License is distributed on an \"AS IS\" BASIS, \
         WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.\n\
         limitations under the License.",
    )?;

    let files = vec![PathBuf::from("LICENSE-APACHE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(
        report.findings.iter().any(|f| f.spdx == "Apache-2.0"),
        "LICENSE-APACHE with full text should detect Apache-2.0"
    );
    Ok(())
}

// ===========================================================================
// 12. LicenseReport Debug impl contains key info
// ===========================================================================

#[test]
fn license_report_debug_contains_findings() {
    let report = LicenseReport {
        findings: vec![LicenseFinding {
            spdx: "MIT".to_string(),
            confidence: 0.95,
            source_path: "Cargo.toml".to_string(),
            source_kind: LicenseSourceKind::Metadata,
        }],
        effective: Some("MIT".to_string()),
    };
    let dbg = format!("{:?}", report);
    assert!(dbg.contains("MIT"));
    assert!(dbg.contains("Cargo.toml"));
}

// ===========================================================================
// 13. LicenseFinding Clone impl preserves all fields
// ===========================================================================

#[test]
fn license_finding_clone_preserves_fields() {
    let original = LicenseFinding {
        spdx: "Apache-2.0".to_string(),
        confidence: 0.85,
        source_path: "LICENSE".to_string(),
        source_kind: LicenseSourceKind::Text,
    };
    let cloned = original.clone();
    assert_eq!(original.spdx, cloned.spdx);
    assert_eq!(original.confidence, cloned.confidence);
    assert_eq!(original.source_path, cloned.source_path);
    assert_eq!(original.source_kind, cloned.source_kind);
}

// ===========================================================================
// 14. Findings same-confidence ordering by spdx ascending
// ===========================================================================

#[test]
fn findings_with_same_confidence_sorted_by_spdx_ascending() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"Zlib\"\n",
    )?;
    fs::write(
        dir.path().join("package.json"),
        r#"{"name": "x", "license": "AAL"}"#,
    )?;

    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("package.json")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_findings(
        &report,
        &[
            ("AAL", "package.json", LicenseSourceKind::Metadata, 0.95),
            ("Zlib", "Cargo.toml", LicenseSourceKind::Metadata, 0.95),
        ],
    );
    Ok(())
}

// ===========================================================================
// 15. Cargo.toml with license in [workspace.package] is not detected
// ===========================================================================

#[test]
fn cargo_toml_workspace_package_section_not_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[workspace.package]\nlicense = \"MIT\"\n\n[workspace]\nmembers = [\"crates/*\"]\n",
    )?;

    let files = vec![PathBuf::from("Cargo.toml")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    // [workspace.package] is not [package] so should not be detected
    assert!(
        report.findings.is_empty(),
        "license in [workspace.package] should not be detected as [package]"
    );
    Ok(())
}

// ===========================================================================
// 16. MPL-2.0 with all three phrases yields highest confidence
// ===========================================================================

#[test]
fn mpl2_with_all_phrases_yields_high_confidence() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Mozilla Public License\nVersion 2.0\n\
         This Source Code Form is subject to the terms of the Mozilla Public License, \
         v. 2.0. If a copy of the MPL was not distributed with this file, You can \
         obtain one at http://mozilla.org/MPL/2.0/.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert_findings(
        &report,
        &[("MPL-2.0", "LICENSE", LicenseSourceKind::Text, 1.0)],
    );

    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"sample\"\nlicense = \"MIT\"\n",
    )?;
    let files = [PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let ranked = build_license_report(dir.path(), &files, &default_limits())?;
    assert_findings(
        &ranked,
        &[
            ("MPL-2.0", "LICENSE", LicenseSourceKind::Text, 1.0),
            ("MIT", "Cargo.toml", LicenseSourceKind::Metadata, 0.95),
        ],
    );
    Ok(())
}

// The standard MPL 2.0 definition lists other licenses. It is not a GNU grant.
const MPL_DEFINITION: &str = r#"1.12. "Secondary License"
    means either the GNU General Public License, Version 2.0, the GNU
    Lesser General Public License, Version 2.1, the GNU Affero General
    Public License, Version 3.0, or any later versions of those
    licenses."#;

#[test]
fn mpl2_secondary_license_definition_does_not_override_the_grant() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let files = ["LICENSE", "Cargo.toml"].map(PathBuf::from);
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"sample\"\nlicense = \"MPL-2.0\"\n",
    )?;
    for (scheme, definition) in [
        ("http", MPL_DEFINITION.to_owned()),
        ("http", MPL_DEFINITION.replace("1.12. ", "1.12.\t")),
        ("https", MPL_DEFINITION.replace("1.12. ", "1.12.  ")),
        (
            "http",
            MPL_DEFINITION.replace("Secondary License", "Secondary\nLicense"),
        ),
        (
            "https",
            MPL_DEFINITION.replace("\"Secondary License\"", "“Secondary License”"),
        ),
        (
            "https",
            MPL_DEFINITION.replace(
                "1.12. \"Secondary License\"",
                "1.12.\r\n \"Secondary\tLicense\"",
            ),
        ),
        ("https", MPL_DEFINITION.replace('\n', "\r\n")),
    ] {
        let text = format!(
            "Mozilla Public License Version 2.0\n{definition}\n\n\
             1.13. \"Source Code Form\"\n{scheme}://mozilla.org/MPL/2.0/."
        );
        fs::write(dir.path().join("LICENSE"), text)?;
        let report = build_license_report(dir.path(), &files, &default_limits())?;
        assert_findings(
            &report,
            &[
                ("MPL-2.0", "LICENSE", LicenseSourceKind::Text, 1.0),
                ("MPL-2.0", "Cargo.toml", LicenseSourceKind::Metadata, 0.95),
            ],
        );
    }
    Ok(())
}

#[test]
fn mpl2_clipped_definition_cannot_supply_gnu_phrases() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let files = [PathBuf::from("LICENSE")];
    let text = format!("Mozilla Public License Version 2.0\n{MPL_DEFINITION}\n");
    fs::write(dir.path().join("LICENSE"), &text)?;
    for end in ["Version 3", "any later version", "those", "licenses."] {
        let start = text.find(end).context("expected MPL definition fragment")?;
        let limits = AnalysisLimits {
            max_file_bytes: Some((start + end.len()) as u64),
            ..default_limits()
        };
        let report = build_license_report(dir.path(), &files, &limits)?;
        assert_findings(
            &report,
            &[("MPL-2.0", "LICENSE", LicenseSourceKind::Text, 0.866_666_7)],
        );
    }
    Ok(())
}

#[test]
fn mpl2_secondary_definition_preserves_separate_gnu_grants() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let files = [PathBuf::from("LICENSE")];
    for (name, id) in [
        ("GNU General Public License", "GPL-3.0-or-later"),
        ("GNU Affero General Public License", "AGPL-3.0-or-later"),
    ] {
        let grant = format!("{name}\nVersion 3 or any later version");
        let mpl = format!("Mozilla Public License Version 2.0\n{MPL_DEFINITION}");
        for text in [
            format!("{grant}\n{mpl}"),
            format!("{mpl}\n{grant}"),
            format!("1.12. \"Secondary License\"\n{grant}"),
            format!("1.12. “Secondary License”\nmeans either the {grant}"),
            format!("{mpl}\n{grant}\n{MPL_DEFINITION}"),
        ] {
            fs::write(dir.path().join("LICENSE"), text)?;
            let report = build_license_report(dir.path(), &files, &default_limits())?;
            assert_findings(&report, &[(id, "LICENSE", LicenseSourceKind::Text, 1.0)]);
        }
    }
    Ok(())
}

#[test]
fn mpl2_url_counts_as_one_phrase_regardless_of_case() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let files = [PathBuf::from("LICENSE")];
    for url in [
        "http://mozilla.org/MPL/2.0/",
        "http://mozilla.org/mpl/2.0/",
        "HTTP://MOZILLA.ORG/MpL/2.0/",
        "https://mozilla.org/MPL/2.0/",
        "HtTpS://MoZiLlA.OrG/MpL/2.0/",
    ] {
        for phrase in ["Mozilla Public License", "Version 2.0"] {
            fs::write(dir.path().join("LICENSE"), format!("{phrase}\n{url}\n"))?;
            let report = build_license_report(dir.path(), &files, &default_limits())?;
            assert_findings(
                &report,
                &[("MPL-2.0", "LICENSE", LicenseSourceKind::Text, 0.866_666_7)],
            );
        }
    }
    Ok(())
}

#[test]
fn mpl2_requires_two_distinct_phrases() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let files = [PathBuf::from("LICENSE")];
    for input in [
        "Mozilla Public License",
        "Version 2.0",
        "http://mozilla.org/MPL/2.0/",
        "http://mozilla.org/MPL/2.0/\nhttp://mozilla.org/mpl/2.0/",
        "Mozilla Public License\nhttp://mozilla.org/MPL/1.1/",
        "https://mozilla.org/MPL/2.0/\nhttp://mozilla.org/MPL/2.0/",
    ] {
        fs::write(dir.path().join("LICENSE"), input)?;
        let report = build_license_report(dir.path(), &files, &default_limits())?;
        assert_findings(&report, &[]);
    }
    Ok(())
}

// ===========================================================================
// 17. LicenseReport JSON shape has expected top-level keys
// ===========================================================================

#[test]
fn license_report_json_shape() -> anyhow::Result<()> {
    let report = LicenseReport {
        findings: vec![],
        effective: None,
    };
    let v: serde_json::Value = serde_json::to_value(report)?;
    assert!(v.is_object());
    assert!(v.get("findings").is_some());
    assert!(v.get("effective").is_some());
    assert!(v["findings"].is_array());
    assert!(v["effective"].is_null());
    Ok(())
}

// ===========================================================================
// 18. LicenseReport with effective set serializes correctly
// ===========================================================================

#[test]
fn license_report_with_effective_serializes_correctly() -> anyhow::Result<()> {
    let report = LicenseReport {
        findings: vec![LicenseFinding {
            spdx: "MIT".to_string(),
            confidence: 0.95,
            source_path: "Cargo.toml".to_string(),
            source_kind: LicenseSourceKind::Metadata,
        }],
        effective: Some("MIT".to_string()),
    };
    let v: serde_json::Value = serde_json::to_value(report)?;
    assert_eq!(v["effective"], "MIT");
    assert_eq!(
        v.get("findings")
            .and_then(serde_json::Value::as_array)
            .context("expected a findings array")?
            .len(),
        1
    );
    Ok(())
}

// ===========================================================================
// 19. Empty LICENSE text file produces no findings
// ===========================================================================

#[test]
fn zero_byte_license_file_no_findings() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("LICENSE"), "")?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    assert!(report.findings.is_empty());
    Ok(())
}

// ===========================================================================
// 20. GPL text without "any later version" doesn't match AGPL
// ===========================================================================

#[test]
fn gpl_text_without_later_version_does_not_match_agpl() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let files = vec![PathBuf::from("LICENSE")];
    fs::write(
        dir.path().join("LICENSE"),
        "GNU General Public License\nVersion 3, 29 June 2007",
    )?;
    let without_later = build_license_report(dir.path(), &files, &default_limits())?;
    assert!(matches!(
        without_later.effective.as_deref(),
        Some("GPL-3.0-only" | "GPL-3.0-or-later")
    ));

    // The extra phrase also occurs in AGPL. GPL still has the stronger match.
    fs::write(
        dir.path().join("LICENSE"),
        "GNU General Public License\n\
         Version 3, 29 June 2007\n\
         This program is free software: you can redistribute it and/or modify it \
         under the terms of the GNU General Public License.\n\
         Everyone is permitted to copy and distribute verbatim copies.\n\
         You may redistribute under version 3 or any later version.",
    )?;

    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(report.effective.as_deref(), Some("GPL-3.0-or-later"));

    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.spdx == "AGPL-3.0-or-later"),
        "GPL text should not match AGPL-3.0-or-later"
    );
    Ok(())
}

// ===========================================================================
// 21. Confidence formula: exactly N out of M phrases → expected value
// ===========================================================================

#[test]
fn confidence_formula_produces_expected_value_for_mit_one_phrase() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge, to any person.",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    // MIT has 2 phrases, min_hits=1. 1/2 hit → confidence = 0.6 + 0.4 * (1/2) = 0.8
    let mit = report.findings.iter().find(|f| f.spdx == "MIT");
    assert!(mit.is_some());
    let conf = mit.context("expected a MIT finding")?.confidence;
    assert!(
        (conf - 0.8).abs() < 0.01,
        "expected ~0.8 confidence for 1/2 MIT phrases, got {conf}"
    );
    Ok(())
}

#[test]
fn confidence_formula_produces_expected_value_for_mit_both_phrases() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge.\n\
         The software is provided \"as is\".",
    )?;

    let files = vec![PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;

    // MIT has 2 phrases, 2/2 hit → confidence = 0.6 + 0.4 * (2/2) = 1.0
    let mit = report
        .findings
        .iter()
        .find(|f| f.spdx == "MIT")
        .context("expected MIT finding")?;
    assert!(
        (mit.confidence - 1.0).abs() < f32::EPSILON,
        "expected 1.0 confidence for 2/2 MIT phrases, got {}",
        mit.confidence
    );
    Ok(())
}

// ===========================================================================
// 23. Deserialization from known JSON
// ===========================================================================

#[test]
fn license_finding_deserializes_from_known_json() -> anyhow::Result<()> {
    let json =
        r#"{"spdx":"MIT","confidence":0.95,"source_path":"Cargo.toml","source_kind":"metadata"}"#;
    let finding: LicenseFinding = serde_json::from_str(json)?;
    assert_eq!(finding.spdx, "MIT");
    assert_eq!(finding.confidence, 0.95);
    assert_eq!(finding.source_path, "Cargo.toml");
    assert_eq!(finding.source_kind, LicenseSourceKind::Metadata);
    Ok(())
}

#[test]
fn license_report_deserializes_from_known_json() -> anyhow::Result<()> {
    let json = r#"{"findings":[{"spdx":"Apache-2.0","confidence":0.85,"source_path":"LICENSE","source_kind":"text"}],"effective":"Apache-2.0"}"#;
    let report: LicenseReport = serde_json::from_str(json)?;
    assert_findings(
        &report,
        &[("Apache-2.0", "LICENSE", LicenseSourceKind::Text, 0.85)],
    );
    Ok(())
}

// ===========================================================================
// 25. Effective license always matches first finding's spdx
// ===========================================================================

#[test]
fn effective_always_matches_first_finding() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"x\"\nlicense = \"BSD-2-Clause\"\n",
    )?;
    fs::write(
        dir.path().join("LICENSE"),
        "Permission is hereby granted, free of charge.\n\
         The software is provided \"as is\".",
    )?;

    let files = vec![PathBuf::from("Cargo.toml"), PathBuf::from("LICENSE")];
    let report = build_license_report(dir.path(), &files, &default_limits())?;
    assert_findings(
        &report,
        &[
            ("MIT", "LICENSE", LicenseSourceKind::Text, 1.0),
            (
                "BSD-2-Clause",
                "Cargo.toml",
                LicenseSourceKind::Metadata,
                0.95,
            ),
        ],
    );
    Ok(())
}

// ===========================================================================
// 26. JSON serialization is deterministic across calls
// ===========================================================================

#[test]
fn json_serialization_is_deterministic() -> anyhow::Result<()> {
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
    let r1 = build_license_report(dir.path(), &files, &default_limits())?;
    assert_eq!(r1.findings.len(), files.len());
    let r2 = build_license_report(dir.path(), &files, &default_limits())?;

    let json1 = serde_json::to_string(&r1)?;
    let json2 = serde_json::to_string(&r2)?;
    assert_eq!(json1, json2, "JSON serialization must be deterministic");
    Ok(())
}
