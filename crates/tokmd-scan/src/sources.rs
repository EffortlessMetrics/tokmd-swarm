//! Resolve receipt labels back to the scanned files for all source reads.

use std::borrow::Cow;
use std::collections::{HashMap, hash_map::Entry};
use std::path::Path;

use tokei::Languages;

use anyhow::{Result, bail};

/// Two scanned files share a receipt label. The label can contain arbitrary
/// filename text, so recovery must follow the error type.
#[derive(Debug)]
pub struct AmbiguousSource(String);

impl std::fmt::Display for AmbiguousSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "ambiguous source path {:?} refers to different scanned files",
            self.0
        )
    }
}

impl std::error::Error for AmbiguousSource {}

/// Most scans use one spelling throughout. Keep those cases allocation-free
/// at construction. Only build an index when labels lose source information.
#[derive(Clone, Debug)]
pub enum SourcePaths<'a> {
    Direct,
    UnixAbsolute,
    Indexed(HashMap<String, Cow<'a, Path>>),
}

impl<'a> SourcePaths<'a> {
    /// Index only source reports that survived scanning and ignore filters.
    pub fn from_languages(languages: &'a Languages) -> Result<Self> {
        Self::from_selection(languages, &[])
    }

    // Assets can have no Tokei report but share the same display namespace.
    // Validate mixed absolute and relative paths before joining by label.
    pub(super) fn from_selection(
        languages: &'a Languages,
        files: &'a [std::path::PathBuf],
    ) -> Result<Self> {
        Self::from_reports(
            languages
                .values()
                .flat_map(|lang| lang.reports.iter().map(|report| report.name.as_path()))
                // A non-UTF-8 asset has no label to collide with. Preserve it
                // in the selection so the file pass reports a partial scan.
                .chain(files.iter().filter_map(|path| path.to_str().map(Path::new))),
        )
    }

    /// Loaders can release the scan before enrichment. The common variants
    /// contain no references and need neither allocation nor another walk.
    pub fn into_owned(self) -> SourcePaths<'static> {
        match self {
            Self::Direct => SourcePaths::Direct,
            Self::UnixAbsolute => SourcePaths::UnixAbsolute,
            Self::Indexed(map) => SourcePaths::Indexed(
                map.into_iter()
                    .map(|(label, path)| (label, Cow::Owned(path.into_owned())))
                    .collect(),
            ),
        }
    }

    fn from_reports(reports: impl Iterator<Item = &'a Path> + Clone) -> Result<Self> {
        let mut absolute = None;
        for path in reports.clone() {
            let rooted = path.has_root();
            // Unix labels omit the leading slash and preserve literal backslashes.
            // Keep the native spelling for mixed roots, doubled leading separators
            // and rooted Windows paths (including UNC and verbatim paths).
            if absolute.is_some_and(|prev| prev != rooted)
                || (rooted && !cfg!(unix))
                || path.to_str().is_none_or(|s| s.starts_with("//"))
            {
                return Self::index(reports);
            }
            absolute = Some(rooted);
        }
        Ok(if absolute == Some(true) {
            Self::UnixAbsolute
        } else {
            Self::Direct
        })
    }

    fn index(reports: impl Iterator<Item = &'a Path>) -> Result<Self> {
        let mut paths = HashMap::new();
        for source in reports {
            let source = source.strip_prefix(".").unwrap_or(source);
            let label = tokmd_io_port::source_path_label(source)?;
            match paths.entry(label) {
                Entry::Vacant(slot) => {
                    slot.insert(Cow::Borrowed(source));
                }
                Entry::Occupied(slot) if slot.get().as_ref() != source => {
                    // Relative and absolute reports may be two spellings of
                    // one path. Never infer identity via a symlink or an ignore rule.
                    let cwd = std::env::current_dir()?;
                    if cwd.join(slot.get().as_ref()) == cwd.join(source) {
                        continue;
                    }
                    bail!(AmbiguousSource(slot.key().clone()));
                }
                Entry::Occupied(_) => {} // Repeated reports of the same input.
            }
        }
        Ok(Self::Indexed(paths))
    }

    pub fn resolve<'s>(&'s self, label: &'s str) -> Result<Cow<'s, Path>> {
        match self {
            Self::Direct => Ok(Cow::Borrowed(Path::new(label))),
            Self::UnixAbsolute => Ok(Cow::Owned(Path::new("/").join(label))),
            Self::Indexed(paths) => paths
                .get(label)
                .map(|path| Cow::Borrowed(path.as_ref()))
                .ok_or_else(|| anyhow::anyhow!("missing scanned source for {label:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_names_need_no_index() -> Result<()> {
        let files = [Path::new("./a.rs"), Path::new("../other/b.rs")];
        let sources = SourcePaths::from_reports(files.into_iter())?;
        assert!(matches!(sources, SourcePaths::Direct));
        assert_eq!(sources.resolve("a.rs")?.as_ref(), Path::new("a.rs"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn roots_are_restored_without_an_index_for_absolute_scans() -> Result<()> {
        let files = [Path::new("/repo/a.rs"), Path::new("/elsewhere/b.rs")];
        let sources = SourcePaths::from_reports(files.into_iter())?;
        assert!(matches!(sources, SourcePaths::UnixAbsolute));
        assert_eq!(
            sources.resolve("repo/a.rs")?.as_ref(),
            Path::new("/repo/a.rs")
        );
        Ok(())
    }

    #[test]
    fn repeated_reports_are_valid_and_unmapped_names_are_never_guessed() -> Result<()> {
        let source = Path::new("/repo/a.rs");
        let files = [source, source, Path::new("repo/b.rs")];
        let sources = SourcePaths::from_reports(files.into_iter())?;
        assert_eq!(sources.resolve("repo/a.rs")?.as_ref(), source);
        assert!(sources.resolve("repo/c.rs").is_err());
        let retained = sources.into_owned();
        assert_eq!(retained.resolve("repo/a.rs")?.as_ref(), source);
        assert!(retained.resolve("repo/c.rs").is_err());
        Ok(())
    }
}
