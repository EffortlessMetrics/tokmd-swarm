//! Read side of the publisher. Never enter the upload or resume state machine.

use anyhow::{Result, ensure};
use serde_json::Value;

use super::{
    MetadataCommand, PublishArgs, PublishIdentity, PublishPlan, PublishReceipt, PublishRunState,
    derive_publish_identity, resolve_publish_plan, validate_bootstrap_crates,
    validate_recovery_candidate,
};

pub(in crate::tasks) struct Plan {
    plan: PublishPlan,
    identity: PublishIdentity,
    bootstrap: std::collections::BTreeSet<String>,
}

impl Plan {
    pub(in crate::tasks) fn current(source: &str, tree: &str, version: &str) -> Result<Self> {
        let metadata = MetadataCommand::new()
            .env_remove("CARGO_REGISTRY_TOKEN")
            .env_remove("CARGO_REGISTRIES_CRATES_IO_TOKEN")
            .no_deps()
            .other_options(vec!["--locked".to_owned(), "--offline".to_owned()])
            .exec()?;
        let args = PublishArgs::default();
        let plan = resolve_publish_plan(&metadata, &args)?;
        let bootstrap = validate_bootstrap_crates(
            &plan.publish_order,
            Some(&["tokmd-types".to_owned(), "tokmd-envelope".to_owned()]),
        )?;
        let root = metadata.workspace_root.as_std_path();
        let git =
            || crate::tasks::release_status::local_git_command(root, std::ffi::OsStr::new("git"));
        let state = git()
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args([
                "status",
                "--porcelain=v1",
                "--untracked-files=normal",
                "--ignore-submodules=none",
            ])
            .output()?;
        ensure!(
            state.status.success() && state.stdout.is_empty(),
            "clean publication input required"
        );
        let targets = git()
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args(["rev-parse", "HEAD^{commit}", "HEAD^{tree}"])
            .output()?;
        ensure!(
            targets.status.success()
                && String::from_utf8(targets.stdout)?
                    .lines()
                    .eq([source, tree]),
            "unverified publication revision"
        );
        let identity = derive_publish_identity(
            &metadata,
            &plan,
            &bootstrap,
            source.to_owned(),
            tree.to_owned(),
        )?;
        ensure!(
            identity.source_commit == source
                && identity.source_tree == tree
                && identity.workspace_version == version
                && plan.publish_order.iter().any(|name| name == "tokmd"),
            "publisher identity mismatch"
        );
        Ok(Self {
            plan,
            identity,
            bootstrap,
        })
    }

    pub(in crate::tasks) fn names(&self) -> Vec<String> {
        let mut names = self.plan.publish_order.clone();
        names.sort();
        names
    }

    pub(in crate::tasks) fn verify(&self, value: &Value) -> Result<()> {
        let receipt: PublishReceipt = serde_json::from_value(value.clone())?;
        validate_recovery_candidate(&receipt, &self.plan, &self.identity)?;
        ensure!(
            receipt.generation > 0
                && receipt.state == PublishRunState::Complete
                && !receipt.crates.is_empty()
                && receipt.crates.iter().all(|entry| {
                    entry.dependency_closure == Some(true)
                        && entry.reason.is_none()
                        && entry.bootstrap
                            == (entry.attempts > 0 && self.bootstrap.contains(&entry.name))
                }),
            "publisher evidence incomplete"
        );
        Ok(())
    }

    pub(in crate::tasks) fn registry_targets(&self) -> (&[String], &str, std::time::Duration) {
        (
            &self.plan.publish_order,
            &self.plan.workspace_version,
            super::REGISTRY_REQUEST_DELAY,
        )
    }
}
