use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use globset::{Glob, GlobSetBuilder};

use tokmd_analysis_types::NearDupScope;
use tokmd_types::{FileKind, FileRow};

use super::NearDupLimits;

pub(super) struct SelectedFiles<'a> {
    pub(super) files: Vec<&'a FileRow>,
    pub(super) eligible_files: usize,
    pub(super) files_skipped: usize,
    pub(super) excluded_by_pattern: usize,
    pub(super) max_file_bytes: u64,
}

/// Select parent files eligible for near-duplicate fingerprinting.
pub(super) fn select_files<'a>(
    root: &Path,
    input: impl Into<super::NearInput<'a>>,
    max_files: usize,
    limits: &NearDupLimits,
    exclude_patterns: &[String],
) -> Result<SelectedFiles<'a>> {
    let max_file_bytes = limits.max_file_bytes.unwrap_or(512_000);
    let glob_set = build_glob_set(exclude_patterns)?;

    let input = input.into();
    let mut files = Vec::new();
    let mut excluded_by_pattern = 0;
    for row in input
        .export
        .rows
        .iter()
        .filter(|row| row.kind == FileKind::Parent)
    {
        if glob_set.as_ref().is_some_and(|set| set.is_match(&row.path)) {
            excluded_by_pattern += 1;
            continue;
        }
        // FileRow.bytes can be an estimate. Filter on the real source before
        // capping and check the open file again before fingerprinting.
        let path = input.path(root, &row.path)?;
        let bytes = std::fs::metadata(path).map_or(row.bytes as u64, |metadata| metadata.len());
        if bytes <= max_file_bytes {
            files.push(row);
        }
    }

    files.sort_by(|a, b| b.code.cmp(&a.code).then_with(|| a.path.cmp(&b.path)));

    let eligible_files = files.len();
    let files_skipped = if files.len() > max_files {
        let skipped = files.len() - max_files;
        files.truncate(max_files);
        skipped
    } else {
        0
    };

    Ok(SelectedFiles {
        files,
        eligible_files,
        files_skipped,
        excluded_by_pattern,
        max_file_bytes,
    })
}

fn build_glob_set(patterns: &[String]) -> Result<Option<globset::GlobSet>> {
    if patterns.is_empty() {
        return Ok(None);
    }

    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(Glob::new(pattern)?);
    }
    Ok(Some(builder.build()?))
}

/// Process files in ranked order before grouping successful results by scope.
/// This keeps one shared byte allowance across modules and languages.
pub(super) fn partition_files<T>(
    files: &[&FileRow],
    scope: NearDupScope,
    mut visit: impl FnMut(usize, &FileRow) -> Option<T>,
) -> Vec<Vec<T>> {
    let mut map: BTreeMap<&str, Vec<T>> = BTreeMap::new();
    for (index, row) in files.iter().enumerate() {
        let Some(value) = visit(index, row) else {
            continue;
        };
        let key = match scope {
            NearDupScope::Global => "",
            NearDupScope::Module => &row.module,
            NearDupScope::Lang => &row.lang,
        };
        map.entry(key).or_default().push(value);
    }
    map.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokmd_types::ChildIncludeMode;
    use tokmd_types::ExportData;

    fn row(path: &str, module: &str, lang: &str, code: usize, bytes: usize) -> FileRow {
        FileRow {
            path: path.to_string(),
            lang: lang.to_string(),
            module: module.to_string(),
            code,
            comments: 0,
            blanks: 0,
            lines: code,
            bytes,
            tokens: code,
            kind: FileKind::Parent,
        }
    }

    fn export(rows: Vec<FileRow>) -> ExportData {
        ExportData {
            rows,
            module_roots: Vec::new(),
            module_depth: 1,
            children: ChildIncludeMode::Separate,
        }
    }

    #[test]
    fn select_files_sorts_by_code_then_path_and_caps_count() -> Result<()> {
        let export = export(vec![
            row("b.rs", "src", "Rust", 20, 100),
            row("a.rs", "src", "Rust", 20, 100),
            row("c.rs", "src", "Rust", 5, 100),
        ]);

        let dir = tempfile::tempdir()?;
        let selected = select_files(dir.path(), &export, 2, &NearDupLimits::default(), &[])?;

        assert_eq!(selected.eligible_files, 3);
        assert_eq!(selected.files_skipped, 1);
        assert_eq!(selected.files[0].path, "a.rs");
        assert_eq!(selected.files[1].path, "b.rs");
        Ok(())
    }

    #[test]
    fn select_files_excludes_patterns_before_capping() -> Result<()> {
        let export = export(vec![
            row("src/a.rs", "src", "Rust", 30, 100),
            row("vendor/a.rs", "vendor", "Rust", 25, 100),
            row("src/b.rs", "src", "Rust", 20, 100),
        ]);

        let dir = tempfile::tempdir()?;
        let selected = select_files(
            dir.path(),
            &export,
            1,
            &NearDupLimits::default(),
            &["vendor/**".to_string()],
        )?;

        assert_eq!(selected.excluded_by_pattern, 1);
        assert_eq!(selected.eligible_files, 2);
        assert_eq!(selected.files_skipped, 1);
        assert_eq!(selected.files[0].path, "src/a.rs");
        Ok(())
    }

    #[test]
    fn partition_files_groups_by_scope_deterministically() {
        let rows = [
            row("src/b.rs", "src", "Rust", 20, 100),
            row("tests/a.rs", "tests", "Rust", 20, 100),
            row("web/app.js", "web", "JavaScript", 20, 100),
        ];
        let files: Vec<&FileRow> = rows.iter().collect();

        assert_eq!(
            partition_files(&files, NearDupScope::Global, |i, _| Some(i)),
            vec![vec![0, 1, 2]]
        );
        assert_eq!(
            partition_files(&files, NearDupScope::Module, |i, _| Some(i)),
            vec![vec![0], vec![1], vec![2]]
        );
        assert_eq!(
            partition_files(&files, NearDupScope::Lang, |i, _| Some(i)),
            vec![vec![2], vec![0, 1]]
        );
    }
}
