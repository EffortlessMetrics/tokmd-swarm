//! License metadata and text share one read budget.

use std::{fs, path::PathBuf};

use anyhow::Result;
use tokmd_analysis_types::AnalysisLimits;

use crate::{io_trace, license::build_license_report};

const MIT: &str = "Permission is hereby granted, free of charge";

#[test]
fn exhausted_allowances_never_open_metadata_or_text() -> Result<()> {
    let root = tempfile::tempdir()?;
    let files = ["Cargo.toml", "package.json", "pyproject.toml", "LICENSE"].map(PathBuf::from);
    for limits in [
        AnalysisLimits {
            max_bytes: Some(0),
            ..Default::default()
        },
        AnalysisLimits {
            max_file_bytes: Some(0),
            ..Default::default()
        },
    ] {
        let (result, trace) =
            io_trace::scope(|| build_license_report(root.path(), &files, &limits));
        assert_eq!(trace.total_opens, 0);
        assert!(result?.findings.is_empty());
    }
    Ok(())
}

#[test]
fn clipped_toml_cannot_create_a_partial_identifier_or_reference() -> Result<()> {
    let root = tempfile::tempdir()?;
    for line in ["license = 'Apache-2.0'", "license-file = \"CUSTOM\""] {
        let text = format!("[package]\n{line}");
        fs::write(root.path().join("Cargo.toml"), &text)?;
        for size in 1..text.len() {
            for (total, per_file) in [(Some(size as u64), None), (None, Some(size as u64))] {
                let limits = AnalysisLimits {
                    max_bytes: total,
                    max_file_bytes: per_file,
                    ..Default::default()
                };
                let report = build_license_report(root.path(), &["Cargo.toml".into()], &limits)?;
                assert!(report.findings.is_empty(), "line={line}, size={size}");
            }
        }
    }
    Ok(())
}

#[test]
fn one_raw_byte_allowance_covers_metadata_and_text_in_path_order() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cargo = "[package]\nlicense='ISC'\n";
    let python = "[tool.poetry]\nlicense='BSD-2-Clause'\n";
    let json = r#"{"license":"Apache-2.0"}"#;
    fs::write(root.path().join("Cargo.toml"), cargo)?;
    fs::write(root.path().join("pyproject.toml"), python)?;
    fs::write(root.path().join("package.json"), json)?;
    fs::write(root.path().join("LICENSE-1"), [0xff])?;
    fs::write(root.path().join("LICENSE-2"), MIT)?;
    let mut files = [
        "LICENSE-2",
        "pyproject.toml",
        "LICENSE-1",
        "package.json",
        "Cargo.toml",
    ]
    .map(PathBuf::from);
    let metadata_bytes = cargo.len() + python.len() + json.len();
    let full = metadata_bytes + 1 + MIT.len();
    for (size, opens, findings) in [
        (cargo.len(), 1, 1),
        (cargo.len() + json.len() - 1, 2, 1),
        (metadata_bytes, 3, 3),
        (full - 1, 5, 3),
        (full, 5, 4),
    ] {
        let limits = AnalysisLimits {
            max_bytes: Some(size as u64),
            ..Default::default()
        };
        for _ in 0..2 {
            files.reverse();
            let (result, trace) =
                io_trace::scope(|| build_license_report(root.path(), &files, &limits));
            let report = result?;
            assert_eq!(trace.total_opens, opens, "size={size}");
            assert_eq!(trace.unique_paths, opens, "size={size}");
            assert_eq!(
                trace.by_mode.get("text_capped").map(|s| s.opens),
                Some(opens)
            );
            assert_eq!(report.findings.len(), findings, "size={size}");
        }
    }
    Ok(())
}

#[test]
fn default_limit_warns_only_for_clipped_text_even_after_a_complete_read() -> Result<()> {
    use crate::license::tests::assert_findings;
    use tokmd_analysis_types::LicenseSourceKind;

    let root = tempfile::tempdir()?;
    // The scan sorts its inputs. A complete second read must not clear a
    // warning from the first one.
    let files = ["LICENSE-2", "LICENSE-1"].map(PathBuf::from);
    fs::write(root.path().join("LICENSE-2"), "No license identifier here")?;
    let grant = format!("{MIT}. The software is provided \"as is\".");
    let limit = 256 * 1024;
    assert!(grant.len() < limit);
    let mut contents = grant.into_bytes();
    for size in [limit - 1, limit, limit + 1] {
        contents.resize(size, b' ');
        fs::write(root.path().join("LICENSE-1"), &contents)?;
        let mut warnings = Vec::new();
        let (result, trace) = io_trace::scope(|| {
            crate::license::scan_licenses(
                root.path(),
                &files,
                &AnalysisLimits::default(),
                &mut warnings,
                None,
            )
        });
        assert_eq!(trace.total_opens, 2, "size={size}");
        assert_eq!(trace.unique_paths, 2, "size={size}");
        assert_findings(
            &result?,
            &[("MIT", "LICENSE-1", LicenseSourceKind::Text, 1.0)],
        );
        if size > limit {
            assert_eq!(
                warnings,
                ["license scan reached a byte limit. Findings may be incomplete"]
            );
        } else {
            assert!(warnings.is_empty(), "size={size}: {warnings:?}");
        }
    }
    Ok(())
}

