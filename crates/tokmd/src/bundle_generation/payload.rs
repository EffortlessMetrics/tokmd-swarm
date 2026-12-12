//! Measure rendered streams and independently verify the staged bytes.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use super::{StagedWriter, boundary};

/// Count and hash the bytes accepted from the renderer. Staging verifies
/// the actual file independently before it can replace a public payload.
pub(crate) struct PayloadWriter<'a> {
    output: BufWriter<StagedWriter<'a>>,
    hasher: blake3::Hasher,
    bytes: u64,
}

impl<'a> PayloadWriter<'a> {
    pub(crate) fn create(path: &'a Path) -> io::Result<Self> {
        Ok(Self {
            output: BufWriter::new(StagedWriter::create(path)?),
            hasher: blake3::Hasher::new(),
            bytes: 0,
        })
    }

    pub(crate) fn finish(mut self) -> io::Result<(u64, String)> {
        self.flush()?;
        let digest = self.hasher.finalize().to_hex().to_string();
        boundary("hash", self.output.get_ref().path)?;
        Ok((self.bytes, digest))
    }
}

impl Write for PayloadWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.output.write(buf)?;
        let accepted = buf
            .get(..n)
            .ok_or_else(|| io::Error::other("invalid payload write count"))?;
        self.hasher.update(accepted);
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

pub(crate) fn hash_file(path: &Path) -> io::Result<(u64, String)> {
    let mut hasher = blake3::Hasher::new();
    let len = io::copy(&mut File::open(path)?, &mut hasher)?;
    let digest = hasher.finalize().to_hex().to_string();
    boundary("verify hash", path)?;
    Ok((len, digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_matches_empty_small_and_multi_buffer_payloads() -> io::Result<()> {
        let tmp = tempfile::tempdir()?;
        for len in [0, 1, 8191, 8192, 8193, 16385, 131073] {
            let path = tmp.path().join(len.to_string());
            let expected: Vec<_> = (0..len).map(|index| (index % 251) as u8).collect();
            let mut writer = PayloadWriter::create(&path)?;
            for part in expected.chunks(577) {
                writer.write_all(part)?;
            }
            let measured = writer.finish()?;
            assert_eq!(measured.0, expected.len() as u64);
            assert_eq!(measured.1, blake3::hash(&expected).to_hex().as_str());
            assert_eq!(std::fs::read(&path)?, expected);
            assert_eq!(hash_file(&path)?, measured);
        }
        Ok(())
    }
}
