//! Each content pass spends its own byte allowance in selected file order.

use std::path::Path;

use anyhow::Result;

use super::io;

pub(crate) const DEFAULT_MAX_FILE_BYTES: u64 = 128 * 1024;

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

    pub(crate) fn read_head(&mut self, path: &Path) -> Result<Vec<u8>> {
        let mut consumed = 0;
        let result = io::read_head_counted(path, self.limit(), &mut consumed);
        self.charge(consumed);
        result
    }

    pub(super) fn read_lines(&mut self, path: &Path, max_lines: usize) -> Result<Vec<String>> {
        let mut consumed = 0;
        let result = io::read_lines_counted(path, max_lines, self.limit(), &mut consumed);
        self.charge(consumed);
        result
    }
}
