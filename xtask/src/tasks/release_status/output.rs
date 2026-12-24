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

fn aliases_input(destination: &Path, output: Option<&fs::Metadata>, input: &Path) -> Result<bool> {
    // Compare the resolved parent and the absent suffix, too. Neither input
    // nor output needs to exist for the two names to identify the same path.
    let source = physical_destination(input)?;
    if source == destination
        || (cfg!(windows)
            && source
                .as_os_str()
                .eq_ignore_ascii_case(destination.as_os_str()))
    {
        return Ok(true);
    }
    let Some(output) = output else {
        return Ok(false);
    };
    let evidence = match fs::metadata(input) {
        Ok(info) if info.is_file() => info,
        Ok(_) => return Ok(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error).context("inspect release status input"),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Reading metadata does not open a FIFO or block on a missing writer.
        Ok(output.dev() == evidence.dev() && output.ino() == evidence.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = (output, evidence);
        Ok(same_file::is_same_file(destination, input)?)
    }
}

pub(super) fn check(path: &Path, input: Option<&Path>) -> Result<PathBuf> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(info) => {
            ensure!(
                info.is_file(),
                "choose a regular release status output file"
            );
            Some(info)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).context("inspect release status output"),
    };
    let destination = physical_destination(path)?;
    if let Some(input) = input {
        ensure!(
            !aliases_input(&destination, metadata.as_ref(), input)?,
            "output aliases input evidence"
        );
    }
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
