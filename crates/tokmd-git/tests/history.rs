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
    git(root, &["rm", "-q", "--", "bad-\u{fffd}.rs"])?;
    git(root, &["commit", "-qm", "later"])?;
    let history = collect_history(root, None, None)?;
    let [later, first] = history.as_slice() else {
        anyhow::bail!("unexpected history: {history:?}")
    };
    for commit in [later, first] {
        assert_eq!(commit.files, ["bad-\u{fffd}.rs"], "{}", commit.subject);
    }
    Ok(())
}

#[test]
fn a_commit_without_a_parsable_date_keeps_the_rest_of_the_history() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "-q"])?;
    fs::write(root.join("a.rs"), "fn a() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "-qm", "dated"])?;
    let read = |args: &[&str]| -> Result<String> {
        let out = support::git_in(root).args(args).output()?;
        ensure!(
            out.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    };
    let parent = read(&["rev-parse", "HEAD"])?;
    let tree = read(&["rev-parse", "HEAD^{tree}"])?;
    // Some importers wrote commits like this one. Git reads them, but
    // `git commit` cannot create one.
    let raw = root.join(".git/undated");
    fs::write(
        &raw,
        format!(
            "tree {tree}\nparent {parent}\nauthor A <a@x> 1 +0000\ncommitter A <a@x>\n\nundated\n"
        ),
    )?;
    let raw = raw.to_str().context("UTF-8 temp directory")?;
    let undated = read(&["hash-object", "-t", "commit", "-w", "--literally", raw])?;
    git(root, &["update-ref", "HEAD", &undated])?;
    let history = collect_history(root, None, None)?;
    let [undated, dated] = history.as_slice() else {
        anyhow::bail!("unexpected history: {history:?}")
    };
    assert_eq!(
        (undated.subject.as_str(), undated.timestamp),
        ("undated", 0)
    );
    assert!(dated.timestamp > 0);
    assert_eq!(dated.files, ["a.rs"]);
    Ok(())
}

#[test]
fn relative_diffs_cannot_hide_or_shorten_history_names() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    git(root, &["init", "-q"])?;
    git(root, &["config", "diff.relative", "true"])?;
    fs::create_dir(root.join("sub"))?;
    fs::write(root.join("a.rs"), "fn a() {}\n")?;
    fs::write(root.join("sub/b.rs"), "fn b() {}\n")?;
    git(root, &["add", "."])?;
    git(root, &["commit", "-qm", "both"])?;
    let history = collect_history(&root.join("sub"), None, None)?;
    let [only] = history.as_slice() else {
        anyhow::bail!("unexpected history: {history:?}")
    };
    assert_eq!(only.files, ["a.rs", "sub/b.rs"]);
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
        assert_eq!(keys.check(&key), Some(false), "{label}");
    }
    assert_eq!(keys.check("sibling/ok.rs"), Some(true));
    assert_eq!(keys.check("inner.rs"), Some(true));
    assert_eq!(keys.check(".git/hooks/pre-commit"), Some(false));
    for name in ["", "a//b", "/tmp/file", "a/../b", "a/./b", "bad\0name"] {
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
