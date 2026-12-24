//! Only the official GitHub repository and fixed read-only APIs supply hosted facts.
use super::manifest::{Locator, Manifest};
use super::{Evidence, IMAGE, PUBLIC, SWARM, preflight, unique};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, io::Read};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

const PATH: &str = "repos/EffortlessMetrics/tokmd";
const WORKFLOWS: &str = ".github/workflows";
const RELEASE: &str = "release.yml";
const CONSUMER: &str = "release-consumer-smoke.yml";
const CANDIDATE: &str = "release-candidate.yml";
const PROMOTION: &str = "promote-release-aliases.yml";
const MAX_ARTIFACT: usize = 8_000_000;

pub(super) fn time(v: &Value) -> Result<OffsetDateTime> {
    let text = v.as_str().context("missing UTC observation time")?;
    ensure!(text.ends_with('Z'), "expected UTC observation");
    Ok(OffsetDateTime::parse(text, &Rfc3339)?)
}

pub(super) fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(&Value::Null)
}

pub(super) fn array<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    Ok(field(v, key)
        .as_array()
        .context("missing array")?
        .as_slice())
}

pub(super) fn expected_workflow(file: &str) -> Result<&'static [u8]> {
    match file {
        RELEASE => Ok(include_bytes!(
            "../../../../../.github/workflows/release.yml"
        )),
        CONSUMER => Ok(include_bytes!(
            "../../../../../.github/workflows/release-consumer-smoke.yml"
        )),
        CANDIDATE => Ok(include_bytes!(
            "../../../../../.github/workflows/release-candidate.yml"
        )),
        PROMOTION => Ok(include_bytes!(
            "../../../../../.github/workflows/promote-release-aliases.yml"
        )),
        _ => anyhow::bail!("unknown release producer"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Producer {
    Candidate,
    Publisher,
    Consumer,
    Finalization,
    Promotion,
}

impl Producer {
    pub(super) fn workflow(self) -> &'static str {
        match self {
            Self::Candidate => CANDIDATE,
            Self::Promotion => PROMOTION,
            _ => RELEASE,
        }
    }
    pub(super) fn job(self) -> &'static str {
        match self {
            Self::Candidate => "Assemble and verify pre-tag candidate image",
            Self::Publisher => "Publish to crates.io",
            Self::Consumer => "Verify exact-tag Action default / Aggregate consumer-smoke receipt",
            Self::Finalization => "Finalize stable GitHub Release",
            Self::Promotion => "Promote exact release aliases",
        }
    }
    pub(super) fn steps(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Candidate => (
                "Upload candidate receipt",
                &[
                    "Verify candidate anonymously and record digest",
                    "Mark candidate verified",
                ],
            ),
            Self::Publisher => (
                "Upload publication evidence even after failure",
                &["Publish crates with identity-bound receipts"],
            ),
            Self::Consumer => (
                "Upload consolidated receipt",
                &[
                    "Build machine-readable receipt and summary",
                    "Enforce aggregate verdict",
                ],
            ),
            Self::Finalization => (
                "Retain finalization evidence",
                &["Verify receipts and finalize stable release"],
            ),
            Self::Promotion => (
                "Retain promotion progress and readbacks",
                &["Verify release evidence and advance stable aliases"],
            ),
        }
    }
    pub(super) fn artifact(self, m: &Manifest, a: &Locator) -> String {
        let source = &m.source_sha;
        let attempt = a.run_attempt;
        match self {
            Self::Candidate => format!("container-candidate-{source}"),
            Self::Publisher => format!("release-publish-{source}-{attempt}"),
            Self::Consumer => format!("consumer-smoke-final-{source}-{attempt}"),
            Self::Finalization => format!("release-finalization-{source}-{attempt}"),
            Self::Promotion => format!("release-alias-promotion-{}-{attempt}", a.run_id),
        }
    }
    fn files(self, m: &Manifest) -> Vec<String> {
        match self {
            Self::Candidate => vec![format!("container-candidate-{}.json", m.source_sha)],
            Self::Publisher => vec![
                "workflow-identity.json".into(),
                "publish-receipt.json".into(),
                "registry-inventory.json".into(),
            ],
            Self::Consumer => vec![
                "tokmd.release_consumer_smoke.v2.json".into(),
                "release-consumer-smoke.md".into(),
            ],
            Self::Finalization => vec!["tokmd.release_finalization.v1.json".into()],
            Self::Promotion => vec!["release-alias-promotion.json".into()],
        }
    }
}

