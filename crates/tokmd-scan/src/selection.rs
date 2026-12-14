//! Reuse the scanner's validated file selection for live analysis.
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use super::{Languages, Result, ScanOptions};
use crate::path::ValidatedRoot;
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
    selected: SelectedFiles,
}

/// Native walk results before report labels are built. The syntax command
/// has its own path namespace and does not need a language inventory.
#[derive(Debug, Clone)]
pub struct SelectedFiles {
    paths: Vec<PathBuf>,
    // Store only explicit aliases, never a second copy of an entire tree.
    files: BTreeMap<PathBuf, PathBuf>,
    directories: BTreeMap<PathBuf, PathBuf>,
}

impl SelectedFiles {
    fn new(mut paths: Vec<PathBuf>, roots: &[ValidatedRoot], cwd: &Path) -> Self {
        let mut files = BTreeMap::new();
        let mut directories = BTreeMap::new();
        for root in roots {
            if cwd.join(root.input()) == root.canonical() {
                continue;
            }
            // The native selection is sorted before rebasing to caller names.
            let table = match paths.binary_search_by(|p| p.as_path().cmp(root.canonical())) {
                Ok(_) => &mut files,
                // A capped selection can omit even an explicitly named
                // file. Keep a directory alias only if it has a selected child.
                Err(i)
                    if paths
                        .get(i)
                        .is_some_and(|p| p.starts_with(root.canonical())) =>
                {
                    &mut directories
                }
                Err(_) => continue,
            };
            table.insert(caller_path(root.input()), root.canonical().to_owned());
        }
        for path in &mut paths {
            *path = caller_path(&super::roots::rebase_report_path(path, roots));
        }
        Self {
            paths,
            files,
            directories,
        }
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// Recover the target name for parser selection and generated-file
    /// policy without canonicalizing every file discovered under an alias.
    pub fn original_path<'a>(&'a self, path: &'a Path) -> Cow<'a, Path> {
        if let Some(file) = self.files.get(path) {
            return Cow::Borrowed(file);
        }
        if !self.directories.is_empty() {
            for parent in path.ancestors().skip(1) {
                if let Some(target) = self.directories.get(parent)
                    && let Ok(relative) = path.strip_prefix(parent)
                {
                    return Cow::Owned(target.join(relative));
                }
            }
        }
        Cow::Borrowed(path)
    }
}

impl AnalysisSelection {
    pub fn inputs(&self) -> &[PathBuf] {
        &self.inputs
    }

    pub fn files(&self) -> &[PathBuf] {
        self.selected.paths()
    }

    pub fn selected_files(&self) -> &SelectedFiles {
        &self.selected
    }

    pub fn sources(&self) -> &SourcePaths<'_> {
        &self.sources
    }

    /// A renamed manifest or license keeps its original type. Display the
    /// caller's alias even when the selected file has another name.
    pub fn original_name<'a>(&'a self, path: &'a Path) -> &'a Path {
        self.selected.files.get(path).map_or(path, PathBuf::as_path)
    }

    /// Includes selected spellings superseded by another root for the
    /// same file, so a manifest can still refer to either name.
    pub fn file_aliases(&self) -> impl Iterator<Item = (&Path, &Path)> {
        self.selected
            .files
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
        files,
    } = super::scan_native(paths, args, outputs, max_files, super::ScanMode::Host)?;
    super::rebase_report_paths(&mut languages, &roots);
    super::ensure_source_encoding(&languages)?;
    let root = std::env::current_dir()?;
    let selected = SelectedFiles::new(files, &roots, &root);
    let sources = SourcePaths::from_selection(&languages, selected.paths())?.into_owned();
    Ok(AnalysisScan {
        languages,
        root,
        selection: AnalysisSelection {
            inputs: paths.to_vec(),
            sources,
            selected,
        },
    })
}

/// Apply the native walk policy without opening files for line counting.
pub fn list_sources(paths: &[PathBuf], args: &ScanOptions) -> Result<SelectedFiles> {
    let scan = super::scan_native(paths, args, &[], None, super::ScanMode::ListOnly)?;
    Ok(SelectedFiles::new(
        scan.files,
        &scan.roots,
        &std::env::current_dir()?,
    ))
}

// Preserve absolute roots, aliases and '..' components. Remove repeated
// separators and '.' just as the exported labels do.
fn caller_path(path: &Path) -> PathBuf {
    path.components()
        .filter(|c| *c != Component::CurDir)
        .collect()
}
