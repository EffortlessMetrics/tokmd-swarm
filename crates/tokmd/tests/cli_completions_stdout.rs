//! Completion scripts preserve their bytes and return ordinary output errors.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::TempDir;

// BLAKE3 of raw `tokmd --no-progress completions <shell>` stdout from
// 366bfe4e88113e2a09e7392556c9ce057efc74c8, built with --locked and
// --all-features / --no-default-features. Only ast changes the command graph.
// Clap names the app "tokmd" on every platform. Keep every byte, including LF.
// Review script diffs against that baseline before updating these digests.
const SHELLS: [(&str, &str); 5] = if cfg!(feature = "ast") {
    [
        (
            "bash",
            "32934ce25d66c273b797c908e92dbe01cfefc549c5e504da4a57611f2f1dc18a",
        ),
        (
            "elvish",
            "361a239bf3fcb425eb7ed40a47c974d8baf38cc8545bebb2a8129f310b3ac03f",
        ),
        (
            "fish",
            "9b528812ac8e8e1d183faf64849c92baec91689fbaabd36130a996cc368b9889",
        ),
        (
            "powershell",
            "379e33edf45b2027a0f8dec7d762c21f544cbc1750aab5d0cdabc5274e494d6c",
        ),
        (
            "zsh",
            "e46e724a37d0620515e89f76f9a1b597b41bb4b2c3a34d7616a894bbcc98ab76",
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
            "b85d87cbdc86c4ce68c0645692aac95d6ff958c86bf53dbb1fa4d304df095bf8",
        ),
        (
            "fish",
            "a641a049a9b8b664ef323acd0fe14a18f6f3201a99a347c7970438f099080312",
        ),
        (
            "powershell",
            "6df8f82907fde781c41983e65b1fbe74c1d68c9ddb1618b4e4adb65003d1ad3a",
        ),
        (
            "zsh",
            "6a5183adc19ce30475fdcf9c5b6eee6cb56d1f95c72f70dbab3cbf1bd97f768a",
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
