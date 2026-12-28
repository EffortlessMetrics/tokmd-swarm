//! Isolate commands from both tokmd profiles and Tokei preferences.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::Result;
use assert_cmd::Command;

pub(super) fn fixture() -> Result<(tempfile::TempDir, PathBuf)> {
    let dir = tempfile::tempdir()?;
    let work = dir.path().join("work");
    fs::create_dir(&work)?;
    fs::write(dir.path().join("empty.toml"), "")?;
    Ok((dir, work))
}

pub(super) fn command(root: &Path, kind: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .timeout(Duration::from_secs(15))
        .env("TOKMD_CONFIG", root.join("../empty.toml"))
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args(["--no-progress", "--config", "none", kind]);
    cmd
}
