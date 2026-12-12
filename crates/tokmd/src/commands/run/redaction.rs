//! Keep run analysis on the same disclosure boundary as the exported rows.

use std::path::Path;

use anyhow::{Context, Result, bail};
use tokmd_types::RedactMode;

const PATHS: &str = "Redacted analysis uses the scan inventory only. File paths are hashed. Module names remain visible. File contents, Git history and name-based enrichment are omitted.";
const ALL: &str = "Redacted analysis uses the scan inventory only. File paths and module names are hashed. File contents, Git history and name-based enrichment are omitted.";

/// A new redacted scan must not appear to have refreshed an older analysis.
pub(super) fn check_retained_analysis(dir: &Path) -> Result<()> {
    for name in ["analysis.json", "analysis.md"] {
        let path = dir.join(name);
        match path.symlink_metadata() {
            Ok(_) => bail!(
                "The output directory contains an existing {name}. Use a fresh output directory or include --analysis to replace both analysis reports."
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(err).with_context(|| format!("Failed to inspect {}", path.display()));
            }
        }
    }
    Ok(())
}

pub(super) fn notice(mode: RedactMode) -> Option<&'static str> {
    match mode {
        RedactMode::None => None,
        RedactMode::Paths => Some(PATHS),
        RedactMode::All => Some(ALL),
    }
}
