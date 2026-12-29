//! Keep external ignore files out of tests with a known inventory.

use std::io;
use std::path::Path;
use tempfile::TempDir;

/// Retain the parent until the scan completes. Keep the override outside
/// the root so neither the walker nor a hidden-file scan can count it.
pub fn fixed_tree() -> io::Result<(TempDir, TempDir)> {
    fixed_tree_in(&std::env::temp_dir())
}

pub fn fixed_tree_in(base: &Path) -> io::Result<(TempDir, TempDir)> {
    let parent = TempDir::new_in(base)?;
    // Tokei's custom matches and Git rules are independent of .ignore.
    for rules in [".ignore", ".tokeignore", ".gitignore"] {
        std::fs::write(parent.path().join(rules), "!*\n")?;
    }
    let tree = TempDir::new_in(parent.path())?;
    Ok((parent, tree))
}
