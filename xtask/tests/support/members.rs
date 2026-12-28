//! Read this repository's explicit workspace member paths, excluding comments and unrelated tables.
use anyhow::{Context, Result};
use std::path::Path;

pub fn explicit_members(root: &Path) -> Result<Vec<String>> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        workspace: Workspace,
    }
    #[derive(serde::Deserialize)]
    struct Workspace {
        members: Vec<String>,
    }

    let path = root.join("Cargo.toml");
    let source =
        std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    let manifest: Manifest =
        toml::from_str(&source).with_context(|| format!("parse {}", path.display()))?;
    Ok(manifest.workspace.members)
}
