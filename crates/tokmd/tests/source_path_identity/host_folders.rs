//! Folders above the scan root say nothing about the scanned files.

use super::{success, worktree::isolated};
use anyhow::{Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn tokmd(cwd: &Path, args: &[&str], input: &Path) -> Result<String> {
    success(
        isolated(env!("CARGO_BIN_EXE_tokmd"), cwd)
            .args(["--config", "none"])
            .args(args)
            .arg(input)
            .output()?,
    )
}

/// The working directory and input for each way to select `project`.
fn selections(temp: &Path, project: &Path) -> Result<Vec<(PathBuf, PathBuf)>> {
    let other = temp.join("other");
    fs::create_dir_all(&other)?;
    let parent = Path::new("..").join(project.strip_prefix(temp)?);
    Ok(vec![
        (project.to_owned(), PathBuf::from(".")),
        (project.to_owned(), project.to_owned()),
        (other.clone(), project.to_owned()),
        (other, parent),
    ])
}

/// Test files and production files.
fn density(receipt: &str) -> Result<[Option<u64>; 2]> {
    let receipt: Value = serde_json::from_str(receipt)?;
    let density = receipt
        .pointer("/derived/test_density")
        .context("missing test density")?;
    Ok(["test_files", "prod_files"].map(|key| density.get(key).and_then(Value::as_u64)))
}

/// File classifications by name, as one comma-separated string.
fn classes(receipt: &str, list: &str) -> Result<BTreeMap<String, String>> {
    let receipt: Value = serde_json::from_str(receipt)?;
    super::array(&receipt, list)?
        .iter()
        .map(|row| {
            let path = super::field(row, "path")?;
            let names: Vec<_> = row
                .get("classifications")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            let name = path.rsplit('/').next().context("file name")?;
            Ok((name.to_owned(), names.join(",")))
        })
        .collect()
}

fn expected(rows: &[(&str, &str)]) -> BTreeMap<String, String> {
    rows.iter()
        .map(|(name, class)| ((*name).to_owned(), (*class).to_owned()))
        .collect()
}

const ANALYZE: [&str; 5] = ["analyze", "--preset", "receipt", "--format", "json"];
const CONTEXT: [&str; 3] = ["context", "--mode", "json"];

#[test]
fn test_density_ignores_folders_above_the_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let project = temp.path().join("tests/app");
    fs::create_dir_all(project.join("tests"))?;
    fs::write(project.join("main.rs"), "fn main() {}\n")?;
    fs::write(project.join("tests/unit.rs"), "fn unit() {}\n")?;
    let want = [Some(1), Some(1)];
    for (cwd, input) in selections(temp.path(), &project)? {
        assert_eq!(density(&tokmd(&cwd, &ANALYZE, &input)?)?, want, "{input:?}");

        let saved = temp.path().join("saved.json");
        fs::write(
            &saved,
            tokmd(&cwd, &["export", "--format", "json"], &input)?,
        )?;
        let receipt = tokmd(&cwd, &ANALYZE, &saved)?;
        assert_eq!(density(&receipt)?, want, "saved {input:?}");

        for redact in ["none", "paths", "all"] {
            let out = tempfile::tempdir()?;
            let dir = out.path().to_str().context("UTF-8 temp directory")?;
            let args = [
                "run",
                "--analysis",
                "receipt",
                "--redact",
                redact,
                "--output-dir",
                dir,
            ];
            tokmd(&cwd, &args, &input)?;
            let receipt = fs::read_to_string(out.path().join("analysis.json"))?;
            assert_eq!(density(&receipt)?, want, "{redact} {input:?}");
        }
    }
    Ok(())
}

