//! Resolve writer-owned members inside directories that also contain inputs.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use tokmd_scan::__cli::DestinationError;

use crate::cli::RunArgs;
use crate::commands::run::RUN_OUTPUTS;

/// Both the directory and input roots have already been canonicalized.
/// Only a current run will replace required files or requested analysis.
pub(super) fn outputs(
    dir: &Path,
    roots: &[PathBuf],
    current: Option<&RunArgs>,
) -> Result<Vec<PathBuf>> {
    let mut outputs = Vec::new();
    for name in RUN_OUTPUTS {
        let path = dir.join(name);
        let Ok(metadata) = path.symlink_metadata() else {
            continue;
        };
        if name == crate::bundle_generation::STAGE {
            if metadata.is_dir() {
                outputs.push(path);
            }
            continue;
        }
        // An omitted report can be a source directory or a symlink. Never
        // canonicalize that link into an exclusion of the source it names.
        if !metadata.is_file() {
            continue;
        }
        let optional = matches!(name, "analysis.md" | "analysis.json");
        let writing = current.is_some_and(|args| !optional || args.analysis.is_some());
        // The existing leaf may have different case from the writer name.
        if roots.contains(&path.canonicalize()?) {
            ensure!(
                !writing,
                DestinationError(format!(
                    "Output {} is an explicit input. Choose a different run directory",
                    path.display()
                ))
            );
            continue;
        }
        if writing || !optional || prior_analysis(&path) {
            outputs.push(path);
        }
    }
    Ok(outputs)
}

/// The run index names only the required inventory. For unrequested reports
/// recognize the writer's header, without opening arbitrary-sized JSON bodies.
fn prior_analysis(path: &Path) -> bool {
    let Ok(file) = fs::File::open(path) else {
        return false;
    };
    let mut header = Vec::new();
    if file.take(512).read_to_end(&mut header).is_err() {
        return false;
    }
    let header = String::from_utf8_lossy(&header);
    if path.ends_with("analysis.md") {
        let heading = "# tokmd analysis\n\nPreset: `";
        return header.starts_with(heading)
            || (header.starts_with("> Redacted analysis ") && header.contains(heading));
    }
    header.starts_with("{\n  \"schema_version\": ")
        && header.contains("\n    \"name\": \"tokmd\",")
        && header.contains("\n  \"mode\": \"analysis\",")
}
