//! Saved rows can identify individual local files, never the whole directory.
//! Leave the original inventory and signature intact. Only file-backed reports
//! need a normalized view of the available parent rows.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use tokmd_types::{ExportData, FileKind, FileRow};

use super::{AnalysisRequest, PresetPlan};

pub(super) struct Selection<'a> {
    pub(super) files: Vec<PathBuf>,
    pub(super) inventory: Cow<'a, ExportData>,
    pub(super) candidates: Option<ExportData>,
}

pub(super) fn select<'a>(
    root: &Path,
    export: &'a ExportData,
    original_paths: bool,
    plan: &PresetPlan,
    req: &AnalysisRequest,
    warnings: &mut Vec<String>,
) -> Option<Selection<'a>> {
    #[cfg(feature = "effort")]
    let markers = req.effort.is_some();
    #[cfg(not(feature = "effort"))]
    let markers = false;
    if !plan.needs_files() && !req.near_dup && !markers {
        return None;
    }
    if !cfg!(feature = "walk") && plan.needs_files() {
        warnings.push(
            crate::grid::DisabledFeature::FileInventory
                .warning()
                .to_owned(),
        );
        return None;
    }
    if !original_paths {
        warnings.push("saved export lacks original relative file names. Rerun analysis on the source paths for file-backed reports".into());
        return None;
    }
    if req.limits.max_files == Some(0) {
        warnings.push("saved export file-backed reports disabled by max_files=0".into());
        return None;
    }
    let Ok(root) = root.canonicalize() else {
        warnings.push("saved export has no accessible source directory".into());
        return None;
    };

    let limit = req.limits.max_files.unwrap_or(usize::MAX);
    let validate = if req.near_dup { usize::MAX } else { limit };
    // A file that moved since export still contributes its saved estimate to
    // aggregate metrics. Never let near detection change their denominators.
    let mut parents = Parents::group(export);
    let inventory = parents
        .normalized(export)
        .map_or(Cow::Borrowed(export), Cow::Owned);
    let count = parents.rows.len();
    parents.retain_local(&root, validate);
    parents.warn(warnings);
    if parents.rows.is_empty() {
        if parents.missing == 0 {
            warnings.push("saved export has no local parent files".into());
        }
        return None;
    }
    if plan.assets || plan.deps || plan.license {
        warnings.push("saved export covers only listed source files. Scan the original paths to include assets, lockfiles and license texts outside the inventory".into());
    }

    // Near-duplicate selection filters and ranks the full set before capping.
    // The other enrichers take the first N available files in native order.
    if (plan.needs_files() || markers) && parents.rows.len() > limit {
        warnings.push(format!(
            "saved export has {} candidate files, exceeding max_files={limit}",
            parents.rows.len()
        ));
    }
    let candidates = if req.near_dup && parents.rows.len() < count {
        parents.normalized(export)
    } else {
        None
    };
    let files = parents.rows.into_keys().take(limit).collect();
    Some(Selection {
        files,
        inventory,
        candidates,
    })
}

#[derive(Default)]
struct Parents<'a> {
    rows: BTreeMap<PathBuf, &'a FileRow>,
    renamed: bool,
    repeated: usize,
    missing: usize,
}

impl<'a> Parents<'a> {
    fn group(export: &'a ExportData) -> Self {
        let mut selected = Self::default();
        for row in export
            .rows
            .iter()
            .filter(|row| row.kind == FileKind::Parent)
        {
            let Some(path) = relative_label(&row.path) else {
                selected.missing += 1;
                continue;
            };
            selected.renamed |= path.as_os_str() != std::ffi::OsStr::new(&row.path);
            selected
                .rows
                .entry(path)
                .and_modify(|prior| {
                    selected.repeated += 1;
                    if (row.path.len(), &row.path) < (prior.path.len(), &prior.path) {
                        *prior = row;
                    }
                })
                .or_insert(row);
        }
        selected
    }

    fn retain_local(&mut self, root: &Path, limit: usize) {
        // Canonicalize each parent once. Checking the leaf without following
        // links keeps a moved label from reading data under another path.
        let mut parents = BTreeMap::new();
        let mut available = 0;
        self.rows.retain(|path, _| {
            // Uninspected rows remain in the inventory, outside the selected
            // prefix. Near detection always requests the full candidate set.
            if available == limit {
                return true;
            }
            let parent = path.parent().unwrap_or(Path::new(""));
            let within_root = *parents.entry(parent.to_owned()).or_insert_with(|| {
                if parent.as_os_str().is_empty() {
                    return true;
                }
                let dir = root.join(parent);
                dir.canonicalize().is_ok_and(|physical| physical == dir)
            });
            let matched = within_root
                && root
                    .join(path)
                    .symlink_metadata()
                    .is_ok_and(|metadata| metadata.is_file());
            if matched {
                available += 1;
            } else {
                self.missing += 1;
            }
            matched
        });
    }

    fn warn(&self, warnings: &mut Vec<String>) {
        if self.missing > 0 {
            warnings.push(format!("saved export could not match {} parent file(s) to local sources. Rerun analysis on the original source paths", self.missing));
        }
        if self.repeated > 0 {
            warnings.push(format!("saved export has {} repeated parent row(s). File-backed reports count each path once", self.repeated));
        }
    }

    fn normalized(&self, export: &ExportData) -> Option<ExportData> {
        if !self.renamed && self.repeated == 0 && self.missing == 0 {
            return None;
        }
        let rows = self
            .rows
            .iter()
            .map(|(path, row)| FileRow {
                // Keys come exclusively from source_path_label on a Unicode row.
                path: path.to_str().unwrap_or(&row.path).to_owned(),
                ..(*row).clone()
            })
            .collect();
        Some(ExportData {
            rows,
            module_roots: export.module_roots.clone(),
            module_depth: export.module_depth,
            children: export.children,
        })
    }
}

pub(super) fn relative_label(label: &str) -> Option<PathBuf> {
    // Exporters use '/' for Windows separators. A literal Unix backslash
    // cannot identify a nested path when the receipt crosses platforms.
    // A colon inside a Windows filename selects an alternate stream.
    if cfg!(windows) && label.contains(['\\', ':']) {
        return None;
    }
    let path = Path::new(label);
    if !path
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    let normalized = tokmd_io_port::source_path_label(path).ok()?;
    (!normalized.is_empty()).then(|| PathBuf::from(normalized))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_never_select_windows_streams_or_reinterpret_unix_names() {
        for label in ["pkg/name:part.rs", r"pkg\name.rs"] {
            if cfg!(windows) {
                assert!(relative_label(label).is_none());
            } else {
                assert_eq!(relative_label(label).as_deref(), Some(Path::new(label)));
            }
        }
    }
}
