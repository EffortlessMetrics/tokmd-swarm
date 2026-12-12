//! Reuse the scanner's validated file selection for live analysis.
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use super::{Languages, Result, ScanOptions};
use crate::sources::SourcePaths;

/// Inventory and file selection use the same roots and exclusions.
pub struct AnalysisScan {
    pub languages: Languages,
    pub root: PathBuf,
    pub selection: AnalysisSelection,
}

/// Retain only the requested prefix for file-backed reports. Git and
/// near-duplicate ranking use the source names of all language reports.
#[derive(Debug, Clone)]
pub struct AnalysisSelection {
    inputs: Vec<PathBuf>,
    sources: SourcePaths<'static>,
    files: Vec<PathBuf>,
    // Keep only explicit file aliases. A directory scan needs no extra
    // per-file allocation, even when its input is a directory symlink.
    aliases: BTreeMap<PathBuf, PathBuf>,
}

impl AnalysisSelection {
    pub fn inputs(&self) -> &[PathBuf] {
        &self.inputs
    }

    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    pub fn sources(&self) -> &SourcePaths<'_> {
        &self.sources
    }

    /// A renamed manifest or license keeps its original type. Display the
    /// caller's alias even when the selected file has another name.
    pub fn original_name<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.aliases.get(path).map_or(path, PathBuf::as_path)
    }

    /// Includes selected spellings superseded by another root for the
    /// same file, so a manifest can still refer to either name.
    pub fn file_aliases(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.aliases
            .iter()
            .map(|(label, source)| (label.as_path(), source.as_path()))
    }

    pub fn license_candidates(&self, files: &[PathBuf]) -> crate::walk::LicenseCandidates {
        crate::walk::license_candidates_by(files, |path| self.original_name(path))
    }
}

pub fn scan_for_analysis(
    paths: &[PathBuf],
    args: &ScanOptions,
    max_files: Option<usize>,
    outputs: &[&Path],
) -> Result<AnalysisScan> {
    let super::NativeScan {
        mut languages,
        roots,
        mut files,
    } = super::scan_native(paths, args, outputs, max_files, super::Origin::Host)?;
    super::rebase_report_paths(&mut languages, &roots);
    super::ensure_source_encoding(&languages)?;
    let root = std::env::current_dir()?;
    let aliases = roots
        .iter()
        .filter(|entry| {
            root.join(entry.input()) != entry.canonical()
                && files
                    .binary_search_by(|file| file.as_path().cmp(entry.canonical()))
                    .is_ok()
        })
        .map(|entry| (caller_path(entry.input()), entry.canonical().to_path_buf()))
        .collect();
    for path in &mut files {
        let caller = super::roots::rebase_report_path(path, &roots);
        *path = caller_path(&caller);
    }
    let sources = SourcePaths::from_selection(&languages, &files)?.into_owned();
    Ok(AnalysisScan {
        languages,
        root,
        selection: AnalysisSelection {
            inputs: paths.to_vec(),
            sources,
            files,
            aliases,
        },
    })
}

// Preserve absolute roots, aliases and '..' components. Remove repeated
// separators and '.' just as the exported labels do.
fn caller_path(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| *c != Component::CurDir)
        .collect()
}
