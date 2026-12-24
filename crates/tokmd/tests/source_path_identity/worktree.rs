//! Shared checked Git fixture for source identity and run replay.
use super::success;
use anyhow::Result;
use std::{path::Path, process::Command};
pub(super) fn isolated(executable: &str, root: &Path) -> Command {
    let mut command = Command::new(executable);
    // A developer's worktree or index must never receive fixture writes.
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy().to_ascii_uppercase();
        if name.starts_with("GIT_") || name.starts_with("TOKMD_") {
            command.env_remove(key);
        }
    }
    command
        .current_dir(root)
        .env("XDG_CONFIG_HOME", root.join(".git/xdg"))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".git/empty-global"));
    command
}

pub(super) fn git(root: &Path, args: &[&str]) -> Result<()> {
    success(
        isolated("git", root)
            .args([
                "-c",
                "maintenance.auto=false",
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
