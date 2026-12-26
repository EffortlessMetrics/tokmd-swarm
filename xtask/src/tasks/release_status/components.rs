//! Authenticated stable readback. The manifest has coordinates, never verdicts.
//! Each component is bound to its own producer before checking cross-component links.

mod hosted;
mod manifest;
mod receipts;
mod unique;

use super::{
    PublicationFact, ReleaseState as State, ReleaseStatusReceipt as Receipt, StateFact,
    inspect_local, not_run, not_run_publication, preflight_verifier as preflight,
    required_facts_pass, state_fact,
};
use crate::tasks::publish::status::Plan;
use anyhow::{Context, Result, ensure};
use hosted::{Bundle, Producer, field};
use manifest::{Locator, Manifest, Release};
use serde_json::Value;
use std::path::Path;

const PUBLIC: &str = "EffortlessMetrics/tokmd";
const SWARM: &str = "EffortlessMetrics/tokmd-swarm";
const IMAGE: &str = "ghcr.io/effortlessmetrics/tokmd";

trait Evidence {
    fn json(&self, path: &str) -> Result<Value>;
    fn bytes(&self, path: &str, max: usize) -> Result<Vec<u8>>;
    fn raw(&self, path: &str) -> Result<Vec<u8>>;
    fn tag(&self, tag: &str, source: &str) -> Result<()>;
    fn preflight(&self, p: &preflight::Manifest, version: &str) -> Result<preflight::Attempt>;
    fn registry(&self, receipt: &Value) -> Result<bool>;
    fn image(&self, reference: &str, digest: &str) -> Result<()>;
}

struct Live {
    github: preflight::github::Client,
    plan: Plan,
}

#[derive(Debug)]
struct Unavailable;
impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("readback unavailable")
    }
}
impl std::error::Error for Unavailable {}

impl Evidence for Live {
    fn json(&self, path: &str) -> Result<Value> {
        self.github.json(path).context(Unavailable)
    }
    fn raw(&self, path: &str) -> Result<Vec<u8>> {
        self.github.raw_file(path, 1 << 20).context(Unavailable)
    }
    fn bytes(&self, path: &str, max: usize) -> Result<Vec<u8>> {
        self.github.bytes(path, max).context(Unavailable)
    }
    fn tag(&self, tag: &str, source: &str) -> Result<()> {
        self.github
            .check_tag(PUBLIC, tag, source)
            .context(Unavailable)
    }
    fn preflight(&self, p: &preflight::Manifest, version: &str) -> Result<preflight::Attempt> {
        preflight::observe_attempt(p, version, preflight::Binding::ProtectedMain, true)
            .context(Unavailable)
    }
    fn registry(&self, receipt: &Value) -> Result<bool> {
        self.plan.verify(receipt)?;
        hosted::visible(&self.plan)
    }
    fn image(&self, reference: &str, digest: &str) -> Result<()> {
        hosted::public_image(reference, digest)
    }
}

fn fact(state: State, detail: &str) -> StateFact {
    state_fact(state, detail, None)
}
fn unavailable() -> StateFact {
    fact(
        State::Unavailable,
        "Readback unavailable. Check the exact source, provider access and artifact retention.",
    )
}
fn missing() -> StateFact {
    fact(
        State::Missing,
        "Supply the exact producer attempt and artifact coordinates.",
    )
}
fn failure(error: &anyhow::Error) -> StateFact {
    if error.is::<Unavailable>() {
        unavailable()
    } else {
        fact(
            State::Failed,
            "Reconcile the producer decision, identity, coverage or digest before retrying.",
        )
    }
}

fn checked<T>(
    target: &mut StateFact,
    evidence: String,
    check: impl FnOnce() -> Result<T>,
) -> Option<T> {
    match check() {
        Ok(value) => {
            *target = state_fact(
                State::Passed,
                "Verified by current readback.",
                Some(evidence),
            );
            Some(value)
        }
        Err(error) => {
            *target = failure(&error);
            None
        }
    }
}

fn url(a: &Locator) -> String {
    format!(
        "https://github.com/{PUBLIC}/actions/runs/{}/attempts/{}#artifact-{}-{}",
        a.run_id, a.run_attempt, a.artifact_id, a.artifact_digest
    )
}

fn prepare(receipt: &mut Receipt) {
    receipt.schema = "tokmd.release_status.v3".to_owned();
    receipt.schema_version = 3;
    receipt.authenticated = false;
    receipt.complete = false;
    receipt.candidate = Some(not_run(
        "Verify the local tag and import before inspecting the candidate.",
    ));
    receipt.preflight = Some(not_run(
        "Verify the local tag and import before inspecting preflight.",
    ));
}

