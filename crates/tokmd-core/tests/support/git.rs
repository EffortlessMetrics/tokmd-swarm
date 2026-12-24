//! Setup for disposable Git repositories used by core tests.

use anyhow::{Context, Result, ensure};
use std::path::Path;

pub fn run(root: &Path, args: &[&str]) -> Result<()> {
    let output = tokmd_git::git_cmd()
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", root.join(".git/empty-global"))
        .env("XDG_CONFIG_HOME", root.join(".git/xdg"))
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
            "user.email=test@example.invalid",
            "-c",
            "user.name=Fixture",
        ])
        .args(args)
        .output()
        .with_context(|| format!("start git {args:?}"))?;
    ensure!(
        output.status.success(),
        "git {args:?} failed with {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}
