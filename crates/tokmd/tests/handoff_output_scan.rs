//! The handoff inventory should be stable when the destination already exists.
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use assert_cmd::Command;
use serde_json::Value;

fn run(root: &Path, dest: &Path, inputs: &[&str], extra: &[&str]) -> Result<Value> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .timeout(Duration::from_secs(5))
        .args(["--no-progress", "--config", "none", "handoff"])
        .args(inputs)
        .args(["--no-git", "--force", "--output-dir"])
        .arg(dest)
        .args(extra)
        .assert()
        .success();
    Ok(serde_json::from_slice(&fs::read(
        root.join(dest).join("manifest.json"),
    )?)?)
}

fn names(manifest: &Value) -> Result<Vec<&str>> {
    let mut names = manifest
        .get("included_files")
        .and_then(Value::as_array)
        .context("included files")?
        .iter()
        .map(|entry| {
            entry
                .get("path")
                .and_then(Value::as_str)
                .context("file path")
        })
        .collect::<Result<Vec<_>>>()?;
    names.sort_unstable();
    Ok(names)
}

fn repeat(
    root: &Path,
    dest: &Path,
    inputs: &[&str],
    extra: &[&str],
    expected: &[&str],
) -> Result<Value> {
    let output = root.join(dest);
    let first = run(root, dest, inputs, extra)?;
    assert_eq!(names(&first)?, expected, "first generation at {dest:?}");
    let code = fs::read(output.join("code.txt"))?;
    let map = fs::read(output.join("map.jsonl"))?;
    let next = run(root, dest, inputs, extra)?;
    assert_eq!(names(&next)?, expected, "repeat at {dest:?}");
    assert_eq!(
        next.get("total_files").and_then(Value::as_u64),
        Some(expected.len() as u64)
    );
    assert_eq!(next.get("used_tokens"), first.get("used_tokens"));
    assert_eq!(fs::read(output.join("code.txt"))?, code);
    assert_eq!(fs::read(output.join("map.jsonl"))?, map);
    Ok(next)
}

#[test]
fn a_dedicated_destination_is_exact_and_preserves_user_exclusions() -> Result<()> {
    for relative in [false, true] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::create_dir_all(root.join("src/out"))?;
        fs::write(root.join("src/out/keep.rs"), "fn important() {}\n")?;
        fs::write(root.join("skip.rs"), "fn ignored() {}\n")?;
        fs::create_dir(root.join("out"))?;
        fs::write(root.join("out/old.rs"), "fn stale() {}\n")?;
        let absolute = root.join("out");
        let dest = if relative {
            Path::new("out")
        } else {
            &absolute
        };
        let manifest = repeat(
            root,
            dest,
            &["."],
            &["--exclude", "skip.rs"],
            &["src/out/keep.rs"],
        )?;
        assert_eq!(
            manifest
                .pointer("/excluded_paths/0/path")
                .and_then(Value::as_str),
            Some("out")
        );
        assert_eq!(
            manifest.get("excluded_patterns"),
            Some(&serde_json::json!(["skip.rs", "out"]))
        );
        assert_eq!(fs::read(root.join("out/old.rs"))?, b"fn stale() {}\n");
    }
    Ok(())
}

#[test]
fn literal_glob_characters_do_not_hide_neighboring_sources() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("out0"))?;
    fs::write(root.join("out0/keep.rs"), "fn important() {}\n")?;
    let manifest = repeat(root, Path::new("out[0]"), &["."], &[], &["out0/keep.rs"])?;
    assert_eq!(
        manifest
            .pointer("/excluded_paths/0/path")
            .and_then(Value::as_str),
        Some("out[0]")
    );
    ensure!(
        manifest
            .pointer("/excluded_patterns/0")
            .and_then(Value::as_str)
            .is_some_and(|s| s != "out[0]")
    );
    Ok(())
}

#[test]
fn a_shared_root_preserves_source_and_omits_generated_members() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("main.rs"), "fn demo() {}\n")?;
    fs::write(root.join("bundle.txt"), "unrelated context file\n")?;
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/code.txt"), "keep namesake\n")?;
    let manifest = repeat(
        root,
        Path::new("."),
        &["."],
        &[
            "--proof-plan",
            "missing.json",
            "--review-packet-check",
            "missing-check.json",
            "--evidence-packet",
            "external/manifest.json",
        ],
        &["bundle.txt", "main.rs", "src/code.txt"],
    )?;
    let exclusions = manifest
        .get("excluded_paths")
        .and_then(Value::as_array)
        .context("excluded paths")?;
    let items = manifest
        .get("artifacts")
        .and_then(Value::as_array)
        .context("artifacts")?;
    for artifact in items {
        let name = artifact
            .get("path")
            .and_then(Value::as_str)
            .context("artifact path")?;
        ensure!(
            exclusions
                .iter()
                .any(|entry| entry.get("path").and_then(Value::as_str) == Some(name)),
            "missing exclusion for {name}"
        );
    }
    Ok(())
}

