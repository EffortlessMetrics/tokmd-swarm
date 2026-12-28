//! Read-only, fail-closed release state inspection.

mod components;
mod output;
mod preflight_source;

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::workspace::find_workspace_root;
use crate::cli::ReleaseStatusArgs;

#[path = "preflight_verifier.rs"]
mod preflight_verifier;
#[path = "release_rc.rs"]
mod rc;

// Use exactly the same tag policy when assembling the GitHub Release.
pub(super) fn release_kind(version: &str) -> Option<&'static str> {
    rc::kind(version)
}

const SCHEMA: &str = "tokmd.release_status.v2";
const SCHEMA_VERSION: u32 = 2;
const MAX_FIXTURE_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum ReleaseState {
    Missing,
    Pending,
    Passed,
    Failed,
    Unavailable,
    NotSupported,
    NotRun,
    PolicyInapplicable,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct StateFact {
    state: ReleaseState,
    detail: Option<String>,
    evidence: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct SourceFact {
    state: ReleaseState,
    workspace_version: Option<String>,
    expected_version: String,
    sha: Option<String>,
    detail: Option<String>,
    evidence: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PublicationFact {
    state: ReleaseState,
    merge_sha: Option<String>,
    parent_count: Option<u32>,
    publication_ahead: Option<u64>,
    swarm_ahead: Option<u64>,
    detail: Option<String>,
    evidence: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct ReleaseStatusReceipt {
    schema: String,
    schema_version: u32,
    tag: String,
    authenticated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rc_policy: Option<rc::Observation>,
    source: SourceFact,
    publication: PublicationFact,
    git_tag: StateFact,
    // Deserialize is used only for offline receipts. With deny_unknown_fields
    // this also rejects an explicit null preflight in a fixture.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    preflight: Option<StateFact>,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    preflight_source_sha: Option<String>,
    // This field belongs to live stable inspection only. Offline input cannot supply it.
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    candidate: Option<StateFact>,
    github_release: StateFact,
    assets: StateFact,
    registry: StateFact,
    ghcr_exact: StateFact,
    ghcr_aliases: StateFact,
    action_exact: StateFact,
    action_alias: StateFact,
    consumer_proof: StateFact,
    nix: StateFact,
    wasm: StateFact,
    finalization: StateFact,
    complete: bool,
}

pub fn run(args: ReleaseStatusArgs) -> Result<()> {
    let mut receipt = match args.fixture.as_deref() {
        Some(path) => load_fixture(path, &args.tag)?,
        None => inspect_local(&args.tag)?,
    };

    if let Some(manifest) = args.preflight_manifest.as_deref() {
        let mut fact = match args.preflight_source.as_deref() {
            Some(sha) => preflight_source::inspect(&receipt, manifest, sha),
            None => inspect_preflight(&receipt, manifest),
        };
        if fact.state != ReleaseState::Unavailable {
            // A remote read may span a checkout change. Preserve the latest
            // local facts, and invalidate the previous component on a mismatch.
            let current = inspect_local(&args.tag)?;
            if current.source != receipt.source || current.git_tag != receipt.git_tag {
                fact = state_fact(
                    ReleaseState::Unavailable,
                    "Local source changed during preflight verification",
                    None,
                );
            }
            receipt = current;
        }
        attach_preflight(&mut receipt, fact, args.preflight_source);
    }

    if let Some(path) = args.component_manifest.as_deref() {
        receipt = components::inspect(receipt, path)?;
    }
    if let Some(path) = args.json.as_deref() {
        let destination = output::check(
            path,
            args.fixture
                .as_deref()
                .or(args.preflight_manifest.as_deref())
                .or(args.component_manifest.as_deref()),
        )?;
        write_json(&destination, &receipt)?;
    }

    let preflight_summary = receipt
        .preflight
        .as_ref()
        .map(|fact| format!(" preflight={}", state_name(fact.state)))
        .unwrap_or_default();
    println!(
        "release status: tag={} complete={} authenticated={} source={} registry={} consumer_proof={}{preflight_summary}",
        receipt.tag,
        receipt.complete,
        receipt.authenticated,
        state_name(receipt.source.state),
        state_name(receipt.registry.state),
        state_name(receipt.consumer_proof.state),
    );
    Ok(())
}

fn attach_preflight(receipt: &mut ReleaseStatusReceipt, fact: StateFact, selected: Option<String>) {
    // Never echo unverified input in the protected-main identity field.
    receipt.preflight_source_sha = selected.filter(|_| fact.state != ReleaseState::Unavailable);
    receipt.preflight = Some(fact);
}

fn inspect_preflight(receipt: &ReleaseStatusReceipt, manifest: &Path) -> StateFact {
    match (
        receipt.source.state,
        receipt.git_tag.state,
        receipt.source.sha.as_deref(),
    ) {
        (ReleaseState::Passed, ReleaseState::Passed, Some(sha)) => preflight_verifier::verify(
            manifest,
            &receipt.tag,
            sha,
            &receipt.source.expected_version,
            preflight_verifier::Binding::Tag,
        ),
        _ => state_fact(
            ReleaseState::Unavailable,
            "Preflight requires a verified local source and tag",
            None,
        ),
    }
}

fn inspect_local(tag: &str) -> Result<ReleaseStatusReceipt> {
    let directory = std::env::current_dir().context("read current directory")?;
    inspect_local_from(&directory, tag)
}

fn inspect_local_from(directory: &Path, tag: &str) -> Result<ReleaseStatusReceipt> {
    let workspace_root = find_workspace_root(directory).map_err(|_| {
        anyhow::anyhow!("cannot locate the workspace; check the [workspace] table in Cargo.toml")
    })?;
    inspect_local_at(&workspace_root, tag)
}

fn inspect_local_at(workspace_root: &Path, tag: &str) -> Result<ReleaseStatusReceipt> {
    inspect_local_with_git(workspace_root, tag, OsStr::new("git"))
}

fn inspect_local_with_git(
    workspace_root: &Path,
    tag: &str,
    git: &OsStr,
) -> Result<ReleaseStatusReceipt> {
    validate_tag(tag)?;
    let expected_version = tag.strip_prefix('v').unwrap_or(tag).to_string();
    let mut unavailable = Vec::new();
    let workspace_version = match workspace_version(workspace_root) {
        Ok(version) => version,
        Err(error) => {
            unavailable.push(format!("workspace version unavailable: {error}"));
            None
        }
    };
    let (tag_sha, git_tag) = match local_tag_sha(workspace_root, tag, git) {
        Ok(sha) => {
            let fact = state_fact(
                if sha.is_some() {
                    ReleaseState::Passed
                } else {
                    ReleaseState::Missing
                },
                "local git tag inspection",
                Some(format!("git tag {tag}")),
            );
            (sha, fact)
        }
        Err(error) => {
            let detail = format!("local Git tag unavailable: {error}");
            unavailable.push(detail.clone());
            (None, state_fact(ReleaseState::Unavailable, &detail, None))
        }
    };
    let head_sha = match local_head_sha(workspace_root, git) {
        Ok(sha) => sha,
        Err(error) => {
            unavailable.push(format!("current Git HEAD unavailable: {error}"));
            None
        }
    };
    let tracked_changes = match local_has_tracked_changes(workspace_root, git) {
        Ok(changed) => changed,
        Err(error) => {
            unavailable.push(format!("tracked source status unavailable: {error}"));
            false
        }
    };
    let index_issue = match local_index_issue(
        workspace_root,
        git,
        tag_sha.as_deref(),
        workspace_version.as_deref(),
    ) {
        Ok(issue) => issue,
        Err(error) => {
            unavailable.push(format!("tracked source index unavailable: {error}"));
            None
        }
    };
    let source_matches = index_issue.is_none()
        && !tracked_changes
        && matches!(
            (&workspace_version, &tag_sha, &head_sha),
            (Some(version), Some(tag_sha), Some(head_sha))
                if source_matches_tag_commit(version, &expected_version, tag_sha, head_sha)
        );
    let source_state = match (&workspace_version, &tag_sha, &head_sha) {
        _ if !unavailable.is_empty() => ReleaseState::Unavailable,
        (Some(_), Some(_), Some(_)) if source_matches => ReleaseState::Passed,
        (Some(_), Some(_), Some(_)) => ReleaseState::Failed,
        (Some(_), Some(_), None) => ReleaseState::Missing,
        (Some(_), None, _) => ReleaseState::Missing,
        (None, _, _) => ReleaseState::Unavailable,
    };
    let source_detail = match (&workspace_version, &tag_sha, &head_sha) {
        _ if !unavailable.is_empty() => Some(unavailable.join("; ")),
        (Some(_), Some(_), Some(_)) if source_matches => Some(
            "workspace version matches the inspected tag, HEAD resolves to its commit, and tracked source is clean"
                .to_string(),
        ),
        (Some(_), Some(_), None) => {
            Some("tag exists but HEAD cannot be resolved; source cannot be verified".to_string())
        }
        (Some(version), Some(tag_sha), Some(head_sha)) => {
            let mut mismatches = Vec::new();
            if version != &expected_version {
                mismatches.push(format!(
                    "workspace version {version} does not match tag-derived version {expected_version}"
                ));
            }
            if tag_sha != head_sha {
                mismatches.push(format!(
                    "current HEAD {head_sha} does not match tag {tag} commit {tag_sha}"
                ));
            }
            if let Some(issue) = index_issue {
                mismatches.push(issue.to_string());
            }
            if tracked_changes {
                mismatches.push("tracked changes differ from the tagged source".to_string());
            }
            Some(mismatches.join("; "))
        }
        (Some(_), None, None) => Some(
            "tag does not exist and HEAD cannot be resolved; source cannot be verified".to_string(),
        ),
        (Some(_), None, Some(_)) => Some("tag does not exist in the local repository".to_string()),
        (None, _, _) => Some(
            "workspace version could not be read; local source status is unavailable".to_string(),
        ),
    };
    let source = SourceFact {
        state: source_state,
        workspace_version,
        expected_version,
        sha: tag_sha.clone(),
        detail: source_detail,
        evidence: Some("local git tag, tracked status and workspace Cargo.toml".to_string()),
    };

    let receipt = ReleaseStatusReceipt {
        schema: SCHEMA.to_string(),
        schema_version: SCHEMA_VERSION,
        authenticated: false,
        rc_policy: None,
        tag: tag.to_string(),
        source,
        publication: not_run_publication("publication receipt not supplied"),
        git_tag,
        preflight: None,
        preflight_source_sha: None,
        candidate: None,
        github_release: not_run("GitHub Release receipt not supplied"),
        assets: not_run("release asset receipt not supplied"),
        registry: not_run("registry inventory receipt not supplied"),
        ghcr_exact: not_run("exact GHCR receipt not supplied"),
        ghcr_aliases: not_run("mutable GHCR alias receipt not supplied"),
        action_exact: not_run("exact Action receipt not supplied"),
        action_alias: not_run("Action v1 receipt not supplied"),
        consumer_proof: not_run("consumer proof receipt not supplied"),
        nix: not_run("Nix consumer receipt not supplied"),
        wasm: not_run("WASM/browser receipt not supplied"),
        finalization: not_run("finalization receipt not supplied"),
        complete: false,
    };
    Ok(receipt)
}

fn open_regular(path: &Path, label: &str) -> Result<fs::File> {
    if !fs::metadata(path)?.is_file() {
        bail!("expected a regular {label} file");
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    // A replacement with a FIFO between stat and open must not stall inspection.
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options
        .open(path)
        .with_context(|| format!("open {label}"))?;
    if !file.metadata()?.is_file() {
        bail!("expected a regular {label} file");
    }
    Ok(file)
}

fn load_fixture(path: &Path, expected_tag: &str) -> Result<ReleaseStatusReceipt> {
    let mut content = Vec::new();
    open_regular(path, "release status fixture")?
        .take(MAX_FIXTURE_BYTES + 1)
        .read_to_end(&mut content)
        .context("read release status fixture")?;
    if content.len() as u64 > MAX_FIXTURE_BYTES {
        bail!(
            "release status fixture exceeds maximum supported size of {} bytes",
            MAX_FIXTURE_BYTES
        );
    }
    let receipt: ReleaseStatusReceipt = serde_json::from_slice(&content).map_err(|error| {
        anyhow::anyhow!(
            "invalid release status fixture at line {}, column {}; check the receipt schema",
            error.line(),
            error.column()
        )
    })?;
    // Read the typed value first to reject duplicate keys. Check the original
    // document as well: Serde maps absent nullable fields to None.
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../../docs/release-status.schema.json"))?;
    let validator = jsonschema::validator_for(&schema).context("compile release-status schema")?;
    let document: serde_json::Value = serde_json::from_slice(&content)?;
    if let Err(error) = validator.validate(&document) {
        bail!(
            "release status fixture violates the schema at {}",
            error.instance_path()
        );
    }
    validate_fixture(&receipt, expected_tag)?;
    Ok(receipt)
}

fn validate_fixture(receipt: &ReleaseStatusReceipt, expected_tag: &str) -> Result<()> {
    if receipt.schema != SCHEMA || receipt.schema_version != SCHEMA_VERSION {
        bail!("release status fixture must use schema {SCHEMA} version {SCHEMA_VERSION}");
    }
    if receipt.tag != expected_tag {
        bail!("release status fixture tag does not match the requested tag");
    }
    validate_tag(&receipt.tag)?;
    if receipt.authenticated {
        bail!("offline release facts cannot authenticate remote evidence");
    }
    let expected_version = receipt.tag.strip_prefix('v').unwrap_or(&receipt.tag);
    if receipt.source.expected_version != expected_version {
        bail!("release status fixture expected_version does not match the tag-derived version");
    }
    if receipt.source.state == ReleaseState::Passed
        && (receipt.source.workspace_version.as_deref() != Some(expected_version)
            || receipt
                .source
                .sha
                .as_deref()
                .is_none_or(|value| value.trim().is_empty()))
    {
        bail!(
            "passed source evidence must contain the tag-derived workspace version and a non-empty SHA"
        );
    }
    if receipt.source.state == ReleaseState::Passed {
        validate_sha("source", receipt.source.sha.as_deref())?;
    }
    for (name, fact) in [
        ("git_tag", &receipt.git_tag),
        ("github_release", &receipt.github_release),
        ("assets", &receipt.assets),
        ("registry", &receipt.registry),
        ("ghcr_exact", &receipt.ghcr_exact),
        ("ghcr_aliases", &receipt.ghcr_aliases),
        ("action_exact", &receipt.action_exact),
        ("action_alias", &receipt.action_alias),
        ("consumer_proof", &receipt.consumer_proof),
        ("nix", &receipt.nix),
        ("wasm", &receipt.wasm),
        ("finalization", &receipt.finalization),
    ] {
        if fact.state == ReleaseState::PolicyInapplicable && name != "registry" {
            bail!("{name} cannot be policy-inapplicable");
        }
        validate_passed_state_fact(name, fact)?;
    }
    if receipt.source.state == ReleaseState::Passed
        && receipt
            .source
            .evidence
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
    {
        bail!("passed source evidence must include a non-empty evidence field");
    }
    if receipt.source.state == ReleaseState::Passed
        && receipt
            .source
            .detail
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
    {
        bail!("passed source evidence must include a non-empty detail field");
    }
    if receipt.publication.state == ReleaseState::Passed
        && receipt
            .publication
            .merge_sha
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
    {
        bail!("passed publication evidence must contain a non-empty merge SHA");
    }
    if receipt.publication.state == ReleaseState::Passed {
        validate_sha(
            "publication merge",
            receipt.publication.merge_sha.as_deref(),
        )?;
    }
    if receipt.publication.state == ReleaseState::Passed
        && !publication_graph_is_aligned(&receipt.publication)
    {
        bail!("passed publication evidence must include parent_count=2 and graph counters of 0/0");
    }
    if receipt.publication.state == ReleaseState::Passed
        && receipt
            .publication
            .evidence
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
    {
        bail!("passed publication evidence must include a non-empty evidence field");
    }
    if receipt.publication.state == ReleaseState::Passed
        && receipt
            .publication
            .detail
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
    {
        bail!("passed publication evidence must include a non-empty detail field");
    }
    if receipt.source.state == ReleaseState::Passed
        && receipt.publication.state == ReleaseState::Passed
        && !source_and_publication_match(receipt)
    {
        bail!("passed source and publication evidence must name the same commit");
    }
    rc::validate(receipt)?;
    let computed = is_complete(receipt);
    if receipt.complete != computed {
        bail!(
            "release status fixture complete={} disagrees with component states (computed {computed})",
            receipt.complete
        );
    }
    Ok(())
}

fn is_complete(receipt: &ReleaseStatusReceipt) -> bool {
    receipt.preflight.is_none()
        && receipt.preflight_source_sha.is_none()
        && receipt.candidate.is_none()
        && required_facts_pass(receipt)
}

fn required_facts_pass(receipt: &ReleaseStatusReceipt) -> bool {
    let channel = match receipt.tag.strip_prefix('v').and_then(rc::kind) {
        Some("stable") => {
            receipt.rc_policy.is_none() && receipt.registry.state == ReleaseState::Passed
        }
        Some("rc") => receipt.rc_policy.is_some() && rc::validate(receipt).is_ok(),
        _ => false,
    };
    channel
        && receipt.source.state == ReleaseState::Passed
        && receipt.publication.state == ReleaseState::Passed
        && publication_graph_is_aligned(&receipt.publication)
        && source_and_publication_match(receipt)
        && receipt.git_tag.state == ReleaseState::Passed
        && receipt.github_release.state == ReleaseState::Passed
        && receipt.assets.state == ReleaseState::Passed
        && receipt.ghcr_exact.state == ReleaseState::Passed
        && receipt.ghcr_aliases.state == ReleaseState::Passed
        && receipt.action_exact.state == ReleaseState::Passed
        && receipt.action_alias.state == ReleaseState::Passed
        && receipt.consumer_proof.state == ReleaseState::Passed
        && receipt.nix.state == ReleaseState::Passed
        && receipt.wasm.state == ReleaseState::Passed
        && receipt.finalization.state == ReleaseState::Passed
}

fn publication_graph_is_aligned(publication: &PublicationFact) -> bool {
    publication.parent_count == Some(2)
        && publication.publication_ahead == Some(0)
        && publication.swarm_ahead == Some(0)
}

fn source_and_publication_match(receipt: &ReleaseStatusReceipt) -> bool {
    receipt
        .source
        .sha
        .as_deref()
        .zip(receipt.publication.merge_sha.as_deref())
        .is_some_and(|(source, publication)| {
            validate_sha("source", Some(source)).is_ok() && source.eq_ignore_ascii_case(publication)
        })
}

fn workspace_version(workspace_root: &Path) -> Result<Option<String>> {
    let content = fs::read_to_string(workspace_root.join("Cargo.toml"))
        .context("read workspace Cargo.toml")?;
    manifest_version(&content)
}

fn manifest_version(content: &str) -> Result<Option<String>> {
    let manifest: toml::Value = toml::from_str(content).context("parse workspace Cargo.toml")?;
    Ok(manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .map(str::to_string))
}

pub(super) fn local_git_command(workspace_root: &Path, git: &OsStr) -> Command {
    let mut command = Command::new(git);
    command
        .current_dir(workspace_root)
        .env("LC_ALL", "C")
        .env("LANG", "C");
    // Git hooks and other callers can carry repository-local overrides. The
    // receipt must inspect the discovered workspace, not the caller's repo.
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_GRAFT_FILE",
        "GIT_NO_REPLACE_OBJECTS",
        "GIT_REPLACE_REF_BASE",
        "GIT_PREFIX",
        "GIT_SHALLOW_FILE",
        "GIT_NAMESPACE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
    ] {
        command.env_remove(name);
    }
    command.env("GIT_NO_REPLACE_OBJECTS", "1");
    command
}

// A clean parent checkout does not establish the source of an untracked
// workspace nested inside it. Bind the inspected manifest to the release root.
fn local_index_issue(
    workspace_root: &Path,
    git: &OsStr,
    tag_sha: Option<&str>,
    version: Option<&str>,
) -> Result<Option<&'static str>> {
    let (Some(sha), Some(version)) = (tag_sha, version) else {
        return Ok(None);
    };
    validate_sha("local tag", Some(sha))?;
    let output = local_git_command(workspace_root, git)
        .args(["ls-files", "--full-name", "--stage", "-v", "-z"])
        .output()
        .context("inspect tracked source index")?;
    if !output.status.success() {
        bail!("inspect tracked source index failed ({})", output.status);
    }
    // Status can miss edits to any entry marked assume-unchanged or
    // skip-worktree. Keep paths as bytes and split only at the first tab.
    let mut root_manifest = false;
    let Some(rows) = output.stdout.strip_suffix(&[0]) else {
        return Ok(Some(
            "the workspace Cargo.toml is not tracked at the repository root",
        ));
    };
    for row in rows.split(|byte| *byte == 0) {
        let mut parts = row.splitn(2, |byte| *byte == b'\t');
        let header = parts.next().context("missing Git index metadata")?;
        let path = parts.next().context("missing path in Git index record")?;
        if !header.starts_with(b"H ") || !header.ends_with(b" 0") {
            return Ok(Some(
                "a source file is not tracked normally (check skip-worktree, assume-unchanged, and merge conflicts)",
            ));
        }
        if path == b"Cargo.toml" {
            if root_manifest
                || !(header.starts_with(b"H 100644 ") || header.starts_with(b"H 100755 "))
            {
                return Ok(Some(
                    "the workspace Cargo.toml must be a single tracked regular file",
                ));
            }
            root_manifest = true;
        }
    }
    if !root_manifest {
        return Ok(Some(
            "the workspace Cargo.toml is not tracked at the repository root",
        ));
    }
    let tagged = local_git_command(workspace_root, git)
        .args(["cat-file", "blob", &format!("{sha}:Cargo.toml")])
        .output()
        .context("read tagged workspace manifest")?;
    if !tagged.status.success() {
        bail!("read tagged workspace manifest failed ({})", tagged.status);
    }
    let tagged_version = manifest_version(std::str::from_utf8(&tagged.stdout)?)?;
    Ok((tagged_version.as_deref() != Some(version))
        .then_some("the workspace Cargo.toml version differs from the tag"))
}

fn local_head_sha(workspace_root: &Path, git: &OsStr) -> Result<Option<String>> {
    let output = local_git_command(workspace_root, git)
        .args(["rev-parse", "--verify", "HEAD^{commit}"])
        .output()
        .context("resolve current Git HEAD")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if output.status.code() == Some(128) && is_unresolved_head_error(&stderr) {
            return Ok(None);
        }
        bail!("resolve current Git HEAD failed ({})", output.status);
    }
    Ok(Some(
        String::from_utf8(output.stdout)
            .context("current Git HEAD is not UTF-8")?
            .trim()
            .to_string(),
    ))
}

fn local_has_tracked_changes(workspace_root: &Path, git: &OsStr) -> Result<bool> {
    let output = local_git_command(workspace_root, git)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args([
            "status",
            "--porcelain=v1",
            "--untracked-files=no",
            "--ignore-submodules=none",
        ])
        .output()
        .context("inspect tracked Git source")?;
    if !output.status.success() {
        bail!("tracked Git status failed ({})", output.status);
    }
    Ok(!output.stdout.is_empty())
}

fn is_unresolved_head_error(stderr: &str) -> bool {
    stderr.contains("Needed a single revision")
}

fn source_matches_tag_commit(
    workspace_version: &str,
    expected_version: &str,
    tag_sha: &str,
    head_sha: &str,
) -> bool {
    workspace_version == expected_version && tag_sha == head_sha
}

fn validate_sha(name: &str, value: Option<&str>) -> Result<()> {
    let Some(value) = value else {
        bail!("passed {name} evidence must contain a SHA");
    };
    let valid_length = matches!(value.len(), 40 | 64);
    if !valid_length
        || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
        || value.bytes().all(|byte| byte == b'0')
    {
        bail!("passed {name} evidence has an invalid or null Git SHA");
    }
    Ok(())
}

fn validate_passed_state_fact(name: &str, fact: &StateFact) -> Result<()> {
    if fact.state == ReleaseState::Passed
        && (fact
            .evidence
            .as_deref()
            .is_none_or(|value| value.trim().is_empty())
            || fact
                .detail
                .as_deref()
                .is_none_or(|value| value.trim().is_empty()))
    {
        bail!("passed {name} evidence must include non-empty detail and evidence fields");
    }
    Ok(())
}

fn local_tag_sha(workspace_root: &Path, tag: &str, git: &OsStr) -> Result<Option<String>> {
    let reference = format!("refs/tags/{tag}");
    let output = local_git_command(workspace_root, git)
        .args(["show-ref", "--verify", "--quiet", &reference])
        .output()
        .context("inspect local Git tag")?;
    if !output.status.success() {
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        bail!("inspect local Git tag `{tag}` failed ({})", output.status);
    }
    let commit_reference = format!("{reference}^{{commit}}");
    let output = local_git_command(workspace_root, git)
        .args(["rev-parse", "--verify", &commit_reference])
        .output()
        .context("resolve local Git tag commit")?;
    if !output.status.success() {
        bail!(
            "local Git tag `{tag}` exists but does not resolve to a commit ({})",
            output.status
        );
    }
    let sha = String::from_utf8(output.stdout).context("Git tag SHA is not UTF-8")?;
    Ok(Some(sha.trim().to_string()))
}

fn validate_tag(tag: &str) -> Result<()> {
    // Validate the suffix of refs/tags/<tag> without invoking Git: unavailable
    // Git must remain reportable, and fixture validation must work offline.
    // See git-check-ref-format's refname rules; retain the existing stricter
    // rejection of Unicode whitespace in the operator-supplied tag.
    if tag.is_empty()
        || tag.ends_with('.')
        || tag.contains("..")
        || tag.contains("@{")
        || tag.chars().any(|character| {
            character.is_whitespace()
                || character.is_ascii_control()
                || matches!(character, '~' | '^' | ':' | '?' | '*' | '[' | '\\')
        })
        || tag.split('/').any(|component| {
            component.is_empty() || component.starts_with('.') || component.ends_with(".lock")
        })
    {
        bail!("release tag must be a non-empty single Git reference name");
    }
    Ok(())
}

fn state_fact(state: ReleaseState, detail: &str, evidence: Option<String>) -> StateFact {
    StateFact {
        state,
        detail: Some(detail.to_string()),
        evidence,
    }
}

fn not_run(detail: &str) -> StateFact {
    state_fact(ReleaseState::NotRun, detail, None)
}

fn not_run_publication(detail: &str) -> PublicationFact {
    PublicationFact {
        state: ReleaseState::NotRun,
        merge_sha: None,
        parent_count: None,
        publication_ahead: None,
        swarm_ahead: None,
        detail: Some(detail.to_string()),
        evidence: None,
    }
}

fn state_name(state: ReleaseState) -> &'static str {
    match state {
        ReleaseState::Missing => "missing",
        ReleaseState::Pending => "pending",
        ReleaseState::Passed => "passed",
        ReleaseState::Failed => "failed",
        ReleaseState::Unavailable => "unavailable",
        ReleaseState::NotSupported => "not_supported",
        ReleaseState::NotRun => "not_run",
        ReleaseState::PolicyInapplicable => "policy_inapplicable",
    }
}

fn write_json(path: &Path, receipt: &ReleaseStatusReceipt) -> Result<()> {
    replace_receipt(path, |file| {
        serde_json::to_writer_pretty(&mut *file, receipt).context("serialize release status")?;
        file.write_all(b"\n")
            .context("finish release status JSON")?;
        Ok(())
    })
}

fn replace_receipt(path: &Path, write: impl FnOnce(&mut fs::File) -> Result<()>) -> Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).context("create release status output directory")?;
    let mut pending = tempfile::Builder::new()
        .prefix(".tokmd-release-status-")
        .tempfile_in(parent)
        // tempfile includes its private destination path in the error chain.
        .map_err(|error| {
            anyhow::anyhow!("prepare release status temporary file ({:?})", error.kind())
        })?;
    write(pending.as_file_mut())?;
    pending
        .as_file()
        .sync_all()
        .context("sync release status")?;
    pending.persist(path).map_err(|error| {
        anyhow::anyhow!("install release status output ({:?})", error.error.kind())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::ensure;

    #[test]
    fn workspace_discovery_ignores_comments_and_strings_without_changing_cwd() -> Result<()> {
        let original_directory = std::env::current_dir()?;
        let temp = tempfile::tempdir()?;
        fs::write(
            temp.path().join("Cargo.toml"),
            "[workspace.package]\nversion = \"1.15.1\"\n",
        )?;
        let member = temp.path().join("member");
        fs::create_dir(&member)?;
        for manifest in [
            "# [workspace] is declared in the parent\n[package]\nname = \"member\"\n",
            "[package]\nname = \"member\"\ndescription = \"see [workspace]\"\n",
        ] {
            fs::write(member.join("Cargo.toml"), manifest)?;
            ensure!(find_workspace_root(&member)? == temp.path());
            ensure!(std::env::current_dir()? == original_directory);
        }
        Ok(())
    }

    #[test]
    fn workspace_discovery_reports_invalid_manifests_without_changing_cwd() -> Result<()> {
        let original_directory = std::env::current_dir()?;
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("Cargo.toml"), "[workspace\n")?;
        ensure!(find_workspace_root(temp.path()).is_err());
        ensure!(std::env::current_dir()? == original_directory);
        Ok(())
    }

    #[test]
    fn tag_validation_matches_git_ref_rules_without_requiring_git() -> Result<()> {
        for tag in [
            "v1.15.1",
            "v1.15.1-rc.1",
            "release/v1.15.1",
            "étiquette",
            "@",
            "-tag",
        ] {
            validate_tag(tag)?;
            let status = Command::new("git")
                .args(["check-ref-format", &format!("refs/tags/{tag}")])
                .status()?;
            ensure!(status.success(), "Git rejected accepted tag {tag:?}");
        }
        for tag in [
            "",
            "v1..2",
            "v1~1",
            "v1^{}",
            "v1:other",
            "v1?",
            "v1*",
            "v1[",
            "v1\\other",
            "v1@{1}",
            "/v1",
            "v1/",
            "release//v1",
            ".v1",
            "v1.",
            "v1.lock",
            "v1.lock/child",
            "release/.hidden",
            "v1\n",
            "v1\0",
            "v1\u{7f}",
        ] {
            ensure!(validate_tag(tag).is_err(), "invalid tag accepted: {tag:?}");
        }
        Ok(())
    }

    #[test]
    fn inspect_local_records_missing_git_as_unavailable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(
            temp.path().join("Cargo.toml"),
            "[workspace.package]\nversion = \"1.15.1\"\n",
        )?;
        let missing_git = temp.path().join("does-not-exist-git");
        let receipt = inspect_local_with_git(temp.path(), "v1.15.1", missing_git.as_os_str())?;
        ensure!(receipt.source.state == ReleaseState::Unavailable);
        ensure!(receipt.git_tag.state == ReleaseState::Unavailable);
        ensure!(receipt.source.workspace_version.as_deref() == Some("1.15.1"));
        ensure!(!receipt.complete);
        ensure!(receipt.source.detail.as_deref().is_some_and(|detail| {
            detail.contains("local Git tag unavailable")
                && detail.contains("current Git HEAD unavailable")
        }));
        let output = temp.path().join("receipt.json");
        write_json(&output, &receipt)?;
        ensure!(load_fixture(&output, "v1.15.1")? == receipt);
        Ok(())
    }

    #[test]
    fn inspect_local_records_non_repository_as_unavailable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("Cargo.toml"), "[workspace]\n")?;
        let receipt = inspect_local_from(temp.path(), "v1.15.1")?;
        ensure!(receipt.source.state == ReleaseState::Unavailable);
        ensure!(receipt.git_tag.state == ReleaseState::Unavailable);
        ensure!(!receipt.complete);
        Ok(())
    }

    #[test]
    fn inspect_local_records_unreadable_workspace_version_as_unavailable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        run_git(temp.path(), &["init"])?;
        for content in [None, Some("[workspace\n")] {
            if let Some(content) = content {
                fs::write(temp.path().join("Cargo.toml"), content)?;
            }
            let receipt = inspect_local_at(temp.path(), "v1.15.1")?;
            ensure!(receipt.source.state == ReleaseState::Unavailable);
            ensure!(receipt.git_tag.state == ReleaseState::Missing);
            ensure!(
                receipt
                    .source
                    .detail
                    .as_deref()
                    .is_some_and(|detail| { detail.contains("workspace version unavailable") })
            );
        }
        Ok(())
    }

    fn passed(detail: &str) -> StateFact {
        state_fact(ReleaseState::Passed, detail, Some("fixture".to_string()))
    }

    #[test]
    fn json_output_matches_golden_and_failed_preparation_preserves_previous_receipt() -> Result<()>
    {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("status.json");
        let fixture = complete_fixture();
        write_json(&path, &fixture)?;
        let original = fs::read(&path)?;
        let golden = include_str!("../../tests/fixtures/release-status-complete.json");
        ensure!(original == golden.replace("\r\n", "\n").as_bytes());
        ensure!(load_fixture(&path, "v1.15.1")? == fixture);
        let failure = replace_receipt(&path, |file| {
            file.write_all(b"partial new receipt")?;
            bail!("injected write failure")
        });
        ensure!(failure.is_err(), "injected write failure must be reported");
        ensure!(
            fs::read(&path)? == original,
            "previous receipt changed after failure"
        );
        ensure!(
            fs::read_dir(temp.path())?.count() == 1,
            "failed preparation leaked temporary files"
        );
        let mut incomplete = fixture;
        incomplete.finalization = not_run("not finalized");
        incomplete.complete = false;
        write_json(&path, &incomplete)?;
        ensure!(load_fixture(&path, "v1.15.1")? == incomplete);
        Ok(())
    }

    #[test]
    fn null_object_ids_are_not_commit_evidence() -> Result<()> {
        let mut receipt = complete_fixture();
        for width in [40, 64] {
            receipt.source.sha = Some("0".repeat(width));
            receipt
                .publication
                .merge_sha
                .clone_from(&receipt.source.sha);
            ensure!(validate_fixture(&receipt, &receipt.tag).is_err());
            ensure!(!is_complete(&receipt));
        }
        Ok(())
    }

    #[test]
    fn stable_evidence_cannot_complete_any_other_channel() -> Result<()> {
        let mut unprefixed = complete_fixture();
        unprefixed.tag = "1.15.1".to_owned();
        ensure!(!is_complete(&unprefixed));
        for version in ["1.15.1-rc.1", "1.15.1-beta.2", "1.15.1+build", "nightly"] {
            let mut fixture = complete_fixture();
            fixture.tag = format!("v{version}");
            fixture.source.expected_version = version.to_string();
            fixture.source.workspace_version = Some(version.to_string());
            ensure!(
                !is_complete(&fixture),
                "stable completion leaked to {version}"
            );
            ensure!(validate_fixture(&fixture, &fixture.tag).is_err());
            fixture.complete = false;
            validate_fixture(&fixture, &fixture.tag)?;
        }
        Ok(())
    }

    fn complete_fixture() -> ReleaseStatusReceipt {
        ReleaseStatusReceipt {
            schema: SCHEMA.to_string(),
            schema_version: SCHEMA_VERSION,
            authenticated: false,
            rc_policy: None,
            tag: "v1.15.1".to_string(),
            source: SourceFact {
                state: ReleaseState::Passed,
                workspace_version: Some("1.15.1".to_string()),
                expected_version: "1.15.1".to_string(),
                sha: Some("a".repeat(40)),
                detail: Some("fixture".to_string()),
                evidence: Some("fixture".to_string()),
            },
            publication: PublicationFact {
                state: ReleaseState::Passed,
                merge_sha: Some("a".repeat(40)),
                parent_count: Some(2),
                publication_ahead: Some(0),
                swarm_ahead: Some(0),
                detail: Some("fixture".to_string()),
                evidence: Some("fixture".to_string()),
            },
            git_tag: passed("tag"),
            preflight: None,
            preflight_source_sha: None,
            candidate: None,
            github_release: passed("release"),
            assets: passed("assets"),
            registry: passed("registry"),
            ghcr_exact: passed("exact image"),
            ghcr_aliases: passed("aliases"),
            action_exact: passed("exact action"),
            action_alias: passed("action alias"),
            consumer_proof: passed("consumer"),
            nix: passed("nix"),
            wasm: passed("wasm"),
            finalization: passed("finalization"),
            complete: true,
        }
    }

    #[test]
    fn live_preflight_field_cannot_be_supplied_by_a_fixture_or_prove_completion() -> Result<()> {
        let schema =
            serde_json::from_str(include_str!("../../../docs/release-status.schema.json"))?;
        let validator = jsonschema::validator_for(&schema)?;
        let mut receipt = complete_fixture();
        receipt.preflight = Some(passed("hosted preflight"));
        ensure!(!is_complete(&receipt));
        ensure!(!validator.is_valid(&serde_json::to_value(&receipt)?));

        receipt.complete = false;
        let mut live = serde_json::to_value(&receipt)?;
        ensure!(validator.is_valid(&live));
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("fixture.json");
        fs::write(&path, serde_json::to_vec(&live)?)?;
        ensure!(load_fixture(&path, &receipt.tag).is_err());

        let field = live.get_mut("preflight").context("live fact is absent")?;
        *field = serde_json::Value::Null;
        fs::write(&path, serde_json::to_vec(&live)?)?;
        ensure!(load_fixture(&path, &receipt.tag).is_err());
        Ok(())
    }

    #[test]
    fn matching_commit_identity_accepts_hex_case_without_accepting_missing_shas() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.publication.merge_sha = Some("A".repeat(40));
        if !is_complete(&fixture) {
            bail!("hex letter case must not change commit identity");
        }
        validate_fixture(&fixture, "v1.15.1")?;
        fixture.source.sha = None;
        fixture.publication.merge_sha = None;
        if is_complete(&fixture) {
            bail!("absent commit identities cannot prove completion");
        }
        Ok(())
    }

    #[test]
    fn release_status_schema_separates_pre_tag_evidence_from_tagged_source() -> Result<()> {
        let schema =
            serde_json::from_str(include_str!("../../../docs/release-status.schema.json"))?;
        let validator = jsonschema::validator_for(&schema)?;
        let mut receipt = complete_fixture();
        receipt.source.sha = None;
        receipt.source.state = ReleaseState::Missing;
        receipt.git_tag.state = ReleaseState::Missing;
        receipt.complete = false;
        let sha = "c".repeat(40);
        for state in [
            ReleaseState::Pending,
            ReleaseState::Passed,
            ReleaseState::Failed,
            ReleaseState::NotRun,
            ReleaseState::Unavailable,
        ] {
            let fact = state_fact(
                state,
                "component observation",
                Some("workflow attempt".to_string()),
            );
            attach_preflight(&mut receipt, fact, Some(sha.clone()));
            let live = serde_json::to_value(&receipt)?;
            ensure!(validator.is_valid(&live), "invalid pre-tag {state:?}");
            ensure!(!is_complete(&receipt));
            ensure!(serde_json::from_value::<ReleaseStatusReceipt>(live.clone()).is_err());
            if state == ReleaseState::Unavailable {
                ensure!(live.get("preflight_source_sha").is_none());
                continue;
            }
            ensure!(
                live.get("preflight_source_sha")
                    .and_then(serde_json::Value::as_str)
                    == Some(sha.as_str())
            );
            for (path, invalid) in [
                ("/preflight_source_sha", serde_json::json!("0".repeat(40))),
                ("/preflight_source_sha", serde_json::Value::Null),
                ("/git_tag/state", serde_json::json!("passed")),
                ("/source/sha", serde_json::json!(sha)),
                ("/complete", serde_json::json!(true)),
            ] {
                let mut bad = live.clone();
                *bad.pointer_mut(path).context("fixture field")? = invalid;
                ensure!(!validator.is_valid(&bad), "accepted mismatched {path}");
            }
            let mut missing = live.clone();
            missing
                .as_object_mut()
                .context("fixture")?
                .remove("preflight_source_sha");
            ensure!(!validator.is_valid(&missing));
            let mut absent = live;
            absent
                .as_object_mut()
                .context("fixture")?
                .remove("preflight");
            ensure!(!validator.is_valid(&absent));
            ensure!(serde_json::from_value::<ReleaseStatusReceipt>(absent).is_err());
        }
        Ok(())
    }

    #[test]
    fn release_status_formal_schema_accepts_receipts_and_rejects_shape_drift() -> Result<()> {
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../docs/release-status.schema.json"))?;
        let validator =
            jsonschema::validator_for(&schema).context("compile release-status schema")?;
        let valid = serde_json::to_value(complete_fixture())?;
        if !validator.is_valid(&valid) {
            bail!("complete serialized receipt does not satisfy its formal schema");
        }
        let mut unavailable = complete_fixture();
        unavailable.source.state = ReleaseState::Unavailable;
        unavailable.source.workspace_version = None;
        unavailable.source.sha = None;
        unavailable.publication = not_run_publication("no publication evidence");
        unavailable.complete = false;
        if !validator.is_valid(&serde_json::to_value(unavailable)?) {
            bail!("nullable unavailable receipt does not satisfy its formal schema");
        }
        for state in [
            ReleaseState::Missing,
            ReleaseState::Pending,
            ReleaseState::Failed,
            ReleaseState::Unavailable,
            ReleaseState::NotSupported,
            ReleaseState::NotRun,
        ] {
            let mut fixture = complete_fixture();
            fixture.registry = state_fact(state, "not complete", None);
            fixture.complete = false;
            if !validator.is_valid(&serde_json::to_value(fixture)?) {
                bail!("incomplete state {state:?} does not satisfy the schema");
            }
        }
        for (pointer, replacement) in [
            ("/schema_version", serde_json::json!(1)),
            ("/source/sha", serde_json::json!("not-a-sha")),
            ("/registry/state", serde_json::json!("unknown")),
            ("/registry/detail", serde_json::Value::Null),
            ("/publication/parent_count", serde_json::json!("two")),
            ("/publication/swarm_ahead", serde_json::json!(1)),
            ("/action_alias/state", serde_json::json!("pending")),
        ] {
            let mut invalid = valid.clone();
            *invalid
                .pointer_mut(pointer)
                .context("fixture pointer missing")? = replacement;
            if validator.is_valid(&invalid) {
                bail!("formal schema accepted invalid field {pointer}");
            }
        }
        for pointer in ["", "/source", "/publication", "/registry"] {
            let mut invalid = valid.clone();
            invalid
                .pointer_mut(pointer)
                .and_then(serde_json::Value::as_object_mut)
                .context("fixture object missing")?
                .insert("unexpected".to_owned(), serde_json::json!(true));
            if validator.is_valid(&invalid) {
                bail!("formal schema accepted unknown fields at {pointer}");
            }
        }
        let mut missing = valid;
        missing
            .as_object_mut()
            .context("fixture root missing")?
            .remove("tag");
        if validator.is_valid(&missing) {
            bail!("formal schema accepted a missing tag");
        }
        Ok(())
    }

    #[test]
    fn completion_rejects_different_source_and_publication_commits() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.publication.merge_sha = Some("b".repeat(40));
        if is_complete(&fixture) {
            bail!("different source and publication commits must remain incomplete");
        }
        for complete in [true, false] {
            fixture.complete = complete;
            if validate_fixture(&fixture, "v1.15.1").is_ok() {
                bail!("contradictory passed commit identities were accepted");
            }
        }
        Ok(())
    }

    #[test]
    fn completion_requires_every_surface_and_graph_alignment() -> Result<()> {
        let mut fixture = complete_fixture();
        if !is_complete(&fixture) {
            bail!("complete fixture should satisfy the release contract");
        }
        fixture.ghcr_aliases.state = ReleaseState::Pending;
        if is_complete(&fixture) {
            bail!("pending aliases must keep the release incomplete");
        }
        Ok(())
    }

    #[test]
    fn fixture_validation_rejects_stale_complete_claims() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.action_alias.state = ReleaseState::Pending;
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("stale complete claim should be rejected");
        }
        Ok(())
    }

    #[test]
    fn load_fixture_reads_and_validates_an_on_disk_receipt() -> Result<()> {
        let fixture = complete_fixture();
        let temp = tempfile::NamedTempFile::new()?;
        fs::write(temp.path(), serde_json::to_vec_pretty(&fixture)?)?;

        let loaded = load_fixture(temp.path(), "v1.15.1")?;
        if loaded != fixture {
            bail!("on-disk fixture should round-trip through load_fixture");
        }
        Ok(())
    }

    #[test]
    fn fixture_requires_nullable_fields_and_rejects_blank_evidence() -> Result<()> {
        let temp = tempfile::NamedTempFile::new()?;
        let mut incomplete = complete_fixture();
        incomplete.complete = false;
        incomplete.registry = not_run("registry not inspected");
        let mut document = serde_json::to_value(&incomplete)?;
        document
            .get_mut("registry")
            .and_then(serde_json::Value::as_object_mut)
            .context("registry object")?
            .remove("evidence");
        fs::write(temp.path(), serde_json::to_vec(&document)?)?;
        ensure!(load_fixture(temp.path(), "v1.15.1").is_err());
        let mut blank = complete_fixture();
        blank.assets.evidence = Some("  ".to_string());
        ensure!(validate_fixture(&blank, &blank.tag).is_err());
        Ok(())
    }

    #[test]
    fn load_fixture_rejects_input_exceeding_the_read_bound() -> Result<()> {
        let temp = tempfile::NamedTempFile::new()?;
        let mut input = serde_json::to_vec(&complete_fixture())?;
        input.resize(MAX_FIXTURE_BYTES as usize, b' ');
        fs::write(temp.path(), &input)?;
        ensure!(load_fixture(temp.path(), "v1.15.1")?.complete);
        input.push(b' ');
        fs::write(temp.path(), input)?;
        let error = load_fixture(temp.path(), "v1.15.1")
            .err()
            .context("above byte cap")?;
        ensure!(error.to_string().contains("exceeds maximum supported size"));
        Ok(())
    }

    #[test]
    fn fixture_validation_rejects_contradictory_source_evidence() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.source.expected_version = "1.15.0".to_string();
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("tag and source expected version must agree");
        }

        let mut fixture = complete_fixture();
        fixture.source.sha = None;
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed source evidence must include a SHA");
        }
        Ok(())
    }

    #[test]
    fn fixture_validation_rejects_missing_publication_merge_sha() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.publication.merge_sha = None;
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed publication evidence must include a merge SHA");
        }
        Ok(())
    }

    #[test]
    fn fixture_validation_rejects_malformed_passed_shas() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.source.sha = Some("not-a-sha".to_string());
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed source evidence must contain a valid Git SHA");
        }

        let mut fixture = complete_fixture();
        fixture.publication.merge_sha = Some("f".repeat(39));
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed publication evidence must contain a valid Git SHA");
        }
        Ok(())
    }

    #[test]
    fn fixture_deserialization_rejects_unknown_fields() -> Result<()> {
        let mut value = serde_json::to_value(complete_fixture())?;
        let object = value
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("complete fixture should serialize as an object"))?;
        object.insert("source_sha_typo".to_string(), serde_json::json!("deadbeef"));
        if serde_json::from_value::<ReleaseStatusReceipt>(value).is_ok() {
            bail!("unknown release receipt fields must be rejected");
        }
        Ok(())
    }

    #[test]
    fn fixture_validation_rejects_missing_passed_surface_evidence() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.github_release.evidence = None;
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed surfaces must carry evidence");
        }

        let mut fixture = complete_fixture();
        fixture.publication.parent_count = None;
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed publication must carry graph evidence");
        }

        let mut fixture = complete_fixture();
        fixture.source.detail = None;
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed source must carry detail evidence");
        }

        let mut fixture = complete_fixture();
        fixture.publication.detail = None;
        if validate_fixture(&fixture, "v1.15.1").is_ok() {
            bail!("passed publication must carry detail evidence");
        }
        Ok(())
    }

    #[test]
    fn source_status_requires_current_head_to_match_tag() -> Result<()> {
        let tag_sha = "a".repeat(40);
        let head_sha = "b".repeat(40);
        if source_matches_tag_commit("1.15.1", "1.15.1", &tag_sha, &head_sha) {
            bail!("a same-version post-tag checkout must not pass source validation");
        }
        Ok(())
    }

    #[test]
    fn only_git_unresolved_head_diagnostic_maps_to_missing() -> Result<()> {
        if !is_unresolved_head_error("fatal: Needed a single revision\n") {
            bail!("the supported unresolved HEAD diagnostic should be recognized");
        }
        if is_unresolved_head_error("fatal: bad object HEAD\n") {
            bail!("other Git failures must not be classified as an unresolved HEAD");
        }
        Ok(())
    }

    fn run_git(root: &Path, args: &[&str]) -> Result<String> {
        let output = local_git_command(root, OsStr::new("git"))
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "tag.gpgsign=false",
                "-c",
                "core.hooksPath=disabled-fixture-hooks",
            ])
            .args(args)
            .output()
            .with_context(|| format!("run git {:?}", args))?;
        if !output.status.success() {
            bail!(
                "git {:?} failed ({}): {}",
                args,
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        String::from_utf8(output.stdout).with_context(|| format!("decode git {:?} output", args))
    }

    #[test]
    fn inspect_local_rejects_same_version_checkout_after_tag() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(
            temp.path().join("Cargo.toml"),
            "[workspace]\n[workspace.package]\nversion = \"1.15.1\"\n",
        )?;
        let crate_dir = temp.path().join("crates").join("fixture");
        fs::create_dir_all(&crate_dir)?;
        let marker = temp.path().join("marker.txt");
        fs::write(&marker, "tagged\n")?;
        run_git(temp.path(), &["init"])?;
        run_git(temp.path(), &["config", "user.email", "test@example.com"])?;
        run_git(temp.path(), &["config", "user.name", "Release Test"])?;
        run_git(temp.path(), &["add", "."])?;
        run_git(temp.path(), &["commit", "-m", "tagged source"])?;
        run_git(temp.path(), &["tag", "v1.15.1"])?;

        let tagged_receipt = inspect_local_from(&crate_dir, "v1.15.1")?;
        if tagged_receipt.source.state != ReleaseState::Passed {
            bail!(
                "tagged checkout must pass source validation, got {:?}",
                tagged_receipt.source.state
            );
        }

        run_git(
            temp.path(),
            &["update-index", "--assume-unchanged", "Cargo.toml"],
        )?;
        fs::write(
            temp.path().join("Cargo.toml"),
            "[workspace.package]\nversion = \"1.15.2\"\n",
        )?;
        run_git(temp.path(), &["tag", "v1.15.2"])?;
        let hidden = inspect_local_from(&crate_dir, "v1.15.2")?;
        ensure!(hidden.source.state == ReleaseState::Failed);
        run_git(
            temp.path(),
            &["update-index", "--no-assume-unchanged", "Cargo.toml"],
        )?;
        run_git(temp.path(), &["checkout", "HEAD", "--", "Cargo.toml"])?;
        let nested = crate_dir.join("Cargo.toml");
        fs::write(&nested, "[workspace.package]\nversion = \"1.15.1\"\n")?;
        let shadow = inspect_local_from(&crate_dir, "v1.15.1")?;
        ensure!(shadow.source.state == ReleaseState::Failed);
        ensure!(
            shadow
                .source
                .detail
                .as_deref()
                .is_some_and(|s| s.contains("not tracked"))
        );
        fs::remove_file(nested)?;

        fs::write(marker, "post-tag\n")?;
        run_git(temp.path(), &["add", "."])?;
        run_git(temp.path(), &["commit", "-m", "post-tag source"])?;

        let receipt = inspect_local_from(&crate_dir, "v1.15.1")?;
        if receipt.source.state != ReleaseState::Failed {
            bail!(
                "same-version checkout after the tag must fail source validation, got {:?}",
                receipt.source.state
            );
        }
        let detail = receipt.source.detail.context("post-tag source detail")?;
        ensure!(
            detail.contains("current HEAD") && detail.contains("does not match tag v1.15.1 commit")
        );
        ensure!(!detail.contains("workspace version"));
        Ok(())
    }

    #[test]
    fn inspect_local_distinguishes_version_mismatch_from_head_mismatch() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(
            temp.path().join("Cargo.toml"),
            "[workspace.package]\nversion = \"1.15.2\"\n",
        )?;
        run_git(temp.path(), &["init"])?;
        run_git(temp.path(), &["config", "user.email", "test@example.com"])?;
        run_git(temp.path(), &["config", "user.name", "Release Test"])?;
        run_git(temp.path(), &["add", "."])?;
        run_git(temp.path(), &["commit", "-m", "mismatched version"])?;
        run_git(temp.path(), &["tag", "v1.15.1"])?;
        let receipt = inspect_local_at(temp.path(), "v1.15.1")?;
        ensure!(receipt.source.state == ReleaseState::Failed);
        let detail = receipt
            .source
            .detail
            .context("version mismatch source detail")?;
        ensure!(detail == "workspace version 1.15.2 does not match tag-derived version 1.15.1");
        Ok(())
    }

    #[test]
    fn inspect_local_reports_missing_tag_without_head() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(
            temp.path().join("Cargo.toml"),
            "[workspace]\n[workspace.package]\nversion = \"1.15.1\"\n",
        )?;
        let crate_dir = temp.path().join("crates").join("fixture");
        fs::create_dir_all(&crate_dir)?;
        run_git(temp.path(), &["init"])?;

        let receipt = inspect_local_from(&crate_dir, "v1.15.1")?;
        if receipt.source.state != ReleaseState::Missing {
            bail!(
                "missing tag and HEAD must produce missing source state, got {:?}",
                receipt.source.state
            );
        }
        ensure!(
            receipt.source.detail.as_deref().is_some_and(|detail| {
                detail.contains("tag does not exist") && detail.contains("HEAD cannot be resolved")
            }),
            "both missing source facts must remain visible"
        );
        Ok(())
    }

    #[test]
    fn inspect_local_reports_missing_workspace_version_as_unavailable() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(temp.path().join("Cargo.toml"), "[workspace]\n")?;
        let crate_dir = temp.path().join("crates").join("fixture");
        fs::create_dir_all(&crate_dir)?;
        run_git(temp.path(), &["init"])?;

        let receipt = inspect_local_from(&crate_dir, "v1.15.1")?;
        if receipt.source.state != ReleaseState::Unavailable {
            bail!(
                "missing workspace version must produce unavailable source state, got {:?}",
                receipt.source.state
            );
        }
        if !receipt
            .source
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("workspace version could not be read"))
        {
            bail!("unavailable source detail should explain the missing workspace version");
        }
        Ok(())
    }

    #[test]
    fn inspect_local_reports_existing_tag_without_head_as_missing() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(
            temp.path().join("Cargo.toml"),
            "[workspace]\n[workspace.package]\nversion = \"1.15.1\"\n",
        )?;
        let crate_dir = temp.path().join("crates").join("fixture");
        fs::create_dir_all(&crate_dir)?;
        fs::write(temp.path().join("marker.txt"), "tagged\n")?;
        run_git(temp.path(), &["init"])?;
        run_git(temp.path(), &["config", "user.email", "test@example.com"])?;
        run_git(temp.path(), &["config", "user.name", "Release Test"])?;
        run_git(temp.path(), &["add", "."])?;
        run_git(temp.path(), &["commit", "-m", "tagged source"])?;
        run_git(temp.path(), &["tag", "v1.15.1"])?;
        run_git(
            temp.path(),
            &["symbolic-ref", "HEAD", "refs/heads/unborn-fixture"],
        )?;

        let receipt = inspect_local_from(&crate_dir, "v1.15.1")?;
        if receipt.source.state != ReleaseState::Missing {
            bail!(
                "existing tag without HEAD must produce missing source state, got {:?}",
                receipt.source.state
            );
        }
        if !receipt
            .source
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("HEAD cannot be resolved"))
        {
            bail!("missing HEAD source detail should explain the unavailable evidence");
        }
        Ok(())
    }

    #[test]
    fn incomplete_fixture_states_remain_explicit() -> Result<()> {
        let mut fixture = complete_fixture();
        fixture.github_release.state = ReleaseState::Pending;
        fixture.assets.state = ReleaseState::Failed;
        fixture.registry.state = ReleaseState::Unavailable;
        fixture.consumer_proof.state = ReleaseState::NotRun;
        fixture.wasm.state = ReleaseState::NotSupported;
        fixture.complete = false;
        validate_fixture(&fixture, "v1.15.1")?;
        if is_complete(&fixture) {
            bail!("incomplete fixture states must not produce a complete receipt");
        }
        let encoded = serde_json::to_vec(&fixture)?;
        let decoded: ReleaseStatusReceipt = serde_json::from_slice(&encoded)?;
        ensure!(decoded.wasm.state == ReleaseState::NotSupported);
        ensure!(!decoded.complete);
        Ok(())
    }

    #[test]
    fn state_serialization_is_stable_and_explicit() -> Result<()> {
        let cases = [
            (ReleaseState::Missing, "\"missing\""),
            (ReleaseState::Pending, "\"pending\""),
            (ReleaseState::Passed, "\"passed\""),
            (ReleaseState::Failed, "\"failed\""),
            (ReleaseState::Unavailable, "\"unavailable\""),
            (ReleaseState::NotSupported, "\"not_supported\""),
            (ReleaseState::NotRun, "\"not_run\""),
            (ReleaseState::PolicyInapplicable, "\"policy_inapplicable\""),
        ];
        for (state, expected) in cases {
            let json = serde_json::to_string(&state).context("serialize state")?;
            if json != expected {
                bail!("unexpected state JSON for {state:?}: got {json}, expected {expected}");
            }
        }
        Ok(())
    }
}
