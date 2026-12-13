#![cfg(feature = "analysis")]

mod common;

use std::{fs, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use tokmd_analysis_types::AnalysisReceipt;

fn scan(root: &Path, flags: &[&str], inputs: &[&str], limits: &[&str]) -> Result<AnalysisReceipt> {
    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        // Keep the fixture's own ignore rules while isolating user and
        // parent-directory rules. Only this child process sees the settings.
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("XDG_CONFIG_HOME", root)
        .env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .args(["--no-progress", "--config", "none", "--no-ignore-parent"])
        .args(flags)
        .arg("analyze")
        .args(inputs)
        .args(["--preset", "health", "--no-git", "--format", "json"])
        .args(limits)
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn counts(report: AnalysisReceipt) -> Result<(usize, usize, usize)> {
    let derived = report.derived.context("inventory")?;
    let todo = derived.todo.context("tags")?;
    let complexity = report.complexity.context("complexity")?;
    Ok((derived.totals.files, todo.total, complexity.total_functions))
}

const FIRST: &str = "fn excluded() {} // FIXME FIXME\n";
const LAST: &str = "fn included() {} // TODO\n";

#[test]
fn explicit_exclusions_apply_before_file_limits_and_to_content() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), FIRST)?;
    fs::write(dir.path().join("b.rs"), LAST)?;
    for limits in [[].as_slice(), ["--max-files", "1"].as_slice()] {
        assert_eq!(
            counts(scan(dir.path(), &["--exclude", "a.rs"], &["."], limits)?)?,
            (1, 1, 1)
        );
    }
    assert_eq!(
        counts(scan(dir.path(), &[], &[".", "a.rs", "."], &[])?)?,
        (2, 3, 2)
    );
    Ok(())
}

#[test]
fn ignore_files_and_hidden_inputs_follow_scan_options() -> Result<()> {
    for ignore in [".tokeignore", ".ignore"] {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("a.rs"), FIRST)?;
        fs::write(dir.path().join("b.rs"), LAST)?;
        fs::write(dir.path().join(".hidden.rs"), FIRST)?;
        fs::write(dir.path().join(ignore), "a.rs\n")?;
        assert_eq!(
            counts(scan(dir.path(), &[], &["."], &["--max-files", "1"])?)?,
            (1, 1, 1)
        );
        assert_eq!(counts(scan(dir.path(), &[], &["."], &[])?)?, (1, 1, 1));
        assert_eq!(
            counts(scan(dir.path(), &["--no-ignore-dot"], &["."], &[])?)?,
            (2, 3, 2)
        );
        assert_eq!(
            counts(scan(dir.path(), &["--hidden"], &["."], &[])?)?,
            (2, 3, 2)
        );
    }
    Ok(())
}

#[test]
fn selected_untracked_files_are_measured_with_tracked_files() -> Result<()> {
    let dir = tempfile::tempdir()?;
    if !common::git_available() {
        return Ok(());
    }
    common::try_init_git_repo(dir.path())?;
    fs::write(dir.path().join("b.rs"), LAST)?;
    fs::write(dir.path().join(".gitignore"), "skip.rs\n")?;
    common::try_git_add_commit(dir.path(), "tracked sources")?;
    fs::write(dir.path().join("a.rs"), FIRST)?;
    fs::write(dir.path().join("skip.rs"), FIRST)?;
    assert_eq!(counts(scan(dir.path(), &[], &["."], &[])?)?, (2, 3, 2));
    assert_eq!(
        counts(scan(dir.path(), &[], &["."], &["--max-files", "1"])?)?,
        (2, 2, 1)
    );
    assert_eq!(
        counts(scan(dir.path(), &["--no-ignore-vcs"], &["."], &[])?)?,
        (3, 5, 3)
    );
    Ok(())
}

