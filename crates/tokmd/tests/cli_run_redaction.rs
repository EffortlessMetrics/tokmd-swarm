//! End-to-end checks for redaction across all artifacts emitted by one run.

#![cfg(feature = "analysis")]

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use assert_cmd::cargo::cargo_bin_cmd;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisReceipt;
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

        let receipt: AnalysisReceipt = serde_json::from_str(&json)?;
        assert_eq!(receipt.status, ScanStatus::Partial);
        // The visible module in paths mode is distinct from the scan input.
        assert_eq!(
            receipt.source.inputs,
            [tokmd_format::redact_path("private_input")]
        );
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
fn explicit_file_and_exclusions_are_redacted_in_run_metadata() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    let file = "private_input/private_unit.py";
    let excluded = "internal_notes*";
    for mode in ["paths", "all"] {
        cargo_bin_cmd!("tokmd")
            .current_dir(root)
            .args(["--no-progress", "--config", "none", "--exclude", excluded])
            .args(["run", file, "--redact", mode, "--analysis", "receipt"])
            .args(["--output-dir", mode])
            .assert()
            .success();
        let output = root.join(mode);
        let expected = tokmd_format::redact_path(file);
        for name in [
            "lang.json",
            "module.json",
            "export.jsonl",
            "receipt.json",
            "analysis.json",
            "analysis.md",
        ] {
            let text = fs::read_to_string(output.join(name))?;
            assert!(!text.contains("private_unit"), "{mode} {name}");
            assert!(!text.contains("internal_notes"), "{mode} {name}");
            match name {
                "analysis.json" => {
                    let receipt: AnalysisReceipt = serde_json::from_str(&text)?;
                    assert_eq!(receipt.source.inputs, [expected.as_str()]);
                    assert_eq!(receipt.source.export_path.as_deref(), Some("export.jsonl"));
                    assert_eq!(
                        receipt.source.base_receipt_path.as_deref(),
                        Some("export.jsonl")
                    );
                }
                "lang.json" | "module.json" | "export.jsonl" => {
                    #[derive(serde::Deserialize)]
                    struct Meta {
                        scan: tokmd_types::ScanArgs,
                    }
                    let data = if name == "export.jsonl" {
                        text.lines().next().context("export metadata")?
                    } else {
                        &text
                    };
                    let Meta { scan } = serde_json::from_str(data)?;
                    assert_eq!(scan.paths, [expected.as_str()]);
                    assert!(scan.excluded_redacted);
                    assert!(scan.excluded.contains(&tokmd_format::short_hash(excluded)));
                }
                _ => {}
            }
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
    // Exceed both file-size cutoffs for the density and documentation lists.
    let long = "private_input/private_long.rs";
    fs::write(root.join(long), "pub fn step() {}\n".repeat(60))?;
    let expected = tokmd_format::redact_path(long);
    for preset in AnalysisPreset::value_variants() {
        let name = preset.to_possible_value().context("analysis preset")?;
        run(root, "out", "all", name.get_name());
        for artifact in ["analysis.json", "analysis.md"] {
            let text = fs::read_to_string(root.join("out").join(artifact))?;
            assert!(!text.contains("private_"), "{preset:?} {artifact}");
            assert!(!text.contains("unrelated_source"), "{preset:?} {artifact}");
            assert!(text.contains("Redacted analysis"), "{preset:?} {artifact}");
        }
        let receipt: AnalysisReceipt =
            serde_json::from_slice(&fs::read(root.join("out/analysis.json"))?)?;
        assert_eq!(receipt.args.preset, name.get_name());
        assert_eq!(receipt.status, ScanStatus::Partial);
        assert!(receipt.topics.is_none() && receipt.archetype.is_none());
        assert!(receipt.git.is_none() && receipt.complexity.is_none());
        assert!(receipt.api_surface.is_none() && receipt.imports.is_none());
        assert!(receipt.fun.is_none() && receipt.effort.is_none());
        assert!(receipt.assets.is_none() && receipt.deps.is_none());
        assert!(receipt.dup.is_none() && receipt.entropy.is_none());
        assert!(receipt.predictive_churn.is_none() && receipt.corporate_fingerprint.is_none());
        assert!(receipt.license.is_none());
        let data = receipt.derived.context("inventory statistics")?;
        assert!(data.tree.is_none());
        assert_eq!(data.max_file.overall.path, expected);
        for list in [data.top.least_documented, data.top.most_dense] {
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].path, expected);
        }
    }
    Ok(())
}

