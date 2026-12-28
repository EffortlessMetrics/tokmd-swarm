//! Bind downloaded preflight evidence to a GitHub dispatch and an explicit Git source.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::Value;

use super::{ReleaseState, StateFact, state_fact};
use crate::tasks::proof_plan::AffectedPlanFiles;

#[path = "preflight_github.rs"]
pub(super) mod github;
#[path = "preflight_archive.rs"]
pub(super) mod preflight_archive;

const WORKFLOW: &str = ".github/workflows/release-preflight.yml";
const WORKFLOW_BYTES: &[u8] = include_bytes!("../../../.github/workflows/release-preflight.yml");
const JOB: &str = "Exact-source release preflight";
const UPLOAD: &str = "Upload terminal release-preflight evidence";
const ENFORCE: &str = "Enforce terminal release-preflight decision";
const MAX_ARCHIVE: usize = 64 << 20;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    repository: String,
    tag: String,
    source_sha: String,
    affected_base_sha: String,
    release_kind: String,
    run_id: u64,
    run_attempt: u64,
    job_id: u64,
    artifact_id: u64,
    artifact_digest: String,
}

fn lower_hex(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

fn commit_id(value: &str) -> bool {
    super::validate_sha("preflight commit", Some(value)).is_ok() && lower_hex(value)
}

impl Manifest {
    fn read(path: &Path, tag: &str, sha: &str, version: &str) -> Result<Self> {
        let f = super::open_regular(path, "manifest")?;
        let mut bytes = Vec::new();
        f.take(16385).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= 16384, "oversized preflight manifest");
        let m: Self = serde_json::from_slice(&bytes).context("parse preflight expectations")?;
        m.validate(tag, sha, version)?;
        Ok(m)
    }

    pub(super) fn validate(&self, tag: &str, sha: &str, version: &str) -> Result<()> {
        let m = self;
        ensure!(
            matches!(
                m.repository.as_str(),
                "EffortlessMetrics/tokmd-swarm" | "EffortlessMetrics/tokmd"
            ),
            "unsupported release repository"
        );
        ensure!(
            commit_id(&m.source_sha) && commit_id(&m.affected_base_sha),
            "invalid source or affected-base commit"
        );
        ensure!(
            m.tag == tag && m.source_sha == sha && m.tag.strip_prefix('v') == Some(version),
            "manifest does not identify the verified release source/tag"
        );
        let expected_kind =
            super::rc::kind(version).context("invalid release version or RC number")?;
        ensure!(
            m.release_kind == expected_kind,
            "release tag and preflight kind disagree"
        );
        ensure!(
            [m.run_id, m.run_attempt, m.job_id, m.artifact_id]
                .iter()
                .all(|n| *n > 0),
            "missing Actions identifier"
        );
        let digest = m
            .artifact_digest
            .strip_prefix("sha256:")
            .context("expected a SHA-256 digest")?;
        ensure!(
            digest.len() == 64 && lower_hex(digest),
            "invalid SHA-256 digest"
        );
        Ok(())
    }

    pub(super) fn identifies_import(&self, repository: &str, base: &str) -> bool {
        self.repository == repository && self.affected_base_sha == base
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Binding {
    Tag,
    ProtectedMain,
}

impl Binding {
    fn check_remote(self, client: &github::Client, m: &Manifest) -> Result<()> {
        match self {
            Self::Tag => client.check_tag(&m.repository, &m.tag, &m.source_sha),
            Self::ProtectedMain => check_main(
                &client.json(&format!("repos/{}/branches/main", m.repository))?,
                &m.source_sha,
            ),
        }
    }

    fn check_producer(self, run: &Value, m: &Manifest) -> Result<()> {
        check_run(run, m)?;
        if self == Self::ProtectedMain {
            ensure!(
                field(run, "/head_branch") == "main"
                    && field(run, "/head_sha") == m.source_sha.as_str(),
                "pre-tag workflow did not run on the selected main commit"
            );
        }
        Ok(())
    }
}

fn check_main(branch: &Value, sha: &str) -> Result<()> {
    ensure!(
        field(branch, "/name") == "main"
            && field(branch, "/protected") == true
            && field(branch, "/commit/sha") == sha,
        "protected main does not match the selected source"
    );
    Ok(())
}

pub(super) fn verify(
    path: &Path,
    tag: &str,
    source: &str,
    version: &str,
    binding: Binding,
) -> StateFact {
    match Manifest::read(path, tag, source, version).and_then(|m| observe(&m, version, binding)) {
        Ok(fact) => fact,
        Err(error) => state_fact(
            ReleaseState::Unavailable,
            &format!("Preflight evidence unavailable: {error}"),
            None,
        ),
    }
}

// Missing or ill-typed API fields fail the matching predicate.
fn field<'a>(value: &'a Value, path: &str) -> &'a Value {
    value.pointer(path).unwrap_or(&Value::Null)
}

