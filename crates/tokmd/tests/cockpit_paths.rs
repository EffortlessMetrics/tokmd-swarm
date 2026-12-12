//! Exercise checkout discovery and deterministic baseline comparison through the real CLI.
#![cfg(all(feature = "git", feature = "analysis"))]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

fn isolated(root: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_")
            || name.to_string_lossy().starts_with("TOKMD_")
        {
            command.env_remove(name);
        }
    }
    command
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".git/unused"))
        .env("TOKMD_CONFIG", root.join(".git/empty.toml"));
    command
}

fn checkout(root: &Path, file: &str) -> Result<()> {
    fs::create_dir(root)?;
    let git = |args: &[&str]| -> Result<()> {
        let output = isolated(root, "git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()?;
        ensure!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    };
    git(&["init", "-q", "-b", "main"])?;
    fs::write(root.join(".git/empty.toml"), "")?;
    for function in ["first", "second"] {
        fs::write(root.join(file), format!("fn {function}() {{}}\n"))?;
        git(&["add", "--", file])?;
        git(&["commit", "-q", "-m", function])?;
    }
    Ok(())
}

fn tokmd(root: &Path) -> assert_cmd::Command {
    let mut command = assert_cmd::Command::from_std(isolated(root, env!("CARGO_BIN_EXE_tokmd")));
    command
        .timeout(Duration::from_secs(15))
        .args(["--config", "none", "--no-progress"]);
    command
}

fn cockpit(root: &Path, baseline: Option<&Path>) -> Result<Value> {
    let mut command = tokmd(root);
    command.args([
        "cockpit", "--base", "HEAD~1", "--head", "HEAD", "--format", "json",
    ]);
    if let Some(file) = baseline {
        command.arg("--baseline").arg(file);
    }
    let output = command.output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[cfg(unix)]
#[test]
fn cockpit_selects_the_checkout_with_a_trailing_space() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let ordinary = dir.path().join("repo");
    let space = dir.path().join("repo ");
    checkout(&ordinary, "ordinary.rs")?;
    checkout(&space, "space.rs")?;
    for (root, expected) in [(&ordinary, "ordinary.rs"), (&space, "space.rs")] {
        let report = cockpit(root, None)?;
        assert_eq!(
            report
                .pointer("/review_plan/0/path")
                .and_then(Value::as_str),
            Some(expected)
        );
    }
    Ok(())
}

#[test]
fn relative_and_absolute_baselines_exclude_only_the_selected_receipt() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "unit.rs")?;
    let name = Path::new("baseline.json");
    tokmd(&root)
        .args(["baseline", ".", "--determinism", "--output"])
        .arg(name)
        .assert()
        .success();
    let mut selections = vec![root.join(name), name.to_owned(), Path::new(".").join(name)];
    fs::create_dir(root.join("nested"))?;
    selections.push(Path::new("nested/..").join(name));
    #[cfg(unix)]
    {
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias)?;
        selections.push(alias.join(name));
    }
    for selected in selections {
        let report = cockpit(&root, Some(&selected))?;
        let gate = report
            .pointer("/evidence/determinism")
            .context("missing determinism comparison")?;
        assert_eq!(gate["status"], "pass", "{selected:?}: {gate}");
        assert_eq!(gate["expected_hash"], gate["actual_hash"]);
    }
    // An external receipt must not exclude a same-named file in the repo.
    let outside = dir.path().join(name);
    fs::copy(root.join(name), &outside)?;
    let external = cockpit(&root, Some(&outside))?;
    assert_eq!(external["evidence"]["determinism"]["status"], "warn");
    fs::remove_file(root.join(name))?;
    let external = cockpit(&root, Some(&outside))?;
    assert_eq!(external["evidence"]["determinism"]["status"], "pass");
    fs::copy(outside, root.join(name))?;

    // A neighboring file is still part of the source hash.
    fs::write(root.join("another.rs"), "fn other() {}\n")?;
    let changed = cockpit(&root, Some(name))?;
    assert_eq!(
        changed
            .pointer("/evidence/determinism/status")
            .and_then(Value::as_str),
        Some("warn")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn excluding_a_literal_backslash_does_not_hide_a_nested_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "unit.rs")?;
    let name = Path::new(r"sub\receipt.json");
    tokmd(&root)
        .args(["baseline", ".", "--determinism", "--output"])
        .arg(name)
        .assert()
        .success();
    let initial = cockpit(&root, Some(name))?;
    assert_eq!(initial["evidence"]["determinism"]["status"], "pass");

    fs::create_dir(root.join("sub"))?;
    fs::write(root.join("sub/receipt.json"), "{}\n")?;
    let changed = cockpit(&root, Some(name))?;
    assert_eq!(changed["evidence"]["determinism"]["status"], "warn");
    Ok(())
}
