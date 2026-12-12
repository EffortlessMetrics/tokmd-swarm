//! Real worktrees with distinct histories for colliding source labels.

use super::{array, field, success};
use anyhow::{Context, Result};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn isolated(executable: &str, root: &Path) -> Command {
    let mut command = Command::new(executable);
    // A developer's worktree or index must never receive fixture writes.
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy();
        if name.starts_with("GIT_") || name.starts_with("TOKMD_") {
            command.env_remove(key);
        }
    }
    command
        .current_dir(root)
        .env("XDG_CONFIG_HOME", root.join(".git/xdg"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    command
}

fn git(root: &Path, args: &[&str]) -> Result<()> {
    success(
        isolated("git", root)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ])
            .args(args)
            .output()?,
    )?;
    Ok(())
}

fn rank(root: &Path, extra: &[&str]) -> std::io::Result<Output> {
    isolated(env!("CARGO_BIN_EXE_tokmd"), root)
        .args([
            "context",
            "--mode",
            "json",
            "--config",
            "none",
            "--rank-by",
            "hotspot",
        ])
        .args(extra)
        .output()
}

#[test]
fn context_ranking_reports_fallback_for_quoted_git_paths() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "--quiet"])?;
    // A leading-space namesake left only in history must not inflate the score.
    fs::create_dir(root.join(" literal"))?;
    fs::write(root.join(" literal/name.rs"), "fn past() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "prior name"])?;
    git(root, &["rm", "--quiet", "--", " literal/name.rs"])?;
    git(root, &["commit", "--quiet", "-m", "remove prior name"])?;
    fs::create_dir(root.join("literal"))?;
    fs::write(root.join("literal/name.rs"), "fn nested() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "nested"])?;
    let ranked = serde_json::from_str(&success(rank(root, &["--require-git-scores"])?)?)?;
    let [only] = array(&ranked, "files")?.as_slice() else {
        anyhow::bail!("expected the tracked nested file");
    };
    assert_eq!(field(only, "rank_reason")?, "hotspot");
    assert_eq!(only.get("value"), only.get("lines"), "one matching commit");

    fs::write(root.join(r"literal\name.rs"), "fn literal() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "literal"])?;
    let fallback = serde_json::from_str(&success(rank(root, &[])?)?)?;
    assert_eq!(field(&fallback, "rank_by_effective")?, "code");
    assert!(field(&fallback, "fallback_reason")?.contains("git scores"));
    let mut names = array(&fallback, "files")?
        .iter()
        .map(|row| field(row, "path"))
        .collect::<Result<Vec<_>>>()?;
    names.sort_unstable();
    assert_eq!(names, ["literal/name.rs", r"literal\name.rs"]);
    let required = rank(root, &["--require-git-scores"])?;
    assert!(!required.status.success());
    assert!(required.stdout.is_empty());
    assert!(String::from_utf8(required.stderr)?.contains("Git scores required"));
    Ok(())
}

#[test]
fn context_scores_absolute_roots_against_repository_relative_history() -> Result<()> {
    let dir = tempfile::Builder::new().prefix("tokmd-rank-").tempdir()?;
    let root = dir.path().canonicalize()?;
    let nested = root.strip_prefix("/")?.join("live.rs");
    let lookalike = root.join(&nested);
    fs::create_dir_all(lookalike.parent().context("fixture parent")?)?;
    git(&root, &["init", "--quiet"])?;
    fs::write(root.join("live.rs"), "fn selected() {}\n")?;
    fs::write(&lookalike, "fn other() {}\n")?;
    git(&root, &["add", "."])?;
    git(&root, &["commit", "--quiet", "-m", "first"])?;
    fs::write(&lookalike, "fn changed() {}\n")?;
    git(&root, &["add", "."])?;
    git(&root, &["commit", "--quiet", "-m", "second"])?;
    let output = isolated(env!("CARGO_BIN_EXE_tokmd"), dir.path())
        .args([
            "context",
            "--mode",
            "json",
            "--config",
            "none",
            "--rank-by",
            "hotspot",
            "--require-git-scores",
        ])
        .arg(&root)
        .output()?;
    let receipt = serde_json::from_str(&success(output)?)?;
    let files = array(&receipt, "files")?;
    assert_eq!(files.len(), 2);
    for (name, expected) in [(root.join("live.rs"), 1), (lookalike, 2)] {
        let label = name.strip_prefix("/")?.to_str().context("fixture path")?;
        let row = files
            .iter()
            .find(|r| r.get("path").and_then(Value::as_str) == Some(label))
            .context("missing labeled source")?;
        assert_eq!(
            row.get("value").and_then(Value::as_u64),
            Some(expected),
            "{label}"
        );
    }
    Ok(())
}

fn historical_namesake(root: &Path) -> Result<()> {
    git(root, &["init", "--quiet"])?;
    fs::create_dir(root.join("alias"))?;
    fs::write(root.join("alias/live.rs"), "fn obsolete() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "--quiet", "-m", "obsolete directory"])?;
    git(root, &["rm", "--quiet", "alias/live.rs"])?;
    git(root, &["commit", "--quiet", "-m", "remove directory"])?;
    Ok(())
}

#[test]
fn explicit_symlink_uses_the_target_history_with_the_scanned_label() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    historical_namesake(root)?;
    fs::create_dir(root.join("real"))?;
    for name in ["one", "two", "three"] {
        fs::write(root.join("real/live.rs"), format!("fn {name}() {{}}\n"))?;
        git(root, &["add", "real/live.rs"])?;
        git(root, &["commit", "--quiet", "-m", name])?;
    }
    std::os::unix::fs::symlink("real", root.join("alias"))?;
    for paths in [["alias"].as_slice(), &[".", "alias"], &["alias/live.rs"]] {
        let mut args = vec!["--require-git-scores"];
        args.extend(paths);
        let ranked = serde_json::from_str(&success(rank(root, &args)?)?)?;
        let [only] = array(&ranked, "files")?.as_slice() else {
            anyhow::bail!("expected a single symlinked input");
        };
        assert_eq!(field(only, "path")?, "alias/live.rs");
        assert_eq!(field(only, "rank_reason")?, "hotspot");
        // One line, three real commits, two obsolete ones.
        assert_eq!(only.get("value").and_then(Value::as_u64), Some(3));
    }
    Ok(())
}

#[test]
fn cross_worktree_symlink_cannot_reuse_earlier_directory_scores() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    historical_namesake(root)?;
    let elsewhere = tempfile::tempdir()?;
    git(elsewhere.path(), &["init", "--quiet"])?;
    fs::write(elsewhere.path().join("live.rs"), "fn external() {}\n")?;
    std::os::unix::fs::symlink(elsewhere.path(), root.join("alias"))?;
    let fallback = serde_json::from_str(&success(rank(root, &[".", "alias"])?)?)?;
    assert_eq!(field(&fallback, "rank_by_effective")?, "code");
    assert!(field(&fallback, "fallback_reason")?.contains("git scores"));
    let required = rank(root, &["--require-git-scores", ".", "alias"])?;
    assert!(!required.status.success());
    assert!(required.stdout.is_empty());
    assert!(String::from_utf8(required.stderr)?.contains("Git scores required"));
    Ok(())
}

#[test]
fn discovered_nested_worktree_cannot_inherit_outer_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    historical_namesake(root)?;
    let child = root.join("alias");
    fs::create_dir(&child)?;
    git(&child, &["init", "--quiet"])?;
    fs::write(child.join("live.rs"), "fn nested() {}\n")?;
    let receipt = serde_json::from_str(&success(rank(root, &[])?)?)?;
    let [row] = array(&receipt, "files")?.as_slice() else {
        anyhow::bail!("expected the source inside the nested checkout");
    };
    assert_eq!(field(row, "path")?, "alias/live.rs");
    assert_eq!(field(&receipt, "rank_by_effective")?, "code");
    let required = rank(root, &["--require-git-scores"])?;
    assert!(!required.status.success());
    assert!(required.stdout.is_empty());
    assert!(String::from_utf8(required.stderr)?.contains("Git scores required"));
    Ok(())
}

