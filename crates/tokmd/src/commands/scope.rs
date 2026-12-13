//! Native path labels shared by syntax and packet evidence.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

/// Retain symlinks and ".." in the caller's spelling. Resolving either
/// would silently change which input the receipt describes.
pub(super) fn scope_label(path: &Path, cwd: &Path) -> Result<String> {
    if path.is_relative() {
        return relative_label(path);
    }
    #[cfg(windows)]
    let (path, cwd) = same_volume_paths(path, cwd)?;
    let mut prefix = PathBuf::new();
    for dir in cwd.ancestors() {
        if let Ok(suffix) = path.strip_prefix(dir) {
            return relative_label(&prefix.join(suffix));
        }
        prefix.push("..");
    }
    bail!("Cannot express an evidence path relative to the current volume")
}

// Windows returns verbatim prefixes from canonicalize, including when a
// caller specified an ordinary drive or UNC path. Compare the volume before
// stripping either prefix so a path on another drive cannot become a sibling.
#[cfg(windows)]
fn same_volume_paths<'a>(path: &'a Path, cwd: &'a Path) -> Result<(&'a Path, &'a Path)> {
    use std::path::{Component, Prefix};
    fn split(path: &Path) -> Result<(Prefix<'_>, &Path)> {
        let mut components = path.components();
        let Some(Component::Prefix(part)) = components.next() else {
            bail!("Expected an absolute path with a volume")
        };
        let volume = match part.kind() {
            Prefix::VerbatimDisk(drive) => Prefix::Disk(drive),
            Prefix::VerbatimUNC(server, share) => Prefix::UNC(server, share),
            other => other,
        };
        // A bare UNC share has an implicit root. Removing the prefix
        // would otherwise leave an empty relative path.
        let tail = components.as_path();
        let tail = if tail.as_os_str().is_empty() && path.has_root() {
            Path::new(r"\")
        } else {
            tail
        };
        Ok((volume, tail))
    }
    let (drive, path) = split(path)?;
    let (current, cwd) = split(cwd)?;
    let same = match (drive, current) {
        (Prefix::UNC(host, share), Prefix::UNC(other_host, other_share)) => {
            host.eq_ignore_ascii_case(other_host) && share.eq_ignore_ascii_case(other_share)
        }
        _ => drive == current,
    };
    if !same {
        bail!("Cannot express an evidence path relative to the current volume");
    }
    Ok((path, cwd))
}

fn relative_label(path: &Path) -> Result<String> {
    let label = tokmd_io_port::source_path_label(path)?;
    Ok(if label.is_empty() { ".".into() } else { label })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_labels_keep_the_working_directory_and_native_components() -> Result<()> {
        let cwd = std::env::current_dir()?;
        assert_eq!(scope_label(&cwd, &cwd)?, ".");
        assert_eq!(scope_label(Path::new("./"), &cwd)?, ".");
        assert_eq!(
            scope_label(&cwd.join("src/./file.rs"), &cwd)?,
            "src/file.rs"
        );
        assert_eq!(
            scope_label(Path::new("../src//lib.rs"), &cwd)?,
            "../src/lib.rs"
        );
        #[cfg(unix)]
        assert_eq!(scope_label(Path::new(r"src/a\b.rs"), &cwd)?, r"src/a\b.rs");
        #[cfg(windows)]
        assert_eq!(scope_label(Path::new(r"src\a\b.rs"), &cwd)?, "src/a/b.rs");
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_evidence_labels_check_the_volume_before_rebasing() -> Result<()> {
        let cwd = Path::new(r"C:\project");
        assert_eq!(
            scope_label(Path::new(r"\\?\C:\project\src\lib.rs"), cwd)?,
            "src/lib.rs"
        );
        assert_eq!(
            scope_label(Path::new(r"C:\outside.rs"), cwd)?,
            "../outside.rs"
        );
        assert!(scope_label(Path::new(r"D:\project\lib.rs"), cwd).is_err());
        let share = Path::new(r"\\server\share\project");
        assert_eq!(
            scope_label(Path::new(r"\\?\UNC\server\share\project\app.ts"), share)?,
            "app.ts"
        );
        assert_eq!(
            scope_label(Path::new(r"\\SERVER\SHARE\project\app.ts"), share)?,
            "app.ts"
        );
        assert_eq!(scope_label(Path::new(r"\\server\share"), share)?, "..");
        assert_eq!(scope_label(share, Path::new(r"\\server\share"))?, "project");
        assert!(scope_label(Path::new(r"\\other\share\app.ts"), share).is_err());
        assert!(scope_label(Path::new(r"\\server\other\app.ts"), share).is_err());
        Ok(())
    }
}
