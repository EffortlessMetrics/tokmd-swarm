//! Each content pass spends its own byte allowance in selected file order.

use std::path::Path;

use anyhow::Result;

use super::io;

pub(crate) const DEFAULT_MAX_FILE_BYTES: u64 = 128 * 1024;

/// Only trust an incomplete trailing code point when the reader actually cut
/// the file. A malformed byte sequence or a NUL still rejects the whole sample.
pub(crate) struct SourceSample {
    bytes: Vec<u8>,
    clipped: bool,
}

impl SourceSample {
    pub(crate) fn as_text(&self) -> Option<&str> {
        io::as_text(&self.bytes).or_else(|| {
            if !self.clipped {
                return None;
            }
            let error = std::str::from_utf8(&self.bytes).err()?;
            if error.error_len().is_some() {
                return None;
            }
            io::as_text(self.bytes.get(..error.valid_up_to())?)
        })
    }

    pub(super) fn tag_text(&self) -> Option<&str> {
        let text = self.as_text()?;
        // A cut at the end of "TODO" in "TODO_app" is not a delimiter.
        Some(if self.clipped {
            io::trim_unconfirmed_tag(text)
        } else {
            text
        })
    }
}

pub(crate) struct ReadBudget {
    remaining: u64,
    per_file: u64,
}

impl ReadBudget {
    pub(crate) fn new(total: Option<u64>, per_file: u64) -> Self {
        Self {
            remaining: total.unwrap_or(u64::MAX),
            per_file,
        }
    }

    pub(crate) fn source(total: Option<u64>, per_file: Option<u64>) -> Self {
        Self::new(total, per_file.unwrap_or(DEFAULT_MAX_FILE_BYTES))
    }

    pub(crate) fn exhausted(&self) -> bool {
        self.remaining == 0 || self.per_file == 0
    }

    pub(crate) fn limit(&self) -> usize {
        usize::try_from(self.remaining.min(self.per_file)).unwrap_or(usize::MAX)
    }

    pub(crate) fn charge(&mut self, bytes: usize) {
        self.remaining = self.remaining.saturating_sub(bytes as u64);
    }

    fn read_sample<T>(
        &mut self,
        path: &Path,
        read: impl FnOnce(&Path, usize, &mut usize) -> Result<T>,
    ) -> Result<(T, bool)> {
        let limit = self.limit();
        let mut consumed = 0;
        let result = read(path, limit, &mut consumed);
        self.charge(consumed);
        let value = result?;
        let clipped = consumed == limit && path.metadata()?.len() > limit as u64;
        Ok((value, clipped))
    }

    pub(crate) fn read_source(&mut self, path: &Path) -> Result<SourceSample> {
        let (bytes, clipped) = self.read_sample(path, io::read_head_counted)?;
        Ok(SourceSample { bytes, clipped })
    }

    #[cfg(feature = "walk")]
    pub(crate) fn read_text(&mut self, path: &Path) -> Result<(String, bool)> {
        self.read_sample(path, io::read_text_counted)
    }

    pub(super) fn read_lines(&mut self, path: &Path, max_lines: usize) -> Result<Vec<String>> {
        let mut consumed = 0;
        let result = io::read_lines_counted(path, max_lines, self.limit(), &mut consumed);
        self.charge(consumed);
        result
    }
}
