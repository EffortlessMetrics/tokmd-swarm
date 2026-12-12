//! Exact duplicate grouping, full-file hashing and per-module density.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use tokmd_analysis_types::{
    DuplicateGroup, DuplicateReport, DuplicationDensityReport, ModuleDuplicationDensityRow,
    normalize_path,
};
use tokmd_scan::round_f64;
use tokmd_types::{ExportData, FileKind};

use super::{ContentLimits, whole_file::WholeFileBudget};

#[cfg(test)]
pub(crate) fn build_duplicate_report(
    root: &Path,
    files: &[PathBuf],
    export: &ExportData,
    limits: &ContentLimits,
) -> Result<DuplicateReport> {
    scan_duplicates(root, files, export, limits, &mut Vec::new())
}

pub(crate) fn scan_duplicates(
    root: &Path,
    files: &[PathBuf],
    export: &ExportData,
    limits: &ContentLimits,
    warnings: &mut Vec<String>,
) -> Result<DuplicateReport> {
    let mut budget = WholeFileBudget::new(limits.max_bytes, limits.max_file_bytes);
    let mut limited = false;
    let mut oversized = 0usize;
    let mut skipped = 0usize;
    let mut by_size: BTreeMap<u64, Vec<&PathBuf>> = BTreeMap::new();
    let size_limit = limits.max_file_bytes;

    for rel in files {
        let Ok(metadata) = std::fs::metadata(root.join(rel)) else {
            skipped += 1;
            continue;
        };
        let size = metadata.len();
        if size_limit.is_some_and(|limit| size > limit) {
            oversized += 1;
            continue;
        }
        by_size.entry(size).or_default().push(rel);
    }

    let mut path_to_module: BTreeMap<String, &str> = BTreeMap::new();
    let mut module_bytes: BTreeMap<&str, u64> = BTreeMap::new();
    for row in export.rows.iter().filter(|r| r.kind == FileKind::Parent) {
        let normalized = normalize_path(&row.path, root);
        path_to_module.insert(normalized, row.module.as_str());
        *module_bytes.entry(row.module.as_str()).or_insert(0) += row.bytes as u64;
    }

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    let mut wasted_bytes = 0u64;
    let mut duplicate_files = 0usize;
    let mut duplicated_bytes = 0u64;

    let mut module_duplicate_files: BTreeMap<&str, usize> = BTreeMap::new();
    let mut module_wasted_files: BTreeMap<&str, usize> = BTreeMap::new();
    let mut module_duplicated_bytes: BTreeMap<&str, u64> = BTreeMap::new();
    let mut module_wasted_bytes: BTreeMap<&str, u64> = BTreeMap::new();

    for (size, mut paths) in by_size {
        if paths.len() < 2 || size == 0 {
            continue;
        }
        // Later groups are larger. No pair can be compared once two files
        // of this size no longer fit.
        if size > budget.remaining() / 2 {
            limited = true;
            break;
        }
        if limits.max_bytes.is_some() {
            paths.sort_unstable();
        }
        let mut by_hash: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for rel in paths {
            match budget.read(&root.join(rel), Some(size), hash_file_full) {
                Ok(Some(hash)) => by_hash
                    .entry(hash)
                    .or_default()
                    .push(rel.to_string_lossy().replace('\\', "/")),
                Ok(None) => {
                    limited = true;
                    break;
                }
                Err(_) => skipped += 1,
            }
        }
        for (hash, mut files) in by_hash {
            if files.len() < 2 {
                continue;
            }
            files.sort();
            wasted_bytes += (files.len() as u64 - 1) * size;

            for (idx, file) in files.iter().enumerate() {
                let module = path_to_module.get(file).copied().unwrap_or("(unknown)");
                *module_duplicate_files.entry(module).or_default() += 1;
                *module_duplicated_bytes.entry(module).or_default() += size;
                duplicate_files += 1;
                duplicated_bytes += size;

                if idx > 0 {
                    *module_wasted_files.entry(module).or_default() += 1;
                    *module_wasted_bytes.entry(module).or_default() += size;
                }
            }

            groups.push(DuplicateGroup {
                hash,
                bytes: size,
                files,
            });
        }
    }

    if oversized > 0
        && let Some(size) = size_limit
    {
        warnings.push(format!(
            "exact duplicate scan skipped {oversized} file(s) larger than max_file_bytes={size}"
        ));
    }
    if limited && let Some(max_bytes) = limits.max_bytes {
        warnings.push(format!("exact duplicate scan bounded by max_bytes={max_bytes}. Only complete files were compared"));
    }
    if skipped > 0 {
        warnings.push(format!(
            "exact duplicate scan skipped {skipped} unreadable or changed file(s)"
        ));
    }
    groups.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.hash.cmp(&b.hash)));

    let mut modules: BTreeSet<&str> = BTreeSet::new();
    modules.extend(module_duplicate_files.keys().copied());
    modules.extend(module_wasted_files.keys().copied());

    let mut by_module: Vec<ModuleDuplicationDensityRow> = modules
        .into_iter()
        .map(|module| {
            let duplicate_files = module_duplicate_files.get(&module).copied().unwrap_or(0);
            let wasted_files = module_wasted_files.get(&module).copied().unwrap_or(0);
            let duplicated_bytes = module_duplicated_bytes.get(&module).copied().unwrap_or(0);
            let wasted_bytes = module_wasted_bytes.get(&module).copied().unwrap_or(0);
            let module_total = module_bytes.get(module).copied().unwrap_or(0);
            let density = if module_total == 0 {
                0.0
            } else {
                round_f64(wasted_bytes as f64 / module_total as f64, 4)
            };
            ModuleDuplicationDensityRow {
                module: module.to_string(),
                duplicate_files,
                wasted_files,
                duplicated_bytes,
                wasted_bytes,
                module_bytes: module_total,
                density,
            }
        })
        .collect();
    by_module.sort_by(|a, b| {
        b.wasted_bytes
            .cmp(&a.wasted_bytes)
            .then_with(|| a.module.cmp(&b.module))
    });

    let total_codebase_bytes: u64 = module_bytes.values().sum();
    let wasted_pct_of_codebase = if total_codebase_bytes == 0 {
        0.0
    } else {
        round_f64(wasted_bytes as f64 / total_codebase_bytes as f64, 4)
    };
    let density = DuplicationDensityReport {
        duplicate_groups: groups.len(),
        duplicate_files,
        duplicated_bytes,
        wasted_bytes,
        wasted_pct_of_codebase,
        by_module,
    };

    Ok(DuplicateReport {
        groups,
        wasted_bytes,
        strategy: "exact-blake3".to_string(),
        density: Some(density),
        near: None,
    })
}

fn hash_file_full(reader: &mut dyn std::io::Read) -> std::io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(reader)?;
    Ok(hasher.finalize().to_hex().to_string())
}
