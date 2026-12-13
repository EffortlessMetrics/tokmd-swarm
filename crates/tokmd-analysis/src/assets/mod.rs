use crate::analysis::file_label as asset_path;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use tokmd_analysis_types::{AssetCategoryRow, AssetFileRow, AssetReport};

mod dependencies;
pub(crate) use dependencies::build_dependency_report;

const ASSET_TOP_N: usize = 10;

/// Build aggregate asset inventory for files produced by a walk.
pub(crate) fn build_assets_report(root: &Path, files: &[PathBuf]) -> Result<AssetReport> {
    asset_report_with(files, |rel, _| {
        tokmd_scan::walk::file_size(root, rel).unwrap_or(0)
    })
}

/// A selected file can disappear or be replaced between the walk and this
/// pass. Keep its inventory row and mark the reported byte count as partial.
pub(crate) fn build_scanned_assets_report(
    files: &[PathBuf],
    warnings: &mut Vec<String>,
) -> Result<AssetReport> {
    asset_report_with(files, |path, label| {
        let reason = match path.metadata() {
            Ok(meta) if meta.is_file() => return meta.len(),
            Ok(_) => "not a regular file".to_owned(),
            Err(err) => err.to_string(),
        };
        warnings.push(format!(
            "asset size unavailable for {label} ({reason}, counted as 0 bytes)"
        ));
        0
    })
}

fn asset_report_with(
    files: &[PathBuf],
    mut size: impl FnMut(&Path, &str) -> u64,
) -> Result<AssetReport> {
    let mut categories: BTreeMap<&str, (usize, u64, BTreeSet<String>)> = BTreeMap::new();
    let mut top_files: Vec<AssetFileRow> = Vec::with_capacity(ASSET_TOP_N);
    let mut total_files = 0usize;
    let mut total_bytes = 0u64;

    for rel in files {
        let ext = rel
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ext.is_empty() {
            continue;
        }
        let category = match asset_category(&ext) {
            Some(cat) => cat,
            None => continue,
        };
        // Validate every path, including those outside the displayed top ten.
        let path = asset_path(rel)?;
        let bytes = size(rel, &path);
        total_files += 1;
        total_bytes += bytes;

        let entry = categories
            .entry(category)
            .or_insert((0, 0, BTreeSet::new()));
        entry.0 += 1;
        entry.1 += bytes;
        entry.2.insert(ext.clone());

        let index = top_files.partition_point(|row| {
            row.bytes > bytes || (row.bytes == bytes && row.path.as_str() <= path.as_ref())
        });
        if index < ASSET_TOP_N {
            if top_files.len() == ASSET_TOP_N {
                top_files.pop();
            }
            top_files.insert(
                index,
                AssetFileRow {
                    path: path.into_owned(),
                    bytes,
                    category: category.to_string(),
                    extension: ext,
                },
            );
        }
    }

    let mut category_rows: Vec<AssetCategoryRow> = categories
        .into_iter()
        .map(|(category, (files, bytes, exts))| AssetCategoryRow {
            category: category.to_string(),
            files,
            bytes,
            extensions: exts.into_iter().collect(),
        })
        .collect();

    category_rows.sort_by(|a, b| {
        b.bytes
            .cmp(&a.bytes)
            .then_with(|| a.category.cmp(&b.category))
    });

    Ok(AssetReport {
        total_files,
        total_bytes,
        categories: category_rows,
        top_files,
    })
}

fn asset_category(ext: &str) -> Option<&'static str> {
    match ext {
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "tiff" | "ico" => Some("image"),
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "mpeg" | "mpg" => Some("video"),
        "mp3" | "wav" | "flac" | "ogg" | "aac" | "m4a" => Some("audio"),
        "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" => Some("archive"),
        "exe" | "dll" | "so" | "dylib" | "bin" | "class" | "jar" => Some("binary"),
        "ttf" | "otf" | "woff" | "woff2" => Some("font"),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
