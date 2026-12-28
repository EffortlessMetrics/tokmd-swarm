//! Read the workspace files used by both documentation test targets.
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};

pub fn workspace_root() -> Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask must be inside the workspace")
}

pub fn read_text(path: &str) -> Result<String> {
    fs::read_to_string(workspace_root()?.join(path)).with_context(|| format!("read {path}"))
}

pub fn read_json(path: &str) -> Result<serde_json::Value> {
    serde_json::from_str(&read_text(path)?).with_context(|| format!("parse {path}"))
}

pub fn read_const_u32(path: &str, name: &str) -> Result<u32> {
    let prefix = format!("pub const {name}: u32 = ");
    read_text(path)?
        .lines()
        .find_map(|line| line.trim().strip_prefix(&prefix))
        .with_context(|| format!("missing {name} in {path}"))?
        .trim_end_matches(';')
        .trim()
        .parse()
        .with_context(|| format!("invalid {name} in {path}"))
}

/// Match the constant column in the version table, skipping later prose mentions.
pub fn check_documented_version(path: &str, name: &str) -> Result<()> {
    let source = read_const_u32(path, name)?;
    let md = read_text("docs/SCHEMA.md")?;
    let label = format!("`{name}`");
    let mut versions = md.lines().filter_map(|line| {
        let mut cells = line.strip_prefix('|')?.split('|').map(str::trim);
        let version = cells.nth(1)?;
        (cells.next()? == label).then_some(version)
    });
    let documented: u32 = versions
        .next()
        .with_context(|| format!("missing {name} row in docs/SCHEMA.md"))?
        .parse()
        .with_context(|| format!("invalid {name} version in docs/SCHEMA.md"))?;
    ensure!(
        versions.next().is_none(),
        "duplicate {name} row in docs/SCHEMA.md"
    );
    ensure!(
        source == documented,
        "{name} differs between {path} ({source}) and docs/SCHEMA.md ({documented})"
    );
    Ok(())
}
