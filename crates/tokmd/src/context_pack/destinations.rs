//! Check the paths the renderer will actually open before creating any output.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use tokmd_scan::__cli::{DestinationError, destination_path};
use tokmd_types::ContextFileRow;

use super::SourcePaths;
use crate::cli::CliContextArgs;

pub(crate) mod handoff;

#[cfg(unix)]
type FileId = (u64, u64);
#[cfg(not(unix))]
type FileId = PathBuf;

#[cfg(unix)]
fn file_id(meta: &std::fs::Metadata) -> FileId {
    use std::os::unix::fs::MetadataExt;
    (meta.dev(), meta.ino())
}

/// Compare existing source aliases without opening the file for reading.
/// Unix identifies the object through a single stat, including symlinks.
/// Windows canonicalization also expands alternate spellings of a leaf.
#[cfg(feature = "analysis")]
pub(crate) fn file_identity(path: &Path) -> Option<FileId> {
    #[cfg(unix)]
    {
        path.metadata()
            .ok()
            .filter(|meta| meta.is_file())
            .map(|meta| file_id(&meta))
    }
    #[cfg(not(unix))]
    {
        path.canonicalize().ok()
    }
}

#[cfg(windows)]
fn link_count(path: &Path) -> std::io::Result<u64> {
    use std::os::windows::fs::OpenOptionsExt;

    // Canonical paths cannot identify hard links. Request metadata only,
    // including for destinations where we lack permission to read contents.
    let file = std::fs::File::options().access_mode(0).open(path)?;
    Ok(winapi_util::file::information(&file)?.number_of_links())
}

// Windows can discard trailing spaces and dots or interpret a colon as a
// stream selector. Exclude the drive prefix from file-name validation.
#[cfg(any(windows, test))]
fn check_windows_components(path: &Path) -> Result<()> {
    for part in path.components() {
        if let std::path::Component::Normal(name) = part {
            let bytes = name.as_encoded_bytes();
            ensure!(
                !bytes.contains(&b':') && !matches!(bytes.last(), Some(b'.' | b' ')),
                DestinationError(format!(
                    "Ambiguous output path {}. Choose a regular Windows file name",
                    path.display()
                ))
            );
        }
    }
    Ok(())
}

/// Check an individual report file, including destinations excluded from
/// the scan itself. The CLI must never write through a known source alias.
pub(crate) fn check_report_file(path: &Path) -> Result<()> {
    check_leaf(path).map(|_| ())
}

// A symlink target can disappear from the scan under the output exclusion.
// A second hard link may also be outside the budget. Check the destination
// itself, even for empty selections, before opening any file for writing.
fn check_leaf(path: &Path) -> Result<Option<FileId>> {
    #[cfg(windows)]
    check_windows_components(path)?;

    let inspect_error =
        || DestinationError(format!("Failed to inspect output path: {}", path.display()));
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err).with_context(inspect_error),
    };
    ensure!(
        !meta.is_symlink(),
        DestinationError(format!(
            "Output {} is a symbolic link. Choose a separate file",
            path.display()
        ))
    );
    // Opening the log or replacing a bundle marker can happen after other
    // files have already been written. Check every file destination first.
    ensure!(
        !meta.is_dir(),
        DestinationError(format!(
            "Output {} is a directory. Choose a file path",
            path.display()
        ))
    );
    #[cfg(any(unix, windows))]
    if meta.is_file() {
        #[cfg(unix)]
        let links = std::os::unix::fs::MetadataExt::nlink(&meta);
        #[cfg(windows)]
        let links = link_count(path).with_context(inspect_error)?;
        ensure!(
            links == 1,
            DestinationError(format!(
                "Output {} has multiple hard links. Choose a separate file",
                path.display()
            ))
        );
    }
    #[cfg(unix)]
    {
        Ok(Some(file_id(&meta)))
    }
    #[cfg(not(unix))]
    Ok(Some(path.canonicalize().with_context(inspect_error)?))
}

/// An output tree normally disappears from the scan as a whole. When any
/// requested input is inside the tree, keep the tree and exclude only the
/// exact generated members instead. The write checks protect explicit files.
pub(crate) fn scan_paths(dir: &Path, roots: &[PathBuf], members: &[&str]) -> Option<Vec<PathBuf>> {
    let directory = dir.canonicalize().ok()?;
    roots
        .iter()
        .any(|root| {
            root.canonicalize()
                .is_ok_and(|path| path.starts_with(&directory))
        })
        .then(|| {
            // An abandoned update is not source either.
            let stage = dir.join(crate::bundle_generation::STAGE);
            members
                .iter()
                .map(|name| dir.join(name))
                .chain(stage.is_dir().then_some(stage))
                .collect()
        })
}

