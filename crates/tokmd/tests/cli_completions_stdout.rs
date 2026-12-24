//! Completion scripts preserve their bytes and return ordinary output errors.

#[path = "support/cli_output.rs"]
mod cli_output;

use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::TempDir;

// BLAKE3 of raw `tokmd --no-progress completions <shell>` stdout with --locked
// and --all-features / --no-default-features. Only ast changes the command graph.
// Compared with 186827113b0b19a9b9e805ac56db68941e190623, Fish and Zsh
// embed the revised receipt, estimate, health, risk and deep preset help.
// Review script diffs before refreshing digests. Preserve every byte, including LF.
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
            "521872690304da74218ca80c42bada6445e73e8dfbf75a42a03b0cb198ee928c",
        ),
        (
            "powershell",
            "ef6ccbc24e7843a44bb88f9bde6ff09c4b6b79bff11a470b6ee8af1ba36c30c4",
        ),
        (
            "zsh",
            "80d1176eb4316a5a4b236be4b130f80e1b401c20faed2b80bda5916824a7f253",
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
            "adb795132247c734325721906eac30530b0630d4b0a052838bcaa2da6c30e2a3",
        ),
        (
            "powershell",
            "18e2d01cb788dd9b5bd8d8b1616505de3f06431bc4295d4871818172730e780c",
        ),
        (
            "zsh",
            "30c2e70fb512315dccdfc998414fcb9252038f87c240cb7055b3e3c32d9ba30e",
        ),
    ]
};

fn root() -> Result<TempDir> {
    let root = TempDir::new()?;
    std::fs::write(root.path().join("tokmd.toml"), "")?;
    Ok(root)
}

fn command(root: &Path, shell: &str) -> Command {
    cli_output::command(root, &["completions", shell])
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
