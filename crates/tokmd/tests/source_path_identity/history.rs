//! Real source coordinates and Git's worktree-relative history.

use super::{git, isolated, success};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;
#[cfg(not(target_vendor = "apple"))]
use std::ffi::OsStr;
use std::fs;
#[cfg(not(target_vendor = "apple"))]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

fn analyze(cwd: &Path, inputs: &[&Path]) -> Result<Value> {
    let output = isolated(env!("CARGO_BIN_EXE_tokmd"), cwd)
        .args([
            "--config", "none", "analyze", "--preset", "risk", "--git", "--format", "json",
        ])
        .args(inputs)
        .output()?;
    Ok(serde_json::from_str(&success(output)?)?)
}

fn expect_history(cwd: &Path, inputs: &[&Path], expected: &[(&str, u64)]) -> Result<()> {
    expect_rows(&analyze(cwd, inputs)?, expected)
}

fn expect_rows(receipt: &Value, expected: &[(&str, u64)]) -> Result<()> {
    let rows = receipt
        .pointer("/git/hotspots")
        .and_then(Value::as_array)
        .with_context(|| format!("missing history in {receipt}"))?;
    let mut actual = BTreeMap::new();
    for row in rows {
        let file = row
            .get("path")
            .and_then(Value::as_str)
            .context("hotspot path")?;
        let commits = row
            .get("commits")
            .and_then(Value::as_u64)
            .context("hotspot commits")?;
        assert_eq!(actual.insert(file, commits), None, "duplicate {file}");
    }
    assert_eq!(actual, expected.iter().copied().collect(), "{receipt}");
    Ok(())
}

fn commit(root: &Path, message: &str) -> Result<()> {
    git(root, &["add", "-A"])?;
    git(root, &["commit", "--quiet", "-m", message])
}

#[test]
fn live_labels_and_saved_rows_use_their_own_coordinates() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("repo");
    let sub = repo.join("sub");
    fs::create_dir_all(&sub)?;
    git(&repo, &["init", "--quiet"])?;
    for (dir, label) in [(&repo, "first"), (&repo, "second"), (&sub, "nested")] {
        fs::write(dir.join("雪.rs"), format!("fn {label}() {{}}\n"))?;
        commit(&repo, label)?;
    }
    let name = Path::new("雪.rs");
    let absolute = sub.join(name);
    let display = absolute
        .to_str()
        .context("UTF-8 temp directory")?
        .trim_start_matches('/');
    expect_history(&repo, &[Path::new("sub")], &[("sub/雪.rs", 1)])?;
    expect_history(&sub, &[Path::new(".")], &[("雪.rs", 1)])?;
    expect_history(&sub, &[name], &[("雪.rs", 1)])?;
    expect_history(temp.path(), &[&sub], &[(display, 1)])?;
    expect_history(&repo, &[name, &sub], &[("雪.rs", 2), (display, 1)])?;

    check_core_and_run(&sub, temp.path(), display)?;

    // A standalone export has no worktree binding. A namesake at its
    // destination or the caller's current directory is not origin evidence.
    let export = isolated(env!("CARGO_BIN_EXE_tokmd"), &repo)
        .args(["--config", "none", "export", "--format", "json", "雪.rs"])
        .output()?;
    fs::write(sub.join("selected.json"), success(export)?)?;
    expect_unavailable(
        &analyze(&sub, &[Path::new("selected.json")])?,
        "origin worktree",
    );
    let file = sub.join("selected.json");
    expect_unavailable(&analyze(temp.path(), &[&file])?, "origin worktree");
    let other = temp.path().join("other");
    fs::create_dir(&other)?;
    git(&other, &["init", "--quiet"])?;
    fs::write(other.join(name), "fn unrelated() {}\n")?;
    commit(&other, "wrong checkout")?;
    expect_unavailable(&analyze(&other, &[&file])?, "origin worktree");

    let export = isolated(env!("CARGO_BIN_EXE_tokmd"), &repo)
        .args(["--config", "none", "export", "--format", "jsonl", "雪.rs"])
        .output()?;
    let lines = sub.join("selected.jsonl");
    fs::write(&lines, success(export)?)?;
    for saved in [&file, &lines] {
        let copy = other.join(saved.file_name().context("export file")?);
        fs::copy(saved, &copy)?;
        let receipt = analyze(&repo, &[&copy])?;
        expect_unavailable(&receipt, "origin worktree");
        assert!(receipt.get("derived").is_some_and(Value::is_object));
    }
    expect_unavailable(&analyze(&other, &[&lines])?, "origin worktree");
    Ok(())
}

#[test]
fn deleted_literal_backslash_does_not_inflate_a_directory_namesake() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    git(root, &["init", "--quiet"])?;
    let past = root.join(r"sub\name.rs");
    fs::write(&past, "fn old() {}\n")?;
    commit(root, "historical name")?;
    fs::remove_file(past)?;
    commit(root, "remove literal")?;
    fs::create_dir(root.join("sub"))?;
    fs::write(root.join("sub/name.rs"), "fn nested() {}\n")?;
    commit(root, "directory")?;
    expect_history(root, &[Path::new(".")], &[("sub/name.rs", 1)])
}

