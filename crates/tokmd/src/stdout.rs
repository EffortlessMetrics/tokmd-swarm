//! Finish stdout before returning success or a command-specific verdict.
//! This cannot retract a prefix already delivered to the caller.

use anyhow::{Context, Result};
use std::io::{self, Write};

/// Send already-rendered bytes verbatim, including binary data and final LFs.
pub(crate) fn write(artifact: &str, bytes: &[u8]) -> Result<()> {
    write_to(&mut io::stdout().lock(), artifact, bytes)
}

fn write_to(out: &mut impl Write, artifact: &str, bytes: &[u8]) -> Result<()> {
    checked(out, artifact, |out| {
        out.write_all(bytes)?;
        Ok(())
    })
}

pub(crate) fn line(artifact: &str, value: impl std::fmt::Display) -> Result<()> {
    stream(artifact, |out| {
        writeln!(out, "{value}")?;
        Ok(())
    })
}

/// Keep streaming renderers bounded. Only return their result after flushing.
pub(crate) fn stream<T>(
    artifact: &str,
    emit: impl FnOnce(&mut Sink<io::StdoutLock<'_>>) -> Result<T>,
) -> Result<T> {
    checked(io::stdout().lock(), artifact, emit)
}

/// A renderer can read files while writing. Record only failures returned by
/// the sink, preserving the original error and any independent input context.
pub(crate) struct Sink<W> {
    inner: W,
    failure: Option<&'static str>,
}

impl<W: Write> Write for Sink<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let result = self.inner.write(bytes);
        // write_all retries Interrupted and reports WriteZero for zero progress.
        self.failure = match &result {
            Err(error) if error.kind() != io::ErrorKind::Interrupted => Some("write"),
            Ok(0) if !bytes.is_empty() => Some("write"),
            _ => None,
        };
        result
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.inner
            .write_all(bytes)
            .inspect_err(|_| self.failure = Some("write"))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner
            .flush()
            .inspect_err(|_| self.failure = Some("flush"))
    }
}

pub(crate) fn checked<W: Write, T>(
    out: W,
    artifact: &str,
    emit: impl FnOnce(&mut Sink<W>) -> Result<T>,
) -> Result<T> {
    let mut sink = Sink {
        inner: out,
        failure: None,
    };
    let value = emit(&mut sink).map_err(|error| match sink.failure {
        Some(operation) => error.context(format!("Failed to {operation} {artifact} to stdout")),
        None => error,
    })?;
    // A short SVG or binary response may still be buffered here. The
    // process-shutdown flush silently discards errors.
    sink.inner
        .flush()
        .with_context(|| format!("Failed to flush {artifact} to stdout"))?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Writer {
        bytes: Vec<u8>,
        fail_at: Option<(usize, io::ErrorKind)>,
        fail_flush: bool,
        flushes: usize,
    }

    impl Write for Writer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if let Some((offset, kind)) = self.fail_at
                && self.bytes.len() == offset
            {
                return Err(io::Error::new(kind, "write rejected"));
            }
            // Accept a single byte so a single unchecked write cannot pass.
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

    #[test]
    fn verbatim_output_handles_short_writes_and_reports_the_original_failure() -> Result<()> {
        let cases: &[(&str, &[u8])] = &[
            ("completions", b"# completions\ncomplete -c tokmd\n"),
            ("analysis output", b"MThd\0\xff"),
            ("badge SVG", b"<svg/>"),
            ("diff", b"{}\n"),
        ];
        for &(artifact, bytes) in cases {
            let mut out = Writer::default();
            write_to(&mut out, artifact, bytes)?;
            assert_eq!(out.bytes, bytes);
            assert_eq!(out.flushes, 1);
            for kind in [io::ErrorKind::BrokenPipe, io::ErrorKind::StorageFull] {
                for offset in 0..bytes.len() {
                    let mut out = Writer {
                        fail_at: Some((offset, kind)),
                        ..Writer::default()
                    };
                    let err = write_to(&mut out, artifact, bytes)
                        .err()
                        .context("expected write failure")?;
                    assert_eq!(
                        err.to_string(),
                        format!("Failed to write {artifact} to stdout")
                    );
                    let cause = err.downcast_ref::<io::Error>().context("I/O cause")?;
                    assert_eq!(cause.kind(), kind);
                    assert_eq!(cause.to_string(), "write rejected");
                    assert_eq!(crate::exit_code(&err), 1);
                    assert_eq!(out.bytes, bytes.get(..offset).context("written prefix")?);
                    assert_eq!(out.flushes, 0);
                }
            }

            let mut out = Writer {
                fail_flush: true,
                ..Writer::default()
            };
            let err = write_to(&mut out, artifact, bytes)
                .err()
                .context("expected flush failure")?;
            assert_eq!(
                err.to_string(),
                format!("Failed to flush {artifact} to stdout")
            );
            let cause = err.downcast_ref::<io::Error>().context("I/O cause")?;
            assert_eq!(cause.kind(), io::ErrorKind::Other);
            assert_eq!(cause.to_string(), "flush rejected");
            assert_eq!(crate::exit_code(&err), 1);
            assert_eq!(out.bytes, bytes);
            assert_eq!(out.flushes, 1);
        }
        Ok(())
    }
}