pub(super) struct Bundle {
    pub(super) reference: Value,
    pub(super) triggered: OffsetDateTime,
    pub(super) started: OffsetDateTime,
    pub(super) uploaded: OffsetDateTime,
    pub(super) finished: OffsetDateTime,
    pub(super) files: BTreeMap<String, Value>,
}

impl Bundle {
    pub(super) fn get(&self, file: &str) -> Result<&Value> {
        self.files.get(file).context("missing release receipt")
    }
}

pub(super) fn graph(api: &impl Evidence, m: &Manifest) -> Result<()> {
    for repo in [PUBLIC, SWARM] {
        let branch = api.json(&format!("repos/{repo}/branches/main"))?;
        ensure!(
            field(&branch, "name") == "main"
                && field(&branch, "protected") == true
                && branch.pointer("/commit/sha") == Some(&json!(m.source_sha)),
            "publication and swarm must both point to the protected import"
        );
    }
    api.tag(&m.tag, &m.source_sha)?;
    let commit = api.json(&format!("{PATH}/git/commits/{}", m.source_sha))?;
    let source = api.json(&format!("{PATH}/git/commits/{}", m.swarm_sha))?;
    let [first, second] = array(&commit, "parents")? else {
        anyhow::bail!("import needs two parents")
    };
    ensure!(
        field(&commit, "sha") == &m.source_sha
            && field(&source, "sha") == &m.swarm_sha
            && field(first, "sha") == &m.publication_base_sha
            && field(second, "sha") == &m.swarm_sha
            && commit.pointer("/tree/sha") == Some(&json!(m.source_tree))
            && source.pointer("/tree/sha") == commit.pointer("/tree/sha"),
        "import differs from reviewed swarm tree"
    );
    let comparison = api.json(&format!(
        "{PATH}/compare/{}...{}",
        m.publication_base_sha, m.swarm_sha
    ))?;
    ensure!(
        field(&comparison, "status") == "ahead"
            && field(&comparison, "behind_by") == 0
            && comparison.pointer("/merge_base_commit/sha") == Some(&json!(m.publication_base_sha)),
        "divergent publication base"
    );
    Ok(())
}

fn run_details(r: &Value, m: &Manifest, a: &Locator, kind: Producer) -> Result<u64> {
    let release = kind.workflow() == RELEASE;
    let reference = if release { m.tag.as_str() } else { "main" };
    let event = if release { "push" } else { "workflow_dispatch" };
    let id = r
        .pointer("/repository/id")
        .and_then(Value::as_u64)
        .context("missing repository ID")?;
    ensure!(
        id > 0
            && r.pointer("/head_repository/id").and_then(Value::as_u64) == Some(id)
            && r.pointer("/head_repository/full_name")
                .and_then(Value::as_str)
                == Some(PUBLIC)
            && r.pointer("/repository/full_name").and_then(Value::as_str) == Some(PUBLIC)
            && field(r, "id") == a.run_id
            && field(r, "run_attempt") == a.run_attempt
            && field(r, "event") == event
            && field(r, "path") == &format!("{WORKFLOWS}/{}", kind.workflow())
            && field(r, "head_sha") == &m.source_sha
            && field(r, "head_branch") == reference
            && field(r, "status") == "completed"
            && field(r, "conclusion") == "success",
        "invalid workflow attempt"
    );
    Ok(id)
}

fn step(job: &Value, name: &str) -> Result<u64> {
    let mut steps = array(job, "steps")?
        .iter()
        .filter(|s| field(s, "name") == name);
    let s = steps.next().context("missing command")?;
    ensure!(
        steps.next().is_none()
            && field(s, "status") == "completed"
            && field(s, "conclusion") == "success",
        "skipped or ambiguous command"
    );
    field(s, "number")
        .as_u64()
        .filter(|n| *n > 0)
        .context("missing step number")
}

fn job<'a>(list: &'a Value, m: &Manifest, a: &Locator, kind: Producer) -> Result<(&'a Value, u64)> {
    let rows = array(list, "jobs")?;
    ensure!(
        field(list, "total_count").as_u64() == Some(rows.len() as u64),
        "truncated producer jobs"
    );
    let mut matching = rows.iter().filter(|j| field(j, "name") == kind.job());
    let j = matching.next().context("missing producer job")?;
    ensure!(
        matching.next().is_none()
            && field(j, "id") == a.job_id
            && field(j, "run_id") == a.run_id
            && field(j, "run_attempt") == a.run_attempt
            && field(j, "head_sha") == &m.source_sha
            && field(j, "status") == "completed"
            && field(j, "conclusion") == "success",
        "wrong terminal job"
    );
    let (upload, commands) = kind.steps();
    for name in commands {
        step(j, name)?;
    }
    Ok((j, step(j, upload)?))
}

