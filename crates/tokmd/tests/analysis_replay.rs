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
            let row: serde_json::Value = if format == "json" {
                serde_json::from_slice::<serde_json::Value>(&data)?
                    .pointer("/rows/0")
                    .context("redacted row")?
                    .clone()
            } else {
                serde_json::from_str(
                    std::str::from_utf8(&data)?
                        .lines()
                        .nth(1)
                        .context("redacted row")?,
                )?
            };
            let hash = row
                .get("path")
                .and_then(serde_json::Value::as_str)
                .context("redacted label")?;
            ensure!(hash != "source.rs" && Path::new(hash).components().count() == 1);
            fs::write(root.join(hash), INCLUDED)?;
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

#[cfg(unix)]
#[test]
fn an_absolute_scan_root_does_not_select_a_relative_namesake() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let source = root.join("source.rs");
    fs::write(&source, INCLUDED)?;
    for format in ["json", "jsonl"] {
        let data = invoke(
            root,
            &[
                "export",
                source.to_str().context("source")?,
                "--format",
                format,
            ],
        )?;
        let name = format!("absolute.{format}");
        fs::write(root.join(&name), data)?;
        let other = root.join(source.strip_prefix("/")?);
        fs::create_dir_all(other.parent().context("parent")?)?;
        fs::write(other, DECOY)?;
        inventory_only(replay(root, &name, "health")?)?;
    }
    Ok(())
}

#[test]
fn parent_aliases_are_analyzed_once_in_every_pass() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), INCLUDED.repeat(30))?;
    let mut data: serde_json::Value = serde_json::from_slice(&invoke(
        root,
        &["export", "src/lib.rs", "--format", "json"],
    )?)?;
    let row = data.pointer("/rows/0").context("first row")?.clone();
    for names in [
        ["./src/lib.rs"].as_slice(),
        ["src/lib.rs", "src/lib.rs"].as_slice(),
        ["./src/lib.rs", "src/lib.rs", "src/./lib.rs", "src//lib.rs"].as_slice(),
    ] {
        let rows = data
            .get_mut("rows")
            .and_then(serde_json::Value::as_array_mut)
            .context("rows")?;
        rows.clear();
        for name in names {
            let mut other = row.clone();
            *other.get_mut("path").context("label")? = (*name).into();
            rows.push(other);
        }
        fs::write(root.join("saved.json"), serde_json::to_vec(&data)?)?;
        let report = replay(root, "saved.json", "health")?;
        let derived = report.derived.context("inventory")?;
        assert_eq!(derived.todo.context("tags")?.total, 30);
        assert_eq!(report.complexity.context("complexity")?.total_functions, 30);
        let dup = report.dup.context("duplicate pass")?;
        assert!(dup.groups.is_empty());
        let near = dup.near.context("near-duplicate pass")?;
        assert_eq!(near.eligible_files, Some(1));
        assert_eq!(near.files_analyzed, 1);
        assert!(near.pairs.is_empty());
    }
    Ok(())
}

#[test]
fn replay_ranks_near_candidates_before_capping_and_skips_missing_rows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("a.rs"), DECOY)?;
    for name in ["b.rs", "c.rs"] {
        fs::write(root.join(name), INCLUDED.repeat(50))?;
    }
    fs::write(
        root.join("saved.json"),
        invoke(
            root,
            &["export", "--format", "json", "a.rs", "b.rs", "c.rs"],
        )?,
    )?;
    let limited = |n: &str| -> Result<AnalysisReceipt> {
        Ok(serde_json::from_slice(&invoke(
            root,
            &[
                "analyze",
                "saved.json",
                "--format",
                "json",
                "--preset",
                "health",
                "--no-git",
                "--near-dup",
                "--max-files",
                n,
            ],
        )?)?)
    };
    let record = limited("2")?;
    let near = record
        .dup
        .and_then(|report| report.near)
        .context("near candidates")?;
    assert_eq!(near.eligible_files, Some(3));
    assert_eq!(near.files_analyzed, 2);
    assert_eq!(near.pairs.len(), 1);
    assert_eq!(
        record.derived.and_then(|d| d.todo).context("tags")?.total,
        52
    );
    fs::rename(root.join("a.rs"), root.join("gone.rs"))?;
    let record = limited("1")?;
    assert_eq!(record.status, ScanStatus::Partial);
    assert_eq!(
        record.derived.and_then(|d| d.todo).context("tags")?.total,
        50
    );
    Ok(())
}

#[test]
fn transformed_or_unidentified_rows_do_not_bind_to_a_namesake() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/source.rs"), INCLUDED)?;
    fs::write(root.join("source.rs"), DECOY)?;
    for ext in ["json", "jsonl"] {
        let saved = format!("inventory.{ext}");
        let data = invoke(
            root,
            &[
                "export",
                "src/source.rs",
                "--format",
                ext,
                "--strip-prefix",
                "src",
            ],
        )?;
        fs::write(root.join(&saved), data)?;
        inventory_only(replay(root, &saved, "health")?)?;
    }
    let export: serde_json::Value = serde_json::from_slice(&invoke(
        root,
        &["export", "src/source.rs", "--format", "json"],
    )?)?;
    fs::write(
        root.join("rows.json"),
        serde_json::to_vec(export.get("rows").context("rows")?)?,
    )?;
    inventory_only(replay(root, "rows.json", "health")?)?;
    Ok(())
}

