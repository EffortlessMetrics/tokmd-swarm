//! Saved rows can identify individual local files, never the whole directory.
//! Leave the original inventory and signature intact. Only file-backed reports
//! need a normalized view of the available parent rows.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use tokmd_types::{ExportData, FileKind, FileRow};

use super::{AnalysisRequest, PresetPlan};

/// In a mixed export, only an unambiguous relative input can identify
/// a marker file on the replay host. A writer must also protect possible
/// local sources that are too ambiguous to use as markers.
#[derive(Default)]
pub struct SavedInputs {
    local: BTreeSet<PathBuf>,
    other: BTreeSet<PathBuf>,
    output_only: BTreeSet<PathBuf>,
}

impl SavedInputs {
    pub fn new(inputs: &[PathBuf]) -> Self {
        let mut names = Self::default();
        for input in inputs {
            let Ok(label) = tokmd_io_port::source_path_label(input) else {
                // An unknown prefix can overlap every row.
                names.other.insert(PathBuf::new());
                continue;
            };
            let relative = input.to_str().is_some_and(|path| {
                !path.is_empty()
                    && !path.starts_with(['/', '\\'])
                    && path.as_bytes().get(1) != Some(&b':')
                    && input
                        .components()
                        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
            });
            if relative {
                names.local.insert(label.into());
            } else {
                // A relative path through a parent directory is not a
                // marker source, but output could still replace that file.
                if !input.has_root() {
                    names.output_only.insert(PathBuf::from(&label));
                }
                names.other.insert(label.into());
            }
        }
        names
    }

    /// A possible local source must be protected from output replacement,
    /// even if a second input prevents us from reading its marker.
    pub fn may_be_local(&self, path: &Path) -> bool {
        self.other.is_empty()
            || path
                .ancestors()
                .any(|p| self.local.contains(p) || self.output_only.contains(p))
    }

    fn allows_marker(&self, path: &Path) -> bool {
        self.other.is_empty()
            || (path.ancestors().any(|p| self.local.contains(p))
                && !path.ancestors().any(|p| self.other.contains(p)))
    }
}

pub(super) struct Selection<'a> {
    /// Reuse the parent list unless a mixed scan or orphan language
    /// needs a separate ordered selection for generated-file markers.
    #[cfg(feature = "effort")]
    pub(super) marker_files: Option<Vec<PathBuf>>,
    pub(super) files: Vec<PathBuf>,
    pub(super) inventory: Cow<'a, ExportData>,
    pub(super) candidates: Option<ExportData>,
}

pub(super) fn select<'a>(
    root: &Path,
    export: &'a ExportData,
    original_paths: Option<SavedInputs>,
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
    let Some(inputs) = original_paths else {
        warnings.push("saved export lacks original relative file names. Rerun analysis on the source paths for file-backed reports".into());
        return None;
    };
    let markers_only = !inputs.other.is_empty();
    if markers_only {
        warnings.push("saved export lacks original relative file names for some inputs. Only unambiguous local files can supply generated-file markers. Rerun analysis on the source paths for file-backed reports".into());
        if !markers || inputs.local.is_empty() {
            return None;
        }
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
    let near = req.near_dup && !markers_only;
    let validate = if near { usize::MAX } else { limit };
    // A file that moved since export still contributes its saved estimate to
    // aggregate metrics. Never let near detection change their denominators.
    let mut parents = Parents::group(export);
    let inventory = if markers_only {
        // Filter before looking up files or spending a slot in max_files.
        parents.rows.retain(|path, _| inputs.allows_marker(path));
        Cow::Borrowed(export)
    } else {
        parents
            .normalized(export)
            .map_or(Cow::Borrowed(export), Cow::Owned)
    };
    let count = parents.rows.len();
    // A filtered export can keep several embedded languages but no
    // parent. Validate their shared path once, alongside actual parents.
    if markers {
        parents.include_orphans(export, &inputs);
    }
    let separate = markers_only || parents.rows.len() != count;
    parents.retain_local(&root, if markers_only { 0 } else { validate }, limit);
    parents.warn(warnings);

    // Near-duplicate selection filters and ranks the full set before capping.
    // The other enrichers take the first N available files in native order.
    if (plan.needs_files() || markers) && parents.rows.len() > limit {
        warnings.push(format!(
            "saved export has {} candidate files, exceeding max_files={limit}",
            parents.rows.len()
        ));
    }
    #[cfg(feature = "effort")]
    let marker_files = separate.then(|| parents.rows.keys().take(limit).cloned().collect());
    // Child paths never enter the inventory or near-duplicate candidates.
    if markers_only {
        parents.rows.clear();
    } else if separate {
        parents.rows.retain(|_, row| row.kind == FileKind::Parent);
    }
    if parents.rows.is_empty() {
        if !markers_only && parents.missing.is_empty() && (plan.needs_files() || near) {
            warnings.push("saved export has no local parent files".into());
        }
    } else if plan.assets || plan.deps || plan.license {
        warnings.push("saved export covers only listed source files. Scan the original paths to include assets, lockfiles and license texts outside the inventory".into());
    }
    let candidates = if near && parents.rows.len() < count {
        parents.normalized(export)
    } else {
        None
    };
    let files = parents.rows.into_keys().take(limit).collect();
    Some(Selection {
        #[cfg(feature = "effort")]
        marker_files,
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
    missing: BTreeSet<&'a str>,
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
                selected.missing.insert(&row.path);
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

    fn include_orphans(&mut self, export: &'a ExportData, inputs: &SavedInputs) {
        for row in export.rows.iter().filter(|row| row.kind == FileKind::Child) {
            if let Some(path) = relative_label(&row.path) {
                if inputs.allows_marker(&path) {
                    self.rows.entry(path).or_insert(row);
                }
            } else {
                self.missing.insert(&row.path);
            }
        }
    }

    fn retain_local(&mut self, root: &Path, parent_limit: usize, marker_limit: usize) {
        // Canonicalize each parent once. Checking the leaf without following
        // links keeps a moved label from reading data under another path.
        let mut parents = BTreeMap::new();
        let mut available = 0;
        let mut parent_files = 0;
        self.rows.retain(|path, row| {
            // An orphan uses a marker slot but cannot displace a parent
            // from the prefix used by other file-backed reports.
            let is_parent = row.kind == FileKind::Parent;
            if available >= marker_limit && (!is_parent || parent_files >= parent_limit) {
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
                parent_files += usize::from(is_parent);
            } else {
                self.missing.insert(&row.path);
            }
            matched
        });
    }

    fn warn(&self, warnings: &mut Vec<String>) {
        if !self.missing.is_empty() {
            warnings.push(format!("saved export could not match {} file(s) to local sources. Rerun analysis on the original source paths", self.missing.len()));
        }
        if self.repeated > 0 {
            warnings.push(format!("saved export has {} repeated parent row(s). File-backed reports count each path once", self.repeated));
        }
    }

    fn normalized(&self, export: &ExportData) -> Option<ExportData> {
        if !self.renamed && self.repeated == 0 && self.missing.is_empty() {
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
