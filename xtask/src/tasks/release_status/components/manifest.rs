//! Operator input only selects evidence. State, coverage and observations come from the producers.

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{collections::BTreeSet, io::Read, path::Path};

use super::{PUBLIC, preflight};
use crate::tasks::release_status::{open_regular, rc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    schema: String,
    repository: String,
    pub(super) tag: String,
    pub(super) workspace_version: String,
    pub(super) source_sha: String,
    pub(super) source_tree: String,
    pub(super) publication_base_sha: String,
    pub(super) swarm_sha: String,
    pub(super) preflight: Option<preflight::Manifest>,
    pub(super) candidate: Option<Locator>,
    pub(super) release: Option<Release>,
    pub(super) promotion: Option<Locator>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Locator {
    pub(super) run_id: u64,
    pub(super) run_attempt: u64,
    pub(super) job_id: u64,
    pub(super) artifact_id: u64,
    pub(super) artifact_digest: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Release {
    pub(super) run_id: u64,
    pub(super) run_attempt: u64,
    pub(super) publisher: Option<Locator>,
    pub(super) consumer: Option<Locator>,
    pub(super) finalization: Option<Locator>,
}

pub(super) fn hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && value.bytes().any(|b| b != b'0')
}

pub(super) fn digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|s| hex(s, 64))
}

impl Manifest {
    pub(super) fn load(path: &Path, tag: &str) -> Result<Self> {
        let mut bytes = Vec::new();
        open_regular(path, "component manifest")?
            .take(32769)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 32768, "oversized component manifest");
        Self::parse(&bytes, tag)
    }

    pub(super) fn parse(bytes: &[u8], tag: &str) -> Result<Self> {
        let schema: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../docs/release-components.schema.json"
        ))?;
        let validator = jsonschema::validator_for(&schema)?;
        ensure!(
            validator.is_valid(
                &super::unique::parse(bytes)
                    .map_err(|_| anyhow::anyhow!("invalid component manifest"))?
            ),
            "invalid component manifest shape"
        );
        let m: Self = serde_json::from_slice(bytes)
            .map_err(|_| anyhow::anyhow!("invalid component manifest"))?;
        ensure!(
            m.schema == "tokmd.release_components.v1"
                && m.repository == PUBLIC
                && m.tag == tag
                && tag.strip_prefix('v') == Some(m.workspace_version.as_str())
                && rc::kind(&m.workspace_version) == Some("stable")
                && semver::Version::parse(&m.workspace_version)
                    .context("invalid release version")?
                    .major
                    == 1,
            "component inspection requires an exact stable v1 release"
        );
        let ids = [
            &m.source_sha,
            &m.source_tree,
            &m.publication_base_sha,
            &m.swarm_sha,
        ];
        ensure!(
            ids.iter().all(|s| hex(s, 40)) && ids.into_iter().collect::<BTreeSet<_>>().len() == 4,
            "invalid release import identity"
        );
        if let Some(p) = &m.preflight {
            p.validate(tag, &m.source_sha, &m.workspace_version)?;
            ensure!(
                p.identifies_import(PUBLIC, &m.publication_base_sha),
                "preflight does not cover the publication import"
            );
        }
        let mut runs = BTreeSet::new();
        let mut jobs = BTreeSet::new();
        let mut artifacts = BTreeSet::new();
        let mut check = |a: &Locator| -> Result<()> {
            ensure!(
                a.run_id > 0
                    && a.run_attempt > 0
                    && a.job_id > 0
                    && a.artifact_id > 0
                    && digest(&a.artifact_digest)
                    && jobs.insert(a.job_id)
                    && artifacts.insert(a.artifact_id),
                "invalid, missing or reused component identifier"
            );
            Ok(())
        };
        for a in [m.candidate.as_ref(), m.promotion.as_ref()]
            .into_iter()
            .flatten()
        {
            ensure!(runs.insert(a.run_id), "reused producer run");
            check(a)?;
        }
        if let Some(r) = &m.release {
            ensure!(
                r.run_id > 0 && r.run_attempt > 0 && runs.insert(r.run_id),
                "invalid release attempt"
            );
            for a in [
                r.publisher.as_ref(),
                r.consumer.as_ref(),
                r.finalization.as_ref(),
            ]
            .into_iter()
            .flatten()
            {
                ensure!(
                    (a.run_id, a.run_attempt) == (r.run_id, r.run_attempt),
                    "mixed release attempts"
                );
                check(a)?;
            }
        }
        Ok(m)
    }
}
