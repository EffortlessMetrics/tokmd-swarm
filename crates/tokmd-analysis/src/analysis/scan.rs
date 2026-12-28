//! Borrow only the actual reports from the live scan, including mixed roots.
//! A file ignored by the scanner can never become a competing source.
use std::borrow::Cow;
use std::path::{Path, PathBuf};

use tokmd_scan::__cli::SourcePaths;

pub(crate) struct Scan<'a> {
    pub(crate) cwd: &'a Path,
    pub(crate) inputs: &'a [PathBuf],
    sources: &'a SourcePaths<'a>,
}

impl<'a> Scan<'a> {
    pub(crate) fn new((cwd, inputs, sources): super::inventory::Live<'a>) -> Self {
        Self {
            cwd,
            inputs,
            sources,
        }
    }

    pub(crate) fn source<'p>(&'p self, label: &'p str) -> anyhow::Result<Cow<'p, Path>> {
        self.sources.resolve(label)
    }
}
