//! Git commands for disposable repositories, shared by unit and integration tests.

use std::path::Path;
use std::process::Command;

pub fn git_in(dir: &Path) -> Command {
    let mut git = tokmd_git::git_cmd();
    // Even with an empty global config, Git reads $XDG_CONFIG_HOME/git/ignore.
    // Keep both files under this fixture's .git directory, outside its index.
    git.current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join(".git/empty-global"))
        .env("XDG_CONFIG_HOME", dir.join(".git/xdg"))
        .env_remove("GIT_TEMPLATE_DIR")
        .env_remove("GIT_CONFIG_COUNT")
        .env_remove("GIT_CONFIG_PARAMETERS");
    git
}
