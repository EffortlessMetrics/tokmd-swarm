//! File-row collection for model receipts.

use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::path::Path;

use tokei::{CodeStats, Config, Languages};
use tokmd_types::{ChildIncludeMode, FileKind, FileRow};

use crate::module_key::module_key_from_normalized;
use crate::native::{render_source_path, validated_prefix};
use crate::normalize_path;
use crate::sorting::sort_file_rows;

/// Simple heuristic: 1 token ~= 4 chars (bytes).
const CHARS_PER_TOKEN: usize = 4;
/// Conservative bytes-per-line estimate after `tokei` has already read each file.
const ESTIMATED_BYTES_PER_LINE: usize = 40;

#[derive(Default, Clone, Copy)]
struct Agg {
    code: usize,
    comments: usize,
    blanks: usize,
    bytes: usize,
    tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Key<'a> {
    path: String,
    source: &'a Path,
    lang: &'a str,
    kind: FileKind,
}

/// A logical in-memory file used to synthesize `FileRow`s without the host filesystem.
pub struct InMemoryRowInput<'a> {
    pub logical_path: &'a Path,
    pub bytes: &'a [u8],
}

impl<'a> InMemoryRowInput<'a> {
    #[must_use]
    pub fn new(logical_path: &'a Path, bytes: &'a [u8]) -> Self {
        Self {
            logical_path,
            bytes,
        }
    }
}

fn estimated_file_metrics(stats: &CodeStats) -> (usize, usize) {
    // `tokei` already read each file for LOC; avoid a redundant `fs::metadata`
    // syscall per report during row collection. Bytes/tokens remain heuristic
    // estimates aligned with `CHARS_PER_TOKEN`.
    let lines = stats.lines();
    let bytes = lines.saturating_mul(ESTIMATED_BYTES_PER_LINE);
    metrics_from_byte_len(bytes)
}

#[cfg(test)]
fn metrics_from_bytes(bytes: &[u8]) -> (usize, usize) {
    metrics_from_byte_len(bytes.len())
}

fn metrics_from_byte_len(bytes: usize) -> (usize, usize) {
    let tokens = bytes / CHARS_PER_TOKEN;
    (bytes, tokens)
}

mod detection;

#[inline]
fn insert_row<'a>(
    map: &mut BTreeMap<Key<'a>, (String, Agg)>,
    key: Key<'a>,
    module: String,
    stats: &CodeStats,
    bytes: usize,
    tokens: usize,
) {
    let entry = map.entry(key).or_insert_with(|| (module, Agg::default()));
    entry.1.code += stats.code;
    entry.1.comments += stats.comments;
    entry.1.blanks += stats.blanks;
    entry.1.bytes += bytes;
    entry.1.tokens += tokens;
}

/// Map iteration groups every contribution with the same exported label together.
/// Distinct native paths must never share a label, even across different languages.
fn rows_from_map<'a, E>(
    map: BTreeMap<Key<'a>, (String, Agg)>,
    collision: fn() -> Result<(), E>,
) -> Result<Vec<FileRow>, E> {
    let mut rows: Vec<FileRow> = Vec::with_capacity(map.len());
    let mut previous_source = None;
    for (key, (module, agg)) in map {
        if rows.last().is_some_and(|row| row.path == key.path)
            && previous_source != Some(key.source)
        {
            collision()?;
        }
        previous_source = Some(key.source);
        let lines = agg.code + agg.comments + agg.blanks;
        rows.push(FileRow {
            path: key.path,
            module,
            lang: key.lang.to_string(),
            kind: key.kind,
            code: agg.code,
            comments: agg.comments,
            blanks: agg.blanks,
            lines,
            bytes: agg.bytes,
            tokens: agg.tokens,
        });
    }
    sort_file_rows(&mut rows);
    Ok(rows)
}

fn reject_alias() -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "Distinct source paths have the same receipt path. Use a common scan root or change the strip prefix and retry",
    ))
}

