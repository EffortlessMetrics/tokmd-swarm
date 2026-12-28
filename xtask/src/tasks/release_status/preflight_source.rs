//! An explicit pre-tag preflight establishes only one source-bound fact.
//! The tag-derived source and release completeness must stay unverified.

use std::ffi::OsStr;
use std::path::Path;

use anyhow::{Result, ensure};

use super::{
    ReleaseState, ReleaseStatusReceipt, StateFact, find_workspace_root, local_has_tracked_changes,
    local_head_sha, local_index_issue, local_tag_sha, preflight_verifier, state_fact, validate_sha,
    workspace_version,
};

fn check(directory: &Path, tag: &str, expected: &str, sha: &str) -> Result<()> {
    validate_sha("preflight source", Some(sha))?;
    let root = find_workspace_root(directory)?;
    let git = OsStr::new("git");
    ensure!(
        local_head_sha(&root, git)?.as_deref() == Some(sha),
        "different local HEAD"
    );
    ensure!(local_tag_sha(&root, tag, git)?.is_none(), "tag exists");
    ensure!(
        workspace_version(&root)?.as_deref() == Some(expected),
        "different workspace version"
    );
    ensure!(
        !local_has_tracked_changes(&root, git)?
            && local_index_issue(&root, git, Some(sha), Some(expected))?.is_none(),
        "unverified source index"
    );
    Ok(())
}

pub(super) fn inspect(receipt: &ReleaseStatusReceipt, manifest: &Path, sha: &str) -> StateFact {
    let version = &receipt.source.expected_version;
    let current = || {
        std::env::current_dir()
            .ok()
            .is_some_and(|dir| check(&dir, &receipt.tag, version, sha).is_ok())
    };
    let unavailable = || {
        state_fact(
            ReleaseState::Unavailable,
            "Pre-tag inspection requires an absent local tag and a clean, matching workspace at the requested commit",
            None,
        )
    };
    if receipt.git_tag.state != ReleaseState::Missing
        || receipt.source.state != ReleaseState::Missing
        || receipt.source.workspace_version.as_ref() != Some(version)
        || !current()
    {
        return unavailable();
    }
    let fact = preflight_verifier::verify(
        manifest,
        &receipt.tag,
        sha,
        version,
        preflight_verifier::Binding::ProtectedMain,
    );
    // A local change during a slow download must not leave a passing preflight.
    if fact.state != ReleaseState::Unavailable && !current() {
        return unavailable();
    }
    fact
}
