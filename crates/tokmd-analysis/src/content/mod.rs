use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use tokmd_analysis_types::{ImportEdge, ImportReport, TodoReport, TodoTagRow};
use tokmd_types::{ExportData, FileKind, FileRow};

use tokmd_analysis_types::normalize_path;
use tokmd_scan::round_f64;

pub(crate) mod complexity;
mod duplicates;
pub(crate) mod io;
pub(crate) mod whole_file;

#[cfg(test)]
pub(crate) use duplicates::build_duplicate_report;
pub(crate) use duplicates::scan_duplicates;

const DEFAULT_MAX_FILE_BYTES: u64 = 128 * 1024;
const IMPORT_MAX_LINES: usize = 200;

#[derive(Debug, Clone, Copy)]
pub(crate) enum ImportGranularity {
    Module,
    File,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ContentLimits {
    pub max_bytes: Option<u64>,
    pub max_file_bytes: Option<u64>,
}

pub(crate) fn build_todo_report(
    root: &Path,
    files: &[PathBuf],
    limits: &ContentLimits,
    total_code: usize,
) -> Result<TodoReport> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let tags = ["TODO", "FIXME", "HACK", "XXX"];
    let mut total_bytes = 0u64;
    let max_total = limits.max_bytes;
    let per_file_limit = limits.max_file_bytes.unwrap_or(DEFAULT_MAX_FILE_BYTES) as usize;

    for rel in files {
        if max_total.is_some_and(|limit| total_bytes >= limit) {
            break;
        }
        let path = root.join(rel);
        let bytes = crate::content::io::read_head(&path, per_file_limit)?;
        total_bytes += bytes.len() as u64;
        let Some(text) = crate::content::io::as_text(&bytes) else {
            continue;
        };
        for (tag, count) in crate::content::io::count_delimited_tags(text, &tags) {
            *counts.entry(tag).or_insert(0) += count;
        }
    }

    let total: usize = counts.values().sum();
    let kloc = if total_code == 0 {
        0.0
    } else {
        total_code as f64 / 1000.0
    };
    let density = if kloc == 0.0 {
        0.0
    } else {
        round_f64(total as f64 / kloc, 2)
    };

    let mut tags: Vec<TodoTagRow> = counts
        .into_iter()
        .map(|(tag, count)| TodoTagRow { tag, count })
        .collect();
    tags.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.tag.cmp(&b.tag)));

    Ok(TodoReport {
        total,
        density_per_kloc: density,
        tags,
    })
}

pub(crate) fn build_import_report(
    root: &Path,
    files: &[PathBuf],
    export: &ExportData,
    granularity: ImportGranularity,
    limits: &ContentLimits,
) -> Result<ImportReport> {
    let mut map: BTreeMap<String, &FileRow> = BTreeMap::new();
    for row in export.rows.iter().filter(|r| r.kind == FileKind::Parent) {
        let key = normalize_path(&row.path, root);
        map.insert(key, row);
    }

    let mut edges: BTreeMap<(&str, String), usize> = BTreeMap::new();
    let mut total_bytes = 0u64;
    let max_total = limits.max_bytes;
    let per_file_limit = limits.max_file_bytes.unwrap_or(DEFAULT_MAX_FILE_BYTES) as usize;

    for rel in files {
        if max_total.is_some_and(|limit| total_bytes >= limit) {
            break;
        }
        let rel_str = rel.to_string_lossy().replace('\\', "/");
        let row = match map.get(&rel_str) {
            Some(r) => *r,
            None => continue,
        };
        if !crate::imports::supports_language(&row.lang) {
            continue;
        }
        let path = root.join(rel);
        let lines = match crate::content::io::read_lines(&path, IMPORT_MAX_LINES, per_file_limit) {
            Ok(lines) => lines,
            Err(_) => continue,
        };
        total_bytes += lines.iter().map(|l| l.len() as u64).sum::<u64>();
        let imports = crate::imports::parse_imports(&row.lang, &lines);
        if imports.is_empty() {
            continue;
        }
        let source = match granularity {
            ImportGranularity::Module => row.module.as_str(),
            ImportGranularity::File => row.path.as_str(),
        };
        for import in imports {
            let target = crate::imports::normalize_import_target(&import);
            let key = (source, target);
            *edges.entry(key).or_insert(0) += 1;
        }
    }

    let mut edge_rows: Vec<ImportEdge> = edges
        .into_iter()
        .map(|((from, to), count)| ImportEdge {
            from: from.to_string(),
            to,
            count,
        })
        .collect();
    edge_rows.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.from.cmp(&b.from))
            .then_with(|| a.to.cmp(&b.to))
    });

    Ok(ImportReport {
        granularity: match granularity {
            ImportGranularity::Module => "module".to_string(),
            ImportGranularity::File => "file".to_string(),
        },
        edges: edge_rows,
    })
}

#[cfg(test)]
#[path = "tests.rs"]
mod moved_tests;
