//! Git-backed file listing helpers for repository walks.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result};

use crate::path::{BoundedPath, PathViolation, ValidatedRoot};

use super::is_skippable_path_violation;

mod command;
use command::git_cmd;

pub(super) fn git_ls_files(root: &Path) -> Result<Option<Vec<PathBuf>>> {
    let output = git_cmd()
        .arg("-C")
        .arg(root)
        .arg("ls-files")
        .arg("-z")
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output();

    let output = match output {
        Ok(out) => out,
        Err(_) => return Ok(None),
    };
    if !output.status.success() {
        return Ok(None);
    }

    let mut files = Vec::new();
    let bytes = output.stdout;
    for part in bytes.split(|b| *b == 0) {
        if part.is_empty() {
            continue;
        }
        // Lossy decoding can alias a real replacement-character filename and
        // silently remove a tracked file from the downstream inventory.
        let s = std::str::from_utf8(part).with_context(|| {
            format!(
                "git ls-files returned a path that is not valid UTF-8 (raw bytes: {part:02x?}); rename the tracked path to valid UTF-8 and retry"
            )
        })?;
        files.push(PathBuf::from(s));
    }

    if files.is_empty() {
        return Ok(None);
    }

    Ok(Some(files))
}

pub(super) fn bound_git_relative_path(
    root: &ValidatedRoot,
    path: &Path,
) -> Result<Option<PathBuf>, PathViolation> {
    match BoundedPath::existing_relative(root, path) {
        Ok(path) => Ok(Some(path.relative().to_path_buf())),
        Err(PathViolation::Missing(_)) => Ok(None),
        Err(err) if is_skippable_path_violation(&err) => Ok(None),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;

    #[test]
    fn git_cmd_removes_repo_shaping_env_overrides() {
        let removed: BTreeSet<_> = git_cmd()
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();

        for name in command::GIT_REPO_SHAPING_ENV {
            assert!(removed.contains(*name), "missing env_remove for {name}");
        }
    }

    #[test]
    fn git_cmd_removes_execution_helper_env_overrides() {
        let removed: BTreeSet<_> = git_cmd()
            .get_envs()
            .filter(|(_, value)| value.is_none())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();

        for name in [
            "GIT_SSH",
            "GIT_SSH_COMMAND",
            "GIT_ASKPASS",
            "GIT_PAGER",
            "GIT_EDITOR",
            "GIT_PROXY_COMMAND",
            "GIT_EXTERNAL_DIFF",
        ] {
            assert!(
                removed.contains(name),
                "missing execution env_remove for {name}"
            );
        }
    }

    #[test]
    fn test_bound_git_relative_path_accepts_existing_relative_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join("src"))?;
        fs::write(dir.path().join("src/lib.rs"), "pub fn lib() {}\n")?;
        let root = ValidatedRoot::new(dir.path())?;

        let bounded = bound_git_relative_path(&root, Path::new("./src/lib.rs"))?
            .context("existing file should be admitted")?;

        assert_eq!(bounded, PathBuf::from("src/lib.rs"));
        Ok(())
    }

    #[test]
    fn test_bound_git_relative_path_skips_missing_worktree_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = ValidatedRoot::new(dir.path())?;

        let bounded = bound_git_relative_path(&root, Path::new("missing.rs"))?;

        assert!(bounded.is_none());
        Ok(())
    }

    #[test]
    fn test_bound_git_relative_path_rejects_parent_traversal() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = ValidatedRoot::new(dir.path())?;

        let err = bound_git_relative_path(&root, Path::new("../secret.txt")).unwrap_err();

        assert!(err.to_string().contains("parent traversal"));
        Ok(())
    }

    #[test]
    fn test_bound_git_relative_path_rejects_absolute_path() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = ValidatedRoot::new(dir.path())?;

        let err = bound_git_relative_path(&root, Path::new("/secret.txt")).unwrap_err();

        assert!(err.to_string().contains("must be relative"));
        Ok(())
    }
}
