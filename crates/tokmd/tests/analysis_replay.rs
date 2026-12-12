#![cfg(all(feature = "analysis", feature = "walk", feature = "content"))]

use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use tokmd_analysis_types::AnalysisReceipt;
use tokmd_types::ScanStatus;

fn invoke(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args(["--config", "none", "--no-progress"])
        .args(args)
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(result.stdout)
}

fn replay(root: &Path, path: &str, preset: &str) -> Result<AnalysisReceipt> {
    Ok(serde_json::from_slice(&invoke(
        root,
        &[
            "analyze",
            path,
            "--format",
            "json",
            "--preset",
            preset,
            "--no-git",
            "--near-dup",
        ],
    )?)?)
}

const INCLUDED: &str = "fn included() {} // TODO\n";
const DECOY: &str = "fn other() {} // FIXME FIXME\n";

fn inventory_only(receipt: AnalysisReceipt) -> Result<()> {
    assert_eq!(receipt.status, ScanStatus::Partial);
    let derived = receipt.derived.context("inventory")?;
    assert_eq!(derived.totals.files, 1);
    assert!(derived.todo.is_none());
    assert!(receipt.complexity.is_none());
    assert!(receipt.dup.is_none());
    assert!(receipt.assets.is_none());
    assert!(receipt.deps.is_none());
    ensure!(
        receipt.warnings.iter().any(|w| w.contains("saved export")),
        "{:?}",
        receipt.warnings
    );
    Ok(())
}

#[test]
fn run_metadata_cannot_select_unrelated_files_beside_the_receipt() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("source.rs"), INCLUDED)?;
    fs::write(root.join("other.rs"), DECOY)?;
    invoke(root, &["run", "source.rs", "--output-dir", "results"])?;
    fs::write(root.join("results/unrelated.rs"), DECOY)?;
    for entry in ["results", "results/receipt.json"] {
        inventory_only(replay(root, entry, "health")?)?;
    }
    // A standalone export resolves its relative source at the caller. A
    // copied run with its own source can be analyzed in place as well.
    fs::write(root.join("results/source.rs"), INCLUDED)?;
    for entry in ["results", "results/receipt.json", "results/export.jsonl"] {
        let report = replay(root, entry, "health")?;
        let derived = report.derived.context("inventory")?;
        assert_eq!(derived.totals.files, 1);
        assert_eq!(derived.todo.context("tags")?.total, 1);
        assert_eq!(report.complexity.context("complexity")?.total_functions, 1);
    }
    Ok(())
}

#[test]
fn standalone_exports_keep_selected_rows_without_walking_the_caller() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("b.rs"), INCLUDED)?;
    fs::write(root.join("a.rs"), DECOY)?;
    fs::write(root.join("private.png"), "image")?;
    fs::write(
        root.join("Cargo.lock"),
        "[[package]]\nname = \"decoy\"\nversion = \"1.0.0\"\n",
    )?;
    for format in ["json", "jsonl"] {
        let data = invoke(root, &["export", "b.rs", "--format", format])?;
        let name = format!("data.{format}");
        fs::write(root.join(&name), data)?;
        let report = replay(root, &name, "health")?;
        assert_eq!(
            report
                .derived
                .context("inventory")?
                .todo
                .context("tags")?
                .total,
            1
        );
        let supply = replay(root, &name, "supply")?;
        let text = serde_json::to_string(&supply)?;
        assert!(!text.contains("private.png"));
        assert!(!text.contains("Cargo.lock"));
        assert!(!text.contains("decoy"));
    }
    Ok(())
}

#[test]
fn redacted_exports_never_treat_hashed_labels_as_host_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("source.rs"), INCLUDED)?;
    fs::write(root.join("private.png"), "image")?;
    for mode in ["paths", "all"] {
        for format in ["json", "jsonl"] {
            let data = invoke(
                root,
                &["export", "source.rs", "--format", format, "--redact", mode],
            )?;
            let name = format!("export-{mode}.{format}");
            fs::write(root.join(&name), data)?;
            let report = replay(root, &name, "supply")?;
            assert!(!serde_json::to_string(&report)?.contains("private.png"));
            inventory_only(report)?;
            inventory_only(replay(root, &name, "health")?)?;
        }
    }
    Ok(())
}
