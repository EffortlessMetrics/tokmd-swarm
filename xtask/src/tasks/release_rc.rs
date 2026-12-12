//! RC non-promotion and registry policy for release status.
//! These checks establish consistency. They never authorize a registry write.
use super::{ReleaseState, ReleaseStatusReceipt, validate_sha};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub(super) fn kind(version: &str) -> Option<&'static str> {
    let parsed = semver::Version::parse(version).ok()?;
    if !parsed.build.is_empty() || parsed.to_string() != version {
        return None;
    }
    if parsed.pre.is_empty() {
        return Some("stable");
    }
    let number = parsed.pre.as_str().strip_prefix("rc.")?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())).then_some("rc")
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Targets {
    action_v1: String,
    ghcr_major: String,
    ghcr_minor: String,
    ghcr_latest: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(tag = "policy", rename_all = "snake_case", deny_unknown_fields)]
enum Registry {
    #[serde(rename = "omitted_by_adr_0005")]
    OmittedByAdr0005,
    ExplicitlyAuthorized {
        authorization_sha256: String,
        inventory_sha256: String,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    tag: String,
    source_sha: String,
    workspace_version: String,
    run_id: u64,
    run_attempt: u64,
    receipt_sha256: String,
    prerelease: bool,
    latest: bool,
    before: Targets,
    after: Targets,
    registry: Registry,
}

fn digest(value: &str) -> bool {
    value.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}

pub(super) fn validate(receipt: &ReleaseStatusReceipt) -> Result<()> {
    let omitted = ReleaseState::PolicyInapplicable;
    ensure!(
        receipt.source.state != omitted && receipt.publication.state != omitted,
        "source and publication always require proof"
    );
    let Some(fact) = &receipt.rc_policy else {
        ensure!(
            receipt.registry.state != omitted,
            "missing registry policy evidence"
        );
        return Ok(());
    };
    ensure!(
        receipt.tag.strip_prefix('v').and_then(kind) == Some("rc")
            && fact.tag == receipt.tag
            && fact
                .source_sha
                .eq_ignore_ascii_case(receipt.source.sha.as_deref().unwrap_or_default())
            && receipt.source.state == ReleaseState::Passed
            && receipt.source.workspace_version.as_deref() == Some(&fact.workspace_version)
            && receipt.source.expected_version == fact.workspace_version,
        "RC policy requires the exact source, workspace version and canonical RC tag"
    );
    ensure!(
        fact.run_id > 0 && fact.run_attempt > 0 && digest(&fact.receipt_sha256),
        "invalid RC receipt identity"
    );
    ensure!(
        fact.prerelease && !fact.latest,
        "RC must be a non-latest prerelease"
    );
    ensure!(fact.before == fact.after, "RC changed stable targets");
    validate_sha("Action v1", Some(&fact.before.action_v1))?;
    ensure!(
        [
            &fact.before.ghcr_major,
            &fact.before.ghcr_minor,
            &fact.before.ghcr_latest
        ]
        .into_iter()
        .all(|value| digest(value)),
        "invalid stable image digest"
    );
    let evidence = format!(
        "https://github.com/EffortlessMetrics/tokmd/actions/runs/{}/attempts/{}#{}",
        fact.run_id, fact.run_attempt, fact.receipt_sha256
    );
    for surface in [
        &receipt.github_release,
        &receipt.ghcr_aliases,
        &receipt.action_alias,
        &receipt.consumer_proof,
        &receipt.finalization,
        &receipt.registry,
    ] {
        if matches!(
            surface.state,
            ReleaseState::Passed | ReleaseState::PolicyInapplicable
        ) {
            ensure!(
                surface.evidence.as_deref() == Some(evidence.as_str()),
                "RC facts must reference the same publication run, attempt and receipt"
            );
        }
    }
    match &fact.registry {
        Registry::OmittedByAdr0005 => ensure!(
            receipt.registry.state == omitted
                && receipt.registry.detail.as_deref() == Some("ADR-0005"),
            "RC registry omission must explicitly cite ADR-0005"
        ),
        Registry::ExplicitlyAuthorized {
            authorization_sha256,
            inventory_sha256,
        } => ensure!(
            receipt.registry.state == ReleaseState::Passed
                && digest(authorization_sha256)
                && digest(inventory_sha256)
                && authorization_sha256 != inventory_sha256,
            "RC publication requires explicit authorization and registry inventory"
        ),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{is_complete, load_fixture};
    use super::*;
    use anyhow::Context;
    use serde_json::{Value, json};
    use std::fs;

    const RC: &str = "v1.15.1-rc.1";
    const FIXTURE: &str = include_str!("../../tests/fixtures/release-status-rc.json");

    fn read(value: &Value) -> Result<ReleaseStatusReceipt> {
        let file = tempfile::NamedTempFile::new()?;
        fs::write(file.path(), serde_json::to_vec(value)?)?;
        load_fixture(
            file.path(),
            value.get("tag").and_then(Value::as_str).context("tag")?,
        )
    }

    #[test]
    fn canonical_tag_classification_is_shared_with_preflight() {
        assert_eq!(kind("1.15.1"), Some("stable"));
        assert_eq!(kind("1.15.1-rc.1"), Some("rc"));
        for version in [
            "",
            "1.15",
            "v1.15.1",
            "1.15.1rc1",
            "1.15.1-rc1",
            "1.15.1-beta.1",
            "1.15.1-rc.01",
            "1.15.1-rc.1.2",
            "1.15.1-rc.1+foo",
            "1.15.1+foo",
            "nightly",
        ] {
            assert_eq!(kind(version), None);
        }
    }

    #[test]
    fn rc_requires_observed_non_promotion_and_unchanged_source() -> Result<()> {
        let doc: Value = serde_json::from_str(FIXTURE)?;
        let receipt = read(&doc)?;
        ensure!(receipt.tag == RC && is_complete(&receipt) && !receipt.authenticated);
        ensure!(
            serde_json::to_string_pretty(&receipt)? == FIXTURE.replace("\r\n", "\n").trim_end()
        );
        for (pointer, replacement) in [
            ("/authenticated", json!(true)),
            ("/rc_policy", json!(null)),
            ("/rc_policy/prerelease", json!(false)),
            ("/rc_policy/latest", json!(true)),
            ("/rc_policy/after/action_v1", json!("a".repeat(40))),
            (
                "/rc_policy/after/ghcr_major",
                json!(format!("sha256:{}", "9".repeat(64))),
            ),
            (
                "/rc_policy/after/ghcr_minor",
                json!(format!("sha256:{}", "9".repeat(64))),
            ),
            (
                "/rc_policy/after/ghcr_latest",
                json!(format!("sha256:{}", "9".repeat(64))),
            ),
            ("/rc_policy/run_attempt", json!(3)),
            ("/rc_policy/run_id", json!(102)),
            ("/rc_policy/source_sha", json!("9".repeat(40))),
            ("/rc_policy/workspace_version", json!("1.15.1")),
            ("/rc_policy/tag", json!("v1.15.1-rc.2")),
            ("/rc_policy/receipt_sha256", json!("invalid")),
            ("/consumer_proof/evidence", json!("different run")),
            ("/action_alias/state", json!("not_run")),
            ("/ghcr_aliases/state", json!("not_supported")),
            ("/registry/state", json!("unavailable")),
            ("/registry/detail", json!("no record")),
            ("/complete", json!(false)),
        ] {
            let mut bad = doc.clone();
            *bad.pointer_mut(pointer).context("fixture field")? = replacement;
            ensure!(read(&bad).is_err(), "invalid RC accepted at {pointer}");
        }
        Ok(())
    }

    #[test]
    fn registry_policy_is_exclusive_to_verified_rc_claims() -> Result<()> {
        let mut doc: Value = serde_json::from_str(FIXTURE)?;
        let observation = doc.get("rc_policy").cloned().context("RC policy")?;
        doc.as_object_mut().context("object")?.remove("rc_policy");
        ensure!(read(&doc).is_err());
        let mut stable: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/release-status-complete.json"
        ))?;
        stable
            .as_object_mut()
            .context("object")?
            .insert("rc_policy".into(), observation.clone());
        ensure!(read(&stable).is_err());
        stable
            .as_object_mut()
            .context("object")?
            .remove("rc_policy");
        *stable.get_mut("registry").context("registry")? =
            doc.get("registry").cloned().context("omission")?;
        ensure!(read(&stable).is_err());

        doc.as_object_mut()
            .context("object")?
            .insert("rc_policy".into(), observation);
        *doc.pointer_mut("/registry/state").context("state")? = json!("passed");
        *doc.pointer_mut("/registry/detail").context("detail")? = json!("verified inventory");
        ensure!(read(&doc).is_err());
        *doc.pointer_mut("/rc_policy/registry").context("registry")? = json!({
            "policy":"explicitly_authorized",
            "authorization_sha256":format!("sha256:{}", "a".repeat(64)),
            "inventory_sha256":format!("sha256:{}", "b".repeat(64))
        });
        ensure!(read(&doc)?.complete);
        doc.pointer_mut("/rc_policy/registry")
            .and_then(Value::as_object_mut)
            .context("registry")?
            .remove("authorization_sha256");
        ensure!(read(&doc).is_err());
        Ok(())
    }
}
