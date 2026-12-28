//! Discover the analysis directories independently of the command under test.
use anyhow::{Context, Result};
use std::fs::DirEntry;
use std::path::Path;

pub fn directories(crates: &Path) -> Result<Vec<DirEntry>> {
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(crates).with_context(|| format!("read {}", crates.display()))? {
        let entry = entry.with_context(|| format!("list {}", crates.display()))?;
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with("tokmd-analysis")
        {
            let path = entry.path();
            if std::fs::metadata(&path)
                .with_context(|| format!("inspect {}", path.display()))?
                .is_dir()
            {
                dirs.push(entry);
            }
        }
    }
    dirs.sort_by_key(|entry| entry.file_name());
    Ok(dirs)
}