#[test]
fn empty_inventory_has_no_synthetic_redacted_file() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("private_input"))?;
    run(root, "out", "all", "receipt");
    let receipt: AnalysisReceipt =
        serde_json::from_slice(&fs::read(root.join("out/analysis.json"))?)?;
    let data = receipt.derived.context("empty inventory")?;
    assert_eq!(data.totals.files, 0);
    assert!(data.max_file.overall.path.is_empty());
    assert!(data.max_file.by_module.is_empty());
    assert!(data.top.largest_lines.is_empty());
    Ok(())
}

fn output_snapshot(output: &Path) -> std::io::Result<BTreeMap<OsString, Vec<u8>>> {
    fs::read_dir(output)?
        .map(|entry| {
            let entry = entry?;
            Ok((entry.file_name(), fs::read(entry.path())?))
        })
        .collect()
}

#[test]
fn failed_run_replacement_restores_the_previous_inventory_and_allows_retry() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    for analysis in [false, true] {
        let output = root.join(if analysis {
            "with-analysis"
        } else {
            "inventory"
        });
        let command = || {
            let mut cmd = cargo_bin_cmd!("tokmd");
            cmd.current_dir(root)
                .args([
                    "--no-progress",
                    "--config",
                    "none",
                    "run",
                    "private_input",
                    "--output-dir",
                ])
                .arg(&output);
            if analysis {
                cmd.args(["--analysis", "receipt"]);
            }
            cmd
        };
        command().assert().success();
        fs::write(output.join("unrelated.bin"), [0, 0xff])?;
        // Block a late write. A previously successful run must survive intact,
        // including its receipt, even though the next inventory is different.
        let name = if analysis {
            "analysis.json"
        } else {
            "export.jsonl"
        };
        let old = output.join(name);
        let parked = root.join(name);
        fs::rename(&old, &parked)?;
        let before = output_snapshot(&output)?;
        fs::create_dir(&old)?;
        fs::write(
            root.join(format!("private_input/new-{analysis}.rs")),
            "fn added() {}\n",
        )?;
        command().assert().failure();
        fs::remove_dir(&old)?;
        let after = output_snapshot(&output)?;
        assert_eq!(after.len(), before.len());
        for (name, bytes) in &before {
            assert!(after.get(name) == Some(bytes), "changed artifact {name:?}");
        }
        fs::rename(parked, &old)?;
        command().assert().success();
        let export = fs::read_to_string(output.join("export.jsonl"))?;
        assert!(export.contains(&format!("new-{analysis}.rs")));
        assert_eq!(fs::read(output.join("unrelated.bin"))?, [0, 0xff]);
        assert!(!output.join(".tokmd-bundle-stage").exists());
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
        for artifact in ["lang.json", "module.json", "export.jsonl", "receipt.json"] {
            fs::write(output.join(artifact), format!("previous {artifact}"))?;
        }
        fs::write(output.join("unrelated.bin"), [0, 0xff])?;
        let before = output_snapshot(&output)?;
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
        assert_eq!(output_snapshot(&output)?, before, "stale {name}");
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

#[cfg(unix)]
#[test]
fn redaction_keeps_literal_backslashes_distinct_across_run_artifacts() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let nested = "crates/private_input";
    let literal = r"crates\private_input";
    for (name, text) in [
        (nested, "fn first() {}\n"),
        (literal, "fn second() {}\nfn third() {}\n"),
    ] {
        let input = root.join(name);
        fs::create_dir_all(&input)?;
        fs::write(input.join("private_unit.rs"), text)?;
    }
    for mode in ["paths", "all"] {
        cargo_bin_cmd!("tokmd")
            .current_dir(root)
            .args(["--no-progress", "--config", "none", "run", nested, literal])
            .args([
                "--redact",
                mode,
                "--analysis",
                "receipt",
                "--output-dir",
                mode,
            ])
            .assert()
            .success();
        let output = root.join(mode);
        for entry in fs::read_dir(&output)? {
            let file = entry?.path();
            let text = fs::read_to_string(&file)?;
            assert!(!text.contains("private_unit"), "filename in {file:?}");
            if mode == "all" {
                assert!(!text.contains("private_input"), "module in {file:?}");
            }
        }

        let input = fs::read_to_string(output.join("export.jsonl"))?;
        let mut lines = input.lines();
        let meta: serde_json::Value = serde_json::from_str(lines.next().context("metadata")?)?;
        let rows = lines
            .map(serde_json::from_str)
            .collect::<Result<Vec<FileRow>, _>>()?;
        let [first, second] = rows.as_slice() else {
            anyhow::bail!("expected exactly two files in {mode} export");
        };
        assert_ne!(first.path, second.path);
        assert_ne!(first.module, second.module);
        let json = fs::read(output.join("analysis.json"))?;
        let receipt: AnalysisReceipt = serde_json::from_slice(&json)?;
        let report = receipt.derived.context("analysis metrics")?;
        assert_eq!((report.totals.files, report.totals.code), (2, 3));
        assert_eq!(report.max_file.by_module.len(), 2);
        let actual = report
            .top
            .largest_lines
            .into_iter()
            .map(|stat| (stat.path, (stat.module, stat.code)))
            .collect::<BTreeMap<_, _>>();
        let expected = rows
            .into_iter()
            .map(|row| (row.path, (row.module, row.code)))
            .collect::<BTreeMap<_, _>>();
        assert_eq!(actual, expected, "{mode} inventory");
        let [a, b] = receipt.source.inputs.as_slice() else {
            anyhow::bail!("expected two scan inputs");
        };
        assert_ne!(a, b);
        assert_eq!(
            serde_json::json!(receipt.source.inputs),
            meta["scan"]["paths"]
        );
    }
    Ok(())
}

