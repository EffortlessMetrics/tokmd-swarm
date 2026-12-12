//! Exact duplicate grouping, full-file hashing and per-module density.

use std::collections::BTreeMap;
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

struct Entry<'a> {
    module: &'a str,
    bytes: u64,
    selected: Option<&'a Path>,
}

pub(crate) fn scan_duplicates(
    root: &Path,
    files: &[PathBuf],
    export: &ExportData,
    limits: &ContentLimits,
    warnings: &mut Vec<String>,
) -> Result<DuplicateReport> {
    let mut index = BTreeMap::new();
    for row in export.rows.iter().filter(|r| r.kind == FileKind::Parent) {
        index.insert(
            normalize_path(&row.path, root),
            Entry {
                module: &row.module,
                bytes: row.bytes as u64,
                selected: None,
            },
        );
    }

    let mut skipped = 0;
    for rel in files {
        let Ok(metadata) = std::fs::metadata(root.join(rel)) else {
            skipped += 1;
            continue;
        };
        // Git can list submodule directories and links to directories.
        // Only regular files contribute bytes or become hash candidates.
        if !metadata.is_file() {
            continue;
        }
        // Replace export estimates with sizes already obtained for grouping.
        // Assets outside the language inventory also contribute to density.
        let label = tokmd_io_port::validate_source_path(rel)?;
        let label = if cfg!(windows) {
            label.replace('\\', "/")
        } else {
            label.to_owned()
        };
        let entry = index.entry(label).or_insert(Entry {
            module: "(unknown)",
            bytes: 0,
            selected: None,
        });
        entry.bytes = metadata.len();
        entry.selected = Some(rel);
    }

    let groups = find_groups(root, &index, limits, &mut skipped, warnings);
    if skipped > 0 {
        warnings.push(format!(
            "exact duplicate scan skipped {skipped} unreadable or changed file(s)"
        ));
    }
    let density = density(&groups, &index);
    Ok(DuplicateReport {
        wasted_bytes: density.wasted_bytes,
        groups,
        strategy: "exact-blake3".to_string(),
        density: Some(density),
        near: None,
    })
}

fn find_groups(
    root: &Path,
    index: &BTreeMap<String, Entry<'_>>,
    limits: &ContentLimits,
    skipped: &mut usize,
    warnings: &mut Vec<String>,
) -> Vec<DuplicateGroup> {
    let mut budget = WholeFileBudget::new(limits.max_bytes, limits.max_file_bytes);
    let mut by_size: BTreeMap<u64, Vec<(&str, &Path)>> = BTreeMap::new();
    let mut oversized = 0;
    for (label, entry) in index {
        let Some(path) = entry.selected else {
            continue;
        };
        if limits
            .max_file_bytes
            .is_some_and(|limit| entry.bytes > limit)
        {
            oversized += 1;
        } else if entry.bytes > 0 {
            by_size.entry(entry.bytes).or_default().push((label, path));
        }
    }

    let mut groups = Vec::new();
    let mut limited = false;
    for (size, paths) in by_size {
        if paths.len() < 2 {
            continue;
        }
        // Later groups are larger. No pair can be compared once two files
        // of this size no longer fit. Within a size group, paths are sorted.
        if size > budget.remaining() / 2 {
            limited = true;
            break;
        }
        let mut by_hash: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for (label, rel) in paths {
            match budget.read(&root.join(rel), Some(size), hash_file_full) {
                Ok(Some(hash)) => by_hash.entry(hash).or_default().push(label),
                Ok(None) => {
                    limited = true;
                    break;
                }
                Err(_) => *skipped += 1,
            }
        }
        for (hash, files) in by_hash {
            if files.len() >= 2 {
                groups.push(DuplicateGroup {
                    hash,
                    bytes: size,
                    files: files.into_iter().map(str::to_owned).collect(),
                });
            }
        }
    }
    if oversized > 0
        && let Some(size) = limits.max_file_bytes
    {
        warnings.push(format!(
            "exact duplicate scan skipped {oversized} file(s) larger than max_file_bytes={size}"
        ));
    }
    if limited && let Some(max_bytes) = limits.max_bytes {
        warnings.push(format!("exact duplicate scan bounded by max_bytes={max_bytes}. Only complete files were compared"));
    }
    groups.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.hash.cmp(&b.hash)));
    groups
}

fn hash_file_full(reader: &mut dyn std::io::Read) -> std::io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(reader)?;
    Ok(hasher.finalize().to_hex().to_string())
}

fn fraction(wasted: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        round_f64(wasted as f64 / total as f64, 4)
    }
}

fn density(
    groups: &[DuplicateGroup],
    index: &BTreeMap<String, Entry<'_>>,
) -> DuplicationDensityReport {
    let mut modules = BTreeMap::new();
    let mut total_bytes = 0u64;
    for entry in index.values() {
        let row = modules
            .entry(entry.module)
            .or_insert_with(|| ModuleDuplicationDensityRow {
                module: entry.module.to_owned(),
                module_bytes: 0,
                duplicate_files: 0,
                duplicated_bytes: 0,
                wasted_files: 0,
                wasted_bytes: 0,
                density: 0.0,
            });
        row.module_bytes = row.module_bytes.saturating_add(entry.bytes);
        total_bytes = total_bytes.saturating_add(entry.bytes);
    }

    for group in groups {
        for (i, file) in group.files.iter().enumerate() {
            if let Some(row) = index
                .get(file)
                .and_then(|entry| modules.get_mut(entry.module))
            {
                row.duplicate_files += 1;
                row.duplicated_bytes += group.bytes;
                if i > 0 {
                    row.wasted_files += 1;
                    row.wasted_bytes += group.bytes;
                }
            }
        }
    }

    let mut by_module: Vec<_> = modules
        .into_values()
        .filter(|row| row.duplicate_files > 0)
        .map(|mut row| {
            row.density = fraction(row.wasted_bytes, row.module_bytes);
            row
        })
        .collect();
    by_module.sort_by(|a, b| {
        b.wasted_bytes
            .cmp(&a.wasted_bytes)
            .then_with(|| a.module.cmp(&b.module))
    });

    let wasted_bytes = by_module.iter().map(|row| row.wasted_bytes).sum();
    DuplicationDensityReport {
        duplicate_groups: groups.len(),
        duplicate_files: by_module.iter().map(|row| row.duplicate_files).sum(),
        duplicated_bytes: by_module.iter().map(|row| row.duplicated_bytes).sum(),
        wasted_bytes,
        wasted_pct_of_codebase: fraction(wasted_bytes, total_bytes),
        by_module,
    }
}