fn bundle_artifacts(dir: &Path) -> [PathBuf; 3] {
    crate::bundle_generation::CONTEXT_MEMBERS.map(|name| dir.join(name))
}

pub(crate) fn bundle_key(path: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    check_windows_components(path)?;
    let physical = destination_path(path)?;
    if FOLD_NEW_NAMES {
        Ok(comparison_path(&physical, true)?.into_owned())
    } else {
        Ok(physical)
    }
}

// New files have no identity yet. Conservatively reject case-only aliases on
// platforms that commonly use case-insensitive filesystems. Keep the original
// paths for diagnostics and writes.
const FOLD_NEW_NAMES: bool = cfg!(any(windows, target_os = "macos"));

fn comparison_path(path: &Path, fold_case: bool) -> Result<Cow<'_, Path>> {
    if !fold_case {
        return Ok(Cow::Borrowed(path));
    }
    let text = path
        .to_str()
        .context("Cannot compare non-Unicode output paths")?;
    #[cfg(target_os = "macos")]
    let key = macos_name(text);
    #[cfg(not(target_os = "macos"))]
    let key = uppercase_name(text);
    Ok(Cow::Owned(key.into()))
}

fn uppercase_name(text: &str) -> String {
    text.chars()
        .map(|ch| {
            // Windows upcasing does not expand a character into multiple letters.
            let mut upper = ch.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(single), None) => single,
                _ => ch,
            }
        })
        .collect()
}

#[cfg(any(test, target_os = "macos"))]
fn macos_name(text: &str) -> String {
    // Normalize first so both spellings use the same case mapping even
    // when one composed scalar would uppercase into two characters.
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    uppercase_name(&nfd.normalize(text))
}

// Appending the log creates only its file. The bundle writer runs first and
// creates its directory and ancestors, but never a separate log directory.
fn check_log_parent(log: &Path, bundle_dir: Option<&Path>) -> Result<()> {
    // Path::parent strips a trailing separator or "/.". The writer opens the
    // original spelling, which must end at the literal file name.
    let spelling = log.as_os_str().as_encoded_bytes();
    ensure!(
        log.file_name()
            .is_some_and(|leaf| spelling.ends_with(leaf.as_encoded_bytes())),
        DestinationError(format!("Log path {} must name a file", log.display()))
    );
    let Some(parent) = log.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    match parent.metadata() {
        Ok(meta) => ensure!(
            meta.is_dir(),
            DestinationError(format!(
                "Log parent is not a directory: {}",
                parent.display()
            ))
        ),
        Err(err) => {
            // Require exact ancestry. Windows may have case-sensitive directories.
            if err.kind() == std::io::ErrorKind::NotFound
                && let Some(dir) = bundle_dir
                && destination_path(dir)?.starts_with(destination_path(parent)?)
            {
                return Ok(());
            }
            return Err(err).with_context(|| {
                DestinationError(format!(
                    "Cannot open log file {}. Ensure its parent directory exists and is accessible",
                    log.display()
                ))
            });
        }
    }
    Ok(())
}

// Some aliases only become visible when a new destination is created.
// Recheck just the log and at most three files, without rescanning inputs.
pub(super) fn check_log_before_append(log: &Path, args: &CliContextArgs) -> Result<()> {
    let Some(log_id) = check_leaf(log)? else {
        return Ok(());
    };
    let artifacts = args.bundle_dir.iter().flat_map(|dir| bundle_artifacts(dir));
    for output in args.output.iter().cloned().chain(artifacts) {
        ensure!(
            check_leaf(&output)?.as_ref() != Some(&log_id),
            DestinationError(format!(
                "Log {} and output {} refer to the same file. Choose distinct paths",
                log.display(),
                output.display()
            ))
        );
    }
    Ok(())
}

