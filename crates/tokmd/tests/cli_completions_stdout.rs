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
// The --top descriptions also appear in root, lang and module completions for
// Elvish, Fish, PowerShell and Zsh. Bash omits these descriptions.
// Review script diffs before refreshing digests. Preserve every byte, including LF.
const SHELLS: [(&str, &str); 5] = if cfg!(feature = "ast") {
    [
        (
            "bash",
            "32934ce25d66c273b797c908e92dbe01cfefc549c5e504da4a57611f2f1dc18a",
        ),
        (
            "elvish",
            "784110353752d3311cd7d6c9049c05b5fdb92156ead59f520a7fa40587bda14e",
        ),
        (
            "fish",
            "cac30dc76a6a014b6acb6047bdd5f352946bc3cff1e8a0ec7526b9e6a26e4c0a",
        ),
        (
            "powershell",
            "4b26386c474d01a274bd39db5734bec023ce5abd681fa909755b03e81ce8d7fd",
        ),
        (
            "zsh",
            "0c64ab2ee45c6402165f6bab45c1ec5be97b366d957b5597e2d7c35d0e906021",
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
            "f3b484bffcdcbe886b82112010f1841cbe9fe00229a19d30a2bec2da7d92e6e4",
        ),
        (
            "fish",
            "10a32ca9097791cfb425c5b81d57dcf49288d80bc644087ec794878db7d4310b",
        ),
        (
            "powershell",
            "35913026d3b0567dec34439a58adbbbbfb2b7f7c481d276ba18730dfeaacb301",
        ),
        (
            "zsh",
            "b01d3619dfd66c5a91595da28dab12b147b08425105b7397922a96f01279d2a2",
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