fn check_run(run: &Value, m: &Manifest) -> Result<()> {
    ensure!(
        field(run, "/id").as_u64() == Some(m.run_id)
            && field(run, "/run_attempt").as_u64() == Some(m.run_attempt),
        "wrong workflow run or attempt"
    );
    ensure!(
        field(run, "/path").as_str() == Some(WORKFLOW)
            && field(run, "/event") == "workflow_dispatch",
        "unsupported producer workflow or trigger"
    );
    ensure!(
        field(run, "/repository/full_name") == m.repository.as_str()
            && field(run, "/head_repository/full_name") == m.repository.as_str(),
        "foreign workflow repository"
    );
    let repo = field(run, "/repository/id")
        .as_u64()
        .context("missing repository ID")?;
    ensure!(
        repo > 0 && field(run, "/head_repository/id").as_u64() == Some(repo),
        "foreign workflow source"
    );
    ensure!(
        field(run, "/head_sha").as_str().is_some_and(commit_id),
        "missing immutable workflow revision"
    );
    // This provider-generated name comes from the dispatch inputs before checkout.
    ensure!(
        field(run, "/display_title")
            == format!("Release preflight {} ({})", m.source_sha, m.release_kind).as_str(),
        "dispatch source or kind differs from requested release"
    );
    Ok(())
}

fn check_job<'a>(list: &'a Value, m: &Manifest, run_head: &str) -> Result<(&'a Value, u64)> {
    let jobs = field(list, "/jobs")
        .as_array()
        .context("missing attempt jobs")?;
    ensure!(
        field(list, "/total_count").as_u64() == Some(1) && jobs.len() == 1,
        "unexpected preflight attempt job set"
    );
    let job = jobs.first().context("missing preflight job")?;
    ensure!(
        field(job, "/id").as_u64() == Some(m.job_id)
            && field(job, "/run_id").as_u64() == Some(m.run_id)
            && field(job, "/run_attempt").as_u64() == Some(m.run_attempt)
            && field(job, "/head_sha") == run_head
            && field(job, "/name") == JOB
            && field(job, "/status") == "completed",
        "foreign or nonterminal preflight job"
    );
    let steps = field(job, "/steps")
        .as_array()
        .context("missing attempt steps")?;
    let mut uploads = steps.iter().filter(|s| field(s, "/name") == UPLOAD);
    let upload = uploads.next().context("missing artifact upload")?;
    ensure!(
        uploads.next().is_none()
            && field(upload, "/status") == "completed"
            && field(upload, "/conclusion") == "success",
        "artifact upload did not succeed uniquely"
    );
    let step = field(upload, "/number")
        .as_u64()
        .filter(|v| *v > 0)
        .context("missing upload step number")?;
    Ok((job, step))
}

fn check_artifact(a: &Value, m: &Manifest, repo_id: u64, run_head: &str) -> Result<()> {
    ensure!(
        field(a, "/id").as_u64() == Some(m.artifact_id)
            && field(a, "/name") == format!("release-preflight-{}", m.source_sha).as_str()
            && field(a, "/expired").as_bool() == Some(false),
        "missing, expired or different artifact"
    );
    let r = field(a, "/workflow_run");
    ensure!(
        field(r, "/id").as_u64() == Some(m.run_id)
            && field(r, "/repository_id").as_u64() == Some(repo_id)
            && field(r, "/head_repository_id").as_u64() == Some(repo_id)
            && field(r, "/head_sha") == run_head,
        "artifact belongs to a different run or repository"
    );
    ensure!(
        field(a, "/digest") == m.artifact_digest.as_str(),
        "service digest differs from the requested artifact digest"
    );
    Ok(())
}