#[test]
fn handoff_can_rank_an_explicit_file_from_its_parent_worktree() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "--quiet"])?;
    for name in ["one", "two"] {
        fs::write(root.join("live.rs"), format!("fn {name}() {{}}\n"))?;
        git(root, &["add", "live.rs"])?;
        git(root, &["commit", "--quiet", "-m", name])?;
    }
    success(
        isolated(env!("CARGO_BIN_EXE_tokmd"), root)
            .args(["handoff", "--config", "none", "--rank-by", "hotspot"])
            .args(["--out-dir", "out", "live.rs"])
            .output()?,
    )?;
    let manifest: Value = serde_json::from_slice(&fs::read(root.join("out/manifest.json"))?)?;
    let [only] = array(&manifest, "included_files")?.as_slice() else {
        anyhow::bail!("expected just the explicit input file");
    };
    assert_eq!(field(only, "path")?, "live.rs");
    assert_eq!(field(only, "rank_reason")?, "hotspot");
    assert_eq!(only.get("value").and_then(Value::as_u64), Some(2));
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn git_analysis_uses_the_selected_subtree_for_live_and_saved_runs() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let top = dir.path().canonicalize()?;
    let repo = top.join("repo");
    let sub = repo.join("sub");
    let other = top.join("other");
    fs::create_dir_all(&sub)?;
    fs::create_dir(&other)?;
    git(&repo, &["init", "--quiet"])?;
    for i in 0..3 {
        fs::write(repo.join("a.rs"), format!("fn old{i}() {{}}\n"))?;
        git(&repo, &["add", "."])?;
        git(&repo, &["commit", "--quiet", "-m", "root copy"])?;
    }
    let target = sub.join("a.rs");
    fs::write(&target, "fn one() {}\nfn two() {}\n")?;
    git(&repo, &["add", "."])?;
    git(&repo, &["commit", "--quiet", "-m", "nested copy"])?;
    for (i, (cwd, input)) in [
        (sub.as_path(), Path::new(".")),
        (repo.as_path(), Path::new("sub")),
        (repo.as_path(), sub.as_path()),
        (other.as_path(), sub.as_path()),
        (other.as_path(), target.as_path()),
        (other.as_path(), Path::new("../repo/sub/a.rs")),
        (top.as_path(), Path::new("repo/sub")),
    ]
    .into_iter()
    .enumerate()
    {
        let direct = success(
            isolated(env!("CARGO_BIN_EXE_tokmd"), cwd)
                .args([
                    "analyze", "--config", "none", "--preset", "git", "--git", "--format", "json",
                ])
                .arg(input)
                .output()?,
        )?;
        let out = repo.join(format!("out-{i}"));
        success(
            isolated(env!("CARGO_BIN_EXE_tokmd"), cwd)
                .args([
                    "run",
                    "--config",
                    "none",
                    "--analysis",
                    "git",
                    "--output-dir",
                ])
                .arg(&out)
                .arg(input)
                .output()?,
        )?;
        let saved = fs::read_to_string(out.join("analysis.json"))?;
        let replay = |path: &Path| -> Result<String> {
            success(
                isolated(env!("CARGO_BIN_EXE_tokmd"), &repo)
                    .args([
                        "analyze", "--config", "none", "--preset", "git", "--git", "--format",
                        "json",
                    ])
                    .arg(path)
                    .output()?,
            )
        };
        for json in [
            direct,
            saved,
            replay(&out)?,
            replay(&out.join("receipt.json"))?,
            replay(&out.join("export.jsonl"))?,
        ] {
            let receipt: Value = serde_json::from_str(&json)?;
            let report = receipt
                .get("git")
                .with_context(|| format!("missing Git for {input:?} from {cwd:?}"))?;
            let [row] = array(report, "hotspots")?.as_slice() else {
                anyhow::bail!("expected only the nested row for {input:?} from {cwd:?}");
            };
            assert_eq!(
                row.get("commits").and_then(Value::as_u64),
                Some(1),
                "{input:?} from {cwd:?}"
            );
            assert_eq!(field(row, "path")?, "sub/a.rs");
            assert_eq!(row.get("score").and_then(Value::as_u64), Some(2));
        }
    }
    Ok(())
}

