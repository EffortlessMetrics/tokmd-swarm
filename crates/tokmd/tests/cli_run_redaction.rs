//! End-to-end checks for redaction across all artifacts emitted by one run.

#![cfg(feature = "analysis")]

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use assert_cmd::cargo::cargo_bin_cmd;
use tempfile::tempdir;
use tokmd_types::{FileRow, ScanStatus};

fn fixture(root: &Path) -> Result<()> {
    let dir = root.join("private_input");
    fs::create_dir_all(dir.join("tests"))?;
    fs::write(
        dir.join("tests/private_check.rs"),
        "#[test]\nfn works() {}\n",
    )?;
    fs::write(
        dir.join("private_unit.py"),
        "def add(a, b):\n    return a + b\n",
    )?;
    fs::write(root.join("unrelated_source.rs"), "fn other() {}\n")?;
    Ok(())
}

fn run(root: &Path, dest: &str, mode: &str, preset: &str) {
    cargo_bin_cmd!("tokmd")
        .current_dir(root)
        .args([
            "--no-progress",
            "--config",
            "none",
            "run",
            "./private_input",
            "--redact",
            mode,
            "--analysis",
            preset,
            "--output-dir",
            dest,
        ])
        .assert()
        .success();
}

#[test]
fn redacted_analysis_matches_the_saved_inventory() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    for mode in ["paths", "all"] {
        run(root, mode, mode, "receipt");
        let output = root.join(mode);
        let input = fs::read_to_string(output.join("export.jsonl"))?;
        let mut lines = input.lines();
        let meta: serde_json::Value = serde_json::from_str(lines.next().context("metadata")?)?;
        let rows = lines
            .map(serde_json::from_str)
            .collect::<Result<Vec<FileRow>, _>>()?;
        assert_eq!(rows.len(), 2);
        let json = fs::read_to_string(output.join("analysis.json"))?;
        let md = fs::read_to_string(output.join("analysis.md"))?;
        for text in [&json, &md] {
            for name in ["private_check", "private_unit", "unrelated_source"] {
                assert!(!text.contains(name), "{mode} analysis contains {name}");
            }
            assert!(text.contains("Redacted analysis"));
            if mode == "all" {
                assert!(!text.contains("private_input"));
            }
        }
        // Only the JSON report necessarily displays the module column.
        assert_eq!(json.contains("private_input"), mode == "paths");

        let receipt: tokmd_analysis_types::AnalysisReceipt = serde_json::from_str(&json)?;
        assert_eq!(receipt.status, ScanStatus::Partial);
        assert_eq!(
            serde_json::json!(receipt.source.inputs),
            meta["scan"]["paths"]
        );
        assert_eq!(
            serde_json::json!(receipt.source.module_roots),
            meta["args"]["module_roots"]
        );
        let data = receipt.derived.context("analysis metrics")?;
        assert_eq!((data.totals.files, data.totals.code), (2, 4));
        assert_eq!(data.test_density.test_files, 1);
        assert_eq!(data.nesting.max, 3);
        assert_eq!(data.top.largest_lines.len(), rows.len());
        for stat in data.top.largest_lines {
            assert!(
                rows.iter()
                    .any(|r| r.path == stat.path && r.module == stat.module)
            );
        }
    }
    Ok(())
}

#[test]
fn every_redacted_preset_keeps_private_names_out_of_both_formats() -> Result<()> {
    use clap::ValueEnum;
    use tokmd::cli::AnalysisPreset;

    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    for preset in AnalysisPreset::value_variants() {
        let name = preset.to_possible_value().context("analysis preset")?;
        run(root, "out", "all", name.get_name());
        for artifact in ["analysis.json", "analysis.md"] {
            let text = fs::read_to_string(root.join("out").join(artifact))?;
            assert!(!text.contains("private_"), "{preset:?} {artifact}");
            assert!(!text.contains("unrelated_source"), "{preset:?} {artifact}");
            assert!(text.contains("Redacted analysis"), "{preset:?} {artifact}");
        }
    }
    Ok(())
}

#[test]
fn stale_analysis_requires_an_explicit_replacement_before_a_redacted_run() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    for name in ["analysis.json", "analysis.md"] {
        let output = root.join(format!("previous-{name}"));
        fs::create_dir(&output)?;
        fs::write(output.join(name), "private_unit.py")?;
        fs::write(output.join("receipt.json"), "unchanged")?;
        cargo_bin_cmd!("tokmd")
            .current_dir(root)
            .args([
                "--no-progress",
                "run",
                "private_input",
                "--redact",
                "all",
                "--output-dir",
            ])
            .arg(&output)
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicates::str::contains(name));
        assert_eq!(fs::read_to_string(output.join(name))?, "private_unit.py");
        assert_eq!(
            fs::read_to_string(output.join("receipt.json"))?,
            "unchanged"
        );
        assert_eq!(fs::read_dir(&output)?.count(), 2);
    }
    Ok(())
}

#[test]
fn changing_from_plain_to_redacted_analysis_replaces_both_reports() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    for mode in ["none", "all", "none"] {
        run(root, "out", mode, "receipt");
        for name in ["analysis.json", "analysis.md"] {
            let text = fs::read_to_string(root.join("out").join(name))?;
            assert_eq!(text.contains("private_input"), mode == "none");
            assert_eq!(text.contains("Redacted analysis"), mode == "all");
        }
    }
    Ok(())
}