fn check_upload_log(bytes: Vec<u8>, step: u64, m: &Manifest) -> Result<()> {
    verify_upload(
        bytes,
        JOB,
        step,
        &format!("release-preflight-{}", m.source_sha),
        m.artifact_id,
        &m.artifact_digest,
    )
}

pub(super) fn verify_upload(
    bytes: Vec<u8>,
    job: &str,
    step: u64,
    name: &str,
    id: u64,
    artifact_digest: &str,
) -> Result<()> {
    let mut archive = preflight_archive::open_archive(bytes)?;
    // The provider separates step output in its attempt ZIP; other steps cannot supply this entry.
    let prefix = format!("{job}/{step}_");
    let mut members = Vec::new();
    for name in archive.file_names() {
        let name = name?;
        if let Some(rest) = name.strip_prefix(&prefix)
            && rest.ends_with(".txt")
            && !rest.contains('/')
        {
            members.push(name.into_owned());
        }
    }
    let [filename] = members.as_slice() else {
        bail!("missing or ambiguous attempt-scoped upload log");
    };
    let entry = archive.by_name(filename)?;
    ensure!(entry.size() <= 1 << 20, "upload log is too large");
    let mut log = String::new();
    entry.take((1 << 20) + 1).read_to_string(&mut log)?;
    ensure!(log.len() <= 1 << 20, "upload log is too large");
    let artifact = format!("Artifact {name} successfully finalized. Artifact ID {id}");
    let digest = format!(
        "SHA256 digest of uploaded artifact is {}",
        artifact_digest
            .strip_prefix("sha256:")
            .context("missing digest")?
    );
    let mut has_id = false;
    let mut has_digest = false;
    for line in log.lines() {
        if let Some((timestamp, message)) = line.split_once(' ')
            && time::OffsetDateTime::parse(
                timestamp.trim_start_matches('\u{feff}'),
                &time::format_description::well_known::Rfc3339,
            )
            .is_ok()
        {
            if message.starts_with("Artifact ")
                && message.contains("successfully finalized. Artifact ID ")
            {
                ensure!(
                    !has_id && message == artifact,
                    "ambiguous upload artifact ID"
                );
                has_id = true;
            }
            if message.starts_with("SHA256 digest of uploaded artifact is ") {
                ensure!(!has_digest && message == digest, "ambiguous upload digest");
                has_digest = true;
            }
        }
    }
    ensure!(
        has_id && has_digest,
        "upload step did not attest the selected artifact ID and digest"
    );
    Ok(())
}

pub(super) fn check_digest(blob: &[u8], expected: &str) -> Result<()> {
    use std::fmt::Write as _;
    let mut actual = String::from("sha256:");
    for byte in Sha256::digest(blob) {
        write!(actual, "{byte:02x}")?;
    }
    ensure!(expected == actual, "downloaded artifact digest mismatch");
    Ok(())
}

fn pending_fact(run: &Value, workflow: &[u8]) -> Result<Option<StateFact>> {
    ensure!(
        workflow == WORKFLOW_BYTES,
        "unrecognized producer workflow revision"
    );
    match field(run, "/status").as_str() {
        Some("completed") => Ok(None),
        Some("queued" | "in_progress" | "pending" | "waiting" | "requested") => {
            Ok(Some(state_fact(
                ReleaseState::Pending,
                "Preflight attempt has no terminal result",
                None,
            )))
        }
        _ => bail!("unknown run status"),
    }
}

/// The body remains private to this inspection. It is never accepted as
/// a manifest field, logged as a diagnostic or serialized in the receipt.
pub(super) struct Attempt {
    pub(super) fact: StateFact,
    pub(super) finished: Option<time::OffsetDateTime>,
    pub(super) body: Option<String>,
}

impl Attempt {
    pub(super) fn incomplete(fact: StateFact) -> Self {
        Self {
            fact,
            finished: None,
            body: None,
        }
    }
}

