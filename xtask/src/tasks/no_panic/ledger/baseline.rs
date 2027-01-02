//! Build the policy in a sibling directory and validate it before replacement.
//! Explicit exports to other locations remain portable schema 0.3 files.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use tempfile::TempDir;

use super::{DIRECTORY, INDEX_VERSION, SCHEMA_VERSION, package_file, package_name, read};

pub(in crate::tasks::no_panic) struct Baseline {
    split: bool,
    counts: BTreeMap<String, usize>,
    files: BTreeMap<String, String>,
}

fn header() -> String {
    format!(
        "# Approved panic-family entries. See docs/NO_PANIC_POLICY.md.\n\n\
         schema_version = \"{SCHEMA_VERSION}\"\n\n"
    )
}

impl Baseline {
    pub(in crate::tasks::no_panic) fn new(root: &Path, output: &Path) -> Result<Self> {
        let split = super::output::is_index(root, output)?;
        let parent = output.parent().context("missing ledger parent")?;
        fs::create_dir_all(parent)?;
        Ok(Self {
            split,
            counts: BTreeMap::new(),
            files: BTreeMap::new(),
        })
    }

    pub(in crate::tasks::no_panic) fn buffer(&mut self, source: &Path) -> Result<&mut String> {
        let name = if self.split {
            let package = super::source_package(source);
            let count = self.counts.entry(package.clone()).or_default();
            let name = package_file(&package, *count);
            ensure!(package_name(&name)? == package, "invalid package {package}");
            *count += 1;
            name
        } else {
            String::new()
        };
        Ok(self.files.entry(name).or_insert_with(header))
    }

    pub(in crate::tasks::no_panic) fn write(mut self, output: &Path) -> Result<()> {
        let parent = output.parent().context("missing ledger parent")?;
        if !self.split {
            let content = self.files.remove("").unwrap_or_else(header);
            let mut file = tempfile::NamedTempFile::new_in(parent)?;
            file.write_all(content.as_bytes())?;
            file.persist(output)?;
            return Ok(());
        }

        // Git omits empty directories. Keep one tracked page containing only
        // the schema so a checkout can validate an index with no exceptions.
        if self.files.is_empty() {
            self.files.insert(package_file("workspace", 0), header());
        }

        let stage = tempfile::Builder::new()
            .prefix(".no-panic-")
            .tempdir_in(parent)?;
        let parts = stage.path().join(DIRECTORY);
        fs::create_dir(&parts)?;
        let mut index = format!(
            "# File names are relative to policy/no-panic/. Entries keep schema 0.3.\n\
             schema_version = \"{INDEX_VERSION}\"\nparts = [\n"
        );
        for (name, content) in &self.files {
            let body = content.trim_end_matches('\n');
            fs::write(parts.join(name), format!("{body}\n"))?;
            index.push_str(&format!("    \"{name}\",\n"));
        }
        index.push_str("]\n");
        let staged = stage.path().join("index.toml");
        fs::write(&staged, index)?;
        let total: usize = self.counts.values().sum();
        ensure!(read(&staged)?.allow.len() == total, "incomplete baseline");
        install(output, stage)
    }
}

pub(super) fn install(output: &Path, stage: TempDir) -> Result<()> {
    let current = output.with_file_name(DIRECTORY);
    let pending = stage.path().join(DIRECTORY);
    let previous = stage.path().join("previous");
    let had_parts = current.try_exists()?;
    if had_parts || output.try_exists()? {
        // Refuse to replace a directory with unlisted files or symlinks.
        read(output)?;
    }
    if had_parts {
        fs::rename(&current, &previous)?;
    }
    let mut installed = false;
    let publish = fs::rename(&pending, &current).and_then(|()| {
        installed = true;
        fs::rename(stage.path().join("index.toml"), output)
    });
    if let Err(error) = publish {
        let rollback = restore(&current, &pending, &previous, installed, had_parts);
        if let Err(restore_error) = rollback {
            let saved = stage.keep();
            bail!(
                "install failed ({error}), rollback failed ({restore_error}), inspect {}",
                saved.display()
            );
        }
        return Err(error).context("install no-panic baseline");
    }
    Ok(())
}

fn restore(
    current: &Path,
    pending: &Path,
    previous: &Path,
    installed: bool,
    had_parts: bool,
) -> Result<()> {
    if installed {
        fs::rename(current, pending)?;
    }
    if had_parts {
        fs::rename(previous, current)?;
    }
    Ok(())
}