#[test]
fn containing_a_later_root_keeps_both_inputs() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir_all(root.join("out/src"))?;
    fs::write(root.join("out/src/keep.rs"), "fn keep() {}\n")?;
    fs::write(root.join("main.rs"), "fn main() {}\n")?;
    repeat(
        root,
        Path::new("out"),
        &["main.rs", "out/src"],
        &[],
        &["main.rs", "out/src/keep.rs"],
    )?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn destination_aliases_and_literal_backslashes_follow_the_filesystem() -> Result<()> {
    for dest in ["alias", r"src\out"] {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        fs::create_dir_all(root.join("src/out"))?;
        fs::write(root.join("src/out/keep.rs"), "fn keep() {}\n")?;
        fs::create_dir(root.join("actual"))?;
        std::os::unix::fs::symlink("actual", root.join("alias"))?;
        let manifest = repeat(root, Path::new(dest), &["."], &[], &["src/out/keep.rs"])?;
        let expected = if dest == "alias" { "actual" } else { dest };
        assert_eq!(
            manifest
                .pointer("/excluded_paths/0/path")
                .and_then(Value::as_str),
            Some(expected)
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn unused_link_aliases_do_not_exclude_explicit_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("main.rs"), "fn demo() {}\n")?;
    std::os::unix::fs::symlink("main.rs", root.join("proof-links.json"))?;
    repeat(root, Path::new("."), &["main.rs"], &[], &["main.rs"])?;
    assert!(root.join("proof-links.json").is_symlink());
    std::os::unix::fs::symlink("absent", root.join("review-links.json"))?;
    repeat(root, Path::new("."), &["main.rs"], &[], &["main.rs"])?;
    assert!(root.join("review-links.json").is_symlink());
    Ok(())
}

#[test]
fn a_directory_at_an_unused_link_path_keeps_its_files() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("evidence-packet-links.json"))?;
    fs::write(
        root.join("evidence-packet-links.json/keep.rs"),
        "fn keep() {}\n",
    )?;
    repeat(
        root,
        Path::new("."),
        &["."],
        &[],
        &["evidence-packet-links.json/keep.rs"],
    )?;
    Ok(())
}

#[test]
fn an_explicit_unused_link_file_remains_a_source() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("proof-links.json"), b"{\"mine\":true}")?;
    repeat(
        root,
        Path::new("."),
        &["proof-links.json"],
        &["--no-smart-exclude"],
        &["proof-links.json"],
    )?;
    assert_eq!(fs::read(root.join("proof-links.json"))?, b"{\"mine\":true}");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_normalized_source_cannot_copy_the_previous_generation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("out"))?;
    fs::write(root.join("out/code.txt"), "previous generation\n")?;
    fs::write(root.join("out/manifest.json"), "previous manifest\n")?;
    fs::write(root.join(r"out\code.txt"), "current source\n")?;
    let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .timeout(Duration::from_secs(5))
        .args([
            "--no-progress",
            "--config",
            "none",
            "handoff",
            ".",
            "--no-git",
            "--no-smart-exclude",
            "--force",
            "--output-dir",
            "out",
        ])
        .output()?;
    // A future model with native path identities may read the correct source.
    if result.status.success() {
        let code = fs::read_to_string(root.join("out/code.txt"))?;
        ensure!(
            code.contains("current source") && !code.contains("previous generation"),
            "{code}"
        );
    } else {
        ensure!(
            String::from_utf8_lossy(&result.stderr).contains("aliases input"),
            "{result:?}"
        );
        assert_eq!(
            fs::read(root.join("out/code.txt"))?,
            b"previous generation\n"
        );
        assert_eq!(
            fs::read(root.join("out/manifest.json"))?,
            b"previous manifest\n"
        );
    }
    assert_eq!(fs::read(root.join(r"out\code.txt"))?, b"current source\n");
    Ok(())
}

#[cfg(unix)]
fn check_rendered_source(dir: &str, literal: &str, relative: &str) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let output = root.join(dir);
    if relative == "proof-links.json" {
        fs::create_dir_all(&output)?;
        fs::write(output.join(relative), "{\"previous\":true}")?;
    }
    fs::write(root.join(literal), "{\"current\":true}")?;
    let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .timeout(Duration::from_secs(5))
        .args([
            "--no-progress",
            "--config",
            "none",
            "handoff",
            ".",
            "--no-git",
            "--hidden",
            "--no-smart-exclude",
            "--force",
            "--output-dir",
            dir,
        ])
        .output()?;
    if result.status.success() {
        let code = fs::read_to_string(output.join("code.txt"))?;
        ensure!(
            code.contains("{\"current\":true}") && !code.contains("previous"),
            "{literal}: {code}"
        );
    } else {
        ensure!(
            String::from_utf8_lossy(&result.stderr).contains("aliases input"),
            "{literal}: {result:?}"
        );
        ensure!(!output.join("manifest.json").exists());
    }
    ensure!(!output.join(".tokmd-bundle-stage").exists());
    if relative == "proof-links.json" {
        assert_eq!(fs::read(output.join(relative))?, b"{\"previous\":true}");
    }

    Ok(())
}
#[cfg(unix)]
#[test]
fn normalized_name_cannot_select_a_staged_payload() -> Result<()> {
    check_rendered_source(
        "out",
        r"out\.tokmd-bundle-stage\intelligence.json",
        ".tokmd-bundle-stage/intelligence.json",
    )
}

#[cfg(unix)]
#[test]
fn normalized_name_cannot_select_a_previous_optional_link() -> Result<()> {
    check_rendered_source("out", r"out\proof-links.json", "proof-links.json")
}

#[cfg(unix)]
#[test]
fn staging_is_private_even_with_a_shared_output_root() -> Result<()> {
    check_rendered_source(
        ".",
        r".tokmd-bundle-stage\intelligence.json",
        ".tokmd-bundle-stage/intelligence.json",
    )
}