fn graph(receipt: &mut Receipt, api: &impl Evidence, m: &Manifest) -> bool {
    receipt.publication = match hosted::graph(api, m) {
        Ok(()) => PublicationFact {
            state: State::Passed,
            merge_sha: Some(m.source_sha.clone()),
            parent_count: Some(2),
            publication_ahead: Some(0),
            swarm_ahead: Some(0),
            detail: Some(
                "Both protected main refs match the two-parent import and reviewed source tree."
                    .into(),
            ),
            evidence: Some(format!(
                "https://github.com/{PUBLIC}/commit/{}",
                m.source_sha
            )),
        },
        Err(error) => {
            let f = failure(&error);
            let mut p = not_run_publication(
                "Verify the tag, protected main refs, parent order, merge base and tree.",
            );
            p.state = f.state;
            p
        }
    };
    receipt.publication.state == State::Passed
}

fn candidate(api: &impl Evidence, m: &Manifest, receipt: &mut Receipt) -> Option<(String, Bundle)> {
    let Some(a) = &m.candidate else {
        receipt.candidate = Some(missing());
        return None;
    };
    let mut candidate = missing();
    let result = checked(&mut candidate, url(a), || {
        let b = hosted::artifact(api, m, a, Producer::Candidate)?;
        Ok((receipts::candidate(m, &b)?, b))
    });
    receipt.candidate = Some(candidate);
    result
}

fn publisher(
    api: &impl Evidence,
    m: &Manifest,
    r: &Release,
    receipt: &mut Receipt,
    names: &[String],
) -> Option<Bundle> {
    let Some(a) = &r.publisher else {
        receipt.registry = missing();
        return None;
    };
    checked(&mut receipt.registry, url(a), || {
        let b = hosted::artifact(api, m, a, Producer::Publisher)?;
        let publisher = receipts::publisher(m, r, &b, names)?;
        ensure!(api.registry(publisher)?, "registry visibility failed");
        Ok(b)
    })
}

fn installed(
    api: &impl Evidence,
    m: &Manifest,
    r: &Release,
    receipt: &mut Receipt,
    index: &receipts::Assets,
    hash: &str,
) -> Option<Bundle> {
    let Some(a) = &r.consumer else {
        receipt.consumer_proof = missing();
        return None;
    };
    let result = checked(&mut receipt.consumer_proof, url(a), || {
        let b = hosted::artifact(api, m, a, Producer::Consumer)?;
        receipts::consumers(m, r, &b, index, hash)?;
        Ok(b)
    });
    if result.is_some() {
        receipt.nix = receipt.consumer_proof.clone();
        receipt.wasm = receipt.consumer_proof.clone();
        receipt.action_exact = receipt.consumer_proof.clone();
    }
    result
}

fn release(
    api: &impl Evidence,
    m: &Manifest,
    receipt: &mut Receipt,
    body: Option<&str>,
) -> Option<receipts::Assets> {
    let evidence = format!("https://github.com/{PUBLIC}/releases/tag/{}", m.tag);
    let value = checked(&mut receipt.github_release, evidence.clone(), || {
        let v = api.json(&format!("repos/{PUBLIC}/releases/tags/{}", m.tag))?;
        receipts::release(&v, m)?;
        Ok(v)
    })?;
    // The same identity-bound response also carries the asset inventory.
    // A missing or stale copy must not suppress independent asset checks.
    if let Some(expected) = body {
        if receipts::check_body(&value, expected).is_err() {
            receipt.github_release = state_fact(
                State::Failed,
                "The served Release text does not match the verified preflight copy.",
                Some(evidence.clone()),
            );
        }
    } else {
        receipt.github_release = not_run("Verify the preflight copy before checking Release text.");
    }
    checked(&mut receipt.assets, evidence, || {
        receipts::assets(&value, m)
    })
}

fn latest(api: &impl Evidence, m: &Manifest, index: &receipts::Assets) -> Result<()> {
    let current = api.json(&format!("repos/{PUBLIC}/releases/latest"))?;
    let observed = receipts::assets(&current, m)?;
    ensure!(
        observed.id == index.id && observed.digests == index.digests && observed.body == index.body,
        "latest moved"
    );
    Ok(())
}

fn aliases(
    api: &impl Evidence,
    m: &Manifest,
    r: &Release,
    b: &Bundle,
    x: &receipts::Inputs<'_>,
    receipt: &mut Receipt,
) {
    let Some(a) = &m.promotion else {
        receipt.ghcr_aliases = missing();
        receipt.action_alias = missing();
        return;
    };
    let verified = checked(&mut receipt.ghcr_aliases, url(a), || {
        let promoted = hosted::artifact(api, m, a, Producer::Promotion)?;
        receipts::promotion(m, r, a, &promoted, b, x)?;
        for alias in receipts::aliases(m)? {
            api.image(&alias, x.hash)?;
        }
        Ok(promoted)
    });
    if let Some(p) = verified {
        checked(&mut receipt.action_alias, url(a), || {
            let old = field(p.get("release-alias-promotion.json")?, "v1_before")
                .as_str()
                .context("missing Action precondition")?;
            if old != m.source_sha {
                let comp = api.json(&format!("repos/{PUBLIC}/compare/{old}...{}", m.source_sha))?;
                ensure!(
                    field(&comp, "status") == "ahead"
                        && comp
                            .pointer("/merge_base_commit/sha")
                            .and_then(Value::as_str)
                            == Some(old),
                    "Action was not forward-only"
                );
            }
            api.tag("v1", &m.source_sha)
        });
    }
}

