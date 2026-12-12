//! Completion scripts preserve their bytes and return ordinary output errors.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::TempDir;

// BLAKE3 of raw `tokmd --no-progress completions <shell>` stdout from
// b3e2ecc017980b4cf7d319c9019b80002be9f3d0, built with --locked and
// --all-features / --no-default-features. Only ast changes the command graph.
// Clap names the app "tokmd" on every platform. Keep every byte, including LF.
// Only module/export --children descriptions changed from 366bfe4e.
// Review script diffs against that baseline before updating these digests.
const SHELLS: [(&str, &str); 5] = if cfg!(feature = "ast") {
    [
        (
            "bash",
            "32934ce25d66c273b797c908e92dbe01cfefc549c5e504da4a57611f2f1dc18a",
        ),
        (
            "elvish",
            "1cb0a0e3ed316480f49c7db5948f86569be594d8134ae3a356a68f90acb3aa30",
        ),
        (
            "fish",
            "7737e9670528231846cc54a02e382658fb067b20224a618b85d2d0a20d07c26a",
        ),
        (
            "powershell",
            "ef6ccbc24e7843a44bb88f9bde6ff09c4b6b79bff11a470b6ee8af1ba36c30c4",
        ),
        (
            "zsh",
            "6f8e90cd4f92b60dc014d2f8736ac6d33634060ddf1cc0752919e85d42b4805b",
        ),
    ]
} else {
    [
        (
            "bash",
            "e5a1c38f1fc8554ac763cb88537181b152b4346f05ed357418e320d245b17cfe",
        ),
        (
            "elvish",
            "f8b795a5e6006c4939fbeba738c503944f6cddf6ef24a7c5468f241ea052a56d",
        ),
        (
            "fish",
            "d2e12b5c87a073a311d1269e0024ca3f02bebb24440faa6e1af118df60329563",
        ),
        (
            "powershell",
            "18e2d01cb788dd9b5bd8d8b1616505de3f06431bc4295d4871818172730e780c",
        ),
        (
            "zsh",
            "d3b034ac090d5ed144548ad7b8260d278705e3eb0e65823b5fb32ca115a0cc42",
        ),
    ]
};

fn root() -> Result<TempDir> {
    let root = TempDir::new()?;
    std::fs::write(root.path().join("tokmd.toml"), "")?;
    Ok(root)
}

fn command(root: &Path, shell: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .env("TOKMD_CONFIG", root.join("tokmd.toml"))
        .env("XDG_CONFIG_HOME", root)
        .env("APPDATA", root)
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .env_remove("RUST_BACKTRACE")
        .args(["--no-progress", "completions", shell]);
    cmd
}

fn assert_successful_retry(root: &Path, shell: &str, digest: &str) -> Result<()> {
    let output = command(root, shell).output().context("run completions")?;
    anyhow::ensure!(output.status.success(), "{shell}: {output:?}");
    anyhow::ensure!(output.stderr.is_empty(), "{shell}: {output:?}");
    assert_eq!(
        blake3::hash(&output.stdout),
        blake3::Hash::from_hex(digest)?,
        "{shell} script changed ({} bytes)",
        output.stdout.len()
    );
    Ok(())
}

fn assert_output_error(output: std::process::Output, shell: &str) -> Result<()> {
    assert_eq!(output.status.code(), Some(1), "{shell}: {output:?}");
    let stderr = String::from_utf8(output.stderr)?;
    anyhow::ensure!(
        stderr.starts_with("Error: Failed to write completions to stdout:"),
        "{shell}: {stderr}"
    );
    anyhow::ensure!(!stderr.contains("panicked"), "{shell}: {stderr}");
    Ok(())
}

#[test]
fn successful_scripts_match_pinned_bytes() -> Result<()> {
    let root = root()?;
    for (shell, digest) in SHELLS {
        assert_successful_retry(root.path(), shell, digest)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn full_destination_returns_error_then_same_arguments_recover() -> Result<()> {
    let root = root()?;
    for (shell, digest) in SHELLS {
        let full = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .context("open deterministic full destination")?;
        assert_output_error(command(root.path(), shell).stdout(full).output()?, shell)?;
        assert_successful_retry(root.path(), shell, digest)?;
    }
    Ok(())
}

#[test]
fn closed_pipe_returns_error_then_same_arguments_recover() -> Result<()> {
    let root = root()?;
    for (shell, digest) in SHELLS {
        // Close before spawning: this does not depend on pipe size or timing.
        let (reader, writer) = std::io::pipe()?;
        drop(reader);
        let output = command(root.path(), shell)
            .stdout(writer)
            .stderr(Stdio::piped())
            .output()?;
        assert_output_error(output, shell)?;
        assert_successful_retry(root.path(), shell, digest)?;
    }
    Ok(())
}
