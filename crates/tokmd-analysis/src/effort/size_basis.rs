use std::collections::{BTreeMap, BTreeSet};

use super::classify::{ClassKind, FileKind, classify_row, load_gitattributes, tag_name};
use crate::analysis::Inventory;
use tokmd_analysis_types::normalize_path;
use tokmd_analysis_types::{EffortSizeBasis, EffortTagSizeRow};
use tokmd_types::{FileKind as RowKind, FileRow};

#[derive(Debug)]
pub struct SizeBasisResult {
    pub basis: EffortSizeBasis,
    pub source_confidence: f64,
}

// Parents already include their embedded languages. A filtered export
// can retain several child rows without their parent, in any order.
// Index only paths with children so parent-only scans need no extra storage.
fn orphan_paths(rows: &[FileRow]) -> BTreeSet<&str> {
    let mut paths: BTreeSet<_> = rows
        .iter()
        .filter(|row| row.kind == RowKind::Child)
        .map(|row| row.path.as_str())
        .collect();
    if !paths.is_empty() {
        for row in rows.iter().filter(|row| row.kind == RowKind::Parent) {
            paths.remove(row.path.as_str());
        }
    }
    paths
}

pub(super) fn build_size_basis(inventory: &Inventory<'_>) -> anyhow::Result<SizeBasisResult> {
    let attributes_root = inventory.attributes_root;
    let rules = load_gitattributes(attributes_root);
    let physical_root = std::cell::OnceCell::new();
    let mut total_lines = 0usize;
    let mut generated_lines = 0usize;
    let mut vendored_lines = 0usize;
    let mut by_tag: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut unknown_lines = 0usize;

    let orphans = orphan_paths(&inventory.export.rows);
    for row in &inventory.export.rows {
        if row.kind == RowKind::Child && !orphans.contains(row.path.as_str()) {
            continue;
        }
        let source = inventory.marker_path(&row.path)?;
        let file = source.as_deref().map(|path| inventory.root.join(path));
        let anchored = inventory.roots.checked(&row.path)?;
        let shared = if rules.is_empty() {
            None
        } else {
            file.as_deref()
                .and_then(|p| inventory.roots.shared_target(p))
        };
        let normalized = if let Some(target) = shared {
            let root = physical_root.get_or_init(|| {
                attributes_root
                    .canonicalize()
                    .unwrap_or_else(|_| attributes_root.to_owned())
            });
            // Outside the rules directory use the stable scan name, so
            // patterns cannot accidentally match a host directory.
            match target.strip_prefix(root) {
                Ok(relative) => relative.to_string_lossy().replace('\\', "/"),
                Err(_) => anchored.trim_start_matches('/').to_owned(),
            }
        } else {
            match file
                .as_deref()
                .and_then(|p| p.strip_prefix(attributes_root).ok())
            {
                Some(relative) => relative.to_string_lossy().replace('\\', "/"),
                None => normalize_path(&row.path, attributes_root),
            }
        };
        let (class, tag) = classify_row(
            attributes_root,
            &normalized,
            &rules,
            &anchored,
            row,
            file.as_deref(),
        );

        let code = row.code;
        total_lines = total_lines.saturating_add(code);

        let mut authored = code;
        let mut warning: Option<String> = None;

        let generated = matches!(class, ClassKind::Generated);
        let vendored = matches!(class, ClassKind::Vendored);
        if generated {
            generated_lines = generated_lines.saturating_add(code);
            authored = 0;
        }
        if vendored {
            vendored_lines = vendored_lines.saturating_add(code);
            authored = 0;
        }

        if class == ClassKind::Unknown {
            unknown_lines = unknown_lines.saturating_add(code);
            if code > 0 {
                warning = Some("heuristic-only classification used".to_string());
            }
        }

        if class == ClassKind::Unknown && matches!(tag, FileKind::Generated | FileKind::Vendored) {
            unknown_lines = unknown_lines.saturating_sub(code);
        }

        if generated {
            accumulate_tag(&mut by_tag, "generated", code, authored);
        } else if vendored {
            accumulate_tag(&mut by_tag, "vendored", code, authored);
        } else {
            let tag_name = tag_name(&tag);
            accumulate_tag(&mut by_tag, tag_name, code, authored);
        }

        let _ = warning;
    }

    let authored_lines = total_lines.saturating_sub(generated_lines + vendored_lines);
    let kloc_total = (total_lines as f64) / 1000.0;
    let kloc_authored = (authored_lines as f64) / 1000.0;

    let generated_pct = ratio(generated_lines, total_lines);
    let vendored_pct = ratio(vendored_lines, total_lines);

    let by_tag_rows = by_tag
        .into_iter()
        .map(|(tag, (lines, authored))| EffortTagSizeRow {
            tag,
            lines,
            authored_lines: authored,
            pct_of_total: ratio(lines, total_lines),
        })
        .collect::<Vec<_>>();

    let confidence_from_rules = if !rules.is_empty() { 0.75 } else { 0.55 };

    let confidence_heuristic = if total_lines == 0 {
        0.0
    } else {
        1.0 - (unknown_lines as f64) / (total_lines as f64)
    };
    let classification_confidence =
        ((0.4 * confidence_from_rules) + (0.6 * confidence_heuristic)).clamp(0.0, 1.0);

    let warnings = if unknown_lines > 0 {
        vec!["heuristic classification used for some files".to_string()]
    } else {
        Vec::new()
    };

    let basis = EffortSizeBasis {
        total_lines,
        authored_lines,
        generated_lines,
        vendored_lines,
        kloc_total,
        kloc_authored,
        generated_pct,
        vendored_pct,
        classification_confidence: if classification_confidence >= 0.75 {
            tokmd_analysis_types::EffortConfidenceLevel::High
        } else if classification_confidence >= 0.55 {
            tokmd_analysis_types::EffortConfidenceLevel::Medium
        } else {
            tokmd_analysis_types::EffortConfidenceLevel::Low
        },
        warnings,
        by_tag: by_tag_rows,
    };

    Ok(SizeBasisResult {
        basis,
        source_confidence: classification_confidence,
    })
}

