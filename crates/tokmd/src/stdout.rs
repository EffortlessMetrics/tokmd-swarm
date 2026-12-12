//! Finish the CLI's output before returning success or a command-specific verdict.
//! The renderer owns the bytes (including any terminal newlines). Keep native
//! failures in the error chain so diagnostics can distinguish a closed consumer
//! from a failed network request.

#![deny(clippy::let_underscore_must_use)]

use anyhow::{Context, Result};
use std::io::{self, Write};

#[derive(Debug)]
pub(crate) struct Failure {
    operation: &'static str,
    artifact: &'static str,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Failed to {} {} to stdout",
            self.operation, self.artifact
        )
    }
}

pub(crate) fn writing(artifact: &'static str) -> Failure {
    Failure {
        operation: "write",
        artifact,
    }
}

pub(crate) fn flush(out: &mut impl Write, artifact: &'static str) -> Result<()> {
    out.flush().context(Failure {
        operation: "flush",
        artifact,
    })
}

pub(crate) fn emit<T>(
    artifact: &'static str,
    render: impl FnOnce(&mut io::StdoutLock<'_>) -> Result<T>,
) -> Result<T> {
    write_to(&mut io::stdout().lock(), artifact, render)
}

pub(crate) fn write_to<W: Write, T>(
    out: &mut W,
    artifact: &'static str,
    render: impl FnOnce(&mut W) -> Result<T>,
) -> Result<T> {
    let value = render(out).context(writing(artifact))?;
    flush(out, artifact)?;
    Ok(value)
}

pub(crate) fn bytes(artifact: &'static str, bytes: impl AsRef<[u8]>) -> Result<()> {
    emit(artifact, |out| Ok(out.write_all(bytes.as_ref())?))
}

pub(crate) fn line(artifact: &'static str, text: impl std::fmt::Display) -> Result<()> {
    emit(artifact, |out| Ok(writeln!(out, "{text}")?))
}

#[cfg(test)]
mod output_tests {
    use anyhow::{Context, Result, ensure};
    use std::io::{self, Write};

    fn write_output(out: &mut impl Write, payload: &[u8]) -> Result<()> {
        super::write_to(out, "report", |out| Ok(out.write_all(payload)?))
    }

    struct Writer {
        bytes: Vec<u8>,
        fail_at: Option<usize>,
        fail_flush: bool,
        flushes: usize,
    }

    impl Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.fail_at == Some(self.bytes.len()) {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            let Some(&byte) = bytes.first() else {
                return Ok(0);
            };
            self.bytes.push(byte);
            Ok(1)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            if self.fail_flush {
                Err(io::Error::other("flush rejected"))
            } else {
                Ok(())
            }
        }
    }

    fn writer(fail_at: Option<usize>, fail_flush: bool) -> Writer {
        Writer {
            bytes: Vec::new(),
            fail_at,
            fail_flush,
            flushes: 0,
        }
    }

    #[test]
    fn short_writes_preserve_bytes_and_flush() -> Result<()> {
        let mut out = writer(None, false);
        write_output(&mut out, b"{}\n")?;
        ensure!(
            out.bytes == b"{}\n",
            "short write lost output: {:?}",
            out.bytes
        );
        ensure!(out.flushes == 1, "output was not flushed once");
        Ok(())
    }

    #[test]
    fn initial_partial_and_newline_errors_keep_native_cause() -> Result<()> {
        for offset in [0, 1, 2] {
            let mut out = writer(Some(offset), false);
            let error = write_output(&mut out, b"{}\n")
                .err()
                .context("expected write failure")?;
            ensure!(
                error.to_string() == "Failed to write report to stdout",
                "{error:#}"
            );
            ensure!(
                error
                    .downcast_ref::<io::Error>()
                    .context("I/O cause")?
                    .kind()
                    == io::ErrorKind::BrokenPipe,
                "native I/O cause lost: {error:#}"
            );
            ensure!(crate::exit_code(&error) == 1, "incorrect I/O exit code");
            ensure!(
                out.bytes == b"{}\n".get(..offset).context("output prefix")?,
                "incorrect output prefix"
            );
            ensure!(out.flushes == 0, "flushed after a write failure");
        }
        Ok(())
    }

    #[test]
    fn flush_error_is_returned_after_complete_output() -> Result<()> {
        let mut out = writer(None, true);
        let error = write_output(&mut out, b"{}\n")
            .err()
            .context("expected flush failure")?;
        ensure!(
            error.to_string() == "Failed to flush report to stdout",
            "{error:#}"
        );
        let cause = error.downcast_ref::<io::Error>().context("I/O cause")?;
        ensure!(
            cause.kind() == io::ErrorKind::Other && cause.to_string() == "flush rejected",
            "native flush cause lost: {error:#}"
        );
        ensure!(crate::exit_code(&error) == 1, "incorrect flush exit code");
        ensure!(
            out.bytes == b"{}\n" && out.flushes == 1,
            "flush did not follow complete output"
        );
        Ok(())
    }
}