pub(crate) fn check(
    args: &CliContextArgs,
    selected: &[ContextFileRow],
    sources: &SourcePaths<'_>,
) -> Result<()> {
    let mut destinations: Vec<(PathBuf, PathBuf, Option<FileId>)> = Vec::new();
    let artifacts = args.bundle_dir.iter().flat_map(|dir| bundle_artifacts(dir));
    for path in args
        .output
        .iter()
        .chain(&args.log)
        .cloned()
        .chain(artifacts)
    {
        let id = check_leaf(&path)?;
        let physical = destination_path(&path)?;
        // Appending the log after a successful switch must leave the next
        // generation free to reserve its staging directory.
        if args.log.as_ref() == Some(&path)
            && let Some(dir) = args.bundle_dir.as_deref()
        {
            let stage = destination_path(dir)?.join(crate::bundle_generation::STAGE);
            ensure!(
                !comparison_path(&physical, FOLD_NEW_NAMES)?
                    .starts_with(comparison_path(&stage, FOLD_NEW_NAMES)?),
                DestinationError(format!(
                    "Log {} conflicts with the bundle staging directory. Choose a separate log path",
                    path.display()
                ))
            );
        }
        for (other, resolved, other_id) in &destinations {
            let fold_case = FOLD_NEW_NAMES && id.is_none() && other_id.is_none();
            let left = comparison_path(&physical, fold_case)?;
            let right = comparison_path(resolved, fold_case)?;
            ensure!(
                left != right && (id.is_none() || id != *other_id),
                DestinationError(format!(
                    "Output destinations {} and {} refer to the same file. Choose distinct paths",
                    path.display(),
                    other.display()
                ))
            );
            // Every entry is a file, including the three bundle artifacts.
            // Compare resolved path components so siblings can share a prefix.
            ensure!(
                !left.starts_with(&right) && !right.starts_with(&left),
                DestinationError(format!(
                    "Output destinations {} and {} conflict. A file cannot also be a parent directory",
                    path.display(),
                    other.display()
                ))
            );
        }
        destinations.push((path, physical, id));
    }
    if destinations.is_empty() {
        return Ok(());
    }

    let check_source = |path: &Path| -> Result<()> {
        // Unix needs just one stat per selected row, independent of the
        // directory depth and number of destinations.
        #[cfg(unix)]
        let source = path.metadata().map(|meta| file_id(&meta));
        #[cfg(not(unix))]
        let source = path.canonicalize();
        let source = source.with_context(|| format!("Failed to open file: {}", path.display()))?;
        for (output, _, target) in &destinations {
            ensure!(
                target.as_ref() != Some(&source),
                DestinationError(format!(
                    "Output {} aliases input {}. Choose a different destination",
                    output.display(),
                    path.display()
                ))
            );
        }
        Ok(())
    };

    // The scanner removes destinations before ranking. An explicitly named
    // input must still be protected even when the selection is empty.
    let roots = args.paths.as_deref().unwrap_or_default();
    for root in roots {
        check_source(root)?;
    }
    // A modeled path can also alias an output. Check only the selected set,
    // never the full inventory.
    for row in selected {
        check_source(&sources.resolve(&row.path)?)?;
    }
    if let Some(log) = args.log.as_deref() {
        check_log_parent(log, args.bundle_dir.as_deref())?;
    }
    Ok(())
}

#[test]
fn windows_keys_keep_distinct_names_and_parent_boundaries() -> Result<()> {
    let key = |name: &'static str| comparison_path(Path::new(name), true);
    assert_eq!(key("Out/Résumé")?, key("OUT/RÉSUMÉ")?);
    assert!(key("Out/child")?.starts_with(key("out")?));
    assert!(!key("Out.log")?.starts_with(key("out")?));
    assert_ne!(key("Straße")?, key("STRASSE")?);
    Ok(())
}

#[test]
fn windows_component_checks_only_reject_ambiguous_names() -> Result<()> {
    for invalid in [
        "out/manifest.json.",
        "out./log",
        "out /log",
        "result.json:log",
    ] {
        ensure!(check_windows_components(Path::new(invalid)).is_err());
    }
    check_windows_components(Path::new("./some dir/../.out/manifest.json"))?;
    #[cfg(windows)]
    check_windows_components(Path::new(r"C:\some dir\manifest.json"))?;
    Ok(())
}

#[test]
fn macos_names_compare_canonical_equivalents_before_case_changes() {
    assert_eq!(
        macos_name("résumé.json"),
        macos_name("RE\u{301}SUME\u{301}.json")
    );
    // Uppercase of ǰ expands to two scalars. Both spellings must take the
    // same path through single-character case mapping.
    assert_eq!(macos_name("ǰ.json"), macos_name("j\u{30c}.json"));
    assert_ne!(macos_name("j.json"), macos_name("ǰ.json"));
}