fn accumulate_tag(
    map: &mut BTreeMap<String, (usize, usize)>,
    tag: &str,
    lines: usize,
    authored: usize,
) {
    let entry = map.entry(tag.to_string()).or_insert((0, 0));
    entry.0 = entry.0.saturating_add(lines);
    entry.1 = entry.1.saturating_add(authored);
}

fn ratio(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        (num as f64) / (den as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    use std::env;
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};
    use tempfile::tempdir;
    use tokmd_types::ExportData;

    static CWD_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    struct RestoreCurrentDir(Option<PathBuf>);

    impl RestoreCurrentDir {
        fn restore(&mut self) -> anyhow::Result<()> {
            if let Some(original) = &self.0 {
                env::set_current_dir(original).context("restore original directory")?;
                self.0 = None;
            }
            Ok(())
        }
    }

    impl Drop for RestoreCurrentDir {
        fn drop(&mut self) {
            // Also restore on unwind. Normal returns report any restoration error.
            let _ = self.restore();
        }
    }

    fn with_current_dir<T>(
        path: &Path,
        f: impl FnOnce() -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let _lock = CWD_LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .map_err(|_| anyhow::anyhow!("working directory lock poisoned"))?;
        let original = env::current_dir().context("get current directory")?;
        env::set_current_dir(path).context("enter test directory")?;
        let mut restore = RestoreCurrentDir(Some(original));
        let result = f();
        restore.restore()?;
        result
    }

    #[test]
    fn size_basis_detects_generated_sentinels() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let src = dir.path().join("src");
        fs::create_dir_all(&src)?;
        let generated = src.join("app.js");
        fs::write(&generated, "// Generated by build pipeline\nconst x = 1;\n")?;

        let export = ExportData {
            rows: vec![tokmd_types::FileRow {
                path: "src/app.js".to_string(),
                module: "src".to_string(),
                lang: "JavaScript".to_string(),
                kind: tokmd_types::FileKind::Parent,
                code: 12,
                comments: 0,
                blanks: 0,
                lines: 12,
                bytes: 120,
                tokens: 30,
            }],
            module_roots: vec!["src".to_string()],
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };

        let marked = build_size_basis(&Inventory::new(dir.path(), &export, None))?;
        assert_eq!(
            (marked.basis.generated_lines, marked.basis.authored_lines),
            (12, 0)
        );

        // The same neutral JS path without the generated header must be authored.
        fs::write(&generated, "const x = 1;\n")?;
        let plain = build_size_basis(&Inventory::new(dir.path(), &export, None))?;
        assert_eq!(
            (plain.basis.generated_lines, plain.basis.authored_lines),
            (0, 12)
        );
        Ok(())
    }

    #[test]
    fn size_basis_uses_gitattributes_over_heuristics() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let mut ga = File::create(dir.path().join(".gitattributes"))?;
        writeln!(ga, "src/lib.rs linguist-generated")?;

        let export = ExportData {
            rows: vec![tokmd_types::FileRow {
                path: "src/lib.rs".to_string(),
                module: "src".to_string(),
                lang: "Rust".to_string(),
                kind: tokmd_types::FileKind::Parent,
                code: 40,
                comments: 0,
                blanks: 0,
                lines: 40,
                bytes: 300,
                tokens: 20,
            }],
            module_roots: vec!["src".to_string()],
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };

        let res = build_size_basis(&Inventory::new(dir.path(), &export, None))?;
        assert_eq!(res.basis.generated_lines, 40);
        Ok(())
    }

    #[test]
    fn size_basis_reads_rules_and_sentinels_from_their_own_roots() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let repo = dir.path().join("repo");
        fs::create_dir_all(&repo)?;
        fs::write(dir.path().join(".gitattributes"), "*.rs linguist-vendored")?;
        fs::write(repo.join(".gitattributes"), "*.pb.go linguist-generated")?;
        fs::write(repo.join("sentinel.rs"), "// Generated by a tool")?;
        let rows = [("a.pb.go", 10), ("sentinel.rs", 5), ("main.rs", 1)]
            .into_iter()
            .map(|(name, code)| tokmd_types::FileRow {
                path: format!("repo/{name}"),
                module: "repo".to_string(),
                lang: String::new(),
                kind: tokmd_types::FileKind::Parent,
                code,
                comments: 0,
                blanks: 0,
                lines: code,
                bytes: 0,
                tokens: 0,
            })
            .collect();
        let export = ExportData {
            rows,
            module_roots: Vec::new(),
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };

        let mut inventory = Inventory::new(dir.path(), &export, None);
        inventory.attributes_root = &repo;
        let basis = build_size_basis(&inventory)?.basis;

        assert_eq!(basis.generated_lines, 15);
        assert_eq!(basis.vendored_lines, 0);
        assert_eq!(basis.authored_lines, 1);
        Ok(())
    }

    #[test]
    fn size_basis_with_empty_root_does_not_read_current_dir_metadata() -> anyhow::Result<()> {
        let dir = tempdir()?;
        fs::create_dir_all(dir.path().join("src"))?;
        let mut ga = File::create(dir.path().join(".gitattributes"))?;
        writeln!(ga, "src/lib.rs linguist-generated")?;
        let mut source = File::create(dir.path().join("src/lib.rs"))?;
        writeln!(source, "// Generated by host workspace")?;
        writeln!(source, "pub fn host_only() {{}}")?;

        let export = ExportData {
            rows: vec![tokmd_types::FileRow {
                path: "src/lib.rs".to_string(),
                module: "src".to_string(),
                lang: "Rust".to_string(),
                kind: tokmd_types::FileKind::Parent,
                code: 40,
                comments: 0,
                blanks: 0,
                lines: 40,
                bytes: 300,
                tokens: 20,
            }],
            module_roots: vec!["src".to_string()],
            module_depth: 1,
            children: tokmd_types::ChildIncludeMode::Separate,
        };

        let res = with_current_dir(dir.path(), || {
            build_size_basis(&Inventory::new(Path::new(""), &export, None))
        })?;

        assert_eq!(res.basis.generated_lines, 0);
        assert_eq!(res.basis.vendored_lines, 0);
        assert_eq!(res.basis.authored_lines, 40);
        Ok(())
    }
}
