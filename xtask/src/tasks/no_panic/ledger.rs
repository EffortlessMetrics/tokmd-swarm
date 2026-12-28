//! Read the checked-in package index and legacy portable allowlists.
//! Matching, expiry and ID allocation still run once over all entries.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use super::{AllowlistFile, SCHEMA_VERSION, normalize_path, owner_from_path};

mod baseline;
pub(super) mod output;
pub(super) use baseline::Baseline;

const INDEX_VERSION: &str = "0.4";
const DIRECTORY: &str = "no-panic";
const PAGE_SIZE: usize = 1_300;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    schema_version: String,
    parts: Vec<String>,
}

fn source_package(path: &Path) -> String {
    owner_from_path(&normalize_path(path).to_string_lossy())
}

fn package_name(name: &str) -> Result<&str> {
    let stem = name.strip_suffix(".toml").context("expected a TOML part")?;
    let package = if let Some((package, page)) = stem.split_once('.') {
        let number = page.parse::<usize>().context("invalid part number")?;
        ensure!(number >= 2 && number.to_string() == page, "invalid page");
        package
    } else {
        stem
    };
    let valid = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'-' | b'_');
    ensure!(
        !package.is_empty() && package.bytes().all(valid),
        "invalid no-panic part {name:?}"
    );
    Ok(package)
}

fn package_file(package: &str, offset: usize) -> String {
    let page = 1 + offset / PAGE_SIZE;
    if page == 1 {
        format!("{package}.toml")
    } else {
        format!("{package}.{page}.toml")
    }
}

fn parse_flat(content: &str, path: &Path) -> Result<AllowlistFile> {
    let parsed: AllowlistFile = toml::from_str(content)
        .with_context(|| format!("parse no-panic allowlist at {}", path.display()))?;
    ensure!(
        parsed.schema_version == SCHEMA_VERSION,
        "{} schema_version must be {SCHEMA_VERSION}, got {:?}",
        path.display(),
        parsed.schema_version
    );
    Ok(parsed)
}

fn verify_directory(directory: &Path, parts: &[String]) -> Result<()> {
    ensure!(
        fs::symlink_metadata(directory)?.is_dir(),
        "expected a real directory at {}",
        directory.display()
    );
    let mut expected = BTreeSet::new();
    for name in parts {
        package_name(name)?;
        ensure!(expected.insert(name.as_str()), "duplicate part {name}");
    }
    for item in fs::read_dir(directory)? {
        let item = item?;
        let name = item.file_name();
        let name = name.to_str().context("invalid no-panic filename")?;
        ensure!(
            item.file_type()?.is_file(),
            "expected a regular file {name}"
        );
        ensure!(expected.remove(name), "unlisted no-panic part {name}");
    }
    if let Some(name) = expected.first() {
        bail!("missing no-panic part {name}");
    }
    Ok(())
}

fn managed_parts_are_present(path: &Path) -> Result<bool> {
    let checked = path.file_name() == Some("no-panic-allowlist.toml".as_ref());
    let directory = path.with_file_name(DIRECTORY);
    Ok(checked && (directory.is_symlink() || directory.try_exists()?))
}

pub(super) fn missing(path: &Path) -> Result<bool> {
    if path.try_exists()? {
        return Ok(false);
    }
    ensure!(
        !path.is_symlink() && !managed_parts_are_present(path)?,
        "missing or dangling no-panic index at {}",
        path.display()
    );
    Ok(true)
}

pub(super) fn read(path: &Path) -> Result<AllowlistFile> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "expected a regular file at {}",
        path.display()
    );
    let content = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let directory = path.with_file_name(DIRECTORY);
    let Ok(index) = toml::from_str::<Index>(&content) else {
        ensure!(
            !managed_parts_are_present(path)?,
            "flat ledger would ignore {}",
            directory.display()
        );
        return parse_flat(&content, path);
    };
    ensure!(
        index.schema_version == INDEX_VERSION,
        "unsupported no-panic index schema {}",
        index.schema_version
    );
    verify_directory(&directory, &index.parts)?;

    let mut allow = Vec::new();
    for name in index.parts {
        let package = package_name(&name)?;
        let part = directory.join(&name);
        let entries = parse_flat(&fs::read_to_string(&part)?, &part)?;
        for entry in entries.allow {
            ensure!(
                source_package(Path::new(&entry.path)) == package,
                "entry {} belongs to another package in {name}",
                entry.id
            );
            allow.push(entry);
        }
    }
    // Preserve the diagnostic order of the original ledger, including IDs
    // allocated after a package's first contiguous run of entries.
    allow.sort_by_key(|entry| numeric_id(&entry.id));
    Ok(AllowlistFile {
        schema_version: SCHEMA_VERSION.to_string(),
        allow,
    })
}

pub(super) fn numeric_id(id: &str) -> Option<usize> {
    id.strip_prefix("panic-")?.parse().ok()
}

#[cfg(test)]
mod tests;
