//! Exercise the CLI protocol over a real Git process and a disposable worktree.
mod support;
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};
use tokmd_git::collect_history;

fn git(root: &Path, args: &[&str]) -> Result<()> {
    let out = support::git_in(root)
        .args([
            "-c",
            "user.name=History",
            "-c",
            "user.email=lead|history@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .with_context(|| format!("launch Git fixture {args:?}"))?;
    ensure!(
        out.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
fn log_preserves_metadata_empty_commits_and_raw_file_names() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "-q"])?;
    git(root, &["config", "log.showRoot", "false"])?;
    git(root, &["config", "log.showSignature", "true"])?;
    git(root, &["config", "log.showNotes", "true"])?;
    git(root, &["config", "core.quotePath", "true"])?;
    git(root, &["config", "color.ui", "always"])?;
    git(root, &["config", "format.pretty", "%s"])?;
    let mut files = vec![" leading.rs", "dir/name.rs", "雪.rs"];
    if cfg!(unix) {
        files.extend([
            "\nleading.rs",
            "line\nbreak.rs",
            "pipe|file.rs",
            "tab\tfile.rs",
            "\"quote.rs",
            r"dir\name.rs",
        ]);
    }
    fs::create_dir(root.join("dir"))?;
    for path in &files {
        fs::write(root.join(path), "fn sample() {}\n")?;
    }
    git(root, &["add", "--all"])?;
    git(root, &["commit", "-qm", "first|subject"])?;
    git(root, &["notes", "add", "-m", "a note is not a file"])?;
    git(
        root,
        &[
            "commit",
            "--allow-empty",
            "--allow-empty-message",
            "-qm",
            "",
        ],
    )?;
    fs::write(root.join("dir/name.rs"), "fn changed() {}\n")?;
    git(root, &["commit", "-qam", "last"])?;
    let history = collect_history(root, None, None)?;
    let [last, empty, first] = history.as_slice() else {
        anyhow::bail!("unexpected history: {history:?}")
    };
    assert_eq!(last.files, ["dir/name.rs"]);
    assert!(empty.subject.is_empty() && empty.files.is_empty());
    assert_eq!(first.subject, "first|subject");
    assert_eq!(first.author, "lead|history@example.invalid");
    assert!(first.timestamp > 0);
    assert!(first.hash.as_deref().is_some_and(|h| h.len() >= 40));
    files.sort_unstable();
    let mut seen = first.files.clone();
    seen.sort_unstable();
    assert_eq!(seen, files);

    let all = collect_history(root, None, Some(0))?;
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|c| c.files.is_empty()));
    let limited = collect_history(root, Some(2), Some(1))?;
    assert_eq!(limited.len(), 2);
    assert!(limited.last().context("last")?.files.is_empty());
    Ok(())
}

#[cfg(all(unix, not(target_vendor = "apple")))]
#[test]
fn history_does_not_alias_invalid_names_to_replacement_characters() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let td = tempfile::tempdir()?;
    let root = td.path();
    git(root, &["init", "-q"])?;
    fs::write(
        root.join(std::ffi::OsStr::from_bytes(b"bad-\xff.rs")),
        "fn raw() {}",
    )?;
    fs::write(root.join("bad-�.rs"), "fn unicode() {}")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "-qm", "ambiguous if decoded lossily"])?;
    assert!(collect_history(root, None, None).is_err());
    Ok(())
}

#[test]
fn rejected_parent_never_seeds_a_valid_directory_cache() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "-q"])?;
    fs::create_dir_all(root.join("inner/src"))?;
    fs::write(root.join("inner/.git"), "gitdir: missing\n")?;
    let worktree =
        tokmd_git::__scan::Worktree::from_roots(root, &[".".into()]).context("repo root")?;
    let mut keys = tokmd_git::__scan::RepositoryKeys::new(worktree.repo());
    for name in ["a.rs", "b.rs"] {
        let label = format!("inner/src/{name}");
        let key = worktree
            .candidate_key(&label, Path::new(&label))
            .context("candidate")?;
        assert!(keys.check(&key).is_none(), "{label}");
    }
    assert!(keys.check("sibling/ok.rs").is_some());
    for name in [
        "",
        "a//b",
        "/tmp/file",
        "a/../b",
        ".git/config",
        "a/./b",
        "bad\0name",
    ] {
        assert!(keys.check(name).is_none(), "{name:?}");
    }
    Ok(())
}

#[test]
fn explicit_roots_must_share_the_same_physical_checkout_in_either_order() -> Result<()> {
    use tokmd_git::__scan::Worktree;
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "-q"])?;
    fs::create_dir_all(root.join("inner/src"))?;
    fs::write(root.join("a.rs"), "fn outer() {}")?;
    fs::write(root.join("inner/src/b.rs"), "fn inner() {}")?;
    assert!(Worktree::from_roots(root, &["a.rs".into(), "inner/src/b.rs".into()]).is_some());
    git(&root.join("inner"), &["init", "-q"])?;
    for nested in ["inner", "inner/src", "inner/src/b.rs"] {
        for paths in [["a.rs", nested], [nested, "a.rs"]] {
            assert!(
                Worktree::from_roots(root, &paths.map(Into::into)).is_none(),
                "{paths:?}"
            );
        }
    }
    assert!(Worktree::from_roots(root, &["inner".into(), "inner/src/b.rs".into()]).is_some());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("inner/src", root.join("alias"))?;
        assert!(Worktree::from_roots(root, &["a.rs".into(), "alias/b.rs".into()]).is_none());
    }
    Ok(())
}

#[test]
fn fixture_maintenance_stays_disabled_only_for_the_setup_command() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "-q"])?;
    git(root, &["config", "--local", "maintenance.auto", "true"])?;
    let observed = support::git_in(root)
        .args(["config", "--get", "maintenance.auto"])
        .output()?;
    ensure!(observed.status.success());
    assert_eq!(observed.stdout.trim_ascii(), b"false");
    let stored = support::git_in(root)
        .args(["config", "--local", "--get", "maintenance.auto"])
        .output()?;
    ensure!(stored.status.success());
    assert_eq!(stored.stdout.trim_ascii(), b"true");
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_missing_git_cannot_pass_a_history_fixture() -> Result<()> {
    let empty = tempfile::tempdir()?;
    let case = "rejected_parent_never_seeds_a_valid_directory_cache";
    let output = std::process::Command::new(std::env::current_exe()?)
        .args(["--exact", case, "--nocapture"])
        .env("PATH", empty.path())
        .output()?;
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    ensure!(!output.status.success(), "missing Git passed: {log}");
    ensure!(log.contains(case), "no selected history case: {log}");
    ensure!(log.contains("launch Git fixture"), "wrong failure: {log}");
    Ok(())
}