fn observe(api: &impl Evidence, m: &Manifest, names: &[String], receipt: &mut Receipt) {
    if !graph(receipt, api, m) {
        return;
    }
    let attempt = match &m.preflight {
        Some(p) => api
            .preflight(p, &m.workspace_version)
            .unwrap_or_else(|e| preflight::Attempt::incomplete(failure(&e))),
        None => preflight::Attempt::incomplete(missing()),
    };
    if attempt.fact.state == State::Passed && attempt.body.is_some() {
        receipt.preflight_source_sha = Some(m.source_sha.clone());
    }
    receipt.preflight = Some(attempt.fact);
    let preflight_end = attempt.finished;
    let candidate = candidate(api, m, receipt);
    let index = release(api, m, receipt, attempt.body.as_deref());
    let Some(r) = &m.release else {
        receipt.registry = missing();
        receipt.consumer_proof = missing();
        receipt.finalization = missing();
        return;
    };
    let publisher = publisher(api, m, r, receipt, names);
    let (Some((hash, image)), Some(index)) = (candidate, index) else {
        return;
    };
    checked(
        &mut receipt.ghcr_exact,
        format!("{IMAGE}:{}", m.workspace_version),
        || api.image(&m.workspace_version, &hash),
    );
    let consumer = installed(api, m, r, receipt, &index, &hash);
    let (Some(publisher), Some(consumer)) = (publisher, consumer) else {
        return;
    };
    if receipt.github_release.state != State::Passed {
        receipt.finalization = not_run("Verify the tagged Release text before checking latest.");
        return;
    }
    let x = receipts::Inputs {
        names,
        publisher: &publisher,
        consumer: &consumer,
        index: &index,
        hash: &hash,
    };
    let Some(a) = &r.finalization else {
        receipt.finalization = missing();
        return;
    };
    let finalized = checked(&mut receipt.finalization, url(a), || {
        let b = hosted::artifact(api, m, a, Producer::Finalization)?;
        ensure!(
            image.finished < b.triggered && preflight_end.is_some_and(|end| end < b.triggered),
            "candidate and preflight must precede the original release push"
        );
        ensure!(
            publisher.triggered == b.triggered
                && consumer.triggered == b.triggered
                && publisher.started == b.started
                && consumer.started == b.started
                && publisher.finished == b.finished
                && consumer.finished == b.finished,
            "inconsistent release chronology"
        );
        receipts::finalization(m, r, &b, &x)?;
        latest(api, m, &index)?;
        Ok(b)
    });
    if let Some(b) = finalized {
        aliases(api, m, r, &b, &x, receipt);
        if latest(api, m, &index).is_err() {
            receipt.finalization = unavailable();
        }
    }
}

fn ready(receipt: &Receipt) -> bool {
    receipt.schema == "tokmd.release_status.v3"
        && receipt.schema_version == 3
        && receipt.rc_policy.is_none()
        && receipt.preflight_source_sha.is_some()
        && receipt.preflight_source_sha == receipt.source.sha
        && receipt
            .preflight
            .as_ref()
            .is_some_and(|p| p.state == State::Passed)
        && receipt
            .candidate
            .as_ref()
            .is_some_and(|c| c.state == State::Passed)
        && required_facts_pass(receipt)
}

pub(super) fn inspect(mut receipt: Receipt, path: &Path) -> Result<Receipt> {
    let m = Manifest::load(path, &receipt.tag)?;
    prepare(&mut receipt);
    if receipt.source.state != State::Passed
        || receipt.git_tag.state != State::Passed
        || receipt.source.sha.as_deref() != Some(m.source_sha.as_str())
    {
        receipt.publication.state = State::Unavailable;
        receipt.publication.detail =
            Some("Component source must match the clean local tag and checkout.".into());
        return Ok(receipt);
    }
    let Ok(plan) = Plan::current(&m.source_sha, &m.source_tree, &m.workspace_version) else {
        receipt.publication.state = State::Unavailable;
        receipt.publication.detail =
            Some("Cannot resolve the exact clean publication plan and tree.".into());
        return Ok(receipt);
    };
    let api = Live {
        github: preflight::github::Client::new(),
        plan,
    };
    observe(&api, &m, &api.plan.names(), &mut receipt);
    let verified = ready(&receipt) && graph(&mut receipt, &api, &m);
    // Complete all remote reads before rechecking the local source and tag.
    let mut current = inspect_local(&m.tag)?;
    if current.source != receipt.source || current.git_tag != receipt.git_tag {
        prepare(&mut current);
        current.publication.state = State::Unavailable;
        current.publication.detail = Some("Checkout changed during inspection.".into());
        return Ok(current);
    }
    // No CLI path accepts a mock provider or turns a fixture into an authenticated result.
    if verified {
        receipt.authenticated = true;
        receipt.complete = true;
    }
    Ok(receipt)
}

#[cfg(test)]
mod tests;
