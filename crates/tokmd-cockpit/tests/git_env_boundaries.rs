#![cfg(feature = "git")]

use std::path::Path;
use std::process::Command;

use tokmd_cockpit::get_file_stats;
use tokmd_git::GitRangeMode;

fn git_in(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .current_dir(dir);
    cmd
}

#[test]
fn get_file_stats_ignores_inherited_git_env_overrides() {
    // Run the entire fixture under hook-style overrides, including setup.
    // The parent and other tests never have to mutate process-wide state.
    const CHILD: &str = "TOKMD_GIT_FIXTURE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let caller = tempfile::tempdir().unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "get_file_stats_ignores_inherited_git_env_overrides",
            ])
            .env(CHILD, "1")
            .env("GIT_DIR", caller.path().join(".git"))
            .env("GIT_WORK_TREE", caller.path())
            .env("GIT_INDEX_FILE", caller.path().join("index"))
            .output()
            .unwrap();
        assert!(
            caller.path().read_dir().unwrap().next().is_none(),
            "fixture wrote to the caller's checkout"
        );
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "child test failed or was not selected: {output:?}"
        );
        return;
    }

    let repo = tempfile::tempdir().unwrap();

    let status = git_in(repo.path())
        .args(["init", "-b", "main"])
        .status()
        .unwrap();
    assert!(status.success(), "git init failed");
    let status = git_in(repo.path())
        .args(["config", "user.email", "tokmd@example.com"])
        .status()
        .unwrap();
    assert!(status.success(), "git config user.email failed");
    let status = git_in(repo.path())
        .args(["config", "user.name", "tokmd"])
        .status()
        .unwrap();
    assert!(status.success(), "git config user.name failed");
    // Disable commit signing so host signing config doesn't break the fixture.
    let _ = git_in(repo.path())
        .args(["config", "commit.gpgsign", "false"])
        .status();
    let _ = git_in(repo.path())
        .args(["config", "tag.gpgsign", "false"])
        .status();

    std::fs::write(repo.path().join("tracked.txt"), "one\n").unwrap();
    let status = git_in(repo.path()).args(["add", "."]).status().unwrap();
    assert!(status.success(), "git add base failed");
    let status = git_in(repo.path())
        .args(["commit", "-m", "base"])
        .status()
        .unwrap();
    assert!(status.success(), "git commit base failed");

    std::fs::write(repo.path().join("tracked.txt"), "one\ntwo\n").unwrap();
    let status = git_in(repo.path()).args(["add", "."]).status().unwrap();
    assert!(status.success(), "git add head failed");
    let status = git_in(repo.path())
        .args(["commit", "-m", "head"])
        .status()
        .unwrap();
    assert!(status.success(), "git commit head failed");

    let stats = get_file_stats(repo.path(), "HEAD~1", "HEAD", GitRangeMode::TwoDot).unwrap();

    assert_eq!(stats.len(), 1);
    assert_eq!(stats[0].path, "tracked.txt");
}