#[test]
fn replay_cannot_add_license_texts_not_recorded_in_the_export() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nlicense-file = \"extra.txt\"\n",
    )?;
    fs::write(
        root.join("extra.txt"),
        "Permission is hereby granted, free of charge",
    )?;
    let data = invoke(root, &["export", "Cargo.toml", "--format", "json"])?;
    fs::write(root.join("manifest.json"), data)?;
    let report = replay(root, "manifest.json", "security")?;
    assert_eq!(report.status, ScanStatus::Partial);
    assert!(report.license.and_then(|value| value.effective).is_none());
    Ok(())
}

#[test]
fn near_detection_cannot_change_other_passes_when_a_saved_row_is_missing() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for name in ["a.rs", "b.rs"] {
        fs::write(
            root.join(name),
            format!("fn f() {{}} //{}\n", "x".repeat(991)),
        )?;
    }
    fs::write(root.join("c.rs"), INCLUDED.repeat(50))?;
    fs::write(
        root.join("saved.json"),
        invoke(
            root,
            &["export", "--format", "json", "a.rs", "b.rs", "c.rs"],
        )?,
    )?;
    fs::rename(root.join("c.rs"), root.join("moved.rs"))?;
    let report = |near| -> Result<serde_json::Value> {
        let mut args = vec![
            "analyze",
            "saved.json",
            "--format",
            "json",
            "--preset",
            "receipt",
            "--no-git",
            "--max-files",
            "2",
        ];
        if near {
            args.push("--near-dup");
        }
        Ok(serde_json::from_slice(&invoke(root, &args)?)?)
    };
    let exact = report(false)?;
    let both = report(true)?;
    // Two observed 1,004-byte files plus the saved estimate of 50 * 40 bytes.
    assert_eq!(
        exact
            .pointer("/dup/density/by_module/0/module_bytes")
            .and_then(|v| v.as_u64()),
        Some(4008)
    );
    for field in ["/dup/density", "/complexity"] {
        assert_eq!(
            exact.pointer(field).context("exact")?,
            both.pointer(field).context("both")?
        );
    }
    assert_eq!(
        both.pointer("/dup/near/eligible_files")
            .and_then(|v| v.as_u64()),
        Some(2)
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn replaced_files_and_directories_cannot_redirect_saved_labels() -> Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), INCLUDED)?;
    fs::write(root.join("file.rs"), INCLUDED)?;
    fs::write(
        root.join("saved.json"),
        invoke(root, &["export", "--format", "json", "src", "file.rs"])?,
    )?;
    fs::rename(root.join("src"), root.join("elsewhere"))?;
    fs::rename(root.join("file.rs"), root.join("elsewhere/file.rs"))?;
    symlink("elsewhere", root.join("src"))?;
    symlink("elsewhere/file.rs", root.join("file.rs"))?;
    let report = replay(root, "saved.json", "health")?;
    assert_eq!(report.status, ScanStatus::Partial);
    assert_eq!(report.derived.context("inventory")?.totals.files, 2);
    assert!(report.dup.is_none());
    assert!(report.complexity.is_none());
    Ok(())
}

#[test]
fn zero_file_limit_does_not_depend_on_which_saved_files_are_still_local() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("source.rs"), INCLUDED)?;
    fs::write(
        root.join("saved.json"),
        invoke(root, &["export", "source.rs", "--format", "json"])?,
    )?;
    for moved in [false, true] {
        if moved {
            fs::rename(root.join("source.rs"), root.join("moved.rs"))?;
        }
        for near in [false, true] {
            let mut args = vec![
                "analyze",
                "saved.json",
                "--format",
                "json",
                "--preset",
                "receipt",
                "--no-git",
                "--max-files",
                "0",
            ];
            if near {
                args.push("--near-dup");
            }
            let report = serde_json::from_slice(&invoke(root, &args)?)?;
            inventory_only(report)?;
        }
    }
    Ok(())
}

#[test]
fn relative_scan_inputs_with_repeated_separators_stay_relative_in_both_formats() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), INCLUDED)?;
    for format in ["json", "jsonl"] {
        let name = format!("saved.{format}");
        let data = invoke(root, &["export", ".//.///src//lib.rs", "--format", format])?;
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
    }
    Ok(())
}

#[test]
fn unix_backslash_labels_do_not_select_nested_files_on_other_hosts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("pkg"))?;
    fs::write(root.join("pkg/main.rs"), DECOY)?;
    let mut receipt: tokmd_types::ExportReceipt =
        serde_json::from_slice(&invoke(root, &["export", "pkg", "--format", "json"])?)?;
    receipt.data.rows.first_mut().context("parent")?.path = r"pkg\main.rs".into();
    fs::write(root.join("foreign.json"), serde_json::to_vec(&receipt)?)?;
    inventory_only(replay(root, "foreign.json", "health")?)
}
