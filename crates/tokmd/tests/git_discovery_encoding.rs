//! Non-UTF-8 tracked assets must not produce a complete, lossy inventory.
// The on-disk fixture requires a filesystem that accepts raw non-UTF-8 names.
#![cfg(all(
    unix,
    not(target_vendor = "apple"),
    feature = "analysis",
    feature = "walk"
))]

use std::ffi::OsString;
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

fn fixture_command(root: &Path, program: &str) -> Command {
    let mut cmd = Command::new(program);
    // A parent Git worktree must never receive the fixture's objects or index.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            cmd.env_remove(name);
        }
    }
    cmd.current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".gitconfig"));
    cmd
}

fn stage(root: &Path) -> Result<()> {
    let output = fixture_command(root, "git")
        .args(["add", "--all", "--force"])
        .output()?;
    ensure!(output.status.success(), "Git staging failed: {output:?}");
    Ok(())
}

fn analyze(root: &Path) -> Result<Value> {
    let output = fixture_command(root, env!("CARGO_BIN_EXE_tokmd"))
        .args([
            "--no-progress",
            "--config",
            "none",
            "--no-ignore",
            "analyze",
            ".",
            "--preset",
            "supply",
            "--format",
            "json",
        ])
        .env("TOKMD_CONFIG", root.join(".git/tokmd.toml"))
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .output()?;
    ensure!(output.status.success(), "Analysis failed: {output:?}");
    ensure!(output.stderr.is_empty(), "Unexpected stderr: {output:?}");
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[test]
fn non_utf8_tracked_asset_is_explicitly_partial_and_rename_recovers() -> Result<()> {
    let root = tempfile::tempdir()?;
    let init = fixture_command(root.path(), "git")
        .args(["init", "-q"])
        .output()?;
    ensure!(init.status.success(), "Git initialization failed: {init:?}");
    // Keep configuration outside the tracked inventory.
    fs::write(root.path().join(".git/tokmd.toml"), "")?;
    fs::write(root.path().join("main.rs"), b"fn main() {}\n")?;
    fs::write(root.path().join("raw-\u{fffd}.png"), b"valid-image")?;
    let invalid = root
        .path()
        .join(OsString::from_vec(b"raw-\xff.png".to_vec()));
    fs::write(&invalid, b"other-image")?;
    stage(root.path())?;

    let failure = analyze(root.path())?;
    assert_eq!(
        failure.get("status").and_then(Value::as_str),
        Some("partial")
    );
    ensure!(
        failure.get("assets").is_none_or(Value::is_null),
        "Must not advertise incomplete asset counts"
    );
    let warnings = failure
        .get("warnings")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("missing warnings"))?;
    ensure!(
        warnings
            .iter()
            .any(|warning| warning.as_str().is_some_and(|s| {
                // Live analysis consumes the native walk, including untracked
                // files. walk_git_path_encoding exercises Git's byte framing.
                s.contains("walk failed: Unsupported source path: non-UTF-8 component")
                    && s.contains("(hex 7261772dff2e706e67)")
                    && s.contains("Rename the component to valid UTF-8 and retry")
                    && !s.contains('\u{fffd}')
            })),
        "Missing encoding failure and recovery: {warnings:?}"
    );

    fs::rename(&invalid, root.path().join("repaired.png"))?;
    stage(root.path())?;
    let repaired = analyze(root.path())?;
    assert_eq!(
        repaired.get("status").and_then(Value::as_str),
        Some("complete")
    );
    assert_eq!(repaired.get("warnings"), Some(&serde_json::json!([])));
    assert_eq!(
        repaired
            .pointer("/assets/total_files")
            .and_then(Value::as_u64),
        Some(2)
    );
    let paths: Vec<_> = repaired
        .pointer("/assets/top_files")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("missing asset files"))?
        .iter()
        .map(|row| {
            row.get("path")
                .and_then(Value::as_str)
                .context("asset path missing")
        })
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        paths.contains(&"raw-\u{fffd}.png") && paths.contains(&"repaired.png"),
        "Wrong file identities: {paths:?}"
    );
    Ok(())
}
