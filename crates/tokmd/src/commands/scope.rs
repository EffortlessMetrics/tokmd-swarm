//! Native path labels shared by syntax and packet evidence.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};

/// Packet inputs must be portable because the manifest also records
/// commands to run from a different checkout.
pub(super) fn packet_scope_label(path: &Path, cwd: &Path) -> Result<String> {
    #[cfg(windows)]
    {
        let drive_relative = !path.has_root()
            && matches!(
                path.components().next(),
                Some(std::path::Component::Prefix(_))
            );
        if drive_relative || (path.has_root() && same_volume_paths(path, cwd)?.is_none()) {
            bail!("Cannot express an evidence path relative to the current volume");
        }
    }
    scope_label(path, cwd)
}

/// Retain symlinks and ".." in the caller's spelling. Resolving either
/// would silently change which input the receipt describes.
pub(super) fn scope_label(path: &Path, cwd: &Path) -> Result<String> {
    if !path.has_root() {
        return relative_label(path);
    }
    #[cfg(windows)]
    let Some((path, base)) = same_volume_paths(path, cwd)? else {
        // No relative path exists between volumes, so keep the full input.
        return Ok(tokmd_io_port::validate_source_path(path)?.replace('\\', "/"));
    };
    #[cfg(not(windows))]
    let base = cwd;
    let mut prefix = PathBuf::new();
    for dir in base.ancestors() {
        if let Ok(suffix) = path.strip_prefix(dir) {
            return relative_label(&prefix.join(suffix));
        }
        #[cfg(windows)]
        if let Some(suffix) = windows_alias_suffix(path, dir, cwd) {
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
fn same_volume_paths<'a>(path: &'a Path, cwd: &'a Path) -> Result<Option<(&'a Path, &'a Path)>> {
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
    let (current, cwd) = split(cwd)?;
    // A rooted path such as \src\lib.rs inherits the current volume.
    if path.is_relative() {
        return Ok(Some((path, cwd)));
    }
    let (drive, path) = split(path)?;
    let same = match (drive, current) {
        (Prefix::UNC(host, share), Prefix::UNC(other_host, other_share)) => {
            host.eq_ignore_ascii_case(other_host) && share.eq_ignore_ascii_case(other_share)
        }
        _ => drive == current,
    };
    Ok(same.then_some((path, cwd)))
}

// A Windows directory may be case-sensitive. Accept alternate spellings
// only after the filesystem confirms the common ancestor. Never resolve
// the suffix, which can include a symlink or a literal ".." component.
#[cfg(windows)]
fn windows_alias_suffix<'a>(path: &'a Path, dir: &Path, cwd: &Path) -> Option<&'a Path> {
    use std::ffi::OsStr;
    use std::os::windows::fs::MetadataExt;

    // Short names such as RUNNER~1 can appear in a launcher's temp path.
    // A tilde is a reason to check the directory, never proof of identity.
    fn may_be_short(name: &OsStr) -> bool {
        name.as_encoded_bytes()
            .windows(2)
            .any(|pair| matches!(pair, [b'~', b'0'..=b'9']))
    }

    let mut suffix = path.components();
    for (depth, expected) in dir.components().enumerate() {
        let actual = suffix.next()?.as_os_str();
        let name = expected.as_os_str();
        if actual.eq_ignore_ascii_case(name)
            || actual.to_str()?.to_uppercase() == name.to_str()?.to_uppercase()
        {
            continue;
        }
        if !may_be_short(actual) && !may_be_short(name) {
            return None;
        }
        // Do not mistake a deliberately named symlink or junction for a
        // DOS alias, even when following it would lead to the same target.
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        for spelling in [dir, path] {
            let prefix: PathBuf = spelling.components().take(depth + 1).collect();
            let entry = cwd.join(prefix).symlink_metadata().ok()?;
            if entry.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return None;
            }
        }
    }
    let candidate = path.ancestors().nth(suffix.clone().count())?;
    // Both paths have already been checked for volume equality. Restore
    // the volume for the filesystem lookup, including on UNC shares.
    let actual = cwd.join(candidate).canonicalize().ok()?;
    let expected = cwd.join(dir).canonicalize().ok()?;
    (actual == expected).then_some(suffix.as_path())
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
        assert_eq!(packet_scope_label(&cwd, &cwd)?, ".");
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
    fn windows_packet_inputs_must_be_relative_to_the_current_volume() -> Result<()> {
        let cwd = Path::new(r"C:\project");
        let share = Path::new(r"\\server\share\project");
        for (path, base) in [
            (r"D:src\lib.rs", cwd),
            (r"C:src\lib.rs", cwd),
            (r"D:\project\lib.rs", cwd),
            (r"\\?\D:\project\lib.rs", cwd),
            (r"\\server\share\project\lib.rs", cwd),
            (r"\\other\share\app.ts", share),
            (r"\\server\other\app.ts", share),
        ] {
            assert!(packet_scope_label(Path::new(path), base).is_err());
        }
        assert_eq!(
            packet_scope_label(Path::new(r"C:\project\lib.rs"), cwd)?,
            "lib.rs"
        );
        assert_eq!(
            packet_scope_label(Path::new(r"\\server\share\project\lib.rs"), share)?,
            "lib.rs"
        );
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
        assert_eq!(
            scope_label(Path::new(r"D:\project\lib.rs"), cwd)?,
            "D:/project/lib.rs"
        );
        assert_eq!(
            scope_label(Path::new(r"\src\main.rs"), cwd)?,
            "../src/main.rs"
        );
        assert_eq!(
            scope_label(Path::new("/project/src/main.rs"), cwd)?,
            "src/main.rs"
        );
        let share = Path::new(r"\\server\share\project");
        assert_eq!(
            scope_label(Path::new(r"\\?\UNC\server\share\project\app.ts"), share)?,
            "app.ts"
        );
        assert_eq!(
            scope_label(Path::new(r"\\SERVER\SHARE\project\app.ts"), share)?,
            "app.ts"
        );
        assert_eq!(
            scope_label(Path::new(r"\src\main.rs"), share)?,
            "../src/main.rs"
        );
        assert_eq!(scope_label(Path::new(r"\\server\share"), share)?, "..");
        assert_eq!(scope_label(share, Path::new(r"\\server\share"))?, "project");
        assert_eq!(
            scope_label(Path::new(r"\\other\share\app.ts"), share)?,
            "//other/share/app.ts"
        );
        assert_eq!(
            scope_label(Path::new(r"\\server\other\app.ts"), share)?,
            "//server/other/app.ts"
        );
        Ok(())
    }
}
