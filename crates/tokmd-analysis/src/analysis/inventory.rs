//! Source coordinates owned by one analysis. Resolve the selected checkout
//! only if a Git enricher or an effort comparison actually requests it.

#[cfg(feature = "effort")]
use std::borrow::Cow;
use std::path::{Path, PathBuf};

use tokmd_types::ExportData;

#[cfg(feature = "git")]
use super::Scan;
#[cfg(feature = "git")]
use crate::git::Repository;

pub(super) type Live<'a> = (
    &'a Path,
    &'a [PathBuf],
    &'a tokmd_scan::__cli::SourcePaths<'a>,
);

pub(crate) struct Inventory<'a> {
    pub(crate) root: &'a Path,
    pub(crate) export: &'a ExportData,
    /// Holds the `.gitattributes` that classify the effort size basis.
    #[cfg(feature = "effort")]
    pub(crate) attributes_root: &'a Path,
    /// The caller's scan inputs, which the row labels start with.
    #[cfg(feature = "effort")]
    pub(crate) inputs: Cow<'a, [PathBuf]>,
    #[cfg(feature = "effort")]
    pub(crate) sources: Option<&'a tokmd_scan::__cli::SourcePaths<'a>>,
    #[cfg(feature = "git")]
    scanned: Option<Scan<'a>>,
    #[cfg(feature = "git")]
    repository: std::cell::OnceCell<anyhow::Result<Repository<'a>>>,
}

impl<'a> Inventory<'a> {
    pub(crate) fn new(root: &'a Path, export: &'a ExportData, scanned: Option<Live<'a>>) -> Self {
        #[cfg(not(any(feature = "git", feature = "effort")))]
        let _ = scanned;
        Self {
            root,
            export,
            #[cfg(feature = "effort")]
            attributes_root: root,
            #[cfg(feature = "effort")]
            inputs: scanned.map_or_else(
                || Cow::Owned(vec![root.to_path_buf()]),
                |(_, inputs, _)| Cow::Borrowed(inputs),
            ),
            #[cfg(feature = "effort")]
            sources: scanned.map(|(_, _, sources)| sources),
            #[cfg(feature = "git")]
            scanned: scanned.map(Scan::new),
            #[cfg(feature = "git")]
            repository: std::cell::OnceCell::new(),
        }
    }

    #[cfg(feature = "git")]
    pub(super) fn disable_unbound_history(&self) {
        self.repository.get_or_init(|| {
            Err(anyhow::anyhow!(
                "saved export does not identify its origin worktree; rerun analysis on the original source paths"
            ))
        });
    }

    #[cfg(feature = "git")]
    pub(crate) fn repository(&self) -> anyhow::Result<&Repository<'a>> {
        self.repository
            .get_or_init(|| Repository::resolve(self.root, self.scanned.as_ref(), self.export))
            .as_ref()
            .map_err(|error| anyhow::anyhow!("{error:#}"))
    }

    /// Disclose the files left out of a join that some enricher requested.
    #[cfg(feature = "git")]
    pub(super) fn unmapped_warning(&self) -> Option<String> {
        let unmapped = self.repository.get()?.as_ref().ok()?.rows.unmapped;
        (unmapped != 0).then(|| {
            format!(
                "git metrics omit {unmapped} scanned file(s) in nested Git checkouts; analyze those checkouts separately"
            )
        })
    }
}
