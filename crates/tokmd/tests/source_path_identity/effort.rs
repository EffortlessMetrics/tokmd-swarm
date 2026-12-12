//! Estimates from external scans and saved run directories.

use super::{git, isolated, success};
use anyhow::{Context, Result};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;

fn tokmd(cwd: &Path) -> Command {
    let mut cmd = isolated(env!("CARGO_BIN_EXE_tokmd"), cwd);
    cmd.args(["--config", "none"]);
    cmd
}

fn estimate(cwd: &Path, inputs: &[&Path], extra: &[&str]) -> Result<Value> {
    let out = tokmd(cwd)
        .args(["analyze", "--preset", "estimate", "--format", "json"])
        .args(extra)
        .args(inputs)
        .output()?;
    Ok(serde_json::from_str(&success(out)?)?)
}

#[test]
fn effort_refs_resolve_the_same_run_with_a_bare_manifest_name() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    git(root, &["init", "--quiet"])?;
    for name in ["old", "new"] {
        fs::write(root.join("feature.rs"), format!("fn {name}() {{}}\n"))?;
        git(root, &["add", "feature.rs"])?;
        git(root, &["commit", "--quiet", "-m", name])?;
    }
    let run = root.join(".measurement");
    success(
        tokmd(root)
            .args(["run", "--output-dir"])
            .arg(&run)
            .arg(".")
            .output()?,
    )?;
    for entry in [".", "./receipt.json", "receipt.json"] {
        let receipt = estimate(
            &run,
            &[Path::new(entry)],
            &[
                "--git",
                "--effort-base-ref",
                "HEAD~1",
                "--effort-head-ref",
                "HEAD",
            ],
        )?;
        assert_eq!(
            receipt
                .pointer("/effort/delta/langs_changed")
                .and_then(Value::as_u64),
            Some(1),
            "{entry}"
        );
        assert!(receipt.get("git").is_some_and(Value::is_object), "{entry}");
    }
    Ok(())
}

#[test]
fn effort_delta_joins_worktree_edits_to_the_selected_namesake() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let sub = root.join("sub");
    fs::create_dir(&sub)?;
    git(root, &["init", "--quiet"])?;
    for (folder, label) in [(root, "first"), (&sub, "inside"), (root, "outside")] {
        fs::write(folder.join("feature.rs"), format!("fn {label}() {{}}\n"))?;
        git(root, &["add", "."])?;
        git(root, &["commit", "--quiet", "-m", label])?;
    }

    // Each diff touches one file. Only the first change belongs to the scan.
    let absolute = sub.to_str().context("UTF-8 temp directory")?;
    for (cwd, path) in [
        (root, "sub"),
        (&*sub, "."),
        (&*sub, "feature.rs"),
        (root, absolute),
    ] {
        for (base, head, count) in [("HEAD~2", "HEAD~1", 1), ("HEAD~1", "HEAD", 0)] {
            let result = isolated(env!("CARGO_BIN_EXE_tokmd"), cwd)
                .args([
                    "--config",
                    "none",
                    "analyze",
                    "--preset",
                    "estimate",
                    "--git",
                    "--format",
                    "json",
                    "--effort-base-ref",
                    base,
                    "--effort-head-ref",
                    head,
                    path,
                ])
                .output()?;
            let receipt: Value = serde_json::from_str(&success(result)?)?;
            let delta = receipt
                .pointer("/effort/delta")
                .context("missing effort delta")?;
            assert_eq!(delta.get("files_changed").and_then(Value::as_u64), Some(1));
            for metric in ["modules_changed", "langs_changed", "hotspot_files_touched"] {
                assert_eq!(
                    delta.get(metric).and_then(Value::as_u64),
                    Some(count),
                    "{path} {base}..{head} {metric}"
                );
            }
        }
    }
    Ok(())
}