#[test]
fn hidden_scans_skip_git_metadata_but_respect_explicit_roots() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::create_dir(dir.path().join(".git"))?;
    fs::write(dir.path().join(".git/private.rs"), FIRST)?;
    fs::write(dir.path().join(".hidden.rs"), LAST)?;
    for flags in [
        ["--hidden"].as_slice(),
        ["--hidden", "--no-ignore"].as_slice(),
    ] {
        assert_eq!(counts(scan(dir.path(), flags, &["."], &[])?)?, (1, 1, 1));
        assert_eq!(counts(scan(dir.path(), flags, &[".git"], &[])?)?, (1, 2, 1));
        assert_eq!(
            counts(scan(dir.path(), flags, &[".", ".git/private.rs"], &[])?)?,
            (2, 3, 2)
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn near_and_exact_scans_do_not_reopen_absolute_labels_under_the_caller() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let caller = root.join("caller");
    fs::create_dir(&caller)?;
    let real = root.join("first.rs");
    let second = root.join("second.rs");
    let contents = LAST.repeat(40);
    fs::write(&real, &contents)?;
    fs::write(&second, &contents)?;
    let other = caller.join(real.strip_prefix("/")?);
    fs::create_dir_all(other.parent().context("relative namesake")?)?;
    fs::write(&other, FIRST.repeat(40))?;

    for path in [second.as_path(), Path::new("../second.rs")] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(&caller)
            .args(["--no-progress", "--config", "none", "analyze"])
            .arg(&real)
            .arg(path)
            .args([
                "--format",
                "json",
                "--preset",
                "receipt",
                "--no-git",
                "--near-dup",
                "--near-dup-scope",
                "lang",
            ])
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let receipt: AnalysisReceipt = serde_json::from_slice(&output.stdout)?;
        let report = receipt.dup.context("duplicates")?;
        assert_eq!(report.groups.len(), 1);
        let density = report.density.context("density")?;
        assert_eq!(density.wasted_bytes, contents.len() as u64);
        assert_eq!(density.duplicated_bytes, 2 * contents.len() as u64);
        let near = report.near.context("near matches")?;
        assert_eq!(near.files_analyzed, 2);
        assert_eq!(near.pairs.len(), 1);
    }
    Ok(())
}

#[test]
fn parent_relative_and_absolute_assets_keep_native_sizes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let caller = root.join("caller");
    fs::create_dir(&caller)?;
    let image = root.join("pic.png");
    fs::write(&image, b"content")?;
    for path in [image.as_path(), Path::new("../pic.png")] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(&caller)
            .args(["--no-progress", "--config", "none", "analyze"])
            .arg(path)
            .args(["--preset", "supply", "--no-git", "--format", "json"])
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let receipt: AnalysisReceipt = serde_json::from_slice(&output.stdout)?;
        let report = receipt.assets.context("expected asset inventory")?;
        assert_eq!((report.total_files, report.total_bytes), (1, 7), "{path:?}");
        let top = report.top_files.first().context("top asset")?;
        assert_eq!(top.bytes, 7);
        assert_eq!(top.path, tokmd_model::native_report_path(path, None)?);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn ambiguous_asset_labels_fail_before_building_partial_reports() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let caller = root.join("caller");
    let image = root.join("pic.png");
    let relative = image.strip_prefix("/")?;
    fs::create_dir_all(caller.join(relative).parent().context("relative image")?)?;
    fs::write(&image, b"one")?;
    fs::write(caller.join(relative), b"two")?;
    for preset in ["supply", "receipt"] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(&caller)
            .args(["--no-progress", "--config", "none", "analyze"])
            .arg(&image)
            .arg(relative)
            .args([
                "--preset",
                preset,
                "--no-git",
                "--near-dup",
                "--format",
                "json",
            ])
            .output()?;
        ensure!(
            !output.status.success() && output.stdout.is_empty(),
            "ambiguous {preset} output"
        );
        let stderr = String::from_utf8(output.stderr)?;
        ensure!(stderr.contains("ambiguous source path"), "{stderr}");
    }
    Ok(())
}