#[cfg(not(target_vendor = "apple"))]
#[test]
fn invalid_utf8_in_history_does_not_become_a_replacement_character() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    git(root, &["init", "--quiet"])?;
    let past = root.join(OsStr::from_bytes(b"\xff.rs"));
    fs::write(&past, "fn old() {}\n")?;
    commit(root, "non-UTF8 name")?;
    fs::remove_file(past)?;
    fs::write(root.join("\u{fffd}.rs"), "fn new() {}\n")?;
    commit(root, "replacement character")?;
    expect_history(root, &[Path::new(".")], &[("\u{fffd}.rs", 1)])
}

#[test]
fn a_nested_checkout_does_not_inherit_the_outer_worktree_history() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let child = root.join("sub");
    fs::create_dir(&child)?;
    git(root, &["init", "--quiet"])?;
    fs::write(child.join("name.rs"), "fn first() {}\n")?;
    commit(root, "outer")?;
    git(&child, &["init", "--quiet"])?;
    fs::write(child.join("name.rs"), "fn nested() {}\n")?;
    let receipt = analyze(root, &[Path::new(".")])?;
    expect_unavailable(&receipt, "worktree");

    // Other files keep their own history, and the gap is disclosed.
    fs::write(root.join("main.rs"), "fn main() {}\n")?;
    git(root, &["add", "main.rs"])?;
    git(root, &["commit", "--quiet", "-m", "outer file"])?;
    let receipt = analyze(root, &[Path::new(".")])?;
    expect_rows(&receipt, &[("main.rs", 1)])?;
    assert!(receipt.get("corporate_fingerprint").is_some());
    let warnings = receipt
        .get("warnings")
        .and_then(Value::as_array)
        .context("warnings")?
        .iter()
        .filter_map(Value::as_str)
        .filter(|warning| warning.contains("nested Git checkouts"))
        .collect::<Vec<_>>();
    let [warning] = warnings.as_slice() else {
        anyhow::bail!("expected one coverage warning in {receipt}")
    };
    assert!(warning.contains("omit 1 scanned file"), "{warning}");
    assert_eq!(
        receipt.get("status").and_then(Value::as_str),
        Some("partial")
    );

    // Naming both checkouts is a request that no single history can answer.
    expect_unavailable(
        &analyze(root, &[Path::new("main.rs"), Path::new("sub")])?,
        "worktree",
    );
    Ok(())
}

fn expect_unavailable(receipt: &Value, reason: &str) {
    assert!(receipt.get("git").is_none_or(Value::is_null));
    assert!(
        receipt
            .get("warnings")
            .and_then(Value::as_array)
            .is_some_and(|items| items
                .iter()
                .any(|item| item.as_str().is_some_and(|s| s.contains(reason)))),
        "{receipt}"
    );
}

fn check_core_and_run(src: &Path, out: &Path, absolute: &str) -> Result<()> {
    use tokmd_core::settings::{AnalyzeSettings, ScanSettings};

    let mut inputs = ScanSettings::for_paths(vec![src.to_str().context("UTF-8 root")?.to_owned()]);
    // This direct library call cannot inherit the CLI fixture’s environment.
    inputs.options.config = tokmd_types::ConfigMode::None;
    inputs.options.no_ignore = true;
    let request = AnalyzeSettings {
        preset: "risk".into(),
        git: Some(true),
        ..Default::default()
    };
    let core = tokmd_core::analyze_workflow(&inputs, &request)?;
    expect_rows(&serde_json::to_value(&core)?, &[(absolute, 1)])?;

    let run = out.join("measurement");
    success(
        isolated(env!("CARGO_BIN_EXE_tokmd"), src)
            .args([
                "--config",
                "none",
                "run",
                "--analysis",
                "risk",
                "--output-dir",
            ])
            .arg(&run)
            .arg(".")
            .output()?,
    )?;
    let receipt = serde_json::from_slice(&fs::read(run.join("analysis.json"))?)?;
    expect_rows(&receipt, &[("雪.rs", 1)])
}

#[test]
fn ignored_namesake_is_not_a_competing_scan_report() -> Result<()> {
    let repo = tempfile::tempdir()?;
    let root = repo.path();
    let caller = root.join("caller");
    let selected = root.join("wanted.rs");
    let relative = selected.strip_prefix("/")?;
    let ignored = caller.join(relative);
    fs::create_dir_all(ignored.parent().context("namesake parent")?)?;
    git(root, &["init", "--quiet"])?;
    fs::write(&selected, "fn actual() {}\n")?;
    fs::write(ignored, "fn decoy() {}\n")?;
    fs::write(caller.join(".ignore"), "wanted.rs\n")?;
    fs::write(caller.join("local.rs"), "fn local() {}\n")?;
    commit(root, "scan")?;
    fs::write(&selected, "fn newer() {}\n")?;
    commit(root, "edit actual file")?;
    expect_history(
        &caller,
        &[Path::new("."), &selected],
        &[
            ("local.rs", 1),
            (relative.to_str().context("UTF-8 label")?, 2),
        ],
    )
}
