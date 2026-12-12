//! Check-ignore reports must reach the consumer before returning a decision.

use super::{finish, tokmd};
use std::process::{Command, Stdio};

use anyhow::{Result, ensure};
use tempfile::TempDir;

struct Fixture(TempDir);

impl Fixture {
    fn new() -> Result<Self> {
        let fixture = Self(tempfile::tempdir()?);
        for (name, contents) in [
            ("tokmd.toml", ""),
            (".tokeignore", "ignored.rs\n"),
            ("ignored.rs", "fn ignored() {}\n"),
            ("keep.rs", "fn keep() {}\n"),
        ] {
            std::fs::write(fixture.0.path().join(name), contents)?;
        }
        Ok(fixture)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = tokmd(self.0.path(), &["check-ignore"]);
        command.args(args);
        command
    }

    fn writable(&self, args: &[&str], code: i32, stdout: &str) -> Result<()> {
        let output = finish(&mut self.command(args))?;
        ensure!(output.status.code() == Some(code), "{output:?}");
        ensure!(output.stdout == stdout.as_bytes(), "{output:?}");
        ensure!(output.stderr.is_empty(), "{output:?}");
        Ok(())
    }

    fn failed_sink(&self, args: &[&str], sink: impl Into<Stdio>) -> Result<()> {
        let output = finish(self.command(args).stdout(sink))?;
        let status = output.status;
        let stderr = String::from_utf8(output.stderr)?;
        ensure!(status.code() == Some(1), "{status:?}: {stderr}");
        ensure!(
            stderr.starts_with("Error: Failed to write check-ignore report to stdout:"),
            "{stderr}"
        );
        ensure!(!stderr.contains("panicked"), "{stderr}");
        Ok(())
    }
}

const CASES: &[(&[&str], i32, &str)] = &[
    (&["ignored.rs"], 0, "ignored.rs: ignored\n"),
    (
        &["-v", "ignored.rs"],
        0,
        "ignored.rs: ignored\n  .tokeignore: ignored.rs\n",
    ),
    (&["keep.rs"], 1, "keep.rs: not ignored\n"),
    (&["-v", "keep.rs"], 1, "keep.rs: not ignored\n"),
    (
        &["ignored.rs", "keep.rs"],
        1,
        "ignored.rs: ignored\nkeep.rs: not ignored\n",
    ),
];

#[test]
fn writable_reports_keep_literal_bytes_and_decision_exits() -> Result<()> {
    let fixture = Fixture::new()?;
    for (args, code, expected) in CASES {
        fixture.writable(args, *code, expected)?;
    }
    Ok(())
}

#[test]
fn closed_consumer_returns_io_error_then_identical_argv_recovers() -> Result<()> {
    let fixture = Fixture::new()?;
    for (args, code, expected) in CASES {
        // Close before spawn, independent of pipe capacity or scheduling.
        let (reader, writer) = std::io::pipe()?;
        drop(reader);
        fixture.failed_sink(args, writer)?;
        fixture.writable(args, *code, expected)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn full_sink_returns_io_error_then_identical_argv_recovers() -> Result<()> {
    let fixture = Fixture::new()?;
    for (args, code, expected) in CASES {
        fixture.failed_sink(
            args,
            std::fs::OpenOptions::new().write(true).open("/dev/full")?,
        )?;
        fixture.writable(args, *code, expected)?;
    }
    Ok(())
}