fn checked_plans(root: &Path, m: &Manifest) -> Result<AffectedPlanFiles> {
    use crate::proof::{policy::parse_policy_str, validate::validate_policy};
    use crate::tasks::{affected, proof_plan};

    let git = |args: &[&str]| -> Result<Vec<u8>> {
        let output = super::local_git_command(root, std::ffi::OsStr::new("git"))
            .env("GIT_NO_LAZY_FETCH", "1")
            .args(args)
            .output()?;
        ensure!(
            output.status.success(),
            "cannot reproduce preflight planning inputs"
        );
        Ok(output.stdout)
    };
    let base = m.affected_base_sha.as_str();
    let head = m.source_sha.as_str();
    ensure!(
        String::from_utf8(git(&[
            "rev-parse",
            "--verify",
            &format!("{base}^{{commit}}")
        ])?)?
        .trim_end()
            == base,
        "affected base must be an exact commit"
    );
    git(&["merge-base", "--is-ancestor", base, head])?;
    let paths = affected::parse_diff_paths(git(&[
        // The --no-relative flag requires Git 2.28.
        "-c",
        "diff.relative=false",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--name-only",
        "-z",
        base,
        head,
        "--",
    ])?)?;
    ensure!(!paths.is_empty(), "empty preflight range");

    // Read the policy from the selected commit even when the caller's
    // checkout has unrelated ignored or untracked files.
    let bytes = git(&["cat-file", "blob", &format!("{head}:ci/proof.toml")])?;
    let policy = parse_policy_str(std::str::from_utf8(&bytes)?)?;
    ensure!(
        validate_policy(&policy).is_empty(),
        "invalid source proof policy"
    );
    let affected = affected::affected_report(&policy, base, head, paths)?;
    ensure!(
        affected.ok && affected.unknown_files.is_empty(),
        "unmapped preflight paths"
    );
    proof_plan::affected_plan_files(&policy, affected)
}

fn checked_outputs(root: &Path, m: &Manifest) -> Result<(String, AffectedPlanFiles)> {
    use std::ffi::OsStr;
    let git = OsStr::new("git");
    ensure!(
        super::local_head_sha(root, git)?.as_deref() == Some(m.source_sha.as_str())
            && !super::local_has_tracked_changes(root, git)?,
        "release body source changed"
    );
    check_inputs(root, m)?;
    let body = crate::tasks::changelog::check::release_body(root, &m.tag)?;
    Ok((body, checked_plans(root, m)?))
}

fn check_inputs(root: &Path, m: &Manifest) -> Result<()> {
    let git = std::ffi::OsStr::new("git");
    // General source checks ignore untracked outputs. Never let an untracked
    // input (even a gitignored narrative or ledger) stand in for a release file.
    let mut files = super::local_git_command(root, git);
    files.env("GIT_OPTIONAL_LOCKS", "0").args([
        "ls-files",
        "--others",
        "-z",
        "--",
        ".changes",
        ".changie.yaml",
        ".changie-version",
        "CHANGELOG.md",
        "Cargo.toml",
    ]);
    if m.release_kind == "stable" {
        files.arg("CITATION.cff");
        let key = m.tag.strip_prefix('v').context("missing stable tag")?;
        for suffix in ["", "-readiness", "-ledger"] {
            files.arg(format!("docs/releases/{key}{suffix}.md"));
        }
    }
    let others = files.output()?;
    ensure!(
        others.status.success() && others.stdout.is_empty(),
        "unverified release body input"
    );
    Ok(())
}

fn observe(m: &Manifest, version: &str, binding: Binding) -> Result<StateFact> {
    Ok(observe_attempt(m, version, binding, false)?.fact)
}

