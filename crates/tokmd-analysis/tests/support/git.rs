//! Run setup commands only in a disposable repository. Production Git reads
//! still use the caller's configuration. With the Git feature enabled,
//! run the checked setup directly. A failed version probe must never
//! turn an unexecuted test into a pass.

use std::{path::Path, process::Command};

pub fn git_in(dir: &Path) -> Command {
    let mut git = tokmd_git::git_cmd();
    // An empty global config alone still reads $XDG_CONFIG_HOME/git/ignore.
    git.current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join(".git/empty-global"))
        .env("XDG_CONFIG_HOME", dir.join(".git/xdg"))
        .env_remove("GIT_TEMPLATE_DIR")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS")
        .env_remove("GIT_AUTHOR_NAME")
        .env_remove("GIT_AUTHOR_EMAIL")
        .env_remove("GIT_AUTHOR_DATE")
        .env_remove("GIT_COMMITTER_NAME")
        .env_remove("GIT_COMMITTER_EMAIL")
        .env_remove("GIT_COMMITTER_DATE")
        .args([
            "-c",
            "maintenance.auto=false",
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ]);
    git
}

pub fn run(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let output = git_in(dir).args(args).output()?;
    anyhow::ensure!(
        output.status.success(),
        "git {args:?} failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
