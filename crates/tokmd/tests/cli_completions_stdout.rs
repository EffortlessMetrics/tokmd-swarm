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
// The context and handoff per-file limit descriptions also appear in those
// four shells. Only their two option descriptions changed in each command.
// Review script diffs before refreshing digests. Preserve every byte, including LF.
const SHELLS: [(&str, &str); 5] = if cfg!(feature = "ast") {
    [
        (
            "bash",
            "32934ce25d66c273b797c908e92dbe01cfefc549c5e504da4a57611f2f1dc18a",
        ),
        (
            "elvish",
            "2d52e25891ec7a572a2a58045ff0f81c697884b91f2e3a91f409005177f418c1",
        ),
        (
            "fish",
            "913a8de2d020a06be592dfff174e402b824394e939998065bc65f9a07bcddba1",
        ),
        (
            "powershell",
            "2542042077749a2e94694bb1ca4b891784852cd27dc5ac931d81bd6c1aa6a812",
        ),
        (
            "zsh",
            "e341b00d98702edfe3b263005a2545c26845ac947d25fbea01ecf7330b8615ae",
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
            "5c80c3ba5caf7cee0ff405045a601722fe8b157a12e96c07f794cb1ead6989ed",
        ),
        (
            "fish",
            "3d8f089443af7989adbfe83aca7fa306435a3679915f34798946f356bd005716",
        ),
        (
            "powershell",
            "a2af2ae0efbbfb1354320bbc7043551762104d12a9111ac34401434827b6e71a",
        ),
        (
            "zsh",
            "515d52fe4af598ff6c6233b5a6783baf5f13fe7fe2949d9fd6ba6c73988dc61d",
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