#[cfg(all(feature = "analysis", feature = "walk", feature = "content"))]
#[test]
fn mixed_native_aliases_are_joined_once_per_selected_file() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let top = temp.path().canonicalize()?;
    let repo = top.join("repo");
    let other = top.join("sibling");
    fs::create_dir_all(repo.join("sub"))?;
    fs::create_dir_all(repo.join("other"))?;
    fs::create_dir(&other)?;
    git(&repo, &["init", "--quiet"])?;
    fs::write(repo.join("sub/a.rs"), "fn a() {}\nfn b() {}\n")?;
    fs::write(repo.join("other/c.rs"), "fn c() {}\n")?;
    git(&repo, &["add", "."])?;
    git(&repo, &["commit", "--quiet", "-m", "two files"])?;
    std::os::unix::fs::symlink("sub", repo.join("alias"))?;
    for (preset, key, expected) in [
        ("health", "/complexity/total_functions", 3),
        ("git", "/git/files_seen", 2),
    ] {
        let result = success(
            isolated(env!("CARGO_BIN_EXE_tokmd"), &other)
                .args([
                    "analyze", "--config", "none", "--preset", preset, "--format", "json",
                ])
                .arg(repo.join("alias/a.rs"))
                .arg("../repo/sub/../other/c.rs")
                .output()?,
        )?;
        let receipt: Value = serde_json::from_str(&result)?;
        assert_eq!(receipt.pointer(key).and_then(Value::as_u64), Some(expected));
    }
    Ok(())
}
