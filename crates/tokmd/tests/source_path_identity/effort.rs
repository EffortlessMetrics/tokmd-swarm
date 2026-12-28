//! Estimates from external scans and saved run directories.

use super::{
    success,
    worktree::{git, isolated},
};
use anyhow::{Context, Result};
use serde_json::Value;
#[cfg(all(feature = "walk", feature = "content"))]
use std::collections::BTreeMap;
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

fn size_basis(receipt: &Value) -> Result<[Option<u64>; 3]> {
    let basis = receipt
        .pointer("/effort/size_basis")
        .context("missing effort size basis")?;
    Ok(["generated_lines", "vendored_lines", "authored_lines"]
        .map(|key| basis.get(key).and_then(Value::as_u64)))
}

#[test]
fn folders_above_the_input_do_not_classify_its_files() -> Result<()> {
    let temp = tempfile::tempdir()?;
    // Some hosts leave an empty placeholder above the selected inputs.
    fs::create_dir(temp.path().join(".git"))?;
    let build = temp.path().join("build");
    let project = build.join("project");
    let other = temp.path().join("other");
    fs::create_dir_all(project.join("vendor"))?;
    fs::create_dir(&other)?;
    fs::write(project.join("main.rs"), "fn main() {}\n")?;
    fs::write(project.join("vendor/lib.rs"), "fn a() {}\nfn b() {}\n")?;
    let want = [Some(0), Some(2), Some(1)];
    let parent = Path::new("../build/project");
    for (cwd, input) in [
        (&project, Path::new(".")),
        (&project, project.as_path()),
        (&other, project.as_path()),
        (&other, parent),
    ] {
        let receipt = estimate(cwd, &[input], &["--no-git"])?;
        assert_eq!(size_basis(&receipt)?, want, "{input:?}");
        // The saved rows have the same labels, and the receipt names the input.
        for format in ["json", "jsonl"] {
            let saved = temp.path().join(format!("saved.{format}"));
            let export = tokmd(cwd)
                .args(["export", "--format", format])
                .arg(input)
                .output()?;
            fs::write(&saved, success(export)?)?;
            let receipt = estimate(cwd, &[&saved], &["--no-git"])?;
            assert_eq!(size_basis(&receipt)?, want, "{format} {input:?}");
        }
    }
    Ok(())
}

#[test]
fn parent_inputs_keep_their_folder_names_inside_a_checkout() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("build/repo");
    let app = repo.join("a");
    let deep = app.join("b/c");
    fs::create_dir_all(&deep)?;
    git(&repo, &["init", "--quiet"])?;
    for (folder, want) in [
        ("vendor", [Some(0), Some(1), Some(0)]),
        ("target", [Some(1), Some(0), Some(0)]),
        ("src", [Some(0), Some(0), Some(1)]),
    ] {
        fs::create_dir(app.join(folder))?;
        fs::write(app.join(folder).join("lib.rs"), "fn a() {}\n")?;
        for (cwd, input) in [
            (app.join("b"), Path::new("..").join(folder)),
            (deep.clone(), Path::new("../..").join(folder)),
            (deep.clone(), app.join(folder)),
        ] {
            let receipt = estimate(&cwd, &[&input], &["--no-git"])?;
            assert_eq!(size_basis(&receipt)?, want, "{input:?}");
        }
    }
    Ok(())
}

#[test]
fn saved_exports_drop_the_folders_above_each_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("build/project");
    let (app, lib) = (project.join("app"), project.join("lib"));
    fs::create_dir_all(&app)?;
    fs::create_dir_all(lib.join("vendor"))?;
    fs::write(app.join("main.rs"), "fn main() {}\n")?;
    fs::write(lib.join("vendor/lib.rs"), "fn a() {}\nfn b() {}\n")?;
    let saved = temp.path().join("saved.json");
    let export = tokmd(temp.path())
        .args(["export", "--format", "json"])
        .args([&app, &lib])
        .output()?;
    fs::write(&saved, success(export)?)?;
    let receipt = estimate(temp.path(), &[&saved], &["--no-git"])?;
    assert_eq!(size_basis(&receipt)?, [Some(0), Some(2), Some(1)]);
    Ok(())
}

#[test]
fn unbound_run_cannot_borrow_effort_refs_from_a_manifest_directory() -> Result<()> {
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
        assert!(
            receipt.pointer("/effort/delta").is_none_or(Value::is_null),
            "{entry}"
        );
        assert!(receipt.get("git").is_none_or(Value::is_null), "{entry}");
        let warnings = receipt
            .get("warnings")
            .and_then(Value::as_array)
            .context("warnings")?;
        for kind in ["git scan failed", "effort estimate failed"] {
            assert!(
                warnings
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|w| w.contains(kind) && w.contains("origin worktree")),
                "{entry}: {warnings:?}"
            );
        }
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