fn unpack(blob: Vec<u8>, names: &[String]) -> Result<BTreeMap<String, Value>> {
    let mut archive = preflight::preflight_archive::open_archive(blob)?;
    ensure!(archive.len() == names.len(), "wrong evidence file count");
    let mut out = BTreeMap::new();
    for name in names {
        let entry = archive.by_name(name.as_str())?;
        let size = entry.size();
        ensure!(
            entry.is_file() && (1..=4_000_000).contains(&size),
            "unexpected member type or size"
        );
        let mut bytes = Vec::new();
        entry.take(size + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 == size, "invalid receipt length");
        if name.ends_with(".json") {
            out.insert(name.clone(), unique::parse(&bytes)?);
        }
    }
    Ok(out)
}

pub(super) fn artifact(
    api: &impl Evidence,
    m: &Manifest,
    a: &Locator,
    kind: Producer,
) -> Result<Bundle> {
    let root = format!("{PATH}/actions/runs/{}", a.run_id);
    let attempt = format!("{root}/attempts/{}", a.run_attempt);
    let r = api.json(&attempt)?;
    let repo = run_details(&r, m, a, kind)?;
    let started = time(field(&r, "run_started_at"))?;
    let finished = time(field(&r, "updated_at"))?;
    for file in [
        Some(kind.workflow()),
        (kind == Producer::Consumer).then_some(CONSUMER),
    ]
    .into_iter()
    .flatten()
    {
        let workflow = api.raw(&format!(
            "{PATH}/contents/{WORKFLOWS}/{file}?ref={}",
            m.source_sha
        ))?;
        ensure!(
            workflow == expected_workflow(file)?,
            "producer workflow mismatch"
        );
    }
    let jobs = api.json(&format!("{attempt}/jobs?per_page=100"))?;
    let (j, upload) = job(&jobs, m, a, kind)?;
    let name = kind.artifact(m, a);
    let list = api.json(&format!("{root}/artifacts?name={name}&per_page=100"))?;
    let [item] = array(&list, "artifacts")? else {
        anyhow::bail!("missing or duplicate artifact")
    };
    let size = field(item, "size_in_bytes")
        .as_u64()
        .context("missing artifact size")?;
    let uploaded = time(field(item, "created_at"))?;
    ensure!(
        field(&list, "total_count") == 1
            && field(item, "name") == &name
            && field(item, "id") == a.artifact_id
            && field(item, "digest") == &a.artifact_digest
            && field(item, "expired") == false
            && item.pointer("/workflow_run/id") == Some(&json!(a.run_id))
            && item.pointer("/workflow_run/repository_id") == Some(&json!(repo))
            && item.pointer("/workflow_run/head_repository_id") == Some(&json!(repo))
            && item.pointer("/workflow_run/head_sha") == Some(&json!(m.source_sha))
            && (1..=MAX_ARTIFACT as u64).contains(&size)
            && started <= time(field(j, "started_at"))?
            && time(field(j, "started_at"))? <= uploaded
            && uploaded <= time(field(j, "completed_at"))?
            && time(field(j, "completed_at"))? <= finished,
        "stale or foreign artifact"
    );
    // Only the candidate artifact name omits the attempt. Require the attempt-scoped
    // step log to bind its artifact ID and uploaded SHA-256 to the successful job.
    if kind == Producer::Candidate {
        let logs = api.bytes(&format!("{attempt}/logs"), 64 << 20)?;
        preflight::verify_upload(
            logs,
            kind.job(),
            upload,
            &name,
            a.artifact_id,
            &a.artifact_digest,
        )?;
    }
    let blob = api.bytes(
        &format!("{PATH}/actions/artifacts/{}/zip", a.artifact_id),
        MAX_ARTIFACT,
    )?;
    ensure!(blob.len() as u64 == size, "artifact length mismatch");
    preflight::check_digest(&blob, &a.artifact_digest)?;
    let files = unpack(blob, &kind.files(m))?;
    // On reruns the attempt was created later. Only the run root carries
    // the original dispatch/push timestamp. Its updated_at can change long
    // after the workflow ends, so use the attempt's terminal time above.
    let latest = api.json(&root)?;
    let triggered = time(field(&latest, "created_at"))?;
    ensure!(
        run_details(&latest, m, a, kind)? == repo
            && triggered <= started
            && time(field(&latest, "run_started_at"))? == started
            && time(field(&r, "created_at"))? >= triggered
            && time(field(&r, "created_at"))? <= finished,
        "producer moved or has inconsistent timestamps"
    );
    Ok(Bundle {
        reference: json!({"name":name,"digest":a.artifact_digest,"id":a.artifact_id,"created_at":field(item,"created_at")}),
        triggered,
        started,
        uploaded,
        finished,
        files,
    })
}

