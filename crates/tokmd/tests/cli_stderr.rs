//! Successful file writes must survive a failed diagnostic stream.

use std::fs;
use std::io;
use std::process::Stdio;

use anyhow::Result;

#[path = "support/cli_output.rs"]
mod cli_output;
use cli_output::command;

fn check_outputs(args: &[&str], message: &str, artifact: &str) -> Result<()> {
    let (read, write) = io::pipe()?;
    drop(read);
    let sinks = [
        ("closed pipe", Stdio::from(write)),
        #[cfg(target_os = "linux")]
        (
            "full device",
            Stdio::from(fs::OpenOptions::new().write(true).open("/dev/full")?),
        ),
        ("normal", Stdio::piped()),
    ];
    for (name, sink) in sinks {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("src"))?;
        fs::write(dir.path().join("src/main.rs"), "fn main() {}\n")?;
        fs::write(dir.path().join("tokmd.toml"), "")?;
        let output = command(dir.path(), args).stderr(sink).output()?;
        assert!(output.status.success(), "{name} {args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{name} {args:?}: {output:?}");
        if name == "normal" {
            assert!(
                String::from_utf8(output.stderr)?.contains(message),
                "{args:?}"
            );
        }
        let bytes = fs::read(dir.path().join(artifact))?;
        if artifact == ".tokeignore" {
            assert!(std::str::from_utf8(&bytes)?.contains("# .tokeignore"));
        }
        if artifact.ends_with(".json") {
            let json: serde_json::Value = serde_json::from_slice(&bytes)?;
            if artifact == "baseline.json" {
                assert!(json["metrics"].is_object());
            } else {
                assert_eq!(json["included_files"][0]["path"], "src/main.rs");
            }
        }
    }
    Ok(())
}

#[test]
fn handoff_survives_failed_stderr() -> Result<()> {
    check_outputs(
        &["handoff", "src", "--no-git", "--out-dir", "out"],
        "Wrote handoff bundle to",
        "out/manifest.json",
    )
}

#[test]
fn context_survives_failed_stderr() -> Result<()> {
    check_outputs(
        &["context", "src", "--no-git", "--output-dir", "out"],
        "Wrote bundle to",
        "out/manifest.json",
    )
}

#[cfg(feature = "analysis")]
#[test]
fn baseline_survives_failed_stderr() -> Result<()> {
    check_outputs(
        &["baseline", "src", "--output", "baseline.json"],
        "Baseline generated at",
        "baseline.json",
    )
}

#[test]
fn init_survives_failed_stderr() -> Result<()> {
    check_outputs(&["init", "--non-interactive"], "Initialized", ".tokeignore")
}

#[test]
fn broken_stderr_does_not_hide_a_real_file_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(".tokeignore");
    fs::write(&path, "user settings")?;
    let (read, write) = io::pipe()?;
    drop(read);
    fs::write(dir.path().join("tokmd.toml"), "")?;
    let args = ["init", "--non-interactive"];
    for (name, sink) in [("closed", Stdio::from(write)), ("normal", Stdio::piped())] {
        let output = command(dir.path(), &args).stderr(sink).output()?;
        assert_eq!(output.status.code(), Some(1));
        assert!(output.stdout.is_empty());
        if name == "normal" {
            let error = String::from_utf8(output.stderr)?;
            assert!(error.contains(".tokeignore already exists"), "{error}");
        }
        assert_eq!(fs::read(&path)?, b"user settings");
    }
    Ok(())
}