#[test]
fn moved_exports_cannot_validate_effort_refs_in_a_different_checkout() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("source");
    fs::create_dir(&source)?;
    fs::write(source.join("file.rs"), "fn original() {}\n")?;
    let contents = success(
        tokmd(&source)
            .args(["export", "file.rs", "--format", "jsonl"])
            .output()?,
    )?;
    for repo in [false, true] {
        let destination = dir
            .path()
            .join(if repo { "empty-repo" } else { "standalone" });
        fs::create_dir(&destination)?;
        if repo {
            git(&destination, &["init", "--quiet"])?;
        }
        let path = destination.join("copied.jsonl");
        fs::write(&path, &contents)?;
        for flag in ["--no-git", "--git"] {
            let receipt = estimate(
                &source,
                &[&path],
                &[
                    flag,
                    "--effort-base-ref",
                    "HEAD~1",
                    "--effort-head-ref",
                    "HEAD",
                ],
            )?;
            assert!(receipt.get("derived").is_some_and(Value::is_object));
            assert!(receipt.get("git").is_none_or(Value::is_null));
            assert!(receipt.pointer("/effort/delta").is_none_or(Value::is_null));
            let warnings = receipt
                .get("warnings")
                .and_then(Value::as_array)
                .context("warnings")?;
            assert!(
                warnings
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|w| w.contains("effort estimate failed") && w.contains("origin worktree")),
                "{flag}: {warnings:?}"
            );
        }
    }
    Ok(())
}

#[cfg(all(feature = "walk", feature = "content"))]
#[test]
fn standalone_exports_resolve_relative_rows_from_the_scan_caller() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let out = root.join("out");
    fs::create_dir_all(out.join("out"))?;
    fs::write(root.join("lib.rs"), "fn source() {}\nfn another() {}\n")?;
    fs::write(out.join("lib.rs"), "fn first() {}\n")?;
    fs::write(
        out.join("out/lib.rs"),
        "fn wrong() {}\nfn decoy() {}\nfn third() {}\n",
    )?;
    for format in ["json", "jsonl"] {
        let name = format!("out/data.{format}");
        let export = isolated(env!("CARGO_BIN_EXE_tokmd"), root)
            .args([
                "--config",
                "none",
                "export",
                "--format",
                format,
                "lib.rs",
                "out/lib.rs",
            ])
            .output()?;
        let absolute = root.join(&name);
        fs::write(&absolute, success(export)?)?;
        for input in [Path::new(&name), absolute.as_path()] {
            let output = isolated(env!("CARGO_BIN_EXE_tokmd"), root)
                .args([
                    "--config", "none", "analyze", "--no-git", "--preset", "health", "--format",
                    "json",
                ])
                .arg(input)
                .output()?;
            let receipt: Value = serde_json::from_str(&success(output)?)?;
            let files = receipt
                .pointer("/complexity/files")
                .and_then(Value::as_array)
                .context("complexity files")?;
            let mut counts = BTreeMap::new();
            for row in files {
                let path = row
                    .get("path")
                    .and_then(Value::as_str)
                    .context("file path")?;
                let count = row
                    .get("function_count")
                    .and_then(Value::as_u64)
                    .context("function count")?;
                assert_eq!(counts.insert(path, count), None);
            }
            assert_eq!(
                counts,
                BTreeMap::from([("lib.rs", 2), ("out/lib.rs", 1)]),
                "{input:?}"
            );
        }
    }
    Ok(())
}

#[cfg(all(unix, not(target_vendor = "apple")))]
#[test]
fn unselected_non_utf8_edits_count_in_the_diff_without_aliasing_a_utf8_row() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    git(root, &["init", "--quiet"])?;
    let selected = Path::new("bad-�.rs");
    fs::write(root.join(selected), "fn selected() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "selected"])?;

    let invalid = std::ffi::OsStr::from_bytes(b"bad-\xff.rs");
    fs::write(root.join(invalid), "fn unrelated() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "unrelated"])?;
    fs::write(root.join(selected), "fn changed() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "selected again"])?;

    for (head, files, joined) in [("HEAD~1", 1, 0), ("HEAD", 2, 1)] {
        for git_flag in ["--git", "--no-git"] {
            let report = estimate(
                root,
                &[selected],
                &[
                    git_flag,
                    "--effort-base-ref",
                    "HEAD~2",
                    "--effort-head-ref",
                    head,
                ],
            )?;
            let delta = report
                .pointer("/effort/delta")
                .context("missing effort delta")?;
            for (metric, want) in [
                ("files_changed", files),
                ("langs_changed", joined),
                ("modules_changed", joined),
            ] {
                assert_eq!(
                    delta.get(metric).and_then(Value::as_u64),
                    Some(want),
                    "{head} {git_flag} {metric}"
                );
            }
        }
    }
    Ok(())
}

#[path = "effort_overlap.rs"]
mod overlap;

#[path = "effort_replay.rs"]
mod replay;