#[test]
fn context_classes_ignore_folders_above_the_input() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let want = expected(&[
        ("main.rs", ""),
        ("lib.rs", "vendored"),
        ("sample.rs", "fixture"),
    ]);
    for host in ["vendor", "fixtures"] {
        let project = temp.path().join(host).join("app");
        fs::create_dir_all(project.join("vendor"))?;
        fs::create_dir_all(project.join("fixtures"))?;
        fs::write(project.join("main.rs"), "fn main() {}\n")?;
        fs::write(project.join("vendor/lib.rs"), "fn a() {}\n")?;
        fs::write(project.join("fixtures/sample.rs"), "fn b() {}\n")?;
        for (cwd, input) in selections(temp.path(), &project)? {
            let receipt = tokmd(&cwd, &CONTEXT, &input)?;
            assert_eq!(classes(&receipt, "files")?, want, "{host} {input:?}");

            let out = tempfile::tempdir()?;
            let dir = out.path().join("handoff");
            let dir_arg = dir.to_str().context("UTF-8 temp directory")?;
            tokmd(&cwd, &["handoff", "--out-dir", dir_arg], &input)?;
            let manifest = fs::read_to_string(dir.join("manifest.json"))?;
            assert_eq!(
                classes(&manifest, "included_files")?,
                want,
                "handoff {host} {input:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn folders_inside_a_checkout_still_classify_a_selected_path() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("repo");
    let app = repo.join("app");
    fs::create_dir_all(&app)?;
    super::worktree::git(&repo, &["init", "--quiet"])?;
    for folder in ["tests", "vendor"] {
        fs::create_dir(repo.join(folder))?;
        fs::write(repo.join(folder).join("lib.rs"), "fn a() {}\n")?;
    }
    for (cwd, prefix) in [
        (&repo, Path::new("")),
        (&repo, &repo),
        (&app, Path::new("..")),
    ] {
        let tests = prefix.join("tests");
        let receipt = tokmd(cwd, &ANALYZE, &tests)?;
        assert_eq!(density(&receipt)?, [Some(1), Some(0)], "{tests:?}");
        let vendor = prefix.join("vendor");
        let receipt = tokmd(cwd, &CONTEXT, &vendor)?;
        assert_eq!(
            classes(&receipt, "files")?,
            expected(&[("lib.rs", "vendored")]),
            "{vendor:?}"
        );
    }
    Ok(())
}

// Mixed roots can share a label prefix without sharing a file. Give the
// absolute project its own checkout so the host directory cannot classify it.
#[cfg(unix)]
fn mixed_sources(base: &Path, host: &str, content: &str) -> Result<(PathBuf, PathBuf, PathBuf)> {
    let cwd = base.join("caller");
    let absolute = base.canonicalize()?.join(host).join("app");
    let relative = absolute.strip_prefix("/")?.to_owned();
    fs::create_dir_all(&absolute)?;
    super::worktree::git(&absolute, &["init", "--quiet"])?;
    fs::create_dir_all(cwd.join(&relative))?;
    fs::write(absolute.join("outside.rs"), "fn outside() {}\n")?;
    fs::write(cwd.join(&relative).join("inside.rs"), content)?;
    Ok((cwd, absolute, relative))
}

#[cfg(unix)]
#[test]
fn mixed_roots_preserve_test_density_before_redaction() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let (cwd, first, second) = mixed_sources(tmp.path(), "tests", "fn inner() {}\n")?;
    let want = [Some(1), Some(1)];
    for paths in [[&first, &second], [&second, &first]] {
        let run = |args: &[&str]| {
            success(
                isolated(env!("CARGO_BIN_EXE_tokmd"), &cwd)
                    .args(["--config", "none"])
                    .args(args)
                    .args(paths)
                    .output()?,
            )
        };
        assert_eq!(density(&run(&ANALYZE)?)?, want);
        for mode in ["none", "paths", "all"] {
            let out = tempfile::tempdir()?;
            run(&[
                "run",
                "--analysis",
                "receipt",
                "--redact",
                mode,
                "--output-dir",
                out.path().to_str().context("UTF-8 output")?,
            ])?;
            let receipt = fs::read_to_string(out.path().join("analysis.json"))?;
            assert_eq!(density(&receipt)?, want, "{mode}");
            if mode != "none" {
                assert!(!receipt.contains("inside.rs") && !receipt.contains("outside.rs"));
            }
        }
        let file = cwd.join("saved.json");
        fs::write(&file, run(&["export", "--format", "json"])?)?;
        let saved = tokmd(&cwd, &ANALYZE, &file)?;
        assert_eq!(density(&saved)?, [Some(2), Some(0)]);
        let replay: Value = serde_json::from_str(&saved)?;
        assert_eq!(super::field(&replay, "status")?, "partial");
        assert!(
            super::array(&replay, "warnings")?
                .iter()
                .filter_map(Value::as_str)
                .any(|warning| warning.contains("Test density uses the saved labels"))
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn mixed_roots_keep_large_vendored_files_out_of_context_and_handoff() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let content = (0..80)
        .map(|i| format!("fn part_{i}() {{}}\n"))
        .collect::<String>();
    let (cwd, first, second) = mixed_sources(tmp.path(), "vendor", &content)?;
    for paths in [[&first, &second], [&second, &first]] {
        let run = |args: &[&str]| {
            success(
                isolated(env!("CARGO_BIN_EXE_tokmd"), &cwd)
                    .args(["--config", "none"])
                    .args(args)
                    .args(["--max-file-tokens", "128"])
                    .args(paths)
                    .output()?,
            )
        };
        let context = run(&CONTEXT)?;
        let out = tempfile::tempdir()?;
        let bundle = out.path().join("handoff");
        run(&[
            "handoff",
            "--out-dir",
            bundle.to_str().context("UTF-8 output")?,
        ])?;
        let handoff = fs::read_to_string(bundle.join("manifest.json"))?;
        for (report, field) in [(&context, "files"), (&handoff, "included_files")] {
            assert_eq!(classes(report, field)?, expected(&[("outside.rs", "")]));
            assert_eq!(
                classes(report, "excluded_by_policy")?,
                expected(&[("inside.rs", "vendored")])
            );
            let parsed: Value = serde_json::from_str(report)?;
            let excluded = super::array(&parsed, "excluded_by_policy")?
                .first()
                .context("excluded file")?;
            assert_eq!(super::field(excluded, "policy")?, "skip");
        }
    }
    Ok(())
}
