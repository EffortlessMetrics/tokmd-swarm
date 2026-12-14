//! Byte accounting for comparisons that require a complete file. A sampled
//! prefix must never be used as a full-file digest or fingerprint.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub(crate) struct WholeFileBudget {
    total: u64,
    per_file: u64,
    used: u64,
}

impl WholeFileBudget {
    pub(crate) fn new(total: Option<u64>, per_file: Option<u64>) -> Self {
        Self {
            total: total.unwrap_or(u64::MAX),
            per_file: per_file.unwrap_or(u64::MAX),
            used: 0,
        }
    }

    pub(crate) fn used(&self) -> u64 {
        self.used
    }

    pub(crate) fn remaining(&self) -> u64 {
        self.total.saturating_sub(self.used)
    }

    /// Return None when the file cannot fit. Check the open handle before and
    /// after reading, and cap the descriptor even if the file grows mid-read.
    pub(crate) fn read<T>(
        &mut self,
        path: &Path,
        expected_size: Option<u64>,
        read: impl FnOnce(&mut dyn Read) -> io::Result<T>,
    ) -> io::Result<Option<T>> {
        let available = self.remaining().min(self.per_file);
        if available == 0 || expected_size.is_some_and(|size| size > available) {
            return Ok(None);
        }
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        let size = metadata.len();
        if !metadata.is_file() || expected_size.is_some_and(|expected| expected != size) {
            return Err(io::Error::other("file changed before duplicate comparison"));
        }
        if size > available {
            return Ok(None);
        }

        let mut reader = (&file).take(size);
        let result = read(&mut reader);
        self.used += size - reader.limit();
        let output = result?;
        if reader.limit() != 0 || file.metadata()?.len() != size {
            return Err(io::Error::other("incomplete duplicate comparison"));
        }
        Ok(Some(output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn whole_file_budget_rejects_short_reads_and_changes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("sample");
        std::fs::write(&path, b"abcd")?;
        let mut budget = WholeFileBudget::new(Some(6), None);
        assert!(budget.read(&path, Some(3), |_| Ok(())).is_err());
        assert_eq!(budget.used(), 0);
        assert!(
            budget
                .read(&path, None, |r| r.read_exact(&mut [0; 2]))
                .is_err()
        );
        assert_eq!(budget.used(), 2);
        let mut bytes = Vec::new();
        let changed = budget.read(&path, Some(4), |reader| {
            std::fs::OpenOptions::new()
                .append(true)
                .open(&path)?
                .write_all(b"extra")?;
            reader.read_to_end(&mut bytes)
        });
        assert!(changed.is_err());
        assert_eq!(bytes, b"abcd");
        assert_eq!(budget.used(), 6);
        assert_eq!(
            budget.read(&dir.path().join("absent"), None, |_| Ok(()))?,
            None
        );
        Ok(())
    }
}
