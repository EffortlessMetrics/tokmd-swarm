//! Run a setup command in a disposable scanner fixture and check its result.

#[path = "../../src/walk/git/command.rs"]
mod command;

use std::path::Path;

pub(super) fn git_in(root: &Path) -> std::process::Command {
    let mut git = command::git_cmd();
    git.current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".git/empty-global"))
        .env("XDG_CONFIG_HOME", root.join(".git/xdg"))
        .env_remove("GIT_TEMPLATE_DIR")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS");
    git
}

pub(super) fn run(root: &Path, args: &[&str]) {
    let result = git_in(root).args(args).output();
    assert!(
        result.as_ref().is_ok_and(|output| output.status.success()),
        "git {args:?} failed in {}: {result:?}",
        root.display()
    );
}
