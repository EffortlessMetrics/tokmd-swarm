//! Run a setup command in a disposable scanner fixture and check its result.

#[path = "../../src/walk/git/command.rs"]
mod command;

use std::path::Path;

pub(super) fn run(root: &Path, args: &[&str]) {
    let result = command::git_cmd().args(args).current_dir(root).output();
    assert!(
        result.as_ref().is_ok_and(|output| output.status.success()),
        "git {args:?} failed in {}: {result:?}",
        root.display()
    );
}