#[cfg(all(feature = "walk", feature = "content"))]
#[test]
fn repeated_health_analysis_never_walks_its_own_run() -> Result<()> {
    for (scan, output) in [("src", "out"), (".", "out"), ("src", "."), (".", ".")] {
        let temp = tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("src"))?;
        fs::write(root.join("src/TODO.rs"), "fn clean() {}\n")?;
        let command = || {
            let mut cmd = cargo_bin_cmd!("tokmd");
            cmd.current_dir(root).args([
                "--no-progress",
                "--config",
                "none",
                "run",
                scan,
                "--output-dir",
                output,
            ]);
            cmd
        };
        command().assert().success();
        fs::rename(root.join("src/TODO.rs"), root.join("src/clean.rs"))?;
        for _ in 0..2 {
            command().args(["--analysis", "health"]).assert().success();
            let receipt: AnalysisReceipt =
                serde_json::from_slice(&fs::read(root.join(output).join("analysis.json"))?)?;
            let todo = receipt
                .derived
                .and_then(|d| d.todo)
                .context("health TODO counts")?;
            assert_eq!(todo.total, 0, "scan {scan} output {output}");
            assert_eq!(receipt.complexity.map(|c| c.total_functions), Some(1));
        }
    }
    Ok(())
}

#[test]
fn redaction_checks_retained_reports_only_after_reserving_the_destination() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    let stage = root.join("out/.tokmd-bundle-stage");
    fs::create_dir_all(&stage)?;
    fs::write(root.join("out/analysis.json"), "other writer")?;
    cargo_bin_cmd!("tokmd")
        .current_dir(root)
        .args([
            "--no-progress",
            "run",
            "private_input",
            "--redact",
            "all",
            "--output-dir",
            "out",
        ])
        .assert()
        .failure()
        .stdout("")
        .stderr(predicates::str::contains(
            "Cannot reserve bundle staging directory",
        ));
    assert!(stage.is_dir());
    assert_eq!(
        fs::read_to_string(root.join("out/analysis.json"))?,
        "other writer"
    );
    Ok(())
}

#[test]
fn readers_refuse_incomplete_or_recovering_generations() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fixture(root)?;
    let out = root.join("out");
    let stage = out.join(".tokmd-bundle-stage");
    fs::create_dir_all(&stage)?;
    fs::write(out.join("unrelated.rs"), "fn old() {}\n")?;
    let reject = |args: &[&str]| {
        cargo_bin_cmd!("tokmd")
            .current_dir(root)
            .args(["--no-progress", "--config", "none"])
            .args(args)
            .assert()
            .failure()
            .stdout("")
            .stderr(predicates::str::contains(
                "in progress or requires recovery",
            ));
    };
    reject(&["analyze", "out"]);
    // The receipt has been withdrawn, but one or both payloads are visible.
    fs::write(out.join("export.jsonl"), "")?;
    fs::write(out.join("lang.json"), "{}")?;
    for input in ["out", "out/export.jsonl"] {
        reject(&["analyze", input]);
    }
    for input in ["out", "out/lang.json"] {
        reject(&["diff", input, input]);
    }
    // A visible index alone does not prove a backup cleanup succeeded.
    fs::write(out.join("receipt.json"), "{}")?;
    reject(&["analyze", "out"]);
    reject(&["diff", "out", "out"]);
    Ok(())
}
