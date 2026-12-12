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
    // Only explicit file aliases can change a leaf name. Avoid a second
    // path allocation for every ordinary file in a directory scan.
    renamed: BTreeMap<PathBuf, PathBuf>,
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
        self.renamed.get(path).map_or(path, PathBuf::as_path)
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
    let mut renamed = BTreeMap::new();
    for path in &mut files {
        let caller = super::roots::rebase_report_path(path, &roots);
        // Preserve absolute roots, aliases and '..' components. Remove
        // repeated separators and '.' just as the exported labels do.
        let label: PathBuf = caller
            .components()
            .filter(|c| *c != Component::CurDir)
            .collect();
        let original = std::mem::replace(path, label);
        if path.file_name() != original.file_name() {
            renamed.insert(path.clone(), original);
        }
    }
    let sources = SourcePaths::from_selection(&languages, &files)?.into_owned();
    Ok(AnalysisScan {
        languages,
        root: std::env::current_dir()?,
        selection: AnalysisSelection {
            inputs: paths.to_vec(),
            sources,
            files,
            renamed,
        },
    })
}