pub(super) fn image(data: &[u8], digest: &str) -> Result<()> {
    preflight::check_digest(data, digest)?;
    let doc = unique::parse(data)?;
    ensure!(
        field(&doc, "schemaVersion") == 2,
        "expected a manifest index"
    );
    for arch in ["amd64", "arm64"] {
        let mut matches = array(&doc, "manifests")?.iter().filter(|e| {
            e.pointer("/platform/os").and_then(Value::as_str) == Some("linux")
                && e.pointer("/platform/architecture").and_then(Value::as_str) == Some(arch)
        });
        let member = matches.next().context("missing image platform")?;
        ensure!(
            matches.next().is_none()
                && field(member, "digest")
                    .as_str()
                    .is_some_and(super::manifest::digest),
            "invalid image platform"
        );
    }
    Ok(())
}

pub(super) fn public_image(reference: &str, digest: &str) -> Result<()> {
    use std::process::{Command, Stdio};
    let dir = tempfile::tempdir()?;
    let mut command = Command::new("docker");
    command
        .arg("--config")
        .arg(dir.path())
        .args(["buildx", "imagetools", "inspect", "--raw"])
        .arg(format!("{IMAGE}:{reference}"))
        .env_remove("DOCKER_AUTH_CONFIG")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let data = preflight::github::bounded_read(command, 1 << 20).context(super::Unavailable)?;
    image(&data, digest)
}

// Check public visibility independently of the upload receipt. The publisher
// has its own retry and recovery policy, which must never be entered here.
pub(super) fn visible(plan: &super::Plan) -> Result<bool> {
    use std::time::{Duration, Instant};
    let (members, version, delay) = plan.registry_targets();
    let deadline = Instant::now() + Duration::from_secs(60);
    for (index, name) in members.iter().enumerate() {
        if index > 0 {
            std::thread::sleep(delay);
        }
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_secs()
            .min(10);
        if remaining == 0 {
            return Err(super::Unavailable.into());
        }
        let data = registry_response(name, remaining).context(super::Unavailable)?;
        if !version_visible(&data, name, version)? {
            return Ok(false);
        }
    }
    Ok(!members.is_empty())
}

fn registry_response(name: &str, seconds: u64) -> Result<Vec<u8>> {
    use std::process::{Command, Stdio};
    ensure!(
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
        "invalid package identity"
    );
    let mut command = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    command
        .args([
            "--disable",
            "--proto",
            "=https",
            "--fail",
            "--silent",
            "--connect-timeout",
            "5",
            "--max-time",
        ])
        .arg(seconds.to_string())
        .args([
            "--user-agent",
            "tokmd-xtask-release-status (https://github.com/EffortlessMetrics/tokmd)",
            "--write-out",
            "\\n%{http_code}",
        ])
        .arg(format!("https://crates.io/api/v1/crates/{name}"))
        .env_remove("CARGO_REGISTRY_TOKEN")
        .env_remove("CARGO_REGISTRIES_CRATES_IO_TOKEN")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let data = preflight::github::bounded_read(command, 4 << 20)?;
    Ok(data
        .strip_suffix(b"\n200")
        .context("registry response was not HTTP 200")?
        .to_vec())
}

pub(super) fn version_visible(bytes: &[u8], name: &str, version: &str) -> Result<bool> {
    let response = unique::parse(bytes)?;
    let package = field(&response, "crate");
    ensure!(
        field(package, "id") == name && field(package, "name") == name,
        "foreign crate response"
    );
    let mut matching = array(&response, "versions")?
        .iter()
        .filter(|v| field(v, "num") == version);
    let Some(row) = matching.next() else {
        return Ok(false);
    };
    ensure!(
        matching.next().is_none() && field(row, "crate") == name,
        "ambiguous version identity"
    );
    Ok(field(row, "yanked") == false)
}