pub(super) fn observe_attempt(
    m: &Manifest,
    version: &str,
    binding: Binding,
    with_times: bool,
) -> Result<Attempt> {
    let client = github::Client::new();
    let repo = format!("repos/{}", m.repository);
    binding.check_remote(&client, m)?;
    let attempt = format!(
        "{repo}/actions/runs/{}/attempts/{}",
        m.run_id, m.run_attempt
    );
    let run = client.json(&attempt)?;
    binding.check_producer(&run, m)?;
    let run_head = field(&run, "/head_sha")
        .as_str()
        .context("missing workflow revision")?;
    let workflow = client.raw_file(
        &format!("{repo}/contents/{WORKFLOW}?ref={run_head}"),
        1 << 20,
    )?;
    if let Some(pending) = pending_fact(&run, &workflow)? {
        return Ok(Attempt::incomplete(pending));
    }
    let jobs = client.json(&format!("{attempt}/jobs?per_page=100"))?;
    let (job, step) = check_job(&jobs, m, run_head)?;
    let endpoint = format!("{repo}/actions/artifacts/{}", m.artifact_id);
    let artifact = client.json(&endpoint)?;
    let repo_id = field(&run, "/repository/id")
        .as_u64()
        .context("missing repository ID")?;
    check_artifact(&artifact, m, repo_id, run_head)?;
    let size = field(&artifact, "/size_in_bytes")
        .as_u64()
        .context("missing artifact size")?;
    ensure!(
        size > 0 && size <= MAX_ARCHIVE as u64,
        "artifact exceeds download budget or is empty"
    );
    check_upload_log(
        client.bytes(&format!("{attempt}/logs"), MAX_ARCHIVE)?,
        step,
        m,
    )
    .context("attempt upload log did not attest the selected artifact and digest")?;
    let blob = client.bytes(&format!("{endpoint}/zip"), MAX_ARCHIVE)?;
    ensure!(
        blob.len() as u64 == size,
        "artifact download length mismatch"
    );
    check_digest(&blob, &m.artifact_digest)?;
    let mut observed = preflight_archive::verify_archive(blob, m, version, || {
        let root = super::find_workspace_root(&std::env::current_dir()?)?;
        checked_outputs(&root, m)
    })
    .context("invalid preflight archive, receipt or command observations")?;
    let fact = &mut observed.fact;
    let enforcement = field(job, "/steps")
        .as_array()
        .context("missing producer steps")?
        .iter()
        .filter(|s| field(s, "/name") == ENFORCE)
        .collect::<Vec<_>>();
    if fact.state == ReleaseState::Passed
        && !(field(&run, "/conclusion") == "success"
            && field(job, "/conclusion") == "success"
            && matches!(enforcement.as_slice(),[s] if field(s, "/status")=="completed" && field(s, "/conclusion")=="success"))
    {
        bail!("receipt pass disagrees with the producer's terminal decision");
    }
    // A rerun or source-ref move while downloading evidence invalidates a pass.
    if fact.state == ReleaseState::Passed {
        let latest = client.json(&format!("{repo}/actions/runs/{}", m.run_id))?;
        binding.check_producer(&latest, m)?;
        ensure!(
            field(&latest, "/repository/id").as_u64() == Some(repo_id)
                && field(&latest, "/head_sha") == run_head
                && field(&latest, "/status") == "completed"
                && field(&latest, "/conclusion") == "success",
            "preflight producer changed during verification"
        );
        binding.check_remote(&client, m)?;
    }
    fact.evidence = Some(format!(
        "https://github.com/{}/actions/runs/{}/attempts/{} job={} artifact={} {}",
        m.repository, m.run_id, m.run_attempt, m.job_id, m.artifact_id, m.artifact_digest
    ));
    if binding == Binding::ProtectedMain
        && let Some(ref mut evidence) = fact.evidence
    {
        evidence.push_str(&format!(" pre-tag protected-main={}", m.source_sha));
    }
    let finished = if with_times && fact.state == ReleaseState::Passed {
        let parse = |v: &Value| -> Result<time::OffsetDateTime> {
            Ok(time::OffsetDateTime::parse(
                v.as_str().context("missing attempt time")?,
                &time::format_description::well_known::Rfc3339,
            )?)
        };
        let finished = parse(field(&run, "/updated_at"))?;
        let completed = parse(field(job, "/completed_at"))?;
        ensure!(
            parse(field(&run, "/run_started_at"))? <= completed && completed <= finished,
            "invalid preflight job interval"
        );
        Some(finished)
    } else {
        None
    };
    observed.finished = finished;
    Ok(observed)
}

#[cfg(test)]
#[path = "preflight_verifier_tests.rs"]
mod tests;