#[cfg(feature = "content")]
#[test]
fn cargo_license_references_use_selected_files_relative_to_the_manifest() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let caller = root.join("source/src");
    fs::create_dir_all(&caller)?;
    let manifest = root.join("source/Cargo.toml");
    let legal = root.join("legal.txt");
    fs::write(&manifest, "[package]\nlicense-file = '../legal.txt'\n")?;
    fs::write(
        &legal,
        "Permission is hereby granted, free of charge, to any person obtaining a copy",
    )?;
    fs::write(caller.join("legal.txt"), "Apache License Version 2.0")?;
    for toml in [manifest.as_path(), Path::new("../Cargo.toml")] {
        for target in [legal.as_path(), Path::new("../../legal.txt")] {
            let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
                .current_dir(&caller)
                .args(["--no-progress", "--config", "none", "analyze"])
                .arg(toml)
                .arg(target)
                .arg("legal.txt")
                .args(["--preset", "security", "--no-git", "--format", "json"])
                .output()?;
            ensure!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let receipt: AnalysisReceipt = serde_json::from_slice(&output.stdout)?;
            let report = receipt.license.context("expected license report")?;
            assert_eq!(report.effective.as_deref(), Some("MIT"));
            assert_eq!(report.findings.len(), 1);
            assert_eq!(
                report.findings.first().context("finding")?.source_path,
                tokmd_model::native_report_path(target, None)?
            );
        }
    }
    Ok(())
}

#[cfg(all(unix, feature = "content", feature = "walk"))]
#[test]
fn explicit_file_aliases_keep_the_same_manifest_and_license_text() -> Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("pkg"))?;
    fs::write(
        root.join("pkg/Cargo.toml"),
        "[package]\nlicense-file = 'legal.txt'\n",
    )?;
    fs::write(
        root.join("pkg/legal.txt"),
        "Permission is hereby granted, free of charge, to any person obtaining a copy",
    )?;
    fs::write(root.join("legal.txt"), "Apache License Version 2.0")?;
    symlink("pkg/Cargo.toml", root.join("Cargo.toml"))?;
    symlink("pkg/Cargo.toml", root.join("other.toml"))?;
    symlink("pkg/legal.txt", root.join("name.txt"))?;
    for (aliases, expected) in [
        (vec!["Cargo.toml"], "pkg/legal.txt"),
        (vec!["name.txt"], "name.txt"),
        (vec!["other.toml", "name.txt"], "name.txt"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args([
                "--no-progress",
                "--config",
                "none",
                "analyze",
                "pkg",
                "legal.txt",
            ])
            .args(&aliases)
            .args(["--preset", "security", "--no-git", "--format", "json"])
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let receipt: AnalysisReceipt = serde_json::from_slice(&output.stdout)?;
        let report = receipt.license.context("missing license via alias")?;
        assert_eq!(report.effective.as_deref(), Some("MIT"), "{aliases:?}");
        assert_eq!(report.findings.len(), 1);
        assert_eq!(
            report.findings.first().context("license text")?.source_path,
            expected
        );
    }
    Ok(())
}

#[cfg(all(unix, feature = "content", feature = "walk"))]
#[test]
fn declared_license_alias_must_be_selected_and_is_read_only_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("sub"))?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nlicense-file='stated.txt'\n",
    )?;
    fs::write(
        root.join("sub/Cargo.toml"),
        "[package]\nlicense-file='../real.txt'\n",
    )?;
    fs::write(
        root.join("real.txt"),
        "Permission is hereby granted, free of charge, to any person obtaining a copy",
    )?;
    std::os::unix::fs::symlink("real.txt", root.join("stated.txt"))?;
    for (inputs, expected) in [
        (vec!["Cargo.toml", "stated.txt"], Some("stated.txt")),
        (vec!["Cargo.toml", "real.txt"], None),
        (vec![".", "stated.txt", "real.txt"], Some("real.txt")),
        (vec![".", "real.txt", "stated.txt"], Some("stated.txt")),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args(["--no-progress", "--config", "none", "analyze"])
            .args(&inputs)
            .args(["--preset", "security", "--no-git", "--format", "json"])
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let receipt: AnalysisReceipt = serde_json::from_slice(&output.stdout)?;
        if let Some(label) = expected {
            let report = receipt.license.context("explicit license alias")?;
            assert_eq!(report.findings.len(), 1, "{inputs:?}");
            assert_eq!(report.findings.first().context("text")?.source_path, label);
            assert_eq!(report.effective.as_deref(), Some("MIT"));
            assert!(
                !receipt.warnings.iter().any(|w| w.contains("license-file")),
                "{inputs:?}"
            );
        } else {
            assert!(receipt.license.is_none());
            assert!(receipt.warnings.iter().any(|w| w.contains("license-file")));
        }
    }
    Ok(())
}
