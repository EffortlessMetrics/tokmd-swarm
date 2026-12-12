#![cfg(feature = "git")]

use std::path::Path;
use std::process::Command;

use tokmd_cockpit::get_file_stats;
use tokmd_git::GitRangeMode;

fn git_in(dir: &Path) -> Command {
    let mut cmd = tokmd_git::git_cmd();
    cmd.current_dir(dir);
    cmd
}

#[test]
fn get_file_stats_ignores_inherited_git_env_overrides() -> anyhow::Result<()> {
    // Run the entire fixture under hook-style overrides, including setup.
    // The parent and other tests never have to mutate process-wide state.
    const CHILD: &str = "TOKMD_GIT_FIXTURE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let caller = tempfile::tempdir()?;
        let config = tempfile::tempdir()?;
        std::fs::create_dir(config.path().join("git"))?;
        std::fs::write(config.path().join("git/ignore"), "*.txt\n")?;
        let output = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "get_file_stats_ignores_inherited_git_env_overrides",
            ])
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

    let status = git_in(repo.path()).args(["init", "-b", "main"]).status()?;
    assert!(status.success(), "git init failed");
    let status = git_in(repo.path())
        .args(["config", "user.email", "tokmd@example.com"])
        .status()?;
    assert!(status.success(), "git config user.email failed");
    let status = git_in(repo.path())
        .args(["config", "user.name", "tokmd"])
        .status()?;
    assert!(status.success(), "git config user.name failed");
    // Disable commit signing so host signing config doesn't break the fixture.
    let _ = git_in(repo.path())
        .args(["config", "commit.gpgsign", "false"])
        .status();
    let _ = git_in(repo.path())
        .args(["config", "tag.gpgsign", "false"])
        .status();

    std::fs::write(repo.path().join("tracked.txt"), "one\n")?;
    let status = git_in(repo.path()).args(["add", "."]).status()?;
    assert!(status.success(), "git add base failed");
    let status = git_in(repo.path())
        .args(["commit", "-m", "base"])
        .status()?;
    assert!(status.success(), "git commit base failed");

    std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\n")?;
    let status = git_in(repo.path()).args(["add", "."]).status()?;
    assert!(status.success(), "git add head failed");
    let status = git_in(repo.path())
        .args(["commit", "-m", "head"])
        .status()?;
    assert!(status.success(), "git commit head failed");

    let stats = get_file_stats(repo.path(), "HEAD~1", "HEAD", GitRangeMode::TwoDot)?;

    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].path, "tracked.txt");
    Ok(())
}
