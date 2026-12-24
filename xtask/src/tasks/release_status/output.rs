//! Protect source files and input evidence before creating output parents.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use super::{local_git_command, local_head_sha};

fn physical_destination(path: &Path) -> Result<PathBuf> {
    let absolute = std::path::absolute(path)?;
    let mut ancestor = absolute.as_path();
    let mut tail = Vec::new();
    while !ancestor.try_exists()? {
        ensure!(
            !ancestor.is_symlink(),
            "dangling release status output link"
        );
        tail.push(
            ancestor
                .file_name()
                .context("invalid release status output path")?,
        );
        ancestor = ancestor.parent().context("missing output parent")?;
    }
    let mut destination = fs::canonicalize(ancestor)?;
    destination.extend(tail.into_iter().rev());
    Ok(destination)
}

fn check_worktree(root: &Path, path: &Path) -> Result<()> {
    // Include paths removed from the index but still present at HEAD. Passing
    // pathspecs literally avoids treating a leading colon or glob as a selector.
    let git = OsStr::new("git");
    let mut command = local_git_command(root, git);
    command.args(["--literal-pathspecs", "ls-files", "--cached", "-z"]);
    if local_head_sha(root, git)?.is_some() {
        command.arg("--with-tree=HEAD");
    }
    // Protect the first directory we would create too. For instance, a
    // staged deletion must not let a nested output turn a tracked file
    // into a new directory. Existing directories can have tracked siblings.
    let mut protected = path;
    for parent in path.ancestors().skip(1) {
        if parent == root || parent.try_exists()? {
            break;
        }
        protected = parent;
    }
    let output = command
        .arg("--")
        .arg(protected.strip_prefix(root)?)
        .output()
        .context("check release status destination against the Git index")?;
    ensure!(
        output.status.success(),
        "cannot verify output against the Git index"
    );
    ensure!(
        output.stdout.is_empty(),
        "choose an untracked release status output file"
    );
    Ok(())
}

pub(super) fn check(path: &Path, input: Option<&Path>) -> Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(info) => {
            ensure!(
                info.is_file(),
                "choose a regular release status output file"
            );
            if let Some(input) = input {
                ensure!(
                    !same_file::is_same_file(path, input)?,
                    "output aliases input evidence"
                );
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("inspect release status output"),
    }
    let destination = physical_destination(path)?;
    ensure!(
        !destination
            .components()
            .any(|part| part.as_os_str().eq_ignore_ascii_case(".git")),
        "choose an output outside Git metadata"
    );
    ensure!(
        destination
            .file_name()
            .is_some_and(|name| !name.eq_ignore_ascii_case("Cargo.toml")),
        "cannot replace a workspace manifest"
    );
    for dir in destination.ancestors().skip(1) {
        // An empty .git mount is not a repository. Linked worktrees use
        // a .git file, while a normal checkout has a .git/HEAD.
        let metadata = dir.join(".git");
        if metadata.try_exists()? && (metadata.is_file() || metadata.join("HEAD").try_exists()?) {
            check_worktree(dir, &destination)?;
        }
        ensure!(
            !(dir.join("HEAD").is_file()
                && dir.join("objects").is_dir()
                && dir.join("refs").is_dir()),
            "choose an output outside Git metadata"
        );
    }
    Ok(destination)
}