/// Collect `FileRow`s directly from ordered in-memory inputs.
///
/// This path avoids host filesystem metadata and keeps logical paths intact,
/// which makes it suitable for browser/WASM callers.
///
/// This compatibility API accepts representable, unambiguous inputs. Use
/// [`try_collect_in_memory_file_rows`] to report encoding and label errors for arbitrary paths.
pub fn collect_in_memory_file_rows(
    inputs: &[InMemoryRowInput<'_>],
    module_roots: &[String],
    module_depth: usize,
    children: ChildIncludeMode,
    config: &Config,
) -> Vec<FileRow> {
    let Ok(rows) = collect_in_memory_file_rows_with(
        inputs,
        module_roots,
        module_depth,
        children,
        config,
        |path| {
            Ok::<_, Infallible>(
                render_source_path(path, None).unwrap_or_else(|_| normalize_path(path, None)),
            )
        },
        || Ok(()),
    );
    rows
}

/// Like [`collect_in_memory_file_rows`], rejecting unsupported source names and ambiguous labels
/// before returning any rows.
pub fn try_collect_in_memory_file_rows(
    inputs: &[InMemoryRowInput<'_>],
    module_roots: &[String],
    module_depth: usize,
    children: ChildIncludeMode,
    config: &Config,
) -> std::io::Result<Vec<FileRow>> {
    collect_in_memory_file_rows_with(
        inputs,
        module_roots,
        module_depth,
        children,
        config,
        |path| render_source_path(path, None),
        reject_alias,
    )
}

fn collect_in_memory_file_rows_with<E>(
    inputs: &[InMemoryRowInput<'_>],
    module_roots: &[String],
    module_depth: usize,
    children: ChildIncludeMode,
    config: &Config,
    label: impl Fn(&Path) -> Result<String, E>,
    collision: fn() -> Result<(), E>,
) -> Result<Vec<FileRow>, E> {
    let mut map = BTreeMap::new();

    for input in inputs {
        let path = label(input.logical_path)?;
        let Some(lang_type) = detection::language(input.logical_path, input.bytes, config) else {
            continue;
        };

        let module = module_key_from_normalized(&path, module_roots, module_depth);
        let stats = lang_type.parse_from_slice(input.bytes, config);
        let summary = stats.summarise();
        let (bytes, tokens) = estimated_file_metrics(&summary);

        if children == ChildIncludeMode::Separate {
            for (child_type, child_stats) in &stats.blobs {
                let child_summary = child_stats.summarise();
                insert_row(
                    &mut map,
                    Key {
                        path: path.clone(),
                        source: input.logical_path,
                        lang: child_type.name(),
                        kind: FileKind::Child,
                    },
                    module.clone(),
                    &child_summary,
                    0,
                    0,
                );
            }
        }

        insert_row(
            &mut map,
            Key {
                path,
                source: input.logical_path,
                lang: lang_type.name(),
                kind: FileKind::Parent,
            },
            module,
            &summary,
            bytes,
            tokens,
        );
    }

    rows_from_map(map, collision)
}

/// Collect per-file contributions, optionally including embedded language reports.
///
/// This returns one row per native source, language and kind. Reports for the same
/// tuple are aggregated. Different sources can have identical output labels when
/// the caller supplies an ambiguous prefix or names outside the UTF-8 contract.
///
/// This compatibility API accepts representable, unambiguous inputs. Use
/// [`try_collect_file_rows`] to report encoding and label errors for arbitrary paths.
pub fn collect_file_rows(
    languages: &Languages,
    module_roots: &[String],
    module_depth: usize,
    children: ChildIncludeMode,
    strip_prefix: Option<&Path>,
) -> Vec<FileRow> {
    let Ok(rows) = collect_file_rows_with(
        languages,
        module_roots,
        module_depth,
        children,
        |path| {
            Ok::<_, Infallible>(
                render_source_path(path, strip_prefix)
                    .unwrap_or_else(|_| normalize_path(path, strip_prefix)),
            )
        },
        || Ok(()),
    );
    rows
}

/// Like [`collect_file_rows`], rejecting unsupported source names and ambiguous labels
/// before returning any rows.
pub fn try_collect_file_rows(
    languages: &Languages,
    module_roots: &[String],
    module_depth: usize,
    children: ChildIncludeMode,
    strip_prefix: Option<&Path>,
) -> std::io::Result<Vec<FileRow>> {
    let strip_prefix = validated_prefix(strip_prefix)?;
    collect_file_rows_with(
        languages,
        module_roots,
        module_depth,
        children,
        |path| render_source_path(path, strip_prefix),
        reject_alias,
    )
}

fn collect_file_rows_with<E>(
    languages: &Languages,
    module_roots: &[String],
    module_depth: usize,
    children: ChildIncludeMode,
    label: impl Fn(&Path) -> Result<String, E>,
    collision: fn() -> Result<(), E>,
) -> Result<Vec<FileRow>, E> {
    let mut map = BTreeMap::new();

    // Parent reports
    for (lang_type, lang) in languages.iter() {
        for report in &lang.reports {
            let path = label(&report.name)?;
            let module = module_key_from_normalized(&path, module_roots, module_depth);
            let st = report.stats.summarise();
            let (bytes, tokens) = estimated_file_metrics(&st);
            insert_row(
                &mut map,
                Key {
                    path,
                    source: &report.name,
                    lang: lang_type.name(),
                    kind: FileKind::Parent,
                },
                module,
                &st,
                bytes,
                tokens,
            );
        }
    }

    if children == ChildIncludeMode::Separate {
        for lang in languages.values() {
            for (child_type, reports) in &lang.children {
                for report in reports {
                    let path = label(&report.name)?;
                    let module = module_key_from_normalized(&path, module_roots, module_depth);
                    let st = report.stats.summarise();
                    insert_row(
                        &mut map,
                        Key {
                            path,
                            source: &report.name,
                            lang: child_type.name(),
                            kind: FileKind::Child,
                        },
                        module,
                        &st,
                        0,
                        0,
                    );
                }
            }
        }
    }

    rows_from_map(map, collision)
}

/// Count parent files by native identity, without building or sorting file rows.
pub fn unique_parent_file_count(languages: &Languages) -> usize {
    languages
        .values()
        .flat_map(|language| &language.reports)
        .map(|report| report.name.as_path())
        .collect::<BTreeSet<_>>()
        .len()
}

pub fn unique_parent_file_count_from_rows(file_rows: &[FileRow]) -> usize {
    parent_paths_from_rows(file_rows).len()
}

pub(crate) fn parent_paths_from_rows(file_rows: &[FileRow]) -> BTreeSet<&str> {
    file_rows
        .iter()
        .filter(|row| row.kind == FileKind::Parent)
        .map(|row| row.path.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn estimated_file_metrics_derives_bytes_from_line_count() {
        let mut stats = CodeStats::new();
        stats.code = 10;
        stats.comments = 2;
        stats.blanks = 1;
        let (bytes, tokens) = estimated_file_metrics(&stats);
        assert_eq!(bytes, 13 * ESTIMATED_BYTES_PER_LINE);
        assert_eq!(tokens, bytes / CHARS_PER_TOKEN);
    }

    #[test]
    fn byte_metrics_use_floor_token_estimate() {
        assert_eq!(metrics_from_byte_len(0), (0, 0));
        assert_eq!(metrics_from_byte_len(12), (12, 3));
        assert_eq!(metrics_from_byte_len(15), (15, 3));
        assert_eq!(metrics_from_bytes(b"hello world!"), (12, 3));
    }

    #[test]
    fn collect_in_memory_rows_detects_env_shebang_without_extension() -> Result<(), &'static str> {
        let config = Config::default();
        let bytes = b"#!/usr/bin/env -S python3 -O\nprint('hello')\n";
        let input = InMemoryRowInput::new(Path::new("tools/greet"), bytes);

        let rows =
            collect_in_memory_file_rows(&[input], &[], 1, ChildIncludeMode::ParentsOnly, &config);

        assert_eq!(rows.len(), 1);
        let row = rows.first().ok_or("expected exactly 1 row")?;
        assert_eq!(row.path, "tools/greet");
        assert_eq!(row.module, "tools");
        assert_eq!(row.lang, "Python");
        assert_eq!(row.kind, FileKind::Parent);
        assert_eq!(row.bytes, row.lines * ESTIMATED_BYTES_PER_LINE);
        assert_eq!(row.tokens, row.bytes / CHARS_PER_TOKEN);
        assert!(row.code > 0);
        Ok(())
    }

    #[test]
    fn collect_in_memory_rows_aggregates_duplicate_path_language_kind() -> Result<(), &'static str>
    {
        let config = Config::default();
        let first = b"print('one')\n";
        let second = b"print('two')\n";
        let inputs = [
            InMemoryRowInput::new(Path::new("src/main.py"), first),
            InMemoryRowInput::new(Path::new("src/main.py"), second),
        ];

        let rows =
            collect_in_memory_file_rows(&inputs, &[], 1, ChildIncludeMode::ParentsOnly, &config);

        assert_eq!(rows.len(), 1);
        let row = rows.first().ok_or("expected exactly 1 row")?;
        assert_eq!(row.path, "src/main.py");
        assert_eq!(row.module, "src");
        assert_eq!(row.lang, "Python");
        assert_eq!(row.kind, FileKind::Parent);
        assert_eq!(row.bytes, row.lines * ESTIMATED_BYTES_PER_LINE);
        assert_eq!(row.tokens, row.bytes / CHARS_PER_TOKEN);
        assert_eq!(row.lines, row.code + row.comments + row.blanks);
        Ok(())
    }
}
