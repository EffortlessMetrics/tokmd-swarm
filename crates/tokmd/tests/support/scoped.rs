//! Launch a native scope fixture without user or parent-directory overrides.
use std::{path::Path, process::Command};

pub(super) fn command(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        // Keep the fixture's own ignore rules while isolating user and
        // parent-directory rules. Only this child process sees the settings.
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("XDG_CONFIG_HOME", root)
        .env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args(["--no-progress", "--config", "none", "--no-ignore-parent"]);
    cmd
}
