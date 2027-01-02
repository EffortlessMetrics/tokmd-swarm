#[path = "support/git.rs"]
mod fixture_git;

use std::path::{Path, PathBuf};
use std::process::Command;

use tokmd_scan::walk::list_files;

fn init_git_repo(dir: &Path) {
    fixture_git::run(dir, &["init"]);
}

fn git_add(dir: &Path, path: &str) {
    fixture_git::run(dir, &["add", "-f", "--", path]);
}

#[test]
fn list_files_ignores_inherited_git_env_overrides() -> anyhow::Result<()> {
    // Run the entire fixture under hook-style overrides, including setup.
    // The parent and other tests never have to mutate process-wide state.
    const CHILD: &str = "TOKMD_GIT_FIXTURE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let caller = tempfile::tempdir()?;
        let config = tempfile::tempdir()?;
        std::fs::create_dir(config.path().join("git"))?;
        std::fs::write(config.path().join("git/ignore"), "*.txt\n")?;
        let output = Command::new(std::env::current_exe()?)
            .args(["--exact", "list_files_ignores_inherited_git_env_overrides"])
            .env(CHILD, "1")
            .env("XDG_CONFIG_HOME", config.path())
            .env("GIT_CONFIG_GLOBAL", config.path().join("global"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_DIR", caller.path().join(".git"))
            .env("GIT_WORK_TREE", caller.path())
            .env("GIT_INDEX_FILE", caller.path().join("index"))
            .env("GIT_CONFIG", caller.path().join("config"))
            .output()?;
        assert!(
            caller.path().read_dir()?.next().is_none(),
            "fixture wrote to the caller's checkout"
        );
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "child test failed or was not selected: {output:?}"
        );
        return Ok(());
    }

    let repo = tempfile::tempdir()?;

    init_git_repo(repo.path());
    fixture_git::run(repo.path(), &["config", "user.email", "tokmd@example.com"]);
    fixture_git::run(repo.path(), &["config", "user.name", "tokmd"]);

    std::fs::write(repo.path().join("tracked.txt"), "tracked\n")?;
    git_add(repo.path(), "tracked.txt");
    fixture_git::run(repo.path(), &["commit", "-m", "tracked"]);

    std::fs::write(repo.path().join("untracked.txt"), "untracked\n")?;

    let files = list_files(repo.path(), None)?;

    assert_eq!(files, vec![std::path::PathBuf::from("tracked.txt")]);
    Ok(())
}

#[test]
fn list_files_git_fast_path_returns_root_relative_tracked_paths() -> anyhow::Result<()> {
    let repo = tempfile::tempdir()?;
    init_git_repo(repo.path());

    std::fs::create_dir_all(repo.path().join("src"))?;
    std::fs::write(repo.path().join("root.txt"), "root\n")?;
    std::fs::write(repo.path().join("src/lib.rs"), "pub fn lib() {}\n")?;
    std::fs::write(repo.path().join("untracked.txt"), "untracked\n")?;
    git_add(repo.path(), "root.txt");
    git_add(repo.path(), "src/lib.rs");

    let files = list_files(repo.path(), None)?;

    assert_eq!(
        files,
        vec![PathBuf::from("root.txt"), PathBuf::from("src/lib.rs")]
    );
    assert!(files.iter().all(|path| path.is_relative()));
    Ok(())
}

#[test]
fn list_files_git_fast_path_skips_tracked_files_missing_from_worktree() -> anyhow::Result<()> {
    let repo = tempfile::tempdir()?;
    init_git_repo(repo.path());

    std::fs::write(repo.path().join("keep.txt"), "keep\n")?;
    std::fs::write(repo.path().join("gone.txt"), "gone\n")?;
    git_add(repo.path(), "keep.txt");
    git_add(repo.path(), "gone.txt");
    std::fs::remove_file(repo.path().join("gone.txt"))?;

    let files = list_files(repo.path(), None)?;

    assert_eq!(files, vec![PathBuf::from("keep.txt")]);
    Ok(())
}

#[test]
fn list_files_git_fast_path_rejects_tracked_symlink_escape_when_supported() -> anyhow::Result<()> {
    let repo = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    init_git_repo(repo.path());

    let outside_file = outside.path().join("secret.txt");
    let link = repo.path().join("secret-link.txt");
    std::fs::write(&outside_file, "secret\n")?;
    if create_file_symlink(&outside_file, &link).is_err() {
        return Ok(());
    }
    git_add(repo.path(), "secret-link.txt");

    let err = list_files(repo.path(), None).unwrap_err();
    let message = err.to_string();

    assert!(
        message.contains("escapes scan root"),
        "expected symlink escape rejection, got: {message}"
    );
    Ok(())
}

#[test]
fn list_files_git_fast_path_skips_tracked_dangling_symlink_when_supported() -> anyhow::Result<()> {
    let repo = tempfile::tempdir()?;
    init_git_repo(repo.path());

    std::fs::write(repo.path().join("keep.txt"), "keep\n")?;
    let missing_target = repo.path().join("missing-target.txt");
    let link = repo.path().join("broken-link.txt");
    if create_file_symlink(&missing_target, &link).is_err() {
        return Ok(());
    }
    git_add(repo.path(), "keep.txt");
    git_add(repo.path(), "broken-link.txt");

    let files = list_files(repo.path(), None)?;

    assert_eq!(files, vec![PathBuf::from("keep.txt")]);
    Ok(())
}

#[cfg(unix)]
fn create_file_symlink(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(src, dst)
}

#[cfg(windows)]
fn create_file_symlink(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(src, dst)
}
