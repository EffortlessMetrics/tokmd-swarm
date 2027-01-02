//! Launch fixed-inventory probes without inheriting a user's profile or ignores.
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path, process::Command};

pub(super) fn run(root: &Path, args: &[&str]) -> Result<String> {
    // Keep HOME and the explicit empty config outside the scanned tree. The
    // fixture's own .gitignore still applies, including to hidden_by_git.rs.
    let home = tempfile::tempdir()?;
    let config = home.path().join("tokmd.toml");
    fs::write(&config, "")?;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    for name in [
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "APPDATA",
        "LOCALAPPDATA",
    ] {
        cmd.env(name, home.path());
    }
    let output = cmd
        .current_dir(root)
        .env("TOKMD_CONFIG", config)
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args(["--config", "none", "--no-ignore-parent"])
        .args(args)
        .output()
        .with_context(|| format!("run tokmd {args:?}"))?;
    ensure!(output.status.success(), "tokmd {args:?} failed: {output:?}");
    let text = String::from_utf8(output.stdout)?;
    ensure!(!text.trim().is_empty(), "empty output from tokmd {args:?}");
    Ok(text)
}