#[test]
fn invalid_and_unselected_cargo_references_are_counted_separately() -> Result<()> {
    use crate::license::tests::assert_findings;
    use tokmd_analysis_types::LicenseSourceKind;

    let root = tempfile::tempdir()?;
    fs::write(root.path().join("package.json"), r#"{"license":"ISC"}"#)?;
    fs::write(root.path().join("CUSTOM"), MIT)?;
    let mut files = vec![PathBuf::from("package.json")];
    // Each invalid reference contributes one. Two relative references
    // resolve to the same unselected file, which contributes only once.
    for (member, reference, count) in [
        ("first", "/invalid-one", 1),
        ("second", "/invalid-two", 2),
        ("third", "../CUSTOM", 3),
        ("fourth", "../CUSTOM", 3),
    ] {
        let manifest = PathBuf::from(member).join("Cargo.toml");
        fs::create_dir(root.path().join(member))?;
        fs::write(
            root.path().join(&manifest),
            format!("[package]\nlicense-file='{reference}'\n"),
        )?;
        files.push(manifest);
        let mut warnings = Vec::new();
        let (result, trace) = io_trace::scope(|| {
            crate::license::scan_licenses(
                root.path(),
                &files,
                &AnalysisLimits::default(),
                &mut warnings,
                None,
            )
        });
        assert_eq!(trace.total_opens, u64::try_from(files.len())?, "{member}");
        assert_eq!(trace.unique_paths, u64::try_from(files.len())?, "{member}");
        assert_findings(
            &result?,
            &[("ISC", "package.json", LicenseSourceKind::Metadata, 0.95)],
        );
        assert_eq!(
            warnings,
            [format!(
                "{count} Cargo license-file reference(s) did not match a selected license text"
            )],
            "{member}"
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_a_selected_alias_can_supply_the_declared_license_text() -> Result<()> {
    use std::os::unix::fs::symlink;
    use tokmd_analysis_types::LicenseSourceKind;

    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let manifest = root.join("Cargo.toml");
    let alias = root.join("stated.txt");
    let target = root.join("real.txt");
    fs::write(&manifest, "[package]\nlicense-file='stated.txt'\n")?;
    fs::write(
        &target,
        format!("{MIT}. The software is provided \"as is\"."),
    )?;
    symlink("real.txt", &alias)?;

    // The target also exists when only the unreferenced spelling was selected.
    for (input, selected) in [(&target, false), (&alias, true)] {
        let scan = tokmd_scan::__cli::scan_for_analysis(
            &[manifest.clone(), input.clone()],
            &Default::default(),
            None,
            &[],
        )?;
        let mut warnings = Vec::new();
        let (result, trace) = io_trace::scope(|| {
            crate::license::scan_licenses(
                &scan.root,
                scan.selection.files(),
                &AnalysisLimits::default(),
                &mut warnings,
                Some(&scan.selection),
            )
        });
        if selected {
            assert_eq!(trace.total_opens, 2);
            assert_eq!(trace.unique_paths, 2);
            let label = tokmd_io_port::source_path_label(&alias)?;
            crate::license::tests::assert_findings(
                &result?,
                &[("MIT", label.as_str(), LicenseSourceKind::Text, 1.0)],
            );
            assert!(warnings.is_empty());
        } else {
            assert_eq!(trace.total_opens, 1);
            assert!(matches!(
                result,
                Err(ref error) if error.to_string().contains("1 Cargo license-file reference")
            ));
        }
    }
    Ok(())
}

#[test]
fn manifest_relative_references_share_one_selected_read() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::create_dir_all(root.path().join("pkg/sub"))?;
    fs::write(
        root.path().join("pkg/Cargo.toml"),
        "[package]\nlicense-file='./CUSTOM'\n",
    )?;
    fs::write(
        root.path().join("pkg/sub/Cargo.toml"),
        "[package]\nlicense-file='../CUSTOM'\n",
    )?;
    fs::write(root.path().join("pkg/CUSTOM"), MIT)?;
    fs::write(root.path().join("CUSTOM"), "Apache License Version 2.0")?;
    let files = ["pkg/sub/Cargo.toml", "pkg/CUSTOM", "pkg/Cargo.toml"].map(PathBuf::from);
    let (report, trace) =
        io_trace::scope(|| build_license_report(root.path(), &files, &AnalysisLimits::default()));
    let report = report?;
    assert_eq!(trace.total_opens, 3);
    assert_eq!(report.effective.as_deref(), Some("MIT"));
    assert_eq!(report.findings.len(), 1);
    assert_eq!(
        report.findings.first().map(|f| f.source_path.as_str()),
        Some("pkg/CUSTOM")
    );
    Ok(())
}

#[test]
fn references_cannot_extend_the_selection_or_discard_other_findings() -> Result<()> {
    let root = tempfile::tempdir()?;
    let files = ["Cargo.toml", "package.json"].map(PathBuf::from);
    fs::write(root.path().join("package.json"), r#"{"license":"ISC"}"#)?;
    fs::write(root.path().join("CUSTOM"), MIT)?;
    for value in ["CUSTOM", "../CUSTOM", "Cargo.toml", "package.json"] {
        fs::write(
            root.path().join("Cargo.toml"),
            format!("[package]\nlicense-file='{value}'\n"),
        )?;
        let mut warnings = Vec::new();
        let (report, trace) = io_trace::scope(|| {
            crate::license::scan_licenses(
                root.path(),
                &files,
                &AnalysisLimits::default(),
                &mut warnings,
                None,
            )
        });
        let report = report?;
        assert_eq!(trace.total_opens, 2, "{value}");
        assert_eq!(report.findings.len(), 1);
        assert_eq!(report.effective.as_deref(), Some("ISC"));
        assert_eq!(warnings.len(), 1, "{value}");
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("license-file"))
        );
    }
    Ok(())
}

#[test]
fn nested_licenses_and_direct_candidates_are_opened_once() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(
        root.path().join("Cargo.toml"),
        "[package]\nlicense-file='LICENSE'\n",
    )?;
    fs::write(root.path().join("LICENSE"), MIT)?;
    let files = ["LICENSE", "Cargo.toml", "Cargo.toml"].map(PathBuf::from);
    let (report, trace) =
        io_trace::scope(|| build_license_report(root.path(), &files, &AnalysisLimits::default()));
    assert_eq!(trace.total_opens, 2);
    assert_eq!(report?.findings.len(), 1);
    Ok(())
}

#[test]
fn complete_quoted_fields_survive_comments_and_escaped_quotes() {
    let python = std::path::Path::new("pyproject.toml");
    for (field, expected) in [
        (r#""ISC" # declared"#, Some("ISC")),
        (r#""MIT OR \"ISC\""#, None),
        (r#"{ text = "MIT" }"#, Some("MIT")),
        (r#"{ file = "COPYING" }"#, None),
        (r#"true # "ISC""#, None),
        (r#"' '"#, None),
    ] {
        let text = format!("[project]\nlicense = {field}\n");
        let parsed = crate::license::metadata::parse(python, &text);
        assert_eq!(parsed.spdx.as_deref(), expected, "{field}");
    }
}

#[test]
fn missing_selected_files_do_not_erase_independent_license_evidence() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("package.json"), r#"{"license":"ISC"}"#)?;
    fs::write(root.path().join("NOTICE"), MIT)?;
    // The other files disappeared between selection and reading. This works
    // under any uid and tests failures before and after successful reads.
    let files = ["Cargo.toml", "package.json", "LICENSE", "NOTICE"].map(PathBuf::from);
    let mut warnings = Vec::new();
    let report = crate::license::scan_licenses(
        root.path(),
        &files,
        &AnalysisLimits::default(),
        &mut warnings,
        None,
    )?;
    assert_eq!(report.findings.len(), 2);
    assert_eq!(report.effective.as_deref(), Some("ISC"));
    assert!(
        warnings
            .iter()
            .any(|message| message.contains("2 unreadable"))
    );
    Ok(())
}

#[test]
fn multiline_descriptions_are_neither_sections_nor_license_fields() {
    let manifest = std::path::Path::new("Cargo.toml");
    for body in [
        "[Guide](https://example.com)",
        "[dependencies]",
        "license = 'Fake'",
    ] {
        let text = format!(
            "[package]\ndescription = \"\"\"\n{body}\n\"\"\"\nlicense = 'MIT'\nlicense-file = 'CUSTOM'\n"
        );
        let fields = crate::license::metadata::parse(manifest, &text);
        assert_eq!(fields.spdx.as_deref(), Some("MIT"), "{body}");
        assert_eq!(fields.reference.as_deref(), Some("CUSTOM"), "{body}");
    }
}
