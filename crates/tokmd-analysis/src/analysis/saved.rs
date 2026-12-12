//! Local replay only has the parent rows of an export. A sibling on disk
//! cannot become part of that inventory simply by being in the same tree.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

#[cfg(feature = "content")]
use tokmd_types::ExportData;
use tokmd_types::FileKind;

use super::{AnalysisRequest, Inventory, PresetPlan};

pub(super) fn select(
    inventory: &Inventory<'_>,
    original_paths: bool,
    plan: &PresetPlan,
    req: &AnalysisRequest,
    warnings: &mut Vec<String>,
) -> Option<Vec<PathBuf>> {
    if !plan.needs_files() && !req.near_dup {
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
        warnings.push("saved export lacks original file names. Rerun analysis on the source paths for file-backed reports".into());
        return None;
    }
    let Ok(root) = inventory.root.canonicalize() else {
        warnings.push("saved export has no accessible source directory".into());
        return None;
    };
    let paths: BTreeSet<_> = inventory
        .export
        .rows
        .iter()
        .filter(|row| row.kind == FileKind::Parent)
        .map(|row| Path::new(&row.path))
        .collect();
    let limit = req.limits.max_files.unwrap_or(paths.len());
    if paths.len() > limit {
        warnings.push(format!(
            "saved export has {} parent files, exceeding max_files={limit}",
            paths.len()
        ));
    }
    let mut selected = Vec::new();
    let mut missing = 0;
    for path in paths.into_iter().take(limit) {
        if local_file(&root, path) {
            selected.push(path.to_owned());
        } else {
            missing += 1;
        }
    }
    if missing > 0 {
        warnings.push(format!("saved export could not match {missing} parent file(s) to local sources. Rerun analysis on the original source paths"));
    }
    if selected.is_empty() {
        if missing == 0 {
            warnings.push("saved export has no selected local parent files".into());
        }
        return None;
    }
    if plan.assets || plan.deps || plan.license {
        warnings.push("saved export covers only listed source files. Scan the original paths to include assets, lockfiles and license texts outside the inventory".into());
    }
    Some(selected)
}

fn local_file(root: &Path, relative: &Path) -> bool {
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return false;
    }
    let path = root.join(relative);
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_file())
        && path
            .canonicalize()
            .is_ok_and(|actual| actual.starts_with(root))
}

/// Near-duplicate detection reads its input from the parent rows directly.
/// Narrow those candidates to exactly the same validated paths as other passes.
#[cfg(feature = "content")]
pub(super) fn candidates(export: &ExportData, paths: &[PathBuf]) -> ExportData {
    let rows = export
        .rows
        .iter()
        .filter(|row| {
            row.kind == FileKind::Parent
                && paths
                    .binary_search_by(|p| p.as_path().cmp(Path::new(&row.path)))
                    .is_ok()
        })
        .cloned()
        .collect();
    ExportData {
        rows,
        module_roots: export.module_roots.clone(),
        module_depth: export.module_depth,
        children: export.children,
    }
}
