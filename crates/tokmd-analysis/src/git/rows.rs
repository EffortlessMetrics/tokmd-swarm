//! Match exported file labels to worktree names once for all history metrics.
use crate::analysis::Scan;
use anyhow::{Context, Result, ensure};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tokmd_analysis_types::normalize_path;
use tokmd_git::__scan::{RepositoryKeys, Worktree};
use tokmd_types::{ExportData, FileKind, FileRow};

pub(crate) struct Repository<'a> {
    pub(crate) root: PathBuf,
    pub(crate) rows: Rows<'a>,
}

impl<'a> Repository<'a> {
    /// Public receipts always use the same path label as the hotspot report.
    #[cfg(feature = "effort")]
    pub(crate) fn changed_row<'k>(&'k self, path: &'k str) -> Option<(&'a FileRow, &'k str)> {
        let key = super::normalize_git_path(path);
        let row = self.rows.get(key)?;
        Some((row, self.rows.display_name(key, row)))
    }

    pub(crate) fn resolve(
        root: &Path,
        scanned: Option<&Scan<'_>>,
        export: &'a ExportData,
    ) -> Result<Self> {
        if let Some(scan) = scanned {
            let worktree = Worktree::from_roots(scan.cwd, scan.inputs)
                .context("not a git repo or inputs span multiple worktrees")?;
            let rows = Rows::scan(&worktree, scan, export)?;
            Ok(Self {
                root: worktree.repo().to_owned(),
                rows,
            })
        } else {
            let root = tokmd_git::repo_root(root).context("not a git repo")?;
            let rows = Rows::saved(&root, export);
            Ok(Self { root, rows })
        }
    }
}

pub(crate) struct Rows<'a> {
    files: BTreeMap<Cow<'a, str>, &'a FileRow>,
    live: bool,
    /// Scanned files that belong to a checkout nested in this worktree.
    pub(crate) unmapped: usize,
}

impl<'a> Rows<'a> {
    /// Saved rows use exporter coordinates independent of the receipt's location.
    pub(crate) fn saved(repo: &Path, export: &'a ExportData) -> Self {
        let files = parents(export)
            .map(|row| (Cow::Owned(normalize_path(&row.path, repo)), row))
            .collect();
        Self {
            files,
            live: false,
            unmapped: 0,
        }
    }

    fn scan(checkout: &Worktree, scan: &Scan<'_>, export: &'a ExportData) -> Result<Self> {
        let mut files = BTreeMap::new();
        let mut unmapped = 0;
        let mut keys = RepositoryKeys::new(checkout.repo());
        for row in parents(export) {
            let source = scan.source(&row.path)?;
            let key = checkout
                .candidate_key(&row.path, &source)
                .context("selected files cannot be mapped to one Git worktree")?;
            if !keys
                .check(&key)
                .context("selected files cannot be mapped to one Git worktree")?
            {
                unmapped += 1;
                continue;
            }
            if let Some(other) = files.insert(key, row) {
                ensure!(
                    other.path == row.path,
                    "multiple scan labels map to the same worktree file"
                );
            }
        }
        ensure!(
            unmapped == 0 || !files.is_empty(),
            "selected files belong to checkouts nested in the Git worktree"
        );
        Ok(Self {
            files,
            live: true,
            unmapped,
        })
    }

    pub(super) fn get(&self, key: &str) -> Option<&'a FileRow> {
        self.files.get(key).copied()
    }

    pub(super) fn display_name<'r>(&self, key: &'r str, row: &'r FileRow) -> &'r str {
        if self.live { &row.path } else { key }
    }
}

fn parents(export: &ExportData) -> impl Iterator<Item = &FileRow> {
    export
        .rows
        .iter()
        .filter(|row| row.kind == FileKind::Parent)
}
