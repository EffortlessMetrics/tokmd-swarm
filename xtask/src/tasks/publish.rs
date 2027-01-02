//! Publish crates to crates.io in dependency order.
//!
//! Safety guarantees:
//! - Only publishes workspace members (not external dependencies)
//! - Filters out non-publishable crates (publish = false)
//! - Validates exclusions don't break required dependencies
//! - Requires confirmation for actual publishing (or explicit --yes)

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::fs;
use std::fs::File;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::sleep;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::dates;
use anyhow::{Context, Result, anyhow, bail};
use cargo_metadata::{DependencyKind, Metadata, MetadataCommand, Package, PackageId};
use petgraph::algo::toposort;
use petgraph::graph::DiGraph;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc2822};

use crate::cli::PublishArgs;

/// Result of attempting to publish a single crate.
#[derive(Debug)]
pub enum PublishResult {
    Success,
    AlreadyPublished,
    Failed(anyhow::Error),
}

/// Information about why a crate was included in the publish set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InclusionReason {
    /// Explicitly requested via --crates
    Explicit,
    /// Included as a transitive dependency of an explicit crate
    TransitiveDep(String),
    /// Included because no --crates filter was specified (all publishable)
    Default,
}

/// Information about why a crate was excluded from the publish set.
#[derive(Debug, Clone)]
pub enum ExclusionReason {
    /// Crate has publish = false in Cargo.toml
    NotPublishable,
    /// Crate is xtask (internal tooling)
    IsXtask,
    /// Crate is fuzz (testing infrastructure)
    IsFuzz,
    /// Explicitly excluded via --exclude
    ExplicitExclude,
    /// Not in the requested --crates set or their dependencies
    NotRequested,
}

/// The resolved publish plan.
#[derive(Debug)]
pub struct PublishPlan {
    /// Crates to publish, in topological order.
    pub publish_order: Vec<String>,
    /// Why each crate was included.
    pub inclusion_reasons: BTreeMap<String, InclusionReason>,
    /// Why each crate was excluded.
    pub exclusion_reasons: BTreeMap<String, ExclusionReason>,
    /// The workspace version (from [workspace.package].version).
    pub workspace_version: String,
    /// Direct internal predecessors for each planned crate.
    pub predecessors: BTreeMap<String, BTreeSet<String>>,
}

/// The workflow records this projection before the registry step. Eligibility
/// and dependency order always come from the same resolved Rust plan.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct PublishPlanSummary {
    schema: String,
    workspace_version: String,
    publish_order: Vec<String>,
}

impl PublishPlan {
    fn summary(&self) -> PublishPlanSummary {
        PublishPlanSummary {
            schema: "tokmd.publish_plan.v1".into(),
            workspace_version: self.workspace_version.clone(),
            publish_order: self.publish_order.clone(),
        }
    }

    fn require_expected_plan(&self, path: &Path) -> Result<PathBuf> {
        let bytes = fs::read(path)
            .with_context(|| format!("read expected publication plan {}", path.display()))?;
        let expected: PublishPlanSummary =
            serde_json::from_slice(&bytes).context("invalid expected publication plan")?;
        if self.publish_order.is_empty() || expected != self.summary() {
            bail!(
                "expected publication plan differs from the resolved workspace version or crate order"
            );
        }
        // A retry may start in a different workspace member. Only resolve the
        // location after checking the path as supplied, preserving symlinks.
        std::path::absolute(path).context("resolve expected publication plan")
    }
}

const PUBLISH_RECEIPT_SCHEMA: &str = "tokmd.publish_receipt.v3";
const PUBLISH_RECEIPT_VERSION: u32 = 3;
const PUBLISH_REGISTRY_ID: &str = "crates.io:https://crates.io";
static RECEIPT_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn receipt_nonce() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum PublishReceiptState {
    Planned,
    InProgress,
    Published,
    AlreadyPresent,
    Yanked,
    Failed,
    Blocked,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum PublishRunState {
    Planned,
    InProgress,
    Complete,
    Incomplete,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct PublishCrateReceipt {
    name: String,
    version: String,
    state: PublishReceiptState,
    // A failed inventory must not turn an uncertain upload into a fresh plan.
    // Older blockers lack this evidence and therefore stay blocked on absence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    blocked_from: Option<PublishReceiptState>,
    attempts: u32,
    registry_visible: Option<bool>,
    dependency_closure: Option<bool>,
    #[serde(default)]
    bootstrap: bool,
    reason: Option<String>,
    updated_at: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct PublishIdentity {
    source_commit: String,
    source_tree: String,
    registry_id: String,
    workspace_version: String,
    plan_digest: String,
    options_digest: String,
    manifest_digests: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct PublishReceipt {
    schema: String,
    schema_version: u32,
    workspace_version: String,
    generation: u64,
    identity: PublishIdentity,
    state: PublishRunState,
    publish_order: Vec<String>,
    crates: Vec<PublishCrateReceipt>,
}

struct PublishReceiptLock {
    path: PathBuf,
    _file: File,
}

impl Drop for PublishReceiptLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn acquire_publish_receipt_lock(
    path: &Path,
    identity: Option<&PublishIdentity>,
) -> Result<PublishReceiptLock> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("create publication receipt parent {}", parent.display()))?;
    }
    // Display text can map a native path to a different sibling or parent.
    let mut lock_name = path.as_os_str().to_owned();
    lock_name.push(".lock");
    let lock_path = PathBuf::from(lock_name);
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&lock_path)
        .map_err(|error| {
            let detail = if error.kind() == io::ErrorKind::AlreadyExists {
                format!(
                    "publication receipt lock {lock_path:?} already exists. Another publisher may be active. Remove the lock only after proving no publisher owns it"
                )
            } else {
                format!("create publication receipt lock {lock_path:?}")
            };
            anyhow!(error).context(detail)
        })?;
    writeln!(file, "pid={}", std::process::id())?;
    writeln!(file, "lock_nonce={}", receipt_nonce())?;
    if let Some(name) = path.to_str() {
        writeln!(file, "receipt_path={name}")?;
    } else {
        writeln!(file, "receipt_path_native={path:?}")?;
    }
    if let Some(identity) = identity {
        writeln!(file, "identity_digest={}", canonical_digest(identity)?)?;
    }
    file.sync_all()?;
    Ok(PublishReceiptLock {
        path: lock_path,
        _file: file,
    })
}

fn validated_publish_receipt_path(path: &Path, workspace_root: &Path) -> Result<PathBuf> {
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        bail!("publication receipt paths must not contain `..`");
    }

    if !path.is_absolute() && !path.starts_with("target") {
        bail!(
            "a relative publication receipt must be under ignored target/; use target/publishing/publish-receipt.json"
        );
    }

    // file_name() strips trailing separators and "/.". Those spellings
    // require a directory and can make a dangling link look absent.
    if !path.file_name().is_some_and(|name| {
        path.as_os_str()
            .as_encoded_bytes()
            .ends_with(name.as_encoded_bytes())
    }) {
        bail!("a publication receipt must name a file");
    }
    let workspace_root = canonicalize_with_missing_tail(workspace_root)?;
    let resolved_path = canonicalize_with_missing_tail(&workspace_root.join(path))?;
    // Only the literal target/ tree is ignored. Resolving target itself could
    // grant its destination (e.g. docs/) the same exemption. Check the parent
    // so the sibling lock and recovery files also stay under target/.
    if path_is_within(&resolved_path, &workspace_root)
        && !resolved_path
            .parent()
            .is_some_and(|parent| path_is_within(parent, &workspace_root.join("target")))
    {
        bail!(
            "a receipt inside the worktree must be under ignored target/; use target/publishing/publish-receipt.json or a path outside the worktree"
        );
    }
    if resolved_path.try_exists()? && !resolved_path.is_file() {
        bail!("a publication receipt must name a regular file");
    }
    Ok(resolved_path)
}

fn canonicalize_with_missing_tail(path: &Path) -> Result<PathBuf> {
    let mut existing = path;
    let mut tail = Vec::new();
    // A dangling symlink is an existing entry with an unverified destination,
    // not a missing tail that can be appended to a verified ancestor.
    while fs::symlink_metadata(existing).is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
    {
        let name = existing.file_name().ok_or_else(|| {
            anyhow!(
                "publication receipt path has no existing ancestor: {}",
                path.display()
            )
        })?;
        tail.push(name.to_os_string());
        existing = existing.parent().ok_or_else(|| {
            anyhow!(
                "publication receipt path has no existing ancestor: {}",
                path.display()
            )
        })?;
    }
    let mut resolved = existing
        .canonicalize()
        .with_context(|| format!("canonicalize publication receipt path {}", path.display()))?;
    for component in tail.iter().rev() {
        resolved.push(component);
    }
    Ok(resolved)
}

fn path_is_within(path: &Path, parent: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;

        fn component_eq(left: &std::ffi::OsStr, right: &std::ffi::OsStr) -> bool {
            let left: Vec<u16> = left.encode_wide().collect();
            let right: Vec<u16> = right.encode_wide().collect();
            let Ok(left_len) = i32::try_from(left.len()) else {
                return false;
            };
            let Ok(right_len) = i32::try_from(right.len()) else {
                return false;
            };
            // SAFETY: both pointers remain valid for the duration of the call and
            // the explicit lengths describe their respective UTF-16 buffers.
            unsafe {
                windows_sys::Win32::Globalization::CompareStringOrdinal(
                    left.as_ptr(),
                    left_len,
                    right.as_ptr(),
                    right_len,
                    1,
                ) == 2
            }
        }

        let mut path_components = path.components();
        parent.components().all(|parent_component| {
            path_components.next().is_some_and(|path_component| {
                component_eq(path_component.as_os_str(), parent_component.as_os_str())
            })
        })
    }
    #[cfg(not(windows))]
    {
        path.starts_with(parent)
    }
}

/// Read-only validation of the existing plan and receipt for stable release status.
#[path = "release_status/registry.rs"]
pub(super) mod status;

/// Publish all workspace crates in dependency order.
pub fn run(args: PublishArgs) -> Result<()> {
    // Keep the historical hidden alias behavior identical to --dry-run.
    let mut args = normalize_publish_args(args);
    if args.json && !args.plan {
        bail!("--json requires --plan");
    }
    if args.expected_plan.is_some() && args.receipt.is_none() {
        bail!("--expected-plan requires --receipt");
    }

    // Load workspace metadata
    // Use no_deps() for faster metadata loading - we only need workspace members
    // and their manifest-declared dependencies, not the full resolved graph
    let metadata = MetadataCommand::new()
        .env_remove("CARGO_REGISTRY_TOKEN")
        .env_remove("CARGO_REGISTRIES_CRATES_IO_TOKEN")
        .no_deps()
        .other_options(vec!["--locked".to_owned()])
        .exec()
        .context("Failed to load cargo metadata")?;

    // Resolve the publish plan (workspace-scoped, validated)
    let plan = resolve_publish_plan(&metadata, &args)?;

    if args.verify_release_receipt {
        let bootstrap = validate_bootstrap_crates(
            &plan.publish_order,
            Some(&["tokmd-types".to_owned(), "tokmd-envelope".to_owned()]),
        )?;
        let identity = build_publish_identity(&metadata, &plan, &args, &bootstrap)?;
        let receipt: PublishReceipt = serde_json::from_reader(io::stdin().lock())
            .context("read stable publication receipt from stdin")?;
        return verify_release_receipt(&receipt, &plan, &identity, &bootstrap);
    }

    // Registry inventory is intentionally read-only and writes its receipt even
    // when the registry is incomplete. It must not run publish preflight or
    // mutate crates.io.
    if let Some(path) = args.registry_inventory.as_deref() {
        return run_registry_inventory(&metadata, &plan, path);
    }

    validate_publish_mode(&args)?;

    // Check both fresh and resumed runs before creating a checkpoint,
    // consulting the registry or giving Cargo an opportunity to upload.
    if let Some(path) = args.expected_plan.as_deref() {
        args.expected_plan = Some(plan.require_expected_plan(path)?);
    }

    if let Some(path) = args.receipt.as_deref() {
        args.receipt = Some(validated_publish_receipt_path(
            path,
            metadata.workspace_root.as_std_path(),
        )?);
    }

    let bootstrap = validate_bootstrap_crates(&plan.publish_order, args.bootstrap.as_deref())?;
    let identity = args
        .receipt
        .as_ref()
        .map(|_| build_publish_identity(&metadata, &plan, &args, &bootstrap))
        .transpose()?;

    let _receipt_lock = args
        .receipt
        .as_deref()
        .map(|path| acquire_publish_receipt_lock(path, identity.as_ref()))
        .transpose()?;

    let mut receipt = match args.receipt.as_deref() {
        Some(path) if args.resume => Some(load_publish_receipt_for_identity(
            path,
            &plan,
            identity
                .as_ref()
                .ok_or_else(|| anyhow!("receipt identity was not constructed"))?,
        )?),
        Some(path) => {
            if path.exists() || has_publish_recovery_candidates(path)? {
                bail!(
                    "publication receipt or recovery candidate exists; {}",
                    resume_instruction(Some(path), &args)
                );
            }
            Some(new_publish_receipt_with_identity(
                &plan,
                identity
                    .as_ref()
                    .ok_or_else(|| anyhow!("receipt identity was not constructed"))?,
                dates::timestamp()?,
            ))
        }
        None => None,
    };

    let start_idx = if let Some(ref from_crate) = args.from {
        plan.publish_order
            .iter()
            .position(|name| name == from_crate)
            .ok_or_else(|| anyhow!("Crate '{}' not found in publish order", from_crate))?
    } else {
        0
    };
    // Handle --plan mode: just print and exit
    if args.plan {
        if args.json {
            println!("{}", serde_json::to_string(&plan.summary())?);
        } else {
            print_plan(&plan, &args);
        }
        return Ok(());
    }

    // A failed package check or test must leave the authorized first run
    // resumable without obscuring any existing recovery checkpoint.
    if !args.resume
        && let (Some(path), Some(receipt)) = (args.receipt.as_deref(), receipt.as_ref())
    {
        write_publish_receipt(path, receipt)?;
    }

    // Run pre-publish checks (unless skipped)
    if !args.skip_checks {
        run_pre_publish_checks(&args, &metadata, &plan)?;
        if let Some(receipt) = receipt.as_mut() {
            mark_dependency_closure_verified(receipt);
        }
    }

    if !args.dry_run && !bootstrap.is_empty() && args.receipt.is_none() {
        bail!("--bootstrap requires --receipt so the no-verify decision is auditable");
    }

    // A receipt-backed live run inventories every exact crate version before
    // the first upload. Resume never trusts persisted visibility on its own.
    if let (Some(path), Some(receipt)) = (args.receipt.as_deref(), receipt.as_mut()) {
        let inventory = inventory_publish_plan(&plan);
        reconcile_inventory(path, receipt, &inventory)?;
    }

    let crates_to_publish = crates_to_publish(&plan, start_idx, receipt.as_ref());
    if crates_to_publish.is_empty() {
        validate_no_work_resume(&args, receipt.as_ref())?;
        if let (Some(path), Some(receipt)) = (args.receipt.as_deref(), receipt.as_mut()) {
            receipt.state = completed_publish_run_state(receipt);
            write_publish_receipt(path, receipt)?;
        }
        println!("No crates require publication after live registry inventory.");
        return Ok(());
    }

    if let (Some(path), Some(receipt)) = (args.receipt.as_deref(), receipt.as_ref()) {
        write_publish_receipt(path, receipt)?;
    }

    // Print summary and require confirmation for real publishing
    print_pre_publish_summary(&plan, &args, start_idx);

    validate_publish_authorization(&args, io::stdin().is_terminal())?;
    if !args.dry_run && !args.yes && !confirm_publish()? {
        println!("\nPublish cancelled.");
        return Ok(());
    }

    // Execute publishing
    let result = execute_publish(
        &crates_to_publish,
        &args,
        &plan.workspace_version,
        &bootstrap,
        &plan.predecessors,
        args.receipt.as_deref(),
        receipt.as_mut(),
    );
    let (succeeded, failed) = match result {
        Ok(summary) => summary,
        Err(error) => {
            // A process interruption leaves the last in-progress checkpoint.
            // An ordinary error must persist its incomplete outcome.
            if let (Some(path), Some(receipt)) = (args.receipt.as_deref(), receipt.as_mut()) {
                receipt.state = PublishRunState::Incomplete;
                write_publish_receipt(path, receipt).with_context(|| {
                    format!("checkpoint incomplete publication after {error:#}")
                })?;
            }
            return Err(error);
        }
    };

    // Print summary
    println!("\n--- Summary ---");
    if args.dry_run {
        println!("[DRY RUN] Validated: {} (no uploads)", succeeded.len());
    } else {
        println!("Succeeded: {}", succeeded.len());
    }
    if !failed.is_empty() {
        println!("Failed: {} ({:?})", failed.len(), failed);
    }

    // Create git tag if requested
    if args.tag && failed.is_empty() && !args.dry_run {
        create_git_tag(&args, &plan.workspace_version)?;
    }

    if !failed.is_empty() {
        if let (Some(path), Some(receipt)) = (args.receipt.as_deref(), receipt.as_mut()) {
            receipt.state = PublishRunState::Incomplete;
            write_publish_receipt(path, receipt)?;
        }
        if args.dry_run {
            bail!("{} crate(s) failed package validation", failed.len());
        }
        bail!("{} crate(s) failed to publish", failed.len());
    }

    if let (Some(path), Some(receipt)) = (args.receipt.as_deref(), receipt.as_mut()) {
        receipt.state = completed_publish_run_state(receipt);
        write_publish_receipt(path, receipt)?;
        if receipt.state != PublishRunState::Complete {
            bail!("publication ended without complete registry evidence");
        }
    }

    Ok(())
}

fn normalize_publish_args(mut args: PublishArgs) -> PublishArgs {
    args.dry_run |= args.verify;
    args.verify = false;
    args
}

fn validate_publish_mode(args: &PublishArgs) -> Result<()> {
    if args.dry_run && args.receipt.is_some() {
        bail!("--receipt cannot be combined with --dry-run or --verify");
    }
    if args.receipt.is_some() && args.skip_checks {
        bail!("--skip-checks cannot be used with receipt-backed publication");
    }
    if args.receipt.is_some() && args.skip_git_check {
        bail!("--skip-git-check cannot be used with receipt-backed publication");
    }
    if args.receipt.is_some() && args.from.is_some() {
        bail!(
            "--from cannot be used with a publication receipt; --resume derives work from live registry state"
        );
    }
    if args.receipt.is_some() && args.tag {
        bail!(
            "--tag cannot be used with receipt-backed publication; release finalization is a separate step"
        );
    }
    Ok(())
}

#[derive(Serialize)]
struct CanonicalPlanIdentity<'a> {
    domain: &'static str,
    workspace_version: &'a str,
    publish_order: &'a [String],
    predecessors: &'a BTreeMap<String, BTreeSet<String>>,
    manifest_digests: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
struct CanonicalOptionsIdentity<'a> {
    domain: &'static str,
    bootstrap: &'a BTreeSet<String>,
}

fn canonical_digest<T: Serialize>(value: &T) -> Result<String> {
    let bytes = serde_json::to_vec(value).context("serialize canonical publication identity")?;
    Ok(blake3::hash(&bytes).to_hex().to_string())
}

fn unprivileged_command(program: &str) -> Command {
    let mut child = Command::new(program);
    child
        .env_remove("CARGO_REGISTRY_TOKEN")
        .env_remove("CARGO_REGISTRIES_CRATES_IO_TOKEN");
    child
}

fn git_identity_value(spec: &str) -> Result<String> {
    let output = unprivileged_command("git")
        .args(["rev-parse", "--verify", spec])
        .output()
        .with_context(|| format!("resolve git identity {spec}"))?;
    if !output.status.success() {
        bail!(
            "cannot resolve immutable git identity {spec}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim()
        .to_ascii_lowercase())
}

fn build_publish_identity(
    metadata: &Metadata,
    plan: &PublishPlan,
    _args: &PublishArgs,
    bootstrap: &BTreeSet<String>,
) -> Result<PublishIdentity> {
    let status = unprivileged_command("git")
        .args(["status", "--porcelain", "--untracked-files=normal"])
        .output()
        .context("inspect git worktree before receipt-backed publication")?;
    if !status.status.success() || !status.stdout.is_empty() {
        bail!("receipt-backed publication requires a clean, committed worktree");
    }

    derive_publish_identity(
        metadata,
        plan,
        bootstrap,
        git_identity_value("HEAD^{commit}")?,
        git_identity_value("HEAD^{tree}")?,
    )
}

fn derive_publish_identity(
    metadata: &Metadata,
    plan: &PublishPlan,
    bootstrap: &BTreeSet<String>,
    source_commit: String,
    source_tree: String,
) -> Result<PublishIdentity> {
    let planned: BTreeSet<&str> = plan.publish_order.iter().map(String::as_str).collect();
    let root = metadata.workspace_root.as_std_path();
    let mut manifest_digests = BTreeMap::new();
    for package in &metadata.packages {
        if !planned.contains(package.name.as_str()) {
            continue;
        }
        let manifest = package.manifest_path.as_std_path();
        let bytes = fs::read(manifest).with_context(|| {
            format!(
                "read manifest for publication identity: {}",
                manifest.display()
            )
        })?;
        let relative = manifest.strip_prefix(root).unwrap_or(manifest);
        let key = format!(
            "{}:{}",
            package.name,
            relative.to_string_lossy().replace('\\', "/")
        );
        manifest_digests.insert(key, blake3::hash(&bytes).to_hex().to_string());
    }
    if manifest_digests.len() != plan.publish_order.len() {
        bail!("publication identity could not account for every planned crate manifest");
    }

    let plan_digest = canonical_digest(&CanonicalPlanIdentity {
        domain: "tokmd.publish.plan.v1",
        workspace_version: &plan.workspace_version,
        publish_order: &plan.publish_order,
        predecessors: &plan.predecessors,
        manifest_digests: &manifest_digests,
    })?;
    let options_digest = canonical_digest(&CanonicalOptionsIdentity {
        domain: "tokmd.publish.options.v1",
        bootstrap,
    })?;

    Ok(PublishIdentity {
        source_commit,
        source_tree,
        registry_id: PUBLISH_REGISTRY_ID.to_string(),
        workspace_version: plan.workspace_version.clone(),
        plan_digest,
        options_digest,
        manifest_digests,
    })
}

fn validate_no_work_resume(args: &PublishArgs, receipt: Option<&PublishReceipt>) -> Result<()> {
    if !args.resume {
        return Ok(());
    }
    let receipt = receipt.ok_or_else(|| anyhow!("--resume requires a publication receipt"))?;
    if receipt.state != PublishRunState::Complete
        && (receipt.crates.is_empty()
            || receipt
                .crates
                .iter()
                .any(|entry| !is_release_complete_entry(entry)))
    {
        bail!(
            "publication receipt is incomplete; no publishable crates remain, so inspect the receipt before retrying"
        );
    }
    Ok(())
}

fn new_publish_receipt_with_identity(
    plan: &PublishPlan,
    identity: &PublishIdentity,
    now: String,
) -> PublishReceipt {
    PublishReceipt {
        schema: PUBLISH_RECEIPT_SCHEMA.to_string(),
        schema_version: PUBLISH_RECEIPT_VERSION,
        workspace_version: plan.workspace_version.clone(),
        generation: 0,
        identity: identity.clone(),
        state: PublishRunState::Planned,
        publish_order: plan.publish_order.clone(),
        crates: plan
            .publish_order
            .iter()
            .map(|name| PublishCrateReceipt {
                name: name.clone(),
                version: plan.workspace_version.clone(),
                state: PublishReceiptState::Planned,
                blocked_from: None,
                attempts: 0,
                registry_visible: None,
                dependency_closure: None,
                bootstrap: false,
                reason: None,
                updated_at: now.clone(),
            })
            .collect(),
    }
}

fn load_publish_receipt_for_identity(
    path: &Path,
    plan: &PublishPlan,
    identity: &PublishIdentity,
) -> Result<PublishReceipt> {
    let receipt = recover_publish_receipt(path, plan, identity)?;
    if receipt.schema != PUBLISH_RECEIPT_SCHEMA || receipt.schema_version != PUBLISH_RECEIPT_VERSION
    {
        bail!(
            "publication receipt {} has schema `{}` and schema_version {}; expected `{PUBLISH_RECEIPT_SCHEMA}` version {PUBLISH_RECEIPT_VERSION}",
            path.display(),
            receipt.schema,
            receipt.schema_version
        );
    }
    if &receipt.identity != identity {
        bail!(
            "publication receipt identity does not match the current committed source, registry, plan, manifests, or options"
        );
    }
    if receipt.workspace_version != plan.workspace_version {
        bail!(
            "publication receipt version {} does not match workspace version {}",
            receipt.workspace_version,
            plan.workspace_version
        );
    }
    if receipt.publish_order != plan.publish_order {
        bail!(
            "publication receipt order does not match the current publish plan; rebuild the receipt from the same workspace and filters"
        );
    }
    if receipt.crates.len() != plan.publish_order.len()
        || receipt
            .crates
            .iter()
            .zip(plan.publish_order.iter())
            .any(|(entry, name)| entry.name != *name || entry.version != plan.workspace_version)
    {
        bail!("publication receipt crate entries do not match the current publish plan");
    }
    for entry in &receipt.crates {
        validate_publish_receipt_entry(entry)?;
    }
    if receipt.state == PublishRunState::Complete
        && receipt
            .crates
            .iter()
            .any(|entry| !is_release_complete_entry(entry))
    {
        bail!("complete publication receipt contains a non-terminal crate entry");
    }
    Ok(receipt)
}

#[cfg(test)]
fn fixture_publish_identity(plan: &PublishPlan) -> PublishIdentity {
    PublishIdentity {
        source_commit: "fixture-commit".to_string(),
        source_tree: "fixture-tree".to_string(),
        registry_id: PUBLISH_REGISTRY_ID.to_string(),
        workspace_version: plan.workspace_version.clone(),
        plan_digest: "fixture-plan".to_string(),
        options_digest: "fixture-options".to_string(),
        manifest_digests: BTreeMap::new(),
    }
}

#[cfg(test)]
fn new_publish_receipt(plan: &PublishPlan) -> PublishReceipt {
    new_publish_receipt_with_identity(
        plan,
        &fixture_publish_identity(plan),
        "2026-01-01T00:00:00Z".into(),
    )
}

#[cfg(test)]
fn load_publish_receipt(path: &Path, plan: &PublishPlan) -> Result<PublishReceipt> {
    load_publish_receipt_for_identity(path, plan, &fixture_publish_identity(plan))
}

fn receipt_snapshot_name(path: &Path, suffix: &str) -> Result<OsString> {
    let mut name = OsString::from(".");
    name.push(
        path.file_name()
            .context("publication receipt path has no file name")?,
    );
    name.push(suffix);
    Ok(name)
}

fn recovery_candidates(path: &Path) -> Result<Vec<PathBuf>> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let prefixes = [
        receipt_snapshot_name(path, ".backup-")?,
        receipt_snapshot_name(path, ".tmp-")?,
    ];
    let mut candidates = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let name = entry.file_name();
        if prefixes.iter().any(|prefix| {
            name.as_encoded_bytes()
                .starts_with(prefix.as_encoded_bytes())
        }) {
            candidates.push(entry.path());
        }
    }
    Ok(candidates)
}

fn has_publish_recovery_candidates(path: &Path) -> Result<bool> {
    Ok(!recovery_candidates(path)?.is_empty())
}

fn recover_publish_receipt(
    path: &Path,
    plan: &PublishPlan,
    identity: &PublishIdentity,
) -> Result<PublishReceipt> {
    let mut candidates = vec![path.to_path_buf()];
    candidates.extend(recovery_candidates(path)?);

    let mut valid: Vec<(PathBuf, PublishReceipt, Vec<u8>)> = Vec::new();
    let mut canonical_error = None;
    for candidate in candidates {
        match fs::read(&candidate).and_then(|bytes| {
            serde_json::from_slice::<PublishReceipt>(&bytes)
                .map(|receipt| (receipt, bytes))
                .map_err(std::io::Error::other)
        }) {
            Ok((receipt, bytes)) => match validate_recovery_candidate(&receipt, plan, identity) {
                Ok(()) => valid.push((candidate, receipt, bytes)),
                Err(error) if candidate == path => canonical_error = Some(error),
                Err(_) => {}
            },
            Err(error) if candidate == path => canonical_error = Some(error.into()),
            _ => {}
        }
    }
    let max_generation = valid
        .iter()
        .map(|(_, receipt, _)| receipt.generation)
        .max()
        .ok_or_else(|| {
            anyhow!(
                "no valid publication receipt or recovery candidate for {}{}",
                path.display(),
                canonical_error
                    .as_ref()
                    .map(|error| format!(": {error}"))
                    .unwrap_or_default()
            )
        })?;
    let mut newest = valid
        .into_iter()
        .filter(|(_, receipt, _)| receipt.generation == max_generation);
    let chosen = newest
        .next()
        .ok_or_else(|| anyhow!("publication receipt recovery candidate disappeared"))?;
    for (_, _, bytes) in newest {
        if bytes != chosen.2 {
            bail!(
                "publication receipt recovery found divergent generation {max_generation} candidates"
            );
        }
    }
    if chosen.0 != path {
        let suffix = format!(".tmp-recovery-{}-{}", std::process::id(), receipt_nonce());
        let recovery_temp = path.with_file_name(receipt_snapshot_name(path, &suffix)?);
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&recovery_temp)?;
        file.write_all(&chosen.2)?;
        file.sync_all()?;
        drop(file);
        install_publish_receipt(&recovery_temp, path).with_context(|| {
            format!(
                "recover publication receipt {} from {}",
                path.display(),
                chosen.0.display()
            )
        })?;
    }
    Ok(chosen.1)
}

// The finalizer has no recovery or registry privileges. Recompute the
// publisher's exact identity, then require a terminal, consistent checkpoint.
fn verify_release_receipt(
    receipt: &PublishReceipt,
    plan: &PublishPlan,
    identity: &PublishIdentity,
    bootstrap: &BTreeSet<String>,
) -> Result<()> {
    validate_recovery_candidate(receipt, plan, identity)?;
    if receipt.generation == 0
        || receipt.state != PublishRunState::Complete
        || receipt.crates.is_empty()
        || receipt.crates.iter().any(|entry| {
            entry.dependency_closure != Some(true)
                || entry.reason.is_some()
                || entry.bootstrap != (entry.attempts > 0 && bootstrap.contains(&entry.name))
        })
    {
        bail!("stable publication receipt is incomplete or has inconsistent bootstrap evidence");
    }
    Ok(())
}

fn validate_recovery_candidate(
    receipt: &PublishReceipt,
    plan: &PublishPlan,
    identity: &PublishIdentity,
) -> Result<()> {
    if receipt.schema != PUBLISH_RECEIPT_SCHEMA || receipt.schema_version != PUBLISH_RECEIPT_VERSION
    {
        bail!("publication receipt schema does not match the current publisher");
    }
    if receipt.identity != *identity {
        bail!("publication receipt identity does not match the current publish run");
    }
    if receipt.workspace_version != plan.workspace_version
        || receipt.publish_order != plan.publish_order
        || receipt.crates.len() != plan.publish_order.len()
        || receipt
            .crates
            .iter()
            .zip(&plan.publish_order)
            .any(|(entry, name)| entry.name != *name || entry.version != plan.workspace_version)
    {
        bail!("publication receipt entries do not match the current publish plan");
    }
    for entry in &receipt.crates {
        validate_publish_receipt_entry(entry)?;
    }
    if receipt.state == PublishRunState::Complete
        && receipt
            .crates
            .iter()
            .any(|entry| !is_release_complete_entry(entry))
    {
        bail!("complete publication receipt contains a non-terminal crate entry");
    }
    Ok(())
}

fn write_publish_receipt(path: &Path, receipt: &PublishReceipt) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("create publication receipt parent {}", parent.display()))?;
    }
    let prior_generation = if path.exists() {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<PublishReceipt>(&bytes).ok())
            .map_or(0, |prior| prior.generation)
    } else {
        0
    };
    let mut snapshot = receipt.clone();
    snapshot.generation = prior_generation.max(receipt.generation).saturating_add(1);
    let json = serde_json::to_string_pretty(&snapshot).context("serialize publication receipt")?;
    let suffix = format!(
        ".tmp-{}-{}-{}",
        std::process::id(),
        receipt_nonce(),
        RECEIPT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let temp_path = path.with_file_name(receipt_snapshot_name(path, &suffix)?);
    let mut temp = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp_path)
        .with_context(|| {
            format!(
                "create temporary publication receipt {}",
                temp_path.display()
            )
        })?;
    let write_result = (|| -> Result<()> {
        temp.write_all(format!("{json}\n").as_bytes())?;
        temp.sync_all()
            .context("sync temporary publication receipt")?;
        Ok(())
    })();
    drop(temp);
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temp_path);
        return Err(error).with_context(|| format!("write publication receipt {}", path.display()));
    }
    install_publish_receipt(&temp_path, path)
}

#[cfg(not(windows))]
fn install_publish_receipt(temp_path: &Path, path: &Path) -> Result<()> {
    fs::rename(temp_path, path)
        .with_context(|| format!("install publication receipt {}", path.display()))?;
    Ok(())
}

#[cfg(windows)]
fn install_publish_receipt(temp_path: &Path, path: &Path) -> Result<()> {
    if !path.exists() {
        fs::rename(temp_path, path)
            .with_context(|| format!("install publication receipt {}", path.display()))?;
        return Ok(());
    }

    let suffix = format!(
        ".backup-{}-{}-{}",
        std::process::id(),
        receipt_nonce(),
        RECEIPT_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let backup_path = path.with_file_name(receipt_snapshot_name(path, &suffix)?);
    fs::rename(path, &backup_path)
        .with_context(|| format!("stage existing publication receipt {}", path.display()))?;

    if let Err(error) = fs::rename(temp_path, path) {
        let restore_result = fs::rename(&backup_path, path);
        if let Err(restore_error) = restore_result {
            return Err(anyhow!(
                "install publication receipt failed: {error}; restoring the previous receipt also failed: {restore_error}; previous receipt remains at {} and the new recovery candidate remains at {}",
                backup_path.display(),
                temp_path.display()
            ));
        }
        let _ = fs::remove_file(temp_path);
        return Err(error)
            .with_context(|| format!("install publication receipt {}", path.display()));
    }

    let _ = fs::remove_file(backup_path);
    Ok(())
}

fn validate_publish_receipt_entry(entry: &PublishCrateReceipt) -> Result<()> {
    let valid = match (&entry.state, entry.attempts, entry.reason.as_deref()) {
        (PublishReceiptState::Planned, 0, None) => true,
        (PublishReceiptState::InProgress, attempts, None) if attempts > 0 => true,
        (
            PublishReceiptState::Published | PublishReceiptState::AlreadyPresent,
            attempts,
            reason,
        ) if (attempts > 0 || entry.state == PublishReceiptState::AlreadyPresent)
            && reason.is_none_or(|reason| !reason.trim().is_empty()) =>
        {
            true
        }
        (PublishReceiptState::Yanked, _, Some(reason)) if !reason.trim().is_empty() => true,
        (PublishReceiptState::Failed, attempts, Some(reason))
            if attempts > 0 && !reason.trim().is_empty() =>
        {
            true
        }
        (PublishReceiptState::Blocked, _, Some(reason)) if !reason.trim().is_empty() => true,
        _ => false,
    };
    if !valid {
        bail!(
            "publication receipt entry `{}` has inconsistent state, attempts, or reason",
            entry.name
        );
    }
    if let Some(from) = entry.blocked_from.as_ref()
        && (entry.state != PublishReceiptState::Blocked
            || !matches!(
                (from, entry.attempts),
                (PublishReceiptState::Planned, 0)
                    | (PublishReceiptState::AlreadyPresent, _)
                    | (
                        PublishReceiptState::InProgress
                            | PublishReceiptState::Published
                            | PublishReceiptState::Failed,
                        1..
                    )
            ))
    {
        bail!(
            "publication receipt entry `{}` has inconsistent blocker history",
            entry.name
        );
    }
    if entry.dependency_closure == Some(false) {
        bail!(
            "publication receipt entry `{}` records a failed dependency-closure proof",
            entry.name
        );
    }
    let visibility_valid = match (&entry.state, entry.attempts, entry.registry_visible) {
        (_, _, None) => true,
        (
            PublishReceiptState::Planned
            | PublishReceiptState::InProgress
            | PublishReceiptState::Failed
            | PublishReceiptState::Blocked,
            _,
            Some(false),
        ) => true,
        // Cargo can acknowledge a version before the registry API sees it.
        // Require the attempted upload and the recorded visibility failure.
        (
            PublishReceiptState::Published | PublishReceiptState::AlreadyPresent,
            1..,
            Some(false),
        ) if entry.reason.is_some() => true,
        (PublishReceiptState::Published, attempts, Some(true)) if attempts > 0 => true,
        (PublishReceiptState::AlreadyPresent, attempts, Some(true)) if attempts > 0 => true,
        (PublishReceiptState::AlreadyPresent, 0, Some(true)) => true,
        (PublishReceiptState::Yanked, attempts, Some(false)) if attempts > 0 => true,
        (PublishReceiptState::Yanked, 0, Some(false)) => true,
        _ => false,
    };
    if !visibility_valid {
        bail!(
            "publication receipt entry `{}` has registry visibility evidence inconsistent with its state",
            entry.name
        );
    }
    Ok(())
}

fn inventory_publish_plan(plan: &PublishPlan) -> BTreeMap<String, RegistryVersionLookup> {
    let mut inventory = BTreeMap::new();
    for (index, name) in plan.publish_order.iter().enumerate() {
        if index > 0 {
            sleep(REGISTRY_REQUEST_DELAY);
        }
        inventory.insert(
            name.clone(),
            query_registry_version(name, &plan.workspace_version),
        );
    }
    inventory
}

fn reconcile_inventory(
    path: &Path,
    receipt: &mut PublishReceipt,
    inventory: &BTreeMap<String, RegistryVersionLookup>,
) -> Result<()> {
    let now = dates::timestamp()?;
    let mut blockers = Vec::new();
    let was_complete = receipt.state == PublishRunState::Complete;
    for entry in &mut receipt.crates {
        let lookup = inventory
            .get(&entry.name)
            .ok_or_else(|| anyhow!("registry inventory omitted planned crate `{}`", entry.name))?;
        match lookup.state {
            "present" => {
                if entry.state != PublishReceiptState::Published {
                    transition_publish_receipt_entry(entry, PublishReceiptState::AlreadyPresent)?;
                }
                entry.registry_visible = Some(true);
                entry.reason = None;
                entry.updated_at = now.clone();
            }
            "missing" => {
                entry.registry_visible = Some(false);
                // Only a known pre-upload or failed attempt can be retried
                // after the live inventory becomes available again.
                if entry.state == PublishReceiptState::Blocked {
                    match entry.blocked_from {
                        Some(PublishReceiptState::Planned) => {
                            transition_publish_receipt_entry(entry, PublishReceiptState::Planned)?;
                            entry.reason = None;
                        }
                        Some(PublishReceiptState::Failed) => {
                            transition_publish_receipt_entry(entry, PublishReceiptState::Failed)?;
                        }
                        _ => {}
                    }
                }
                if matches!(
                    entry.state,
                    PublishReceiptState::Blocked
                        | PublishReceiptState::Published
                        | PublishReceiptState::AlreadyPresent
                        | PublishReceiptState::InProgress
                        | PublishReceiptState::Yanked
                ) || was_complete
                {
                    let blocker = format!(
                        "{} is missing although the receipt records {:?}; retry inventory later and do not re-upload blindly",
                        entry.name, entry.state
                    );
                    if matches!(
                        entry.state,
                        PublishReceiptState::Published
                            | PublishReceiptState::AlreadyPresent
                            | PublishReceiptState::InProgress
                    ) {
                        transition_publish_receipt_entry(entry, PublishReceiptState::Blocked)?;
                    }
                    entry.reason = Some(blocker.clone());
                    blockers.push(blocker);
                } else if entry.state == PublishReceiptState::Planned {
                    transition_publish_receipt_entry(entry, PublishReceiptState::Planned)?;
                    entry.reason = None;
                }
                entry.updated_at = now.clone();
            }
            "yanked" => {
                transition_publish_receipt_entry(entry, PublishReceiptState::Yanked)?;
                entry.registry_visible = Some(false);
                entry.reason = Some("exact registry version is yanked".to_string());
                entry.updated_at = now.clone();
                blockers.push(format!("{} exact version is yanked", entry.name));
            }
            state => {
                let blocker = format!(
                    "{} registry inventory is unavailable ({state}): {}",
                    entry.name,
                    lookup.error.as_deref().unwrap_or("no detail")
                );
                if matches!(
                    entry.state,
                    PublishReceiptState::Planned | PublishReceiptState::InProgress
                ) {
                    transition_publish_receipt_entry(entry, PublishReceiptState::Blocked)?;
                }
                entry.registry_visible = None;
                entry.reason = Some(blocker.clone());
                entry.updated_at = now.clone();
                blockers.push(blocker);
            }
        }
    }
    receipt.state = completed_publish_run_state(receipt);
    write_publish_receipt(path, receipt)?;
    if !blockers.is_empty() {
        bail!(
            "publication stopped before mutation because live registry inventory did not pass:\n  - {}",
            blockers.join("\n  - ")
        );
    }
    Ok(())
}

fn crates_to_publish(
    plan: &PublishPlan,
    start_idx: usize,
    receipt: Option<&PublishReceipt>,
) -> Vec<String> {
    plan.publish_order
        .get(start_idx..)
        .unwrap_or_default()
        .iter()
        .filter(|name| {
            receipt.is_none_or(|receipt| {
                receipt
                    .crates
                    .iter()
                    .find(|entry| entry.name == **name)
                    .is_none_or(|entry| !is_terminal_publish_entry(entry))
            })
        })
        .cloned()
        .collect()
}

fn is_terminal_publish_entry(entry: &PublishCrateReceipt) -> bool {
    match &entry.state {
        PublishReceiptState::Published | PublishReceiptState::AlreadyPresent => {
            entry.registry_visible == Some(true)
        }
        // A yanked version is terminal for resume purposes, but it does not
        // prove a usable release and therefore keeps the run incomplete.
        PublishReceiptState::Yanked => true,
        _ => false,
    }
}

fn is_release_complete_entry(entry: &PublishCrateReceipt) -> bool {
    matches!(
        &entry.state,
        PublishReceiptState::Published | PublishReceiptState::AlreadyPresent
    ) && entry.registry_visible == Some(true)
}

fn completed_publish_run_state(receipt: &PublishReceipt) -> PublishRunState {
    if !receipt.crates.is_empty() && receipt.crates.iter().all(is_release_complete_entry) {
        PublishRunState::Complete
    } else {
        PublishRunState::Incomplete
    }
}

fn pending_visibility_state(
    receipt: Option<&PublishReceipt>,
    crate_name: &str,
) -> Option<PublishReceiptState> {
    receipt
        .and_then(|receipt| receipt.crates.iter().find(|entry| entry.name == crate_name))
        .and_then(|entry| match &entry.state {
            PublishReceiptState::Published | PublishReceiptState::AlreadyPresent
                if entry.registry_visible != Some(true) =>
            {
                Some(entry.state.clone())
            }
            _ => None,
        })
}

fn update_publish_receipt(
    path: &Path,
    receipt: &mut PublishReceipt,
    crate_name: &str,
    state: PublishReceiptState,
    reason: Option<String>,
    increment_attempt: bool,
) -> Result<()> {
    update_publish_receipt_entry(receipt, crate_name, state, reason, increment_attempt)?;
    write_publish_receipt(path, receipt)
}

fn update_publish_receipt_entry(
    receipt: &mut PublishReceipt,
    crate_name: &str,
    state: PublishReceiptState,
    reason: Option<String>,
    increment_attempt: bool,
) -> Result<()> {
    let entry = receipt
        .crates
        .iter_mut()
        .find(|entry| entry.name == crate_name)
        .ok_or_else(|| anyhow!("publication receipt is missing crate `{crate_name}`"))?;
    transition_publish_receipt_entry(entry, state)?;
    if increment_attempt {
        entry.attempts = entry.attempts.saturating_add(1);
    }
    entry.reason = reason;
    entry.updated_at = dates::timestamp()?;
    receipt.state = PublishRunState::InProgress;
    Ok(())
}

fn transition_publish_receipt_entry(
    entry: &mut PublishCrateReceipt,
    state: PublishReceiptState,
) -> Result<()> {
    if !valid_publish_receipt_transition(&entry.state, &state) {
        bail!(
            "publication receipt entry `{}` cannot transition from {:?} to {:?}",
            entry.name,
            entry.state,
            state
        );
    }
    if state == PublishReceiptState::Blocked {
        if entry.state != state {
            entry.blocked_from = Some(entry.state.clone());
        }
    } else {
        if entry.state == PublishReceiptState::Blocked
            && matches!(
                state,
                PublishReceiptState::Planned | PublishReceiptState::Failed
            )
            && entry.blocked_from.as_ref() != Some(&state)
        {
            bail!(
                "cannot retry `{}` without a known retryable blocker",
                entry.name
            );
        }
        entry.blocked_from = None;
    }
    entry.state = state;
    Ok(())
}

fn valid_publish_receipt_transition(
    current: &PublishReceiptState,
    next: &PublishReceiptState,
) -> bool {
    current == next
        || matches!(
            (current, next),
            (
                PublishReceiptState::Planned,
                PublishReceiptState::InProgress
                    | PublishReceiptState::AlreadyPresent
                    | PublishReceiptState::Yanked
                    | PublishReceiptState::Blocked
            ) | (
                PublishReceiptState::InProgress,
                PublishReceiptState::Published
                    | PublishReceiptState::AlreadyPresent
                    | PublishReceiptState::Yanked
                    | PublishReceiptState::Failed
                    | PublishReceiptState::Blocked
            ) | (
                PublishReceiptState::Published,
                PublishReceiptState::Yanked | PublishReceiptState::Blocked
            ) | (
                PublishReceiptState::AlreadyPresent,
                PublishReceiptState::Yanked | PublishReceiptState::Blocked
            ) | (
                PublishReceiptState::Failed,
                PublishReceiptState::Planned
                    | PublishReceiptState::Blocked
                    | PublishReceiptState::InProgress
                    | PublishReceiptState::AlreadyPresent
                    | PublishReceiptState::Yanked
            ) | (
                PublishReceiptState::Blocked,
                PublishReceiptState::Planned
                    | PublishReceiptState::Failed
                    | PublishReceiptState::AlreadyPresent
                    | PublishReceiptState::Yanked
            ) | (
                PublishReceiptState::Yanked,
                PublishReceiptState::AlreadyPresent
            )
        )
}

fn update_publish_receipt_visibility_entry(
    receipt: &mut PublishReceipt,
    crate_name: &str,
    lookup: &RegistryVersionLookup,
) -> Result<()> {
    let entry = receipt
        .crates
        .iter_mut()
        .find(|entry| entry.name == crate_name)
        .ok_or_else(|| anyhow!("publication receipt is missing crate `{crate_name}`"))?;
    entry.registry_visible = match lookup.state {
        "present" => Some(true),
        "missing" | "yanked" => Some(false),
        _ => None,
    };
    entry.updated_at = dates::timestamp()?;
    Ok(())
}

fn update_publish_receipt_with_visibility(
    path: &Path,
    receipt: &mut PublishReceipt,
    crate_name: &str,
    state: PublishReceiptState,
    reason: Option<String>,
    increment_attempt: bool,
    lookup: &RegistryVersionLookup,
) -> Result<()> {
    update_publish_receipt_entry(receipt, crate_name, state, reason, increment_attempt)?;
    update_publish_receipt_visibility_entry(receipt, crate_name, lookup)?;
    write_publish_receipt(path, receipt)
}

fn publish_bootstrap_decision(
    receipt: Option<&mut PublishReceipt>,
    crate_name: &str,
    selected: bool,
    dry_run: bool,
) -> Result<bool> {
    let Some(receipt) = receipt else {
        return Ok(selected);
    };
    let entry = receipt
        .crates
        .iter_mut()
        .find(|entry| entry.name == crate_name)
        .ok_or_else(|| anyhow!("publication receipt is missing crate `{crate_name}`"))?;
    if dry_run {
        return Ok(selected);
    }
    if entry.attempts == 0 && entry.state == PublishReceiptState::Planned {
        entry.bootstrap = selected;
        return Ok(selected);
    }
    if entry.bootstrap != selected {
        bail!(
            "publication receipt bootstrap decision for `{crate_name}` is {}; current selection is {selected}",
            entry.bootstrap
        );
    }
    Ok(entry.bootstrap)
}
#[derive(Debug, Serialize)]
struct RegistryInventoryReceipt {
    schema_version: &'static str,
    generated_at: String,
    workspace_version: String,
    dependency_check_scope: &'static str,
    status: &'static str,
    crates: Vec<RegistryCrateReceipt>,
}

#[derive(Debug, Serialize)]
struct RegistryCrateReceipt {
    name: String,
    version: String,
    state: &'static str,
    dependencies_resolvable: bool,
    published_at: Option<String>,
    error: Option<String>,
}

/// Schema version for the crates.io registry inventory receipt.
pub const PUBLISH_REGISTRY_SCHEMA_VERSION: &str = "tokmd.publish_registry.v1";

/// Delay between consecutive crates.io API requests.
///
/// crates.io asks API clients to rate-limit themselves. Without this the
/// 16-crate publish surface issues 16 back-to-back requests and reliably
/// earns HTTP 429, which would misreport published crates as `unavailable`.
const REGISTRY_REQUEST_DELAY: Duration = Duration::from_millis(1_000);
/// Maximum number of bounded visibility observations after an upload.
const REGISTRY_VISIBILITY_ATTEMPTS: u32 = 3;

/// Maximum number of retries for a single rate-limited crates.io request.
const REGISTRY_RATE_LIMIT_RETRIES: u32 = 3;

/// Fallback backoff when a rate-limit response omits a usable `Retry-After`.
const REGISTRY_RATE_LIMIT_BACKOFF: Duration = Duration::from_secs(5);

#[derive(Debug)]
struct RegistryVersionLookup {
    state: &'static str,
    published_at: Option<String>,
    error: Option<String>,
}

/// Query the crates.io registry for every crate in the resolved publish plan.
///
/// The receipt is deliberately written before the command returns an error.
/// `dependencies_resolvable` covers the internal publish-plan edges; a clean
/// external `cargo install` remains the proof for the complete dependency graph.
fn run_registry_inventory(
    metadata: &Metadata,
    plan: &PublishPlan,
    output_path: &Path,
) -> Result<()> {
    let mut receipts = Vec::with_capacity(plan.publish_order.len());
    for (index, name) in plan.publish_order.iter().enumerate() {
        if index > 0 {
            sleep(REGISTRY_REQUEST_DELAY);
        }
        let lookup = query_registry_version(name, &plan.workspace_version);
        receipts.push(RegistryCrateReceipt {
            name: name.clone(),
            version: plan.workspace_version.clone(),
            state: lookup.state,
            dependencies_resolvable: false,
            published_at: lookup.published_at,
            error: lookup.error,
        });
    }

    let present: BTreeSet<String> = receipts
        .iter()
        .filter(|receipt| receipt.state == "present")
        .map(|receipt| receipt.name.clone())
        .collect();
    let publishable: BTreeSet<String> = plan.publish_order.iter().cloned().collect();
    let packages: BTreeMap<&str, &Package> = metadata
        .packages
        .iter()
        .map(|package| (package.name.as_str(), package))
        .collect();

    for receipt in &mut receipts {
        if receipt.state != "present" {
            continue;
        }
        let Some(package) = packages.get(receipt.name.as_str()) else {
            receipt.error = Some("publish-plan package metadata is missing".to_string());
            continue;
        };
        receipt.dependencies_resolvable = package
            .dependencies
            .iter()
            .filter(|dependency| is_publish_dependency(&dependency.kind))
            .filter(|dependency| publishable.contains(dependency.name.as_str()))
            .all(|dependency| present.contains(dependency.name.as_str()));
    }

    let complete = registry_inventory_is_complete(&receipts);
    let receipt = RegistryInventoryReceipt {
        schema_version: PUBLISH_REGISTRY_SCHEMA_VERSION,
        generated_at: dates::timestamp()?,
        workspace_version: plan.workspace_version.clone(),
        dependency_check_scope: "workspace_internal_publish_edges",
        status: if complete { "passed" } else { "failed" },
        crates: receipts,
    };

    if let Some(parent) = output_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("create registry inventory parent {}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(&receipt).context("serialize registry inventory")?;
    fs::write(output_path, format!("{json}\n"))
        .with_context(|| format!("write registry inventory {}", output_path.display()))?;
    println!(
        "Registry inventory written to {} ({})",
        output_path.display(),
        receipt.status
    );

    if !complete {
        bail!(
            "registry inventory is incomplete; inspect {}",
            output_path.display()
        );
    }
    Ok(())
}

/// Decide whether a registry inventory proves every planned crate is publishable.
///
/// An empty plan is deliberately *not* complete. `--crates`/`--exclude` filters
/// can reduce the publish order to nothing, and a receipt claiming `passed` over
/// zero crates would assert publishability the registry never confirmed.
fn registry_inventory_is_complete(receipts: &[RegistryCrateReceipt]) -> bool {
    !receipts.is_empty()
        && receipts
            .iter()
            .all(|receipt| receipt.state == "present" && receipt.dependencies_resolvable)
}

fn query_registry_version(crate_name: &str, version: &str) -> RegistryVersionLookup {
    if !crate_name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return RegistryVersionLookup {
            state: "unavailable",
            published_at: None,
            error: Some("crate name contains an unsafe URL character".to_string()),
        };
    }

    let mut attempt = 0;
    loop {
        let fetched = match fetch_registry_crate(crate_name) {
            Ok(fetched) => fetched,
            Err(error) => {
                return RegistryVersionLookup {
                    state: "unavailable",
                    published_at: None,
                    error: Some(error),
                };
            }
        };

        // 429 means "ask again later", not "this version does not exist".
        // Classifying it immediately would report a published crate as
        // unavailable and fail an otherwise-complete inventory.
        if is_registry_rate_limited(fetched.status) && attempt < REGISTRY_RATE_LIMIT_RETRIES {
            let backoff = fetched
                .retry_after
                .as_deref()
                .and_then(parse_retry_after)
                .unwrap_or(REGISTRY_RATE_LIMIT_BACKOFF * (attempt + 1));
            eprintln!(
                "crates.io rate-limited {crate_name} (HTTP {}); retrying in {}s",
                fetched.status,
                backoff.as_secs()
            );
            sleep(backoff);
            attempt += 1;
            continue;
        }

        return parse_registry_version_response(crate_name, version, fetched.status, &fetched.body);
    }
}

fn wait_for_registry_visibility(
    crate_name: &str,
    version: &str,
    interval: u64,
) -> RegistryVersionLookup {
    let mut lookup = RegistryVersionLookup {
        state: "unavailable",
        published_at: None,
        error: Some("registry visibility was not observed".to_string()),
    };
    for attempt in 0..REGISTRY_VISIBILITY_ATTEMPTS {
        lookup = query_registry_version(crate_name, version);
        if matches!(lookup.state, "present" | "yanked") {
            return lookup;
        }
        if attempt + 1 < REGISTRY_VISIBILITY_ATTEMPTS && interval > 0 {
            sleep(Duration::from_secs(interval));
        }
    }
    lookup
}

/// A single crates.io API response, reduced to what classification needs.
#[derive(Debug)]
struct RegistryFetch {
    status: u16,
    body: String,
    retry_after: Option<String>,
}

/// HTTP statuses crates.io uses to ask a client to slow down.
fn is_registry_rate_limited(status: u16) -> bool {
    matches!(status, 429 | 503)
}

/// Parse a `Retry-After` header value expressed in delta-seconds.
///
/// crates.io sends the delta-seconds form. The HTTP-date form is intentionally
/// unhandled: falling back to the caller's bounded backoff is safer than
/// trusting a parsed absolute time from a rate-limit response.
fn parse_retry_after(value: &str) -> Option<Duration> {
    let seconds: u64 = value.trim().parse().ok()?;
    // Cap the honored delay so a hostile or misconfigured header cannot stall
    // the inventory indefinitely.
    Some(Duration::from_secs(seconds.min(60)))
}

fn fetch_registry_crate(crate_name: &str) -> Result<RegistryFetch, String> {
    let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
    let url = format!("https://crates.io/api/v1/crates/{crate_name}");
    // Redirects can add several header blocks. Keep every one out of the
    // catalog stream: blank lines are also legal JSON whitespace.
    let headers = tempfile::NamedTempFile::new()
        .map_err(|error| format!("cannot create registry header file: {error}"))?
        .into_temp_path();
    let output = unprivileged_command(curl)
        .args([
            "--silent",
            "--show-error",
            "--location",
            "--connect-timeout",
            "20",
            "--max-time",
            "60",
            "--user-agent",
            "tokmd-xtask-registry-inventory",
            "--dump-header",
        ])
        .arg(&headers)
        .args(["--write-out", "\n%{http_code}", &url])
        .output()
        .map_err(|error| format!("failed to execute {curl}: {error}"))?;

    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }

    let mut fetched = decode_registry_output(&output.stdout)?;
    if is_registry_rate_limited(fetched.status) {
        let bytes = fs::read(&headers)
            .map_err(|error| format!("cannot read registry response headers: {error}"))?;
        fetched.retry_after = header_value(&String::from_utf8_lossy(&bytes), "retry-after");
    }
    Ok(fetched)
}

/// Only curl's final status line is outside the body. Never discard a
/// prefix or repair invalid UTF-8 before deciding whether a version exists.
fn decode_registry_output(response: &[u8]) -> Result<RegistryFetch, String> {
    let mut fields = response.rsplitn(2, |byte| *byte == b'\n');
    let status = fields
        .next()
        .filter(|value| value.len() == 3 && value.iter().all(u8::is_ascii_digit))
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| "invalid crates.io HTTP status".to_string())?;
    let bytes = fields
        .next()
        .ok_or_else(|| "missing crates.io HTTP status separator".to_string())?;
    // Non-success responses may contain a binary error page. Keep their
    // status so the existing rate-limit and missing-crate handling still runs.
    let body = if status == 200 {
        std::str::from_utf8(bytes)
            .map_err(|error| format!("invalid crates.io response encoding: {error}"))?
            .to_owned()
    } else {
        String::new()
    };
    Ok(RegistryFetch {
        status,
        body,
        retry_after: None,
    })
}

/// Only the final response can set the wait for a rate-limited request.
fn header_value(headers: &str, name: &str) -> Option<String> {
    // curl also writes trailers after the empty line. Start at the last HTTP
    // status line, then stop at the end of its headers, before any trailers.
    let last = headers.rsplit_once("\nHTTP/").map_or(headers, |(_, s)| s);
    last.lines()
        .skip(1)
        .take_while(|line| !line.is_empty())
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.trim()
                .eq_ignore_ascii_case(name)
                .then(|| value.trim().to_string())
        })
}

// Deserialize identity fields directly so duplicate keys cannot replace
// earlier evidence. Flattening the unused metadata requires JSON objects at
// all three levels (plain Serde structs also accept positional arrays).
#[derive(Deserialize)]
struct RegistryCatalog {
    #[serde(rename = "crate")]
    package: RegistryPackage,
    versions: Vec<RegistryRelease>,
    #[serde(flatten)]
    _metadata: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
struct RegistryPackage {
    id: String,
    name: String,
    num_versions: Option<usize>,
    versions: Option<Vec<u64>>,
    yanked: Option<bool>,
    default_version: Option<String>,
    #[serde(flatten)]
    _metadata: serde::de::IgnoredAny,
}

#[derive(Deserialize)]
struct RegistryRelease {
    id: Option<u64>,
    #[serde(rename = "crate")]
    package: String,
    num: String,
    yanked: bool,
    created_at: Option<String>,
    #[serde(flatten)]
    _metadata: serde::de::IgnoredAny,
}

fn registry_release(
    body: &str,
    crate_name: &str,
    version: &str,
) -> Result<Option<RegistryRelease>> {
    let RegistryCatalog {
        package, versions, ..
    } = serde_json::from_str(body)?;
    if package.id != crate_name || package.name != crate_name {
        bail!("registry package does not match the requested crate");
    }
    // Absence can authorize a first upload. Validate the full catalog before
    // looking up the requested version, including any advertised totals.
    if versions.is_empty() || package.num_versions.is_some_and(|n| n != versions.len()) {
        bail!("empty or incomplete registry version list");
    }
    let mut numbers = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for row in &versions {
        if row.package != crate_name
            || semver::Version::parse(&row.num).is_err()
            || !numbers.insert(row.num.as_str())
            || row.id.is_some_and(|id| !ids.insert(id))
        {
            bail!("invalid registry version identity");
        }
    }
    if let Some(advertised) = package.versions
        && (advertised.len() != versions.len()
            || ids.len() != versions.len()
            || advertised.into_iter().collect::<BTreeSet<_>>() != ids)
    {
        bail!("registry version IDs disagree with the catalog");
    }
    if package
        .default_version
        .as_deref()
        .is_some_and(|v| !numbers.contains(v))
        || package
            .yanked
            .is_some_and(|all| all != versions.iter().all(|row| row.yanked))
    {
        bail!("registry summary disagrees with the catalog");
    }
    Ok(versions.into_iter().find(|row| row.num == version))
}

fn parse_registry_version_response(
    crate_name: &str,
    version: &str,
    http_status: u16,
    body: &str,
) -> RegistryVersionLookup {
    if http_status == 404 {
        return RegistryVersionLookup {
            state: "missing",
            published_at: None,
            error: None,
        };
    }
    if http_status != 200 {
        return RegistryVersionLookup {
            state: "unavailable",
            published_at: None,
            error: Some(format!("crates.io returned HTTP {http_status}")),
        };
    }

    match registry_release(body, crate_name, version) {
        Ok(Some(row)) => RegistryVersionLookup {
            state: if row.yanked { "yanked" } else { "present" },
            published_at: row.created_at,
            error: None,
        },
        Ok(None) => RegistryVersionLookup {
            state: "missing",
            published_at: None,
            error: None,
        },
        Err(error) => RegistryVersionLookup {
            state: "unavailable",
            published_at: None,
            error: Some(format!(
                "invalid crates.io response for {crate_name}: {error}"
            )),
        },
    }
}

/// Resolve the publish plan from workspace metadata.
///
/// This is the critical safety function that ensures we only consider
/// workspace members, not external dependencies.
fn resolve_publish_plan(metadata: &Metadata, args: &PublishArgs) -> Result<PublishPlan> {
    // Step 1: Get workspace members only (SAFETY: this is the critical filter)
    let workspace_member_ids: HashSet<&PackageId> = metadata.workspace_members.iter().collect();
    let workspace_root = metadata.workspace_root.as_std_path();

    // Step 2: Build the set of publishable workspace packages
    let workspace_packages: Vec<&Package> = metadata
        .packages
        .iter()
        .filter(|pkg| workspace_member_ids.contains(&pkg.id))
        .collect();

    // Step 3: Determine which crates are publishable
    let mut publishable: BTreeSet<String> = BTreeSet::new();
    let mut exclusion_reasons: BTreeMap<String, ExclusionReason> = BTreeMap::new();

    for pkg in &workspace_packages {
        let name = pkg.name.as_str();

        // Check publish = false
        if pkg.publish.as_ref().is_some_and(|p| p.is_empty()) {
            exclusion_reasons.insert(name.to_string(), ExclusionReason::NotPublishable);
            continue;
        }
        if pkg
            .publish
            .as_ref()
            .is_some_and(|registries| !registries.iter().any(|registry| registry == "crates-io"))
        {
            bail!("workspace crate `{name}` does not allow publication to the crates-io registry");
        }

        // Skip xtask and fuzz by convention
        if name == "xtask" {
            exclusion_reasons.insert(name.to_string(), ExclusionReason::IsXtask);
            continue;
        }
        if name == "tokmd-fuzz" || name == "fuzz" {
            exclusion_reasons.insert(name.to_string(), ExclusionReason::IsFuzz);
            continue;
        }

        // Belt-and-suspenders: verify manifest is under workspace root
        let manifest_path = pkg.manifest_path.as_std_path();
        if !manifest_path.starts_with(workspace_root) {
            exclusion_reasons.insert(name.to_string(), ExclusionReason::NotPublishable);
            continue;
        }

        publishable.insert(name.to_string());
    }

    // Step 4: Validate publishable crates don't depend on non-publishable workspace crates
    validate_no_unpublishable_deps(&workspace_packages, &publishable, &exclusion_reasons)?;

    // Step 5: Compute topological order for publishable crates
    let publish_order = compute_publish_order(&workspace_packages, &publishable)?;

    // Step 6: Apply --crates filter (with transitive dependencies)
    let mut inclusion_reasons: BTreeMap<String, InclusionReason> = BTreeMap::new();
    let to_publish: BTreeSet<String> = if let Some(ref crates) = args.crates {
        let requested: HashSet<_> = crates.iter().cloned().collect();

        // Validate requested crates exist and are publishable
        for name in &requested {
            if !publishable.contains(name) {
                if let Some(reason) = exclusion_reasons.get(name) {
                    bail!("Crate '{}' cannot be published: {:?}", name, reason);
                }
                bail!(
                    "Crate '{}' is not a workspace member or does not exist",
                    name
                );
            }
        }

        let mut result = BTreeSet::new();

        // Add requested crates
        for name in &requested {
            result.insert(name.clone());
            inclusion_reasons.insert(name.clone(), InclusionReason::Explicit);
        }

        // Add transitive workspace dependencies
        for name in requested.iter() {
            add_transitive_deps(
                name,
                &workspace_packages,
                &publishable,
                &mut result,
                &mut inclusion_reasons,
            );
        }

        // Mark crates not in result as NotRequested
        for name in &publishable {
            if !result.contains(name) {
                exclusion_reasons.insert(name.clone(), ExclusionReason::NotRequested);
            }
        }

        result
    } else {
        // No filter: publish all publishable crates
        for name in &publishable {
            inclusion_reasons.insert(name.clone(), InclusionReason::Default);
        }
        publishable
    };

    // Step 7: Apply --exclude filter with validation
    let final_set: BTreeSet<String> = if let Some(ref excludes) = args.exclude {
        let exclude_set: HashSet<_> = excludes.iter().collect();

        // Validate exclusions don't break required dependencies
        for name in &to_publish {
            if exclude_set.contains(name) {
                continue;
            }
            let pkg = workspace_packages
                .iter()
                .find(|p| p.name == *name)
                .ok_or_else(|| anyhow!("Package {} not found in workspace", name))?;
            for dep in &pkg.dependencies {
                if !is_publish_dependency(&dep.kind) {
                    continue;
                }
                if exclude_set.contains(&dep.name) && to_publish.contains(&dep.name) {
                    bail!(
                        "Cannot exclude '{}': crate '{}' depends on it",
                        dep.name,
                        name
                    );
                }
            }
        }

        // Apply exclusions
        let mut result = to_publish.clone();
        for name in excludes {
            if result.remove(name) {
                inclusion_reasons.remove(name);
                exclusion_reasons.insert(name.clone(), ExclusionReason::ExplicitExclude);
            }
        }
        result
    } else {
        to_publish
    };

    // Step 8: Filter publish_order to final set
    let filtered_order: Vec<_> = publish_order
        .into_iter()
        .filter(|name| final_set.contains(name))
        .collect();
    let predecessors: BTreeMap<String, BTreeSet<String>> = filtered_order
        .iter()
        .map(|name| {
            let dependencies = workspace_packages
                .iter()
                .find(|package| package.name == *name)
                .map(|package| {
                    package
                        .dependencies
                        .iter()
                        .filter(|dependency| is_publish_dependency(&dependency.kind))
                        .filter(|dependency| final_set.contains(&dependency.name))
                        .map(|dependency| dependency.name.clone())
                        .collect()
                })
                .unwrap_or_default();
            (name.clone(), dependencies)
        })
        .collect();

    // Get workspace version
    let workspace_version = metadata
        .packages
        .iter()
        .find(|p| p.name == "tokmd")
        .map(|p| p.version.to_string())
        .unwrap_or_else(|| "unknown".to_string());

    Ok(PublishPlan {
        publish_order: filtered_order,
        inclusion_reasons,
        exclusion_reasons,
        workspace_version,
        predecessors,
    })
}

/// Print the publish plan (for --plan mode).
fn print_plan(plan: &PublishPlan, args: &PublishArgs) {
    println!("=== Publish Plan ===\n");
    println!("Workspace version: {}\n", plan.workspace_version);

    println!("Publish order ({} crates):", plan.publish_order.len());
    for (i, name) in plan.publish_order.iter().enumerate() {
        let reason = plan
            .inclusion_reasons
            .get(name)
            .map(|r| match r {
                InclusionReason::Explicit => " (explicit)".to_string(),
                InclusionReason::TransitiveDep(parent) => format!(" (dep of {})", parent),
                InclusionReason::Default => String::new(),
            })
            .unwrap_or_default();
        println!("  {:2}. {}{}", i + 1, name, reason);
    }

    if !plan.exclusion_reasons.is_empty() && args.verbose {
        println!("\nExcluded crates:");
        for (name, reason) in &plan.exclusion_reasons {
            println!("  - {}: {:?}", name, reason);
        }
    }

    println!("\nFlags:");
    println!("  --dry-run: {}", args.dry_run);
    println!("  --tag: {}", args.tag);
    if args.tag {
        println!(
            "  --tag-format: {} (would create: {})",
            args.tag_format,
            args.tag_format
                .replace("{version}", &plan.workspace_version)
        );
    }
    if let Some(ref bootstrap) = args.bootstrap {
        println!("  --bootstrap: {}", bootstrap.join(","));
    }
    if let Some(ref from) = args.from {
        println!("  --from: {}", from);
    }

    // Reconstruct the execution command from the current args (minus --plan, plus --yes)
    let exec_cmd = reconstruct_publish_command(args);
    println!("\nTo execute this plan:");
    println!("  {}", exec_cmd);
}

/// Quote a single argument in the shell examples shown to operators.
fn shell_argument(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_-.,/".contains(&byte))
    {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Reconstruct the publish command without --plan, preserving the receipt.
fn reconstruct_publish_command(args: &PublishArgs) -> String {
    let mut parts = vec!["cargo --locked xtask publish".to_string()];
    if let Some(path) = &args.receipt {
        let Some(name) = path.to_str() else {
            return "Use the original --receipt path and options. The native path cannot be shown as a UTF-8 command.".to_owned();
        };
        parts.push(format!("--receipt {}", shell_argument(name)));
    }
    if args.resume {
        parts.push("--resume".to_string());
    }

    // Scope filters (critical for matching the plan)
    if let Some(ref crates) = args.crates {
        parts.push(format!("--crates {}", shell_argument(&crates.join(","))));
    }
    if let Some(ref exclude) = args.exclude {
        parts.push(format!("--exclude {}", shell_argument(&exclude.join(","))));
    }
    if let Some(ref bootstrap) = args.bootstrap {
        parts.push(format!(
            "--bootstrap {}",
            shell_argument(&bootstrap.join(","))
        ));
    }
    if let Some(ref from) = args.from {
        parts.push(format!("--from {}", shell_argument(from)));
    }

    // Mode flags
    if args.dry_run {
        parts.push("--dry-run".to_string());
    }
    if args.tag {
        parts.push("--tag".to_string());
        if args.tag_format != "v{version}" {
            parts.push(format!("--tag-format {}", shell_argument(&args.tag_format)));
        }
    }

    // Skip flags (preserve if user specified them)
    if args.skip_checks {
        parts.push("--skip-checks".to_string());
    }
    if args.skip_tests {
        parts.push("--skip-tests".to_string());
    }
    if args.skip_git_check {
        parts.push("--skip-git-check".to_string());
    }
    if args.skip_changelog_check {
        parts.push("--skip-changelog-check".to_string());
    }
    if args.skip_version_check {
        parts.push("--skip-version-check".to_string());
    }

    append_wait_options(&mut parts, args);

    // Always add --yes for non-dry-run (the whole point of this reconstruction)
    if !args.dry_run {
        parts.push("--yes".to_string());
    }

    if args.verbose {
        parts.push("--verbose".to_string());
    }

    parts.join(" ")
}

fn append_wait_options(parts: &mut Vec<String>, args: &PublishArgs) {
    if args.interval != 10 {
        parts.push(format!("--interval {}", args.interval));
    }
    if args.retry_delay != 30 {
        parts.push(format!("--retry-delay {}", args.retry_delay));
    }
    if args.rate_limit_timeout != 7200 {
        parts.push(format!("--rate-limit-timeout {}", args.rate_limit_timeout));
    }
}

/// Print pre-publish summary before execution.
fn print_pre_publish_summary(plan: &PublishPlan, args: &PublishArgs, start_idx: usize) {
    let crates_to_publish = plan.publish_order.get(start_idx..).unwrap_or_default();
    let action = if args.dry_run {
        "[DRY RUN] Validating"
    } else {
        "Publishing"
    };

    println!("\n{action} {} crate(s):", crates_to_publish.len());
    for name in crates_to_publish {
        println!("  - {}", name);
    }
    println!();
}

/// Ask for confirmation before publishing.
fn confirm_publish() -> Result<bool> {
    print!("Proceed with publishing? [y/N] ");
    io::stdout().flush()?;

    let mut input = String::new();
    io::stdin().read_line(&mut input)?;

    Ok(input.trim().eq_ignore_ascii_case("y") || input.trim().eq_ignore_ascii_case("yes"))
}

fn validate_publish_authorization(args: &PublishArgs, stdin_is_terminal: bool) -> Result<()> {
    if !args.dry_run && !args.yes && !stdin_is_terminal {
        bail!(
            "non-interactive publication requires explicit --yes; CI environment variables do not authorize mutation"
        );
    }
    Ok(())
}

trait PublishBackend {
    fn publish(
        &mut self,
        crate_name: &str,
        args: &PublishArgs,
        bootstrap: bool,
    ) -> Result<PublishResult>;

    fn wait_for_visibility(
        &mut self,
        crate_name: &str,
        version: &str,
        interval: u64,
    ) -> RegistryVersionLookup;
}

struct LivePublishBackend;

impl PublishBackend for LivePublishBackend {
    fn publish(
        &mut self,
        crate_name: &str,
        args: &PublishArgs,
        bootstrap: bool,
    ) -> Result<PublishResult> {
        publish_crate_with_retry(crate_name, args, bootstrap)
    }

    fn wait_for_visibility(
        &mut self,
        crate_name: &str,
        version: &str,
        interval: u64,
    ) -> RegistryVersionLookup {
        wait_for_registry_visibility(crate_name, version, interval)
    }
}

/// Preserve the plan check, package selection and wait limits on a retry.
fn resume_instruction(receipt_path: Option<&Path>, args: &PublishArgs) -> String {
    let Some(path) = receipt_path else {
        return "rerun after inspecting the failure".to_string();
    };
    let Some(name) = path.to_str() else {
        return "resume with the original --receipt path and options, adding --resume. The native path cannot be shown as a UTF-8 command.".to_owned();
    };
    let mut parts = vec![format!(
        "resume with: cargo --locked xtask publish --resume --receipt {}",
        shell_argument(name)
    )];
    if let Some(plan) = &args.expected_plan {
        let Some(name) = plan.to_str() else {
            return "resume with the original --receipt and --expected-plan paths and options, adding --resume. The native path cannot be shown as a UTF-8 command.".to_owned();
        };
        // Keep a leading hyphen in the filename from becoming another option.
        parts.push(format!("--expected-plan={}", shell_argument(name)));
    }
    for (flag, names) in [
        ("--crates", &args.crates),
        ("--exclude", &args.exclude),
        ("--bootstrap", &args.bootstrap),
    ] {
        if let Some(names) = names {
            parts.push(format!("{flag} {}", shell_argument(&names.join(","))));
        }
    }
    append_wait_options(&mut parts, args);
    parts.push("--yes".to_owned());
    parts.join(" ")
}

/// Execute the publish for a list of crates using the live Cargo/registry path.
fn execute_publish(
    crates: &[String],
    args: &PublishArgs,
    version: &str,
    bootstrap: &BTreeSet<String>,
    predecessors: &BTreeMap<String, BTreeSet<String>>,
    receipt_path: Option<&Path>,
    receipt: Option<&mut PublishReceipt>,
) -> Result<(Vec<String>, Vec<String>)> {
    let mut backend = LivePublishBackend;
    execute_publish_with_backend(
        crates,
        args,
        version,
        bootstrap,
        predecessors,
        receipt_path,
        receipt,
        &mut backend,
    )
}

#[allow(clippy::too_many_arguments)] // The test seam mirrors the publish inputs deliberately.
fn execute_publish_with_backend<B: PublishBackend>(
    crates: &[String],
    args: &PublishArgs,
    version: &str,
    bootstrap: &BTreeSet<String>,
    predecessors: &BTreeMap<String, BTreeSet<String>>,
    receipt_path: Option<&Path>,
    mut receipt: Option<&mut PublishReceipt>,
    backend: &mut B,
) -> Result<(Vec<String>, Vec<String>)> {
    let mut succeeded = Vec::new();
    let mut failed = Vec::new();
    let mut unavailable = BTreeSet::new();

    for (idx, crate_name) in crates.iter().enumerate() {
        let position = format!("[{}/{}]", idx + 1, crates.len());
        if args.dry_run {
            println!("{position} [DRY RUN] Validating {crate_name}...");
        } else {
            println!("{position} Publishing {crate_name}...");
        }

        let blocked_by: Vec<_> = predecessors
            .get(crate_name)
            .into_iter()
            .flatten()
            .filter(|name| unavailable.contains(*name))
            .cloned()
            .collect();
        if !blocked_by.is_empty() {
            let reason = format!(
                "blocked by unavailable prerequisite(s): {}",
                blocked_by.join(", ")
            );
            failed.push(crate_name.clone());
            unavailable.insert(crate_name.clone());
            if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
                update_publish_receipt(
                    path,
                    receipt,
                    crate_name,
                    PublishReceiptState::Blocked,
                    Some(reason.clone()),
                    false,
                )?;
            }
            if !args.continue_on_error {
                bail!(
                    "{crate_name} {reason}. {}",
                    resume_instruction(receipt_path, args)
                );
            }
            continue;
        }

        if let Some(previous_state) = pending_visibility_state(receipt.as_deref(), crate_name) {
            println!("  Checking registry visibility for {}...", crate_name);
            let lookup = backend.wait_for_visibility(crate_name, version, args.interval);
            let visible = lookup.state == "present";
            if visible {
                println!("  ✓ Registry visibility confirmed for {}", crate_name);
                succeeded.push(crate_name.clone());
            } else {
                println!(
                    "  ✗ Registry visibility remains unproven for {} ({})",
                    crate_name, lookup.state
                );
                failed.push(crate_name.clone());
                unavailable.insert(crate_name.clone());
            }
            if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
                let state = if lookup.state == "yanked" {
                    PublishReceiptState::Yanked
                } else {
                    previous_state
                };
                let reason = (!visible).then(|| {
                    lookup.error.clone().unwrap_or_else(|| {
                        format!("registry visibility check ended in `{}`", lookup.state)
                    })
                });
                update_publish_receipt_with_visibility(
                    path, receipt, crate_name, state, reason, false, &lookup,
                )?;
            }
            if !visible && !args.continue_on_error {
                bail!(
                    "Registry visibility for {crate_name} remains unproven. {}",
                    resume_instruction(receipt_path, args)
                );
            }
            continue;
        }

        let selected_bootstrap = bootstrap.contains(crate_name);
        let effective_bootstrap = publish_bootstrap_decision(
            receipt.as_deref_mut(),
            crate_name,
            selected_bootstrap,
            args.dry_run,
        )?;
        if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
            update_publish_receipt(
                path,
                receipt,
                crate_name,
                PublishReceiptState::InProgress,
                None,
                true,
            )?;
        }

        let result = backend.publish(crate_name, args, effective_bootstrap)?;

        match result {
            PublishResult::Success => {
                let visibility = (!args.dry_run)
                    .then(|| backend.wait_for_visibility(crate_name, version, args.interval));
                if let Some(lookup) = visibility
                    .as_ref()
                    .filter(|lookup| lookup.state != "present")
                {
                    let reason = lookup.error.clone().unwrap_or_else(|| {
                        format!("registry visibility check ended in `{}`", lookup.state)
                    });
                    println!(
                        "  ✗ Published {} but registry visibility was not proven",
                        crate_name
                    );
                    failed.push(crate_name.clone());
                    unavailable.insert(crate_name.clone());
                    if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
                        let state = if lookup.state == "yanked" {
                            PublishReceiptState::Yanked
                        } else {
                            PublishReceiptState::Published
                        };
                        update_publish_receipt_with_visibility(
                            path,
                            receipt,
                            crate_name,
                            state,
                            Some(reason),
                            false,
                            lookup,
                        )?;
                    }
                    if !args.continue_on_error {
                        bail!(
                            "Published {crate_name} but registry visibility was not proven. {}",
                            resume_instruction(receipt_path, args)
                        );
                    }
                    continue;
                }
                if args.dry_run {
                    println!("  ✓ [DRY RUN] Validated {crate_name}");
                } else {
                    println!("  ✓ Published {crate_name}");
                }
                succeeded.push(crate_name.clone());
                if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
                    if let Some(lookup) = visibility.as_ref() {
                        update_publish_receipt_with_visibility(
                            path,
                            receipt,
                            crate_name,
                            PublishReceiptState::Published,
                            None,
                            false,
                            lookup,
                        )?;
                    } else {
                        update_publish_receipt(
                            path,
                            receipt,
                            crate_name,
                            PublishReceiptState::Published,
                            None,
                            false,
                        )?;
                    }
                }
            }
            PublishResult::AlreadyPublished => {
                let visibility = (!args.dry_run)
                    .then(|| backend.wait_for_visibility(crate_name, version, args.interval));
                if let Some(lookup) = visibility
                    .as_ref()
                    .filter(|lookup| lookup.state != "present")
                {
                    let reason = lookup.error.clone().unwrap_or_else(|| {
                        format!("registry visibility check ended in `{}`", lookup.state)
                    });
                    println!(
                        "  ✗ {} was reported already published but registry visibility was not proven",
                        crate_name
                    );
                    failed.push(crate_name.clone());
                    unavailable.insert(crate_name.clone());
                    if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
                        let state = if lookup.state == "yanked" {
                            PublishReceiptState::Yanked
                        } else {
                            PublishReceiptState::AlreadyPresent
                        };
                        update_publish_receipt_with_visibility(
                            path,
                            receipt,
                            crate_name,
                            state,
                            Some(reason),
                            false,
                            lookup,
                        )?;
                    }
                    if !args.continue_on_error {
                        bail!(
                            "{crate_name} was reported already published but registry visibility was not proven. {}",
                            resume_instruction(receipt_path, args)
                        );
                    }
                    continue;
                }
                println!("  ✓ {} already published", crate_name);
                succeeded.push(crate_name.clone());
                if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
                    if let Some(lookup) = visibility.as_ref() {
                        update_publish_receipt_with_visibility(
                            path,
                            receipt,
                            crate_name,
                            PublishReceiptState::AlreadyPresent,
                            None,
                            false,
                            lookup,
                        )?;
                    } else {
                        update_publish_receipt(
                            path,
                            receipt,
                            crate_name,
                            PublishReceiptState::AlreadyPresent,
                            None,
                            false,
                        )?;
                    }
                }
            }
            PublishResult::Failed(e) => {
                if args.dry_run {
                    println!("  ✗ [DRY RUN] Failed to validate {crate_name}: {e}");
                } else {
                    println!("  ✗ Failed to publish {crate_name}: {e}");
                }
                failed.push(crate_name.clone());
                unavailable.insert(crate_name.clone());
                if let (Some(path), Some(receipt)) = (receipt_path, receipt.as_deref_mut()) {
                    update_publish_receipt(
                        path,
                        receipt,
                        crate_name,
                        PublishReceiptState::Failed,
                        Some(e.to_string()),
                        false,
                    )?;
                }

                if !args.continue_on_error {
                    if args.dry_run {
                        bail!("Dry-run validation of {crate_name} failed");
                    }
                    bail!(
                        "Publishing {crate_name} failed. {}",
                        resume_instruction(receipt_path, args)
                    );
                }
            }
        }
    }

    Ok((succeeded, failed))
}

/// Check if a dependency kind should be considered for publish ordering.
fn is_publish_dependency(kind: &DependencyKind) -> bool {
    matches!(
        kind,
        DependencyKind::Normal | DependencyKind::Build | DependencyKind::Unknown
    )
}

/// Validate the explicitly opted-in development-cycle bootstrap crates.
fn validate_bootstrap_crates(
    crates_to_publish: &[String],
    bootstrap: Option<&[String]>,
) -> Result<BTreeSet<String>> {
    let selected: BTreeSet<String> = bootstrap.unwrap_or_default().iter().cloned().collect();
    if selected
        .iter()
        .any(|name| !matches!(name.as_str(), "tokmd-types" | "tokmd-envelope"))
    {
        bail!("only tokmd-types and tokmd-envelope may use --bootstrap");
    }
    let executable: BTreeSet<&str> = crates_to_publish.iter().map(String::as_str).collect();
    let unknown: Vec<_> = selected
        .iter()
        .filter(|name| !executable.contains(name.as_str()))
        .cloned()
        .collect();
    if !unknown.is_empty() {
        bail!(
            "bootstrap crate(s) are not in the execution set: {}",
            unknown.join(", ")
        );
    }
    Ok(selected)
}
/// Mark every planned crate as having passed the pre-upload dependency check.
fn mark_dependency_closure_verified(receipt: &mut PublishReceipt) {
    for entry in &mut receipt.crates {
        entry.dependency_closure = Some(true);
    }
}

/// Prove that every non-development workspace dependency has a publish target
/// and that its manifest requirement accepts the version in the same plan.
///
/// This is deliberately a metadata check, not a crates.io lookup: registry
/// visibility is recorded separately after each upload and remains a distinct
/// receipt fact.
fn validate_publish_dependency_closure(metadata: &Metadata, plan: &PublishPlan) -> Result<()> {
    let publishable: BTreeSet<&str> = plan.publish_order.iter().map(String::as_str).collect();
    let workspace_member_ids: HashSet<&PackageId> = metadata.workspace_members.iter().collect();
    let packages: BTreeMap<&str, &Package> = metadata
        .packages
        .iter()
        .filter(|package| workspace_member_ids.contains(&package.id))
        .map(|package| (package.name.as_str(), package))
        .collect();
    let mut violations = Vec::new();

    for name in &plan.publish_order {
        let Some(package) = packages.get(name.as_str()) else {
            violations.push(format!(
                "publish-plan package metadata is missing for '{name}'"
            ));
            continue;
        };

        for dependency in &package.dependencies {
            if !is_publish_dependency(&dependency.kind) {
                continue;
            }
            let Some(target) = packages.get(dependency.name.as_str()) else {
                continue;
            };
            if !publishable.contains(dependency.name.as_str()) {
                violations.push(format!(
                    "'{}' depends on workspace crate '{}' outside the publish plan",
                    package.name, dependency.name
                ));
                continue;
            }
            if !dependency.req.matches(&target.version) {
                violations.push(format!(
                    "'{}' requires '{}' as {}, but the publish plan contains {}",
                    package.name, dependency.name, dependency.req, target.version
                ));
            }
        }
    }

    if violations.is_empty() {
        Ok(())
    } else {
        bail!(
            "Cannot publish: dependency closure verification failed:\n  - {}",
            violations.join("\n  - ")
        )
    }
}

/// Validate the package file list for every crate before the first upload.
fn validate_publish_packages(plan: &PublishPlan) -> Result<()> {
    let mut failures = Vec::new();
    for crate_name in &plan.publish_order {
        let output = unprivileged_command("cargo")
            .args(["package", "-p", crate_name, "--list", "--locked"])
            .output()
            .with_context(|| format!("spawn cargo package for {crate_name}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let details = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            let details = if details.is_empty() {
                format!("cargo package exited with status {}", output.status)
            } else {
                details.to_string()
            };
            failures.push(format!("{crate_name}: {details}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        bail!(
            "Cannot publish: package preflight failed:\n  - {}",
            failures.join("\n  - ")
        )
    }
}

/// Validate that publishable crates don't depend on non-publishable workspace crates.
///
/// This catches the "silent broken publish" case where:
/// - Crate A is publishable
/// - Crate A depends on workspace crate B
/// - Crate B has publish = false (or is otherwise excluded)
fn validate_no_unpublishable_deps(
    packages: &[&Package],
    publishable: &BTreeSet<String>,
    exclusion_reasons: &BTreeMap<String, ExclusionReason>,
) -> Result<()> {
    let workspace_names: HashSet<_> = packages.iter().map(|p| p.name.as_str()).collect();
    let mut errors = Vec::new();

    for pkg in packages {
        if !publishable.contains(pkg.name.as_str()) {
            continue;
        }

        for dep in &pkg.dependencies {
            if !is_publish_dependency(&dep.kind) {
                continue;
            }

            // Only check workspace dependencies
            if !workspace_names.contains(dep.name.as_str()) {
                continue;
            }

            // If the dependency is a workspace crate but not publishable, that's an error
            if !publishable.contains(&dep.name) {
                let reason = exclusion_reasons
                    .get(&dep.name)
                    .map(|r| format!("{:?}", r))
                    .unwrap_or_else(|| "unknown".to_string());
                errors.push(format!(
                    "'{}' depends on non-publishable workspace crate '{}' ({})",
                    pkg.name, dep.name, reason
                ));
            }
        }
    }

    if !errors.is_empty() {
        bail!(
            "Cannot publish: workspace dependency violation(s):\n  - {}",
            errors.join("\n  - ")
        );
    }

    Ok(())
}

/// Compute topological publish order from workspace dependencies.
fn compute_publish_order(
    packages: &[&Package],
    publishable: &BTreeSet<String>,
) -> Result<Vec<String>> {
    let mut graph = DiGraph::<&str, ()>::new();
    let mut indices = BTreeMap::new();

    // Add publishable crates as nodes
    for pkg in packages {
        if publishable.contains(pkg.name.as_str()) {
            let idx = graph.add_node(pkg.name.as_str());
            indices.insert(pkg.name.as_str(), idx);
        }
    }

    // Add edges: dependency -> dependent (dependency must be published first)
    for pkg in packages {
        if !publishable.contains(pkg.name.as_str()) {
            continue;
        }
        let &from_idx = indices
            .get(pkg.name.as_str())
            .with_context(|| format!("Missing publish graph node for {}", pkg.name))?;

        for dep in &pkg.dependencies {
            if !is_publish_dependency(&dep.kind) {
                continue;
            }

            // Only add edges for publishable workspace crates
            if let Some(&to_idx) = indices.get(dep.name.as_str()) {
                graph.add_edge(to_idx, from_idx, ());
            }
        }
    }

    // Topological sort
    let sorted =
        toposort(&graph, None).map_err(|cycle| match graph.node_weight(cycle.node_id()) {
            Some(node) => anyhow!("Dependency cycle detected involving: {node}"),
            None => anyhow!("Dependency cycle detected at an unknown publish graph node"),
        })?;

    sorted
        .into_iter()
        .map(|idx| {
            graph
                .node_weight(idx)
                .map(|name| (*name).to_owned())
                .context("Unknown node in publish order")
        })
        .collect()
}

/// Add transitive workspace dependencies to the set.
fn add_transitive_deps(
    crate_name: &str,
    packages: &[&Package],
    publishable: &BTreeSet<String>,
    result: &mut BTreeSet<String>,
    inclusion_reasons: &mut BTreeMap<String, InclusionReason>,
) {
    if let Some(pkg) = packages.iter().find(|p| p.name == crate_name) {
        for dep in &pkg.dependencies {
            if !is_publish_dependency(&dep.kind) {
                continue;
            }

            if publishable.contains(&dep.name) && !result.contains(&dep.name) {
                result.insert(dep.name.clone());
                // Only set reason if not already set (preserve explicit over transitive)
                inclusion_reasons
                    .entry(dep.name.clone())
                    .or_insert_with(|| InclusionReason::TransitiveDep(crate_name.to_string()));
                add_transitive_deps(&dep.name, packages, publishable, result, inclusion_reasons);
            }
        }
    }
}

/// Classify publish errors for retry logic.
#[derive(Debug)]
enum PublishErrorKind {
    /// Dependency not yet visible on crates.io - retryable
    PropagationDelay,
    /// Crate version already exists - treat as success
    AlreadyPublished,
    /// Authentication error - fail fast
    AuthError,
    /// Invalid manifest or missing files - fail fast
    ManifestError,
    /// Network error - potentially retryable
    NetworkError,
    /// Rate limited by crates.io (HTTP 429) - retryable after cooldown
    RateLimited,
    /// Unknown error - fail
    Unknown,
}

/// Classify the stderr output from cargo publish.
fn classify_publish_error(stderr: &str) -> PublishErrorKind {
    // Cargo prints warnings and progress (including sizes) before the
    // diagnostic. Those lines cannot establish whether an upload failed.
    let diagnostic = stderr
        .rsplit_once("\nerror:")
        .map_or(stderr, |(_, last)| last);
    let lower = diagnostic.to_lowercase();

    // Give the uncertain outcome precedence even when a nested cause
    // mentions a dependency, a manifest field or an HTTP status.
    if lower.contains("network")
        || lower.contains("connection")
        || lower.contains("timeout")
        || lower.contains("timed out")
    {
        return PublishErrorKind::NetworkError;
    }

    // Already published - not an error
    if lower.contains("is already uploaded")
        || (lower.contains("crate version") && lower.contains("already exists"))
    {
        return PublishErrorKind::AlreadyPublished;
    }

    // Rate limit (429) - retryable after cooldown
    //
    // Be strict to avoid false positives (e.g. "too many open files").
    let has_status_429 = lower.contains("status 429");
    let has_429_tmr = lower.contains("429 too many requests");
    let has_429 = lower.contains("429");
    let has_rate_limit = lower.contains("rate limit");
    let has_tmr = lower.contains("too many requests");
    let has_crates_io_ctx =
        lower.contains("crates.io") || lower.contains("registry at https://crates.io");
    let has_publish_limit_phrase = lower.contains("you have published too many new crates");
    let has_try_again = lower.contains("try again after");
    let has_help = lower.contains("help@crates.io");

    if has_status_429
        || has_429_tmr
        || (has_429 && has_rate_limit)
        || (has_tmr && has_crates_io_ctx)
        || (has_publish_limit_phrase && (has_try_again || has_help))
    {
        return PublishErrorKind::RateLimited;
    }

    // Auth errors - fail fast, no retry
    if lower.contains("token") && (lower.contains("invalid") || lower.contains("expired"))
        || lower.contains("not logged in")
        || lower.contains("authentication")
        || lower.contains("unauthorized")
        || lower.contains("status 403")
        || lower.contains("got 403")
        || lower.contains("403 forbidden")
    {
        return PublishErrorKind::AuthError;
    }

    // Manifest/packaging errors - fail fast, no retry
    if lower.contains("invalid manifest")
        || lower.contains("missing") && lower.contains("field")
        || lower.contains("could not find")
        || lower.contains("failed to package")
        || lower.contains("invalid license")
        || lower.contains("missing readme")
    {
        return PublishErrorKind::ManifestError;
    }

    // Only a known dependency resolution failure is safe to retry.
    if lower.contains("failed to select a version for the requirement")
        || lower.contains("no matching package named")
        || lower.contains("no matching version")
        || (lower.contains("dependency") && lower.contains("not found"))
    {
        return PublishErrorKind::PropagationDelay;
    }

    PublishErrorKind::Unknown
}

fn publish_failure_kind(
    crate_name: &str,
    args: &PublishArgs,
    stderr: &str,
) -> Result<PublishErrorKind> {
    let kind = classify_publish_error(stderr);
    if args.receipt.is_some()
        && matches!(
            kind,
            PublishErrorKind::NetworkError | PublishErrorKind::Unknown
        )
    {
        // Return an execution error, not a confirmed rejection. Preserve the
        // InProgress checkpoint so only fresh inventory can reconcile it.
        bail!(
            "Uncertain upload outcome for {crate_name}. {}\n{stderr}",
            resume_instruction(args.receipt.as_deref(), args)
        );
    }
    Ok(kind)
}

/// Parse the rate limit retry-after timestamp from crates.io error output.
///
/// Looks for "try again after <RFC2822 timestamp>" in the stderr text.
/// Returns the parsed timestamp, or `None` if not found/parseable.
fn parse_rate_limit_timestamp(stderr: &str) -> Option<OffsetDateTime> {
    // Look for "try again after " (case-insensitive) followed by an RFC2822 timestamp.
    // Example: "Please try again after Tue, 24 Feb 2026 16:57:08 GMT"
    // ASCII case folding preserves byte offsets even when a crate name or
    // another part of the diagnostic contains expanding Unicode lowercase.
    let marker = "try again after ";
    let pos = stderr.to_ascii_lowercase().find(marker)?;
    let after = stderr.get(pos + marker.len()..)?;

    // Stop at the first boundary. Later diagnostic lines may contain " or ".
    let line = after.split(['"', '\n', '\r']).next()?;
    let timestamp_str = line
        .split_once(" or ")
        .map_or(line, |(date, _)| date)
        .trim();

    OffsetDateTime::parse(timestamp_str, &Rfc2822).ok()
}

/// Publish a single crate with retry logic for propagation delays.
fn publish_crate_with_retry(
    crate_name: &str,
    args: &PublishArgs,
    bootstrap: bool,
) -> Result<PublishResult> {
    // Dry-run mode: validate packaging locally.
    //
    // We use `cargo package --list` instead of `cargo publish --dry-run`
    // because lockstep workspace releases reference versions that may not yet
    // exist on crates.io during preparation.
    if args.dry_run {
        let output = unprivileged_command("cargo")
            .args(["package", "-p", crate_name, "--list", "--locked"])
            .output()
            .context("Failed to spawn cargo package")?;

        if output.status.success() {
            return Ok(PublishResult::Success);
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let details = if stderr.trim().is_empty() {
            stdout.to_string()
        } else {
            stderr.to_string()
        };

        return Ok(PublishResult::Failed(anyhow!(
            "Dry-run packaging validation failed:\n{}",
            details
        )));
    }

    retry_upload(
        crate_name,
        args,
        || {
            let output = Command::new("cargo")
                .args(cargo_publish_args(crate_name, bootstrap))
                .output()
                .context("Failed to spawn cargo publish")?;
            Ok((output.status.success(), output.stderr))
        },
        OffsetDateTime::now_utc,
        sleep,
    )
}

// Keep the retry decisions independent of registry access and wall time.
fn retry_upload(
    crate_name: &str,
    args: &PublishArgs,
    mut upload: impl FnMut() -> Result<(bool, Vec<u8>)>,
    now: impl Fn() -> OffsetDateTime,
    mut wait: impl FnMut(Duration),
) -> Result<PublishResult> {
    const MAX_RETRIES: u32 = 5;
    const MAX_RATE_LIMIT_WAITS: u32 = 6;
    const RATE_LIMIT_FALLBACK_SECS: u64 = 300;

    let retry_delay = Duration::from_secs(args.retry_delay);
    let rate_limit_timeout = Duration::from_secs(args.rate_limit_timeout);

    // Actual publish with retries.
    // Rate limit waits are tracked separately and don't count against MAX_RETRIES.
    let mut attempt: u32 = 0;
    let mut rate_limit_waits: u32 = 0;
    let mut total_rate_limit_wait = Duration::ZERO;

    loop {
        attempt += 1;

        let (success, stderr) = upload()?;
        if success {
            return Ok(PublishResult::Success);
        }
        let stderr = String::from_utf8_lossy(&stderr);
        let error_kind = publish_failure_kind(crate_name, args, &stderr)?;

        match error_kind {
            PublishErrorKind::AlreadyPublished => {
                return Ok(PublishResult::AlreadyPublished);
            }
            PublishErrorKind::AuthError => {
                return Ok(PublishResult::Failed(anyhow!(
                    "Authentication error (check `cargo login`):\n{}",
                    stderr
                )));
            }
            PublishErrorKind::ManifestError => {
                return Ok(PublishResult::Failed(anyhow!(
                    "Manifest or packaging error:\n{}",
                    stderr
                )));
            }
            PublishErrorKind::RateLimited => {
                rate_limit_waits += 1;
                if rate_limit_waits > MAX_RATE_LIMIT_WAITS {
                    return Ok(PublishResult::Failed(anyhow!(
                        "Rate limited {} times for {}, giving up:\n{}",
                        rate_limit_waits,
                        crate_name,
                        stderr
                    )));
                }

                // Parse the retry-after timestamp, fall back to default
                let wait_secs = if let Some(retry_after) = parse_rate_limit_timestamp(&stderr) {
                    let seconds = (retry_after - now()).whole_seconds();
                    if seconds > 0 {
                        println!(
                            "  Rate limited by crates.io. Waiting until {} ({}s)...",
                            retry_after, seconds
                        );
                        seconds as u64
                    } else {
                        // Timestamp is in the past, wait a small amount
                        println!(
                            "  Rate limited by crates.io (retry-after already passed). Waiting 10s..."
                        );
                        10
                    }
                } else {
                    println!(
                        "  Rate limited by crates.io (could not parse retry-after). Waiting {}s...",
                        RATE_LIMIT_FALLBACK_SECS
                    );
                    RATE_LIMIT_FALLBACK_SECS
                };

                let wait_duration = Duration::from_secs(wait_secs);

                // Check against total rate limit timeout budget
                if total_rate_limit_wait + wait_duration > rate_limit_timeout {
                    return Ok(PublishResult::Failed(anyhow!(
                        "Rate limit wait would exceed --rate-limit-timeout ({}s) for {}:\n{}",
                        rate_limit_timeout.as_secs(),
                        crate_name,
                        stderr
                    )));
                }

                total_rate_limit_wait += wait_duration;
                wait(wait_duration);
                // Don't increment attempt - rate limit waits are tracked separately
                attempt -= 1;
                continue;
            }
            PublishErrorKind::PropagationDelay | PublishErrorKind::NetworkError => {
                if attempt < MAX_RETRIES {
                    let kind_desc = match error_kind {
                        PublishErrorKind::PropagationDelay => "dependency not yet propagated",
                        PublishErrorKind::NetworkError => "network error",
                        _ => "transient error",
                    };
                    println!(
                        "  Attempt {}/{}: {}, retrying in {}s...",
                        attempt,
                        MAX_RETRIES,
                        kind_desc,
                        retry_delay.as_secs()
                    );
                    if args.verbose {
                        println!("  stderr: {}", stderr.lines().next().unwrap_or(""));
                    }
                    wait(retry_delay);
                    continue;
                }
            }
            PublishErrorKind::Unknown => {
                // Unknown errors don't get retried
            }
        }

        // Max retries exceeded or non-retryable error
        return Ok(PublishResult::Failed(anyhow!(
            "cargo publish failed for {}:\n{}",
            crate_name,
            stderr
        )));
    }
}

fn cargo_publish_args(crate_name: &str, bootstrap: bool) -> Vec<&str> {
    let mut args = vec![
        "publish",
        "-p",
        crate_name,
        "--locked",
        "--registry",
        "crates-io",
    ];
    if bootstrap {
        args.push("--no-verify");
    }
    args
}

/// Run pre-publish checks.
fn run_pre_publish_checks(
    args: &PublishArgs,
    metadata: &Metadata,
    plan: &PublishPlan,
) -> Result<()> {
    println!("Running pre-publish checks...\n");

    // Git status check
    if !args.skip_git_check {
        print!("  Checking git status... ");
        io::stdout().flush()?;

        let status = unprivileged_command("git")
            .args(["status", "--porcelain"])
            .output()
            .context("Failed to run git status")?;

        if !status.status.success() {
            println!("✗");
            bail!(
                "git status failed ({}). Cannot verify the working directory.",
                status.status
            );
        }
        if !status.stdout.is_empty() {
            println!("✗");
            bail!("Working directory is not clean. Commit or stash changes first.");
        }
        println!("✓");
    }

    // Version consistency check
    if !args.skip_version_check {
        print!("  Checking version consistency... ");
        io::stdout().flush()?;

        let workspace_member_ids: HashSet<_> = metadata.workspace_members.iter().collect();

        let mut inconsistent = Vec::new();
        for pkg in &metadata.packages {
            if !workspace_member_ids.contains(&pkg.id) {
                continue;
            }
            // Skip non-publishable crates
            if pkg.publish.as_ref().is_some_and(|p| p.is_empty()) {
                continue;
            }
            if pkg.name == "xtask" || pkg.name == "tokmd-fuzz" || pkg.name == "fuzz" {
                continue;
            }

            let pkg_version = pkg.version.to_string();
            if pkg_version != plan.workspace_version {
                inconsistent.push(format!("{} ({})", pkg.name, pkg_version));
            }
        }

        if !inconsistent.is_empty() {
            println!("✗");
            bail!(
                "Version mismatch! Expected {}, but found:\n  {}",
                plan.workspace_version,
                inconsistent.join("\n  ")
            );
        }
        println!("✓ (all crates at {})", plan.workspace_version);
    }

    // Changelog check
    if !args.skip_changelog_check {
        print!(
            "  Checking CHANGELOG.md contains {}... ",
            plan.workspace_version
        );
        io::stdout().flush()?;

        let changelog_path = Path::new("CHANGELOG.md");
        if !changelog_path.exists() {
            println!("✗");
            bail!("CHANGELOG.md not found");
        }

        let changelog =
            std::fs::read_to_string(changelog_path).context("Failed to read CHANGELOG.md")?;

        // Look for version header like [1.3.0] or ## 1.3.0
        let version_patterns = [
            format!("[{}]", plan.workspace_version),
            format!("## {}", plan.workspace_version),
        ];

        let has_version = version_patterns
            .iter()
            .any(|pattern| changelog.contains(pattern));

        if !has_version {
            println!("✗");
            bail!(
                "CHANGELOG.md does not contain version {}. Add a changelog entry first.",
                plan.workspace_version
            );
        }
        println!("✓");
    }

    print!("  Checking dependency closure... ");
    io::stdout().flush()?;
    validate_publish_dependency_closure(metadata, plan)?;
    println!("✓");

    print!("  Checking package contents... ");
    io::stdout().flush()?;
    validate_publish_packages(plan)?;
    println!("✓ ({} crates)", plan.publish_order.len());

    // Tests
    if !args.skip_tests {
        println!("  Running tests...");
        let mut test_command = unprivileged_command("cargo");
        test_command.args([
            "test",
            "--workspace",
            "--all-features",
            "--exclude",
            "tokmd-fuzz",
            "--locked",
        ]);
        if cfg!(windows) {
            // Windows keeps the running xtask binary locked, so exclude it
            // from the publish preflight workspace test pass and let the
            // dedicated xtask test suite cover the binary crate separately.
            test_command.args(["--exclude", "xtask"]);
        }

        let test_status = test_command.status().context("Failed to run tests")?;

        if !test_status.success() {
            bail!("Tests failed");
        }
        println!("  ✓ Tests passed");
    }

    println!();
    Ok(())
}

/// Create and push a git tag.
fn create_git_tag(args: &PublishArgs, version: &str) -> Result<()> {
    let tag = args.tag_format.replace("{version}", version);

    // Check if tag already exists
    let tag_check = unprivileged_command("git")
        .args(["tag", "-l", &tag])
        .output()
        .context("Failed to check existing tags")?;

    if !tag_check.stdout.is_empty() {
        println!("Tag {} already exists, skipping tag creation.", tag);
        return Ok(());
    }

    println!("Creating git tag: {}", tag);

    let status = unprivileged_command("git")
        .args(["tag", "-a", &tag, "-m", &format!("Release {}", tag)])
        .status()
        .context("Failed to create git tag")?;

    if !status.success() {
        bail!("Failed to create git tag");
    }

    println!("Pushing tag to origin...");
    let push_status = unprivileged_command("git")
        .args(["push", "origin", &tag])
        .status()
        .context("Failed to push git tag")?;

    if !push_status.success() {
        bail!("Failed to push git tag");
    }

    println!("  ✓ Tag {} created and pushed", tag);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Commands, XtaskCli};
    use clap::Parser;
    use serde_json::Value;
    use std::collections::VecDeque;
    use tempfile::tempdir;

    enum FixturePublish {
        Success,
        AlreadyPublished,
        Failed(&'static str),
    }

    struct FixtureAttempt {
        publish: FixturePublish,
        visibility: VecDeque<RegistryVersionLookup>,
    }

    struct FixtureBackend {
        attempts: VecDeque<FixtureAttempt>,
        pending_visibility: VecDeque<RegistryVersionLookup>,
        publish_calls: Vec<(String, bool)>,
        visibility_calls: Vec<String>,
    }

    impl FixtureBackend {
        fn new(attempts: impl IntoIterator<Item = FixtureAttempt>) -> Self {
            Self {
                attempts: attempts.into_iter().collect(),
                pending_visibility: VecDeque::new(),
                publish_calls: Vec::new(),
                visibility_calls: Vec::new(),
            }
        }
    }

    impl PublishBackend for FixtureBackend {
        fn publish(
            &mut self,
            crate_name: &str,
            _args: &PublishArgs,
            bootstrap: bool,
        ) -> Result<PublishResult> {
            let attempt = self
                .attempts
                .pop_front()
                .ok_or_else(|| anyhow!("fixture has no attempt for {crate_name}"))?;
            self.publish_calls.push((crate_name.to_string(), bootstrap));
            self.pending_visibility = attempt.visibility;
            Ok(match attempt.publish {
                FixturePublish::Success => PublishResult::Success,
                FixturePublish::AlreadyPublished => PublishResult::AlreadyPublished,
                FixturePublish::Failed(message) => PublishResult::Failed(anyhow!(message)),
            })
        }

        fn wait_for_visibility(
            &mut self,
            crate_name: &str,
            _version: &str,
            _interval: u64,
        ) -> RegistryVersionLookup {
            self.visibility_calls.push(crate_name.to_string());
            let mut last = RegistryVersionLookup {
                state: "unavailable",
                published_at: None,
                error: Some("fixture omitted a visibility response".to_string()),
            };
            for _ in 0..REGISTRY_VISIBILITY_ATTEMPTS {
                let Some(lookup) = self.pending_visibility.pop_front() else {
                    break;
                };
                last = lookup;
                if matches!(last.state, "present" | "yanked") {
                    break;
                }
            }
            last
        }
    }

    fn fixture_lookup(state: &'static str) -> RegistryVersionLookup {
        RegistryVersionLookup {
            state,
            published_at: None,
            error: (state != "present").then(|| format!("fixture state: {state}")),
        }
    }

    fn fixture_attempt(
        publish: FixturePublish,
        visibility: impl IntoIterator<Item = &'static str>,
    ) -> FixtureAttempt {
        FixtureAttempt {
            publish,
            visibility: visibility.into_iter().map(fixture_lookup).collect(),
        }
    }

    fn fixture_plan() -> PublishPlan {
        PublishPlan {
            publish_order: vec![
                "tokmd-types".to_string(),
                "tokmd-envelope".to_string(),
                "tokmd-core".to_string(),
                "tokmd".to_string(),
            ],
            inclusion_reasons: BTreeMap::new(),
            exclusion_reasons: BTreeMap::new(),
            workspace_version: "1.15.1".to_string(),
            predecessors: BTreeMap::new(),
        }
    }

    #[test]
    fn receipt_uploads_require_inventory_after_uncertain_cargo_outcomes() -> Result<()> {
        let args = PublishArgs {
            receipt: Some(PathBuf::from("target/publish.json")),
            ..Default::default()
        };
        for message in [
            "failed to get a response from crates.io: connection timed out",
            "network failure after sending request",
            "server returned 503",
            "failed to get a response",
            "Packaged 26 files, 403.2KiB\nerror: connection timed out after upload",
            "Packaged 26 files, 403.2KiB\nerror: unknown response",
            "warning: no readme found\nerror: connection timed out after upload",
            "warning: missing field\nerror: unknown response",
            "error: failed to get metadata\nCaused by: network timeout",
            "error: missing field after timeout",
            "error: returned 403.2 KiB of data",
            "",
        ] {
            let error = publish_failure_kind("tokmd", &args, message)
                .err()
                .context("ambiguous result must stop the retry loop")?;
            assert!(
                error
                    .to_string()
                    .contains("--resume --receipt target/publish.json")
            );
        }
        for message in [
            "no matching package named foo",
            "429 Too Many Requests",
            "token is invalid",
        ] {
            publish_failure_kind("tokmd", &args, message)?;
        }
        assert!(matches!(
            publish_failure_kind("tokmd", &PublishArgs::default(), "network error")?,
            PublishErrorKind::NetworkError
        ));
        Ok(())
    }

    #[test]
    fn test_classify_already_published() {
        assert!(matches!(
            classify_publish_error("crate version `1.0.0` is already uploaded"),
            PublishErrorKind::AlreadyPublished
        ));
        assert!(matches!(
            classify_publish_error("the crate version 1.0.0 already exists"),
            PublishErrorKind::AlreadyPublished
        ));
    }

    #[test]
    fn test_classify_auth_error() {
        assert!(matches!(
            classify_publish_error("warning: network retry\nerror: got 403 Forbidden"),
            PublishErrorKind::AuthError
        ));
        assert!(matches!(
            classify_publish_error("token is invalid"),
            PublishErrorKind::AuthError
        ));
        assert!(matches!(
            classify_publish_error("error: not logged in"),
            PublishErrorKind::AuthError
        ));
    }

    #[test]
    fn test_classify_propagation_error() {
        assert!(matches!(
            classify_publish_error("failed to select a version for the requirement `foo`"),
            PublishErrorKind::PropagationDelay
        ));
        assert!(matches!(
            classify_publish_error("no matching package named `bar`"),
            PublishErrorKind::PropagationDelay
        ));
    }

    #[test]
    fn test_classify_manifest_error() {
        assert!(matches!(
            classify_publish_error("invalid manifest: missing field `description`"),
            PublishErrorKind::ManifestError
        ));
    }

    #[test]
    fn test_is_publish_dependency() {
        assert!(is_publish_dependency(&DependencyKind::Normal));
        assert!(is_publish_dependency(&DependencyKind::Build));
        assert!(!is_publish_dependency(&DependencyKind::Development));
    }

    fn retry_script(
        budget: u64,
        diagnostics: &[Option<&str>],
        expected_waits: &[u64],
    ) -> Result<PublishResult> {
        let args = PublishArgs {
            rate_limit_timeout: budget,
            retry_delay: 3,
            ..Default::default()
        };
        let mut responses = diagnostics.iter();
        let mut waits = Vec::new();
        let result = retry_upload(
            "tokmd",
            &args,
            || {
                let error = responses.next().context("unexpected upload attempt")?;
                Ok((
                    error.is_none(),
                    error.unwrap_or_default().as_bytes().to_vec(),
                ))
            },
            || time::macros::datetime!(2026-02-24 16:57:00 UTC),
            |delay| waits.push(delay),
        )?;
        assert_eq!(responses.len(), 0, "stopped before the final response");
        assert_eq!(
            waits,
            expected_waits
                .iter()
                .copied()
                .map(Duration::from_secs)
                .collect::<Vec<_>>()
        );
        Ok(result)
    }

    #[test]
    fn rate_limit_status_needs_no_other_diagnostic() {
        assert!(matches!(
            classify_publish_error("status 429"),
            PublishErrorKind::RateLimited
        ));
    }

    #[test]
    fn too_many_requests_needs_registry_context_without_a_status() {
        assert!(matches!(
            classify_publish_error("crates.io: Too Many Requests"),
            PublishErrorKind::RateLimited
        ));
        assert!(matches!(
            classify_publish_error("Too many requests"),
            PublishErrorKind::Unknown
        ));
    }

    const COOLDOWN: Option<&str> =
        Some("429 Too Many Requests: try again after Tue, 24 Feb 2026 16:57:08 GMT");

    #[test]
    fn rate_limit_delay_handles_future_and_elapsed_timestamps() -> Result<()> {
        let past = Some("429 Too Many Requests: try again after Tue, 24 Feb 2026 16:56:59 GMT");
        let result = retry_script(18, &[COOLDOWN, past, None], &[8, 10])?;
        assert!(matches!(result, PublishResult::Success));
        Ok(())
    }

    #[test]
    fn rate_limit_delay_falls_back_for_missing_or_malformed_timestamps() -> Result<()> {
        let missing = Some("429 Too Many Requests");
        let invalid = Some("429 Too Many Requests: try again after invalid");
        let result = retry_script(600, &[missing, invalid, None], &[300, 300])?;
        assert!(matches!(result, PublishResult::Success));
        Ok(())
    }

    #[test]
    fn rate_limit_timeout_counts_the_entire_wait_before_sleeping() -> Result<()> {
        for (budget, replies, waits) in [
            (0, vec![COOLDOWN], vec![]),
            (15, vec![COOLDOWN, COOLDOWN], vec![8]),
        ] {
            let PublishResult::Failed(err) = retry_script(budget, &replies, &waits)? else {
                bail!("expected the timeout to reject the next wait");
            };
            assert!(
                err.to_string()
                    .contains(&format!("--rate-limit-timeout ({budget}s) for tokmd"))
            );
        }
        Ok(())
    }

    #[test]
    fn rate_limit_waits_preserve_all_propagation_attempts() -> Result<()> {
        let mut replies = vec![COOLDOWN; 6];
        replies.extend([Some("no matching package named abc"); 4]);
        replies.push(None);
        let result = retry_script(48, &replies, &[8, 8, 8, 8, 8, 8, 3, 3, 3, 3])?;
        assert!(matches!(result, PublishResult::Success));
        Ok(())
    }

    #[test]
    fn rate_limit_stops_after_six_waits_with_budget_left() -> Result<()> {
        let PublishResult::Failed(err) = retry_script(7200, &[COOLDOWN; 7], &[8; 6])? else {
            bail!("a seventh rate limit must stop the upload");
        };
        assert!(err.to_string().contains("Rate limited 7 times for tokmd"));
        Ok(())
    }

    #[test]
    fn propagation_stops_after_five_attempts() -> Result<()> {
        let missing = Some("no matching package named abc");
        let result = retry_script(0, &[missing; 5], &[3; 4])?;
        assert!(matches!(result, PublishResult::Failed(_)));
        Ok(())
    }

    #[test]
    fn ambiguous_upload_with_a_receipt_stops_before_waiting_or_retrying() -> Result<()> {
        let args = PublishArgs {
            receipt: Some(PathBuf::from("target/publish.json")),
            ..Default::default()
        };
        let mut attempts = 0;
        let mut waits = Vec::new();
        let error = retry_upload(
            "tokmd",
            &args,
            || {
                attempts += 1;
                Ok((false, b"connection timed out after upload".to_vec()))
            },
            OffsetDateTime::now_utc,
            |delay| waits.push(delay),
        )
        .err()
        .context("receipt must preserve the uncertain outcome")?;
        assert!(
            error
                .to_string()
                .contains("--resume --receipt target/publish.json")
        );
        assert_eq!(attempts, 1);
        assert!(waits.is_empty());
        Ok(())
    }

    #[test]
    fn rate_limit_timeout_survives_command_line_reconstruction() -> Result<()> {
        for (options, seconds, command) in [
            (vec![], 7200, "cargo --locked xtask publish --yes"),
            (
                vec!["--rate-limit-timeout", "0"],
                0,
                "cargo --locked xtask publish --rate-limit-timeout 0 --yes",
            ),
            (
                vec!["--rate-limit-timeout", "37"],
                37,
                "cargo --locked xtask publish --rate-limit-timeout 37 --yes",
            ),
        ] {
            let parsed = XtaskCli::try_parse_from(["xtask", "publish"].into_iter().chain(options))?;
            let Some(Commands::Publish(args)) = parsed.command else {
                bail!("expected publish arguments");
            };
            assert_eq!(args.rate_limit_timeout, seconds);
            assert_eq!(reconstruct_publish_command(&args), command);
        }
        assert!(
            XtaskCli::try_parse_from(["xtask", "publish", "--rate-limit-timeout", "later"])
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn test_classify_rate_limit() {
        // HTTP 429 status code in error message
        assert!(matches!(
            classify_publish_error(
                "the remote server responded with an error (status 429 Too Many Requests): \
                 You have published too many new crates"
            ),
            PublishErrorKind::RateLimited
        ));

        // crates.io publish-limit phrasing (should match only when it looks like the real message)
        assert!(matches!(
            classify_publish_error(
                "You have published too many new crates in a short period of time. \
                 Please try again after Tue, 24 Feb 2026 16:57:08 GMT or email help@crates.io"
            ),
            PublishErrorKind::RateLimited
        ));

        // 429 + Too Many Requests without extra context
        assert!(matches!(
            classify_publish_error("error: 429 Too Many Requests"),
            PublishErrorKind::RateLimited
        ));

        assert!(matches!(
            classify_publish_error("error: 429 rate limit exceeded"),
            PublishErrorKind::RateLimited
        ));

        // unrelated "too many" should not match rate limiting
        assert!(matches!(
            classify_publish_error("open files: too many open files"),
            PublishErrorKind::Unknown
        ));
    }

    #[test]
    fn retry_marker_honors_original_utf8_offsets() {
        let time = "Tue, 24 Feb 2026 16:57:08 GMT";
        let parsed = parse_rate_limit_timestamp(&format!("try again after {time}"));
        assert!(parsed.is_some());
        for tail in ["", " or contact support", "\nhelp: retry or exit", "\""] {
            let msg = format!("429 crate İ 🎁 rate limit. Try AGAIN After {time}{tail}");
            assert_eq!(parse_rate_limit_timestamp(&msg), parsed, "{msg}");
        }
    }

    #[test]
    fn malformed_rate_limit_text_keeps_fallback_available() {
        for suffix in ["é", "", "🕒", "bad date"] {
            let msg = format!("429 rate limit: İ try again after {suffix}");
            assert!(parse_rate_limit_timestamp(&msg).is_none());
        }
    }

    #[test]
    fn test_parse_rate_limit_timestamp() -> Result<()> {
        // Full crates.io error message
        let stderr = "the remote server responded with an error (status 429 Too Many Requests): \
                       You have published too many new crates in a short period of time. \
                       Please try again after Tue, 24 Feb 2026 16:57:08 GMT or email help@crates.io";
        let ts = parse_rate_limit_timestamp(stderr).context("should parse RFC2822 timestamp")?;
        assert_eq!(ts.year(), 2026);
        assert_eq!(ts.month(), time::Month::February);
        assert_eq!(ts.day(), 24);

        // No timestamp present
        assert!(parse_rate_limit_timestamp("some random error").is_none());

        // Marker present but invalid timestamp
        assert!(parse_rate_limit_timestamp("try again after not-a-real-timestamp").is_none());
        Ok(())
    }

    #[test]
    fn registry_response_distinguishes_present_yanked_and_missing() {
        let body = r#"{
            "crate":{"id":"tokmd","name":"tokmd"},
            "versions": [
                {"crate":"tokmd","num":"1.15.0","yanked":false,"created_at":"2026-08-01T00:00:00Z"},
                {"crate":"tokmd","num":"1.14.0","yanked":true,"created_at":"2026-07-01T00:00:00Z"}
            ]
        }"#;

        let present = parse_registry_version_response("tokmd", "1.15.0", 200, body);
        assert_eq!(present.state, "present");
        assert_eq!(
            present.published_at.as_deref(),
            Some("2026-08-01T00:00:00Z")
        );

        let yanked = parse_registry_version_response("tokmd", "1.14.0", 200, body);
        assert_eq!(yanked.state, "yanked");

        let missing = parse_registry_version_response("tokmd", "1.13.0", 200, body);
        assert_eq!(missing.state, "missing");
    }

    #[test]
    fn registry_response_fails_closed_for_transport_and_shape_errors() {
        let not_found = parse_registry_version_response("tokmd", "1.15.0", 404, "");
        assert_eq!(not_found.state, "missing");

        let server_error = parse_registry_version_response("tokmd", "1.15.0", 503, "");
        assert_eq!(server_error.state, "unavailable");

        let malformed = parse_registry_version_response("tokmd", "1.15.0", 200, "{}");
        assert_eq!(malformed.state, "unavailable");

        // An HTML error page served with HTTP 200 must not be read as success.
        let html = parse_registry_version_response(
            "tokmd",
            "1.15.0",
            200,
            "<html><body>502 Bad Gateway</body></html>",
        );
        assert_eq!(html.state, "unavailable");

        // A version entry without a boolean `yanked` field proves nothing.
        let body = r#"{"crate":{"id":"tokmd","name":"tokmd"},
            "versions":[{"crate":"tokmd","num":"1.15.0","created_at":"2026-08-01T00:00:00Z"}]}"#;
        let no_yanked = parse_registry_version_response("tokmd", "1.15.0", 200, body);
        assert_eq!(no_yanked.state, "unavailable");
    }

    #[test]
    fn registry_response_requires_unambiguous_crate_and_version_identity() -> Result<()> {
        let row = r#"{"crate":"tokmd","num":"1.15.0","yanked":false}"#;
        let other = r#"{"crate":"other","num":"1.15.0","yanked":false}"#;
        let yanked = r#"{"crate":"tokmd","num":"1.15.0","yanked":true}"#;
        let package = r#"{"id":"tokmd","name":"tokmd"}"#;
        let response = |identity: &str, versions: &str| {
            format!(r#"{{"crate":{identity},"versions":[{versions}]}}"#)
        };
        for body in [
            format!("[{package},[{row}]]"),
            response(r#"["tokmd","tokmd"]"#, row),
            response(package, r#"["tokmd","1.15.0",false,null]"#),
            response(package, ""),
            response(r#"{"id":"other","name":"other"}"#, other),
            response(r#"{"id":"other","name":"tokmd"}"#, row),
            response(r#"{"id":"tokmd","name":"other"}"#, row),
            response(package, other),
            response(package, r#"{"num":"1.15.0","yanked":false}"#),
            response(package, &format!("{row},{yanked}")),
            response(package, &format!("{yanked},{row}")),
            response(package, &format!("{row},{row}")),
            response(r#"{"id":"other","id":"tokmd","name":"tokmd"}"#, row),
            response(
                package,
                r#"{"crate":"tokmd","num":"1.15.0","yanked":true,"yanked":false}"#,
            ),
            // A malformed or foreign catalog cannot establish absence on resume.
            response(
                package,
                r#"{"crate":"other","num":"1.14.0","yanked":false}"#,
            ),
            response(package, r#"{"crate":"tokmd","num":null,"yanked":false}"#),
            response(
                package,
                r#"{"crate":"tokmd","num":"invalid","yanked":false}"#,
            ),
            response(package, "null"),
        ] {
            let lookup = parse_registry_version_response("tokmd", "1.15.0", 200, &body);
            anyhow::ensure!(
                lookup.state == "unavailable"
                    && lookup.published_at.is_none()
                    && lookup.error.is_some(),
                "unexpected registry decision for {body}: {lookup:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn registry_response_checks_the_full_catalog_before_deciding_absence() -> Result<()> {
        let catalog = serde_json::json!({
            "crate": {"id":"tokmd", "name":"tokmd", "num_versions":2,
                      "versions":[2,1], "yanked":false, "default_version":"1.15.0"},
            "versions":[
                {"id":1, "crate":"tokmd", "num":"1.14.0", "yanked":true},
                {"id":2, "crate":"tokmd", "num":"1.15.0", "yanked":false}
            ],
            "other_metadata": 0.5
        });
        let lookup = |value: &Value, version| {
            parse_registry_version_response("tokmd", version, 200, &value.to_string()).state
        };
        anyhow::ensure!(lookup(&catalog, "1.15.0") == "present");
        anyhow::ensure!(lookup(&catalog, "1.14.0") == "yanked");
        anyhow::ensure!(lookup(&catalog, "1.16.0") == "missing");
        for (path, change) in [
            ("/crate/versions", serde_json::json!([1, 1])),
            ("/crate/num_versions", serde_json::json!(3)),
            ("/crate/default_version", serde_json::json!("1.16.0")),
            ("/crate/yanked", serde_json::json!(true)),
            ("/versions/1/id", serde_json::json!(3)),
            ("/versions/1/id", serde_json::json!(1)),
            ("/versions/1/num", serde_json::json!("1.14.0")),
        ] {
            let mut changed = catalog.clone();
            *changed
                .pointer_mut(path)
                .context("registry fixture field")? = change;
            for version in ["1.15.0", "1.16.0"] {
                anyhow::ensure!(
                    lookup(&changed, version) == "unavailable",
                    "{path}: {version}"
                );
            }
        }
        let mut no_ids = catalog;
        *no_ids
            .pointer_mut("/crate/versions")
            .context("version IDs")? = Value::Null;
        anyhow::ensure!(lookup(&no_ids, "1.15.0") == "present");
        Ok(())
    }

    #[test]
    fn registry_query_rejects_unsafe_crate_names_without_network() {
        for name in ["tokmd/../admin", "tokmd:1", "tokmd?x=1", "tok md"] {
            let lookup = query_registry_version(name, "1.15.0");
            assert_eq!(lookup.state, "unavailable", "name {name} must be rejected");
            assert!(lookup.published_at.is_none());
        }
    }

    fn receipt(
        name: &str,
        state: &'static str,
        dependencies_resolvable: bool,
    ) -> RegistryCrateReceipt {
        RegistryCrateReceipt {
            name: name.to_string(),
            version: "1.15.0".to_string(),
            state,
            dependencies_resolvable,
            published_at: None,
            error: None,
        }
    }

    #[test]
    fn registry_inventory_completeness_is_fail_closed() {
        // An empty plan proves nothing and must not report success.
        assert!(!registry_inventory_is_complete(&[]));

        assert!(registry_inventory_is_complete(&[
            receipt("tokmd-core", "present", true),
            receipt("tokmd", "present", true),
        ]));

        assert!(!registry_inventory_is_complete(&[
            receipt("tokmd-core", "present", true),
            receipt("tokmd", "missing", false),
        ]));

        assert!(!registry_inventory_is_complete(&[receipt(
            "tokmd", "present", false
        )]));

        assert!(!registry_inventory_is_complete(&[receipt(
            "tokmd", "yanked", true
        )]));
    }

    #[test]
    fn retry_after_is_parsed_and_capped() {
        assert_eq!(parse_retry_after("30"), Some(Duration::from_secs(30)));
        assert_eq!(parse_retry_after("  7 "), Some(Duration::from_secs(7)));
        // Hostile or misconfigured values must not stall the inventory.
        assert_eq!(parse_retry_after("100000"), Some(Duration::from_secs(60)));
        // The HTTP-date form falls back to the caller's bounded backoff.
        assert_eq!(parse_retry_after("Wed, 21 Oct 2026 07:28:00 GMT"), None);
        assert_eq!(parse_retry_after(""), None);
    }

    #[test]
    fn registry_retry_after_comes_from_the_final_response() {
        let headers = "HTTP/2 301\r\nretry-after: 51\r\n\r\nHTTP/2 429\r\nretry-after: 12\r\n\r\n";
        assert_eq!(header_value(headers, "Retry-After").as_deref(), Some("12"));
        assert!(header_value(headers, "x-absent").is_none());
        let no_delay = "HTTP/2 301\nRetry-After: 12\n\nHTTP/2 503\n\n";
        assert!(header_value(no_delay, "retry-after").is_none());
        let trailers = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 8\r\n\
            Transfer-Encoding: chunked\r\nTrailer: X-Check\r\n\r\nX-Check: 1\r\n";
        assert_eq!(header_value(trailers, "retry-after").as_deref(), Some("8"));
        assert!(header_value(trailers, "x-check").is_none());
        let trailing_only = "HTTP/2 301\nRetry-After: 12\n\nHTTP/2 503\n\nRetry-After: 6\n";
        assert!(header_value(trailing_only, "retry-after").is_none());
    }

    #[test]
    fn registry_fetch_preserves_body_bytes_and_error_statuses() -> Result<()> {
        let ok = decode_registry_output(b"{\r\n\r\n}\r\n\r\n\n200").map_err(anyhow::Error::msg)?;
        assert_eq!(ok.status, 200);
        assert_eq!(ok.body, "{\r\n\r\n}\r\n\r\n");
        assert!(decode_registry_output(b"{\"note\":\"\xff\"}\n200").is_err());
        for status in [404, 429, 503] {
            let data = [b"\xff\n".as_slice(), status.to_string().as_bytes()].concat();
            let response = decode_registry_output(&data).map_err(anyhow::Error::msg)?;
            assert_eq!(response.status, status);
            assert!(response.body.is_empty());
        }
        for data in ["", "200", "value\n", "{}\n+200", "{}\n0200", "{}\nabc"] {
            assert!(decode_registry_output(data.as_bytes()).is_err());
        }
        Ok(())
    }

    #[test]
    fn rate_limit_statuses_are_retryable() {
        assert!(is_registry_rate_limited(429));
        assert!(is_registry_rate_limited(503));
        assert!(!is_registry_rate_limited(200));
        assert!(!is_registry_rate_limited(404));
    }

    fn receipt_test_plan() -> PublishPlan {
        PublishPlan {
            publish_order: vec!["tokmd-core".to_string(), "tokmd".to_string()],
            inclusion_reasons: BTreeMap::new(),
            exclusion_reasons: BTreeMap::new(),
            workspace_version: "1.15.0".to_string(),
            predecessors: BTreeMap::new(),
        }
    }

    fn write_recovery_candidate(path: &Path, receipt: &PublishReceipt) -> Result<Vec<u8>> {
        let bytes = serde_json::to_vec_pretty(receipt)?;
        fs::write(path, &bytes)?;
        Ok(bytes)
    }

    #[test]
    fn release_verifier_recomputes_identity_and_denies_impossible_terminal_state() -> Result<()> {
        let plan = receipt_test_plan();
        let identity = fixture_publish_identity(&plan);
        let bootstrap = BTreeSet::new();
        let mut receipt = new_publish_receipt(&plan);
        receipt.state = PublishRunState::Complete;
        receipt.generation = 1;
        for entry in &mut receipt.crates {
            entry.state = PublishReceiptState::AlreadyPresent;
            entry.dependency_closure = Some(true);
            entry.registry_visible = Some(true);
        }
        let check = |candidate: &PublishReceipt| {
            verify_release_receipt(candidate, &plan, &identity, &bootstrap)
        };
        check(&receipt)?;
        let mutations: [fn(&mut PublishReceipt); 6] = [
            |r| r.identity.plan_digest.push('x'),
            |r| r.identity.options_digest.push('x'),
            |r| {
                r.identity
                    .manifest_digests
                    .insert("changed".into(), "digest".into());
            },
            |r| r.publish_order.reverse(),
            |r| r.generation = 0,
            |r| r.state = PublishRunState::Incomplete,
        ];
        for change in mutations {
            let mut candidate = receipt.clone();
            change(&mut candidate);
            if check(&candidate).is_ok() {
                bail!("verifier accepted inconsistent release evidence");
            }
        }
        for mutate in 0..4 {
            let mut candidate = receipt.clone();
            let first = candidate.crates.first_mut().context("empty fixture")?;
            match mutate {
                0 => first.bootstrap = true,
                1 => first.state = PublishReceiptState::Published,
                2 => first.reason = Some("stale reason".to_owned()),
                _ => first.dependency_closure = None,
            }
            if check(&candidate).is_ok() {
                bail!("verifier accepted impossible crate state");
            }
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_path_accepts_portable_external_location() -> Result<()> {
        let workspace = tempdir()?;
        let outside = tempdir()?;
        validated_publish_receipt_path(&outside.path().join("publish.json"), workspace.path())?;
        Ok(())
    }

    #[test]
    fn publication_receipt_path_rejects_parent_escape() -> Result<()> {
        let workspace = tempdir()?;
        let escaped = workspace
            .path()
            .join("target")
            .join("..")
            .join("tracked")
            .join("publish.json");
        if validated_publish_receipt_path(&escaped, workspace.path()).is_ok() {
            bail!("target/../tracked must not pass receipt containment");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_path_keeps_lock_and_snapshots_under_target() -> Result<()> {
        let workspace = tempdir()?;
        for path in [PathBuf::from("target"), workspace.path().join("target")] {
            if validated_publish_receipt_path(&path, workspace.path()).is_ok() {
                bail!("a receipt named target would put its siblings in the worktree root");
            }
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_path_requires_a_file_destination() -> Result<()> {
        let workspace = tempdir()?;
        let outside = tempdir()?;
        fs::create_dir_all(workspace.path().join("target/dir"))?;
        for path in [
            Path::new("target/dir"),
            outside.path(),
            Path::new("target/absent/"),
            Path::new("target/absent/."),
        ] {
            if validated_publish_receipt_path(path, workspace.path()).is_ok() {
                bail!("a directory cannot serve as a receipt: {}", path.display());
            }
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    fn create_receipt_directory_alias(destination: &Path, alias: &Path) -> Result<()> {
        #[cfg(unix)]
        std::os::unix::fs::symlink(destination, alias)?;
        #[cfg(windows)]
        {
            // Use a junction so the regression runs without symlink privileges.
            let output = Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "$ErrorActionPreference = 'Stop'; New-Item -ItemType Junction -Path $env:TOKMD_ALIAS -Target $env:TOKMD_DESTINATION | Out-Null",
                ])
                .env("TOKMD_ALIAS", alias)
                .env("TOKMD_DESTINATION", destination)
                .output()
                .context("create publication receipt test junction")?;
            if !output.status.success() {
                bail!(
                    "create test junction failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn publication_receipt_path_rejects_directory_alias_into_tracked_worktree() -> Result<()> {
        let workspace = tempdir()?;
        let tracked = workspace.path().join("tracked");
        fs::create_dir_all(&tracked)?;
        let outside = tempdir()?;
        let alias = outside.path().join("alias");
        create_receipt_directory_alias(&tracked, &alias)?;
        if validated_publish_receipt_path(&alias.join("publish.json"), workspace.path()).is_ok() {
            bail!("a directory alias must not bypass worktree containment");
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn publication_receipt_path_rejects_alias_below_target() -> Result<()> {
        let workspace = tempdir()?;
        let tracked = workspace.path().join("docs");
        let target = workspace.path().join("target");
        fs::create_dir(&tracked)?;
        fs::create_dir(&target)?;
        create_receipt_directory_alias(&tracked, &target.join("alias"))?;
        let relative = Path::new("target/alias/missing/publish.json");
        for path in [relative.to_path_buf(), workspace.path().join(relative)] {
            if validated_publish_receipt_path(&path, workspace.path()).is_ok() {
                bail!("accepted a receipt aliased into docs: {}", path.display());
            }
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn publication_receipt_path_rejects_target_aliased_to_tracked_directory() -> Result<()> {
        let workspace = tempdir()?;
        let tracked = workspace.path().join("docs");
        fs::create_dir(&tracked)?;
        create_receipt_directory_alias(&tracked, &workspace.path().join("target"))?;
        let relative = Path::new("target/missing/publish.json");
        for path in [
            relative.to_path_buf(),
            workspace.path().join(relative),
            tracked.join("missing/publish.json"),
        ] {
            if validated_publish_receipt_path(&path, workspace.path()).is_ok() {
                bail!("aliased target must not authorize docs: {}", path.display());
            }
        }
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[test]
    fn publication_receipt_path_accepts_target_aliased_outside_worktree() -> Result<()> {
        let workspace = tempdir()?;
        let outside = tempdir()?;
        create_receipt_directory_alias(outside.path(), &workspace.path().join("target"))?;
        let path = validated_publish_receipt_path(
            Path::new("target/missing/publish.json"),
            workspace.path(),
        )?;
        if path != outside.path().canonicalize()?.join("missing/publish.json") {
            bail!("receipt must use the resolved external target");
        }
        for path in [PathBuf::from("target"), workspace.path().join("target")] {
            if validated_publish_receipt_path(&path, workspace.path()).is_ok() {
                bail!("the external directory itself must not be a receipt");
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn publication_receipt_path_rejects_dangling_alias() -> Result<()> {
        let workspace = tempdir()?;
        let target = workspace.path().join("target");
        fs::create_dir(&target)?;
        std::os::unix::fs::symlink(workspace.path().join("absent"), target.join("alias"))?;
        for path in [
            "target/alias",
            "target/alias/",
            "target/alias/.",
            "target/alias/missing/publish.json",
        ] {
            if validated_publish_receipt_path(Path::new(path), workspace.path()).is_ok() {
                bail!("a dangling link cannot establish containment: {path}");
            }
        }
        Ok(())
    }

    // Apple filesystems require a UTF-8 name.
    #[cfg(all(unix, not(target_vendor = "apple")))]
    #[test]
    fn publication_receipt_lock_preserves_the_native_parent() -> Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let workspace = tempdir()?;
        let target = workspace.path().join("target");
        let physical = target.join(std::ffi::OsStr::from_bytes(b"run-\xff"));
        let tracked = workspace.path().join("docs");
        fs::create_dir_all(&physical)?;
        fs::create_dir(&tracked)?;
        create_receipt_directory_alias(&physical, &target.join("alias"))?;
        create_receipt_directory_alias(&tracked, &target.join("run-\u{fffd}"))?;
        let path = validated_publish_receipt_path(
            Path::new("target/alias/publish.json"),
            workspace.path(),
        )?;
        let lock = acquire_publish_receipt_lock(&path, None)?;
        let expected = physical.join("publish.json.lock");
        anyhow::ensure!(expected.is_file());
        anyhow::ensure!(fs::read_to_string(&expected)?.contains("receipt_path_native="));
        anyhow::ensure!(!tracked.join("publish.json.lock").try_exists()?);
        let error = acquire_publish_receipt_lock(&path, None)
            .err()
            .context("a second publisher acquired the same native lock")?;
        anyhow::ensure!(
            error
                .to_string()
                .contains(&format!("{:?}", expected.canonicalize()?))
        );
        let args = PublishArgs {
            receipt: Some(path.clone()),
            ..Default::default()
        };
        for message in [
            resume_instruction(Some(&path), &args),
            reconstruct_publish_command(&args),
        ] {
            anyhow::ensure!(message.contains("original --receipt"));
            anyhow::ensure!(!message.contains('\u{fffd}') && !message.contains("--yes"));
        }
        drop(lock);
        anyhow::ensure!(!expected.try_exists()?);
        Ok(())
    }

    // Apple filesystems require a UTF-8 name.
    #[cfg(all(unix, not(target_vendor = "apple")))]
    #[test]
    fn publication_receipt_recovery_distinguishes_native_file_names() -> Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let directory = tempdir()?;
        let path = directory
            .path()
            .join(std::ffi::OsStr::from_bytes(b"run-\xff.json"));
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        receipt.generation = 2;
        let other = directory.path().join(".run-\u{fffd}.json.tmp-other");
        write_recovery_candidate(&other, &receipt)?;
        anyhow::ensure!(!has_publish_recovery_candidates(&path)?);
        anyhow::ensure!(load_publish_receipt(&path, &plan).is_err());
        let own = directory
            .path()
            .join(std::ffi::OsStr::from_bytes(b".run-\xff.json.backup-own"));
        write_recovery_candidate(&own, &receipt)?;
        anyhow::ensure!(has_publish_recovery_candidates(&path)?);
        anyhow::ensure!(load_publish_receipt(&path, &plan)? == receipt);
        anyhow::ensure!(other.is_file());
        Ok(())
    }

    #[test]
    fn relative_receipt_is_normalized_to_workspace_target_from_nested_context() -> Result<()> {
        let workspace = tempdir()?;
        let nested_context = workspace.path().join("docs").join("nested");
        fs::create_dir_all(&nested_context)?;
        let resolved = validated_publish_receipt_path(
            Path::new("target/publishing/publish.json"),
            workspace.path(),
        )?;
        let expected = workspace
            .path()
            .canonicalize()?
            .join("target/publishing/publish.json");
        if resolved != expected || resolved.starts_with(&nested_context) {
            bail!("relative receipt I/O must remain rooted at workspace target/");
        }
        Ok(())
    }

    #[test]
    fn recovery_selects_and_restores_higher_valid_temp() -> Result<()> {
        let plan = receipt_test_plan();
        let identity = fixture_publish_identity(&plan);
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut canonical = new_publish_receipt(&plan);
        canonical.generation = 1;
        write_recovery_candidate(&path, &canonical)?;
        let mut newer = canonical.clone();
        newer.generation = 2;
        let temp = directory.path().join(".publish.json.tmp-fixture");
        let expected = write_recovery_candidate(&temp, &newer)?;

        let recovered = recover_publish_receipt(&path, &plan, &identity)?;
        if recovered.generation != 2 || fs::read(&path)? != expected {
            bail!("the highest valid generation must be restored canonically");
        }
        Ok(())
    }

    #[test]
    fn recovery_restores_backup_when_canonical_is_absent_or_corrupt() -> Result<()> {
        let plan = receipt_test_plan();
        let identity = fixture_publish_identity(&plan);
        for corrupt_canonical in [false, true] {
            let directory = tempdir()?;
            let path = directory.path().join("publish.json");
            if corrupt_canonical {
                fs::write(&path, b"not json")?;
            }
            let mut backup_receipt = new_publish_receipt(&plan);
            backup_receipt.generation = 4;
            let backup = directory.path().join(".publish.json.backup-fixture");
            let expected = write_recovery_candidate(&backup, &backup_receipt)?;
            let recovered = recover_publish_receipt(&path, &plan, &identity)?;
            if recovered.generation != 4 || fs::read(&path)? != expected {
                bail!("a valid backup must replace an absent or corrupt canonical receipt");
            }
        }
        Ok(())
    }

    #[test]
    fn recovery_rejects_equal_generation_divergence() -> Result<()> {
        let plan = receipt_test_plan();
        let identity = fixture_publish_identity(&plan);
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut first = new_publish_receipt(&plan);
        first.generation = 3;
        write_recovery_candidate(&path, &first)?;
        let mut divergent = first.clone();
        divergent.state = PublishRunState::InProgress;
        write_recovery_candidate(
            &directory.path().join(".publish.json.tmp-divergent"),
            &divergent,
        )?;
        if recover_publish_receipt(&path, &plan, &identity).is_ok() {
            bail!("equal-generation divergent candidates must fail closed");
        }
        Ok(())
    }

    #[test]
    fn recovery_ignores_invalid_higher_candidate_and_fails_without_valid_candidate() -> Result<()> {
        let plan = receipt_test_plan();
        let identity = fixture_publish_identity(&plan);
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut valid = new_publish_receipt(&plan);
        valid.generation = 2;
        write_recovery_candidate(&path, &valid)?;
        let mut invalid = valid.clone();
        invalid.generation = 9;
        invalid.identity.source_commit = "different".to_string();
        let temp = directory.path().join(".publish.json.tmp-invalid");
        write_recovery_candidate(&temp, &invalid)?;
        if recover_publish_receipt(&path, &plan, &identity)?.generation != 2 {
            bail!("an invalid higher generation must not supersede valid state");
        }
        fs::remove_file(&path)?;
        if recover_publish_receipt(&path, &plan, &identity).is_ok() {
            bail!("recovery must fail when only invalid candidates remain");
        }
        Ok(())
    }

    #[test]
    fn non_resume_detects_orphaned_recovery_candidate() -> Result<()> {
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        fs::write(directory.path().join(".publish.json.tmp-orphan"), b"orphan")?;
        if !has_publish_recovery_candidates(&path)? {
            bail!("a non-resume run must detect orphaned recovery state");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_replacement_is_atomic_and_parseable() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        write_publish_receipt(&path, &receipt)?;
        receipt.state = PublishRunState::InProgress;
        write_publish_receipt(&path, &receipt)?;
        let restored: PublishReceipt = serde_json::from_slice(&fs::read(&path)?)?;
        if restored.generation != 2 || restored.state != PublishRunState::InProgress {
            bail!("atomic replacement must install the complete newer snapshot");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_transition_guard_rejects_terminal_regression() -> Result<()> {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        let entry = receipt
            .crates
            .first_mut()
            .ok_or_else(|| anyhow!("receipt test plan should contain a crate"))?;
        entry.state = PublishReceiptState::Published;
        entry.attempts = 1;
        entry.registry_visible = Some(true);
        let name = entry.name.clone();
        if update_publish_receipt_entry(
            &mut receipt,
            &name,
            PublishReceiptState::Planned,
            None,
            false,
        )
        .is_ok()
        {
            bail!("terminal publication evidence must not regress to planned");
        }
        Ok(())
    }

    #[test]
    fn current_inventory_can_complete_an_already_present_entry() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        let inventory = plan
            .publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup("present")))
            .collect();
        reconcile_inventory(&path, &mut receipt, &inventory)?;
        if receipt.state != PublishRunState::Complete
            || receipt.crates.iter().any(|entry| {
                entry.state != PublishReceiptState::AlreadyPresent
                    || entry.registry_visible != Some(true)
            })
        {
            bail!("live current-run inventory is valid completion evidence");
        }
        Ok(())
    }

    fn uniform_inventory(
        plan: &PublishPlan,
        state: &'static str,
    ) -> BTreeMap<String, RegistryVersionLookup> {
        plan.publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup(state)))
            .collect()
    }

    #[test]
    fn foreign_catalog_blocks_resume_until_the_exact_crate_is_seen() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        mark_dependency_closure_verified(&mut receipt);
        let mut inventory = uniform_inventory(&plan, "present");
        let body = r#"{"crate":{"id":"tokmd-core","name":"tokmd-core"},
            "versions":[{"crate":"tokmd-core","num":"1.15.0","yanked":false}]}"#;
        inventory.insert(
            "tokmd".into(),
            parse_registry_version_response("tokmd", &plan.workspace_version, 200, body),
        );
        anyhow::ensure!(reconcile_inventory(&path, &mut receipt, &inventory).is_err());
        let mut resumed = load_publish_receipt(&path, &plan)?;
        anyhow::ensure!(resumed.state == PublishRunState::Incomplete);
        anyhow::ensure!(resumed.crates.iter().any(|entry| {
            entry.name == "tokmd"
                && entry.state == PublishReceiptState::Blocked
                && entry.registry_visible.is_none()
        }));
        reconcile_inventory(&path, &mut resumed, &uniform_inventory(&plan, "present"))?;
        anyhow::ensure!(resumed.state == PublishRunState::Complete);
        anyhow::ensure!(crates_to_publish(&plan, 0, Some(&resumed)).is_empty());
        anyhow::ensure!(resumed.crates.iter().all(|entry| entry.attempts == 0));
        Ok(())
    }

    #[test]
    fn delayed_visibility_remains_reloadable_and_never_reoffers_upload() -> Result<()> {
        for outcome in [FixturePublish::Success, FixturePublish::AlreadyPublished] {
            let plan = fixture_plan();
            let directory = tempdir()?;
            let path = directory.path().join("publish.json");
            let mut receipt = new_publish_receipt(&plan);
            let mut backend = FixtureBackend::new([fixture_attempt(outcome, ["missing"; 3])]);
            let result = execute_publish_with_backend(
                &plan.publish_order,
                &PublishArgs::default(),
                &plan.workspace_version,
                &BTreeSet::new(),
                &plan.predecessors,
                Some(&path),
                Some(&mut receipt),
                &mut backend,
            );
            assert!(result.is_err());
            assert_eq!(backend.publish_calls.len(), 1);
            let mut loaded = load_publish_receipt(&path, &plan)?;
            assert_eq!(
                loaded.crates.first().and_then(|c| c.registry_visible),
                Some(false)
            );
            for state in ["missing", "missing", "unavailable", "missing"] {
                let inventory = uniform_inventory(&plan, state);
                assert!(reconcile_inventory(&path, &mut loaded, &inventory).is_err());
                loaded = load_publish_receipt(&path, &plan)?;
                assert_eq!(loaded.state, PublishRunState::Incomplete);
                let first = loaded
                    .crates
                    .first()
                    .context("expected an uploaded crate")?;
                assert_eq!(first.attempts, 1);
                assert!(matches!(
                    first.blocked_from,
                    Some(PublishReceiptState::Published | PublishReceiptState::AlreadyPresent)
                ));
            }
            reconcile_inventory(&path, &mut loaded, &uniform_inventory(&plan, "present"))?;
            assert_eq!(
                load_publish_receipt(&path, &plan)?.state,
                PublishRunState::Complete
            );
            assert!(crates_to_publish(&plan, 0, Some(&loaded)).is_empty());
        }
        Ok(())
    }

    #[test]
    fn missing_never_retries_previous_presence_or_an_ambiguous_attempt() -> Result<()> {
        for state in [
            PublishReceiptState::InProgress,
            PublishReceiptState::AlreadyPresent,
            PublishReceiptState::Blocked,
        ] {
            let plan = fixture_plan();
            let directory = tempdir()?;
            let path = directory.path().join("receipt.json");
            let mut receipt = new_publish_receipt(&plan);
            let entry = receipt.crates.first_mut().context("planned first crate")?;
            entry.attempts = u32::from(state == PublishReceiptState::InProgress);
            if state == PublishReceiptState::Blocked {
                entry.reason = Some("legacy receipt without blocker provenance".to_string());
            }
            entry.state = state;
            for observed in [
                "unavailable",
                "missing",
                "unavailable",
                "missing",
                "missing",
            ] {
                assert!(
                    reconcile_inventory(&path, &mut receipt, &uniform_inventory(&plan, observed))
                        .is_err()
                );
                receipt = load_publish_receipt(&path, &plan)?;
                assert_eq!(receipt.state, PublishRunState::Incomplete);
            }
            reconcile_inventory(&path, &mut receipt, &uniform_inventory(&plan, "present"))?;
            assert!(receipt.crates.iter().all(|c| c.blocked_from.is_none()));
            assert_eq!(receipt.state, PublishRunState::Complete);
        }
        Ok(())
    }

    #[test]
    fn recovery_from_inventory_outage_preserves_first_bootstrap_choice() -> Result<()> {
        let plan = fixture_plan();
        let directory = tempdir()?;
        let path = directory.path().join("receipt.json");
        let mut receipt = new_publish_receipt(&plan);
        assert!(
            reconcile_inventory(
                &path,
                &mut receipt,
                &uniform_inventory(&plan, "unavailable")
            )
            .is_err()
        );
        receipt = load_publish_receipt(&path, &plan)?;
        reconcile_inventory(&path, &mut receipt, &uniform_inventory(&plan, "missing"))?;
        assert!(
            receipt
                .crates
                .iter()
                .all(|c| c.state == PublishReceiptState::Planned && c.attempts == 0)
        );
        assert!(publish_bootstrap_decision(
            Some(&mut receipt),
            "tokmd-types",
            true,
            false
        )?);
        Ok(())
    }

    #[test]
    fn inconsistent_blocker_history_never_authorizes_retry() -> Result<()> {
        let mut receipt = new_publish_receipt(&fixture_plan());
        let entry = receipt.crates.first_mut().context("planned crate")?;
        entry.blocked_from = Some(PublishReceiptState::Planned);
        assert!(validate_publish_receipt_entry(entry).is_err());
        entry.state = PublishReceiptState::Blocked;
        entry.attempts = 1;
        entry.reason = Some("blocked".to_owned());
        assert!(validate_publish_receipt_entry(entry).is_err());
        entry.blocked_from = Some(PublishReceiptState::Published);
        assert!(transition_publish_receipt_entry(entry, PublishReceiptState::InProgress).is_err());
        assert!(transition_publish_receipt_entry(entry, PublishReceiptState::Planned).is_err());
        Ok(())
    }

    #[test]
    fn recovery_hint_preserves_publication_identity_and_quotes_paths() {
        let args = PublishArgs {
            receipt: Some(PathBuf::from("target/operator's run.json")),
            expected_plan: Some(PathBuf::from("target/operator's plan.json")),
            resume: true,
            exclude: Some(vec!["operator's choice".to_string()]),
            bootstrap: Some(vec![
                "tokmd-types".to_string(),
                "tokmd-envelope".to_string(),
            ]),
            crates: Some(vec!["tokmd".to_string()]),
            ..Default::default()
        };
        let message = resume_instruction(Some(Path::new("target/operator's run.json")), &args);
        assert!(message.contains("--bootstrap tokmd-types,tokmd-envelope"));
        assert!(message.contains("--crates tokmd"));
        assert!(message.contains(r"--exclude 'operator'\''s choice'"));
        assert!(message.contains(r"--receipt 'target/operator'\''s run.json'"));
        assert!(message.contains(r"--expected-plan='target/operator'\''s plan.json'"));
        assert!(message.contains("--resume"));
        let plan = reconstruct_publish_command(&args);
        assert!(plan.contains(r"--receipt 'target/operator'\''s run.json' --resume"));
        assert!(plan.contains(r"--exclude 'operator'\''s choice'"));
    }

    #[test]
    fn recovery_hint_round_trips_the_expected_plan_and_wait_limits() -> Result<()> {
        for options in [
            vec![],
            vec!["--expected-plan", "target/publishing/expected-plan.json"],
            vec![
                "--expected-plan=-plan.json",
                "--interval",
                "4",
                "--retry-delay",
                "17",
                "--rate-limit-timeout",
                "0",
            ],
        ] {
            let first = XtaskCli::try_parse_from(
                [
                    "xtask",
                    "publish",
                    "--receipt",
                    "target/publishing/receipt.json",
                    "--bootstrap",
                    "tokmd-types,tokmd-envelope",
                    "--yes",
                ]
                .into_iter()
                .chain(options),
            )?;
            let Some(Commands::Publish(original)) = first.command else {
                bail!("expected a publish command");
            };
            let error = publish_failure_kind("tokmd", &original, "connection timed out")
                .err()
                .context("uncertain upload must stop")?
                .to_string();
            let (_, rest) = error
                .split_once("resume with: cargo --locked ")
                .context("missing resume instruction")?;
            // All values in these examples are single words. Parse, never execute.
            let hint = rest.lines().next().context("missing command")?;
            let retry = XtaskCli::try_parse_from(hint.split_ascii_whitespace())?;
            let Some(Commands::Publish(resumed)) = retry.command else {
                bail!("expected a retry command");
            };
            assert!(resumed.resume && resumed.yes);
            assert_eq!(resumed.receipt, original.receipt);
            assert_eq!(resumed.bootstrap, original.bootstrap);
            assert_eq!(resumed.expected_plan, original.expected_plan);
            assert_eq!(resumed.interval, original.interval);
            assert_eq!(resumed.retry_delay, original.retry_delay);
            assert_eq!(resumed.rate_limit_timeout, original.rate_limit_timeout);
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn recovery_hint_never_substitutes_an_unprintable_plan_path() {
        use std::os::unix::ffi::OsStrExt;
        let args = PublishArgs {
            receipt: Some(PathBuf::from("target/receipt.json")),
            expected_plan: Some(PathBuf::from(std::ffi::OsStr::from_bytes(b"plan-\xff"))),
            ..Default::default()
        };
        let hint = resume_instruction(args.receipt.as_deref(), &args);
        assert!(hint.contains("--expected-plan"));
        assert!(!hint.contains('\u{fffd}') && !hint.contains("--yes") && !hint.contains("cargo "));
    }

    #[test]
    fn registry_credentials_are_removed_from_non_publishing_children() {
        for tool in ["cargo", "git", "curl"] {
            let command = unprivileged_command(tool);
            for name in ["CARGO_REGISTRY_TOKEN", "CARGO_REGISTRIES_CRATES_IO_TOKEN"] {
                assert!(
                    command
                        .get_envs()
                        .any(|(key, value)| key == name && value.is_none())
                );
            }
        }
    }

    #[test]
    fn missing_inventory_blocks_zero_attempt_already_present_receipt() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        let present_inventory = plan
            .publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup("present")))
            .collect();
        reconcile_inventory(&path, &mut receipt, &present_inventory)?;
        let published = receipt
            .crates
            .first_mut()
            .ok_or_else(|| anyhow!("fixture receipt has no crates"))?;
        published.state = PublishReceiptState::Published;
        published.attempts = 1;
        let missing_inventory = plan
            .publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup("missing")))
            .collect();
        if reconcile_inventory(&path, &mut receipt, &missing_inventory).is_ok() {
            bail!("a previously present version that disappears must block publication");
        }
        let loaded = load_publish_receipt(&path, &plan)?;
        if loaded.crates.iter().any(|entry| {
            entry.state != PublishReceiptState::Blocked
                || entry.registry_visible != Some(false)
                || entry
                    .reason
                    .as_deref()
                    .is_none_or(|reason| !reason.contains("missing although the receipt records"))
        }) {
            bail!(
                "published and already-present visibility loss must persist as reloadable blockers"
            );
        }
        Ok(())
    }

    #[test]
    fn expected_plan_rejects_changes_in_order_members_version_and_format() -> Result<()> {
        let target = Path::new("target");
        fs::create_dir_all(target)?;
        let dir = tempfile::tempdir_in(target)?;
        let name = dir
            .path()
            .file_name()
            .context("missing test directory name")?;
        let path = target.join(name).join("expected-plan.json");
        assert!(path.is_relative());
        let plan = receipt_test_plan();
        assert!(plan.require_expected_plan(&path).is_err());
        let selected = plan.summary();
        fs::write(&path, serde_json::to_vec(&selected)?)?;
        assert_eq!(
            plan.require_expected_plan(&path)?,
            std::path::absolute(&path)?
        );
        // The original path must name a readable file before normalizing it
        // for a retry. A trailing "/." requires a directory on Unix.
        #[cfg(unix)]
        assert!(plan.require_expected_plan(&path.join(".")).is_err());

        for (field, value) in [
            ("schema", serde_json::json!("unknown")),
            ("workspace_version", serde_json::json!("1.15.1")),
            ("publish_order", serde_json::json!(["tokmd", "tokmd-core"])),
            ("publish_order", serde_json::json!(["tokmd-core"])),
            (
                "publish_order",
                serde_json::json!(["tokmd-core", "tokmd", "extra"]),
            ),
            ("publish_order", serde_json::json!(["tokmd", "tokmd"])),
            ("publish_order", serde_json::json!(null)),
            ("unrecognized", serde_json::json!(true)),
        ] {
            let mut altered = serde_json::to_value(&selected)?;
            altered
                .as_object_mut()
                .context("publish plan summary should be an object")?
                .insert(field.to_owned(), value);
            fs::write(&path, serde_json::to_vec(&altered)?)?;
            assert!(plan.require_expected_plan(&path).is_err(), "{field}");
        }
        fs::write(&path, b"{")?;
        assert!(plan.require_expected_plan(&path).is_err());
        Ok(())
    }

    #[test]
    fn workflow_plan_options_require_the_corresponding_publish_mode() -> Result<()> {
        for invalid in [
            vec!["--json"],
            vec!["--expected-plan", "plan.json"],
            vec!["--expected-plan", "plan.json", "--plan"],
            vec!["--plan", "--json", "--from", "tokmd"],
            vec!["--json", "--receipt", "checkpoint.json"],
            vec!["--json", "--registry-inventory", "observed.json"],
            vec!["--expected-plan", "plan.json", "--dry-run"],
            vec![
                "--expected-plan",
                "plan.json",
                "--registry-inventory",
                "observed.json",
            ],
        ] {
            assert!(
                XtaskCli::try_parse_from(
                    ["xtask", "publish"]
                        .into_iter()
                        .chain(invalid.iter().copied())
                )
                .is_err(),
                "accepted {invalid:?}"
            );
        }
        for resume in [false, true] {
            let mut args = vec![
                "xtask",
                "publish",
                "--expected-plan",
                "plan.json",
                "--receipt",
                "receipt.json",
            ];
            if resume {
                args.push("--resume");
            }
            XtaskCli::try_parse_from(args)?;
        }
        Ok(())
    }

    #[test]
    fn registry_inventory_rejects_publish_mutation_options() -> Result<()> {
        for extra in [["--from", "tokmd-core"].as_slice(), ["--tag"].as_slice()] {
            let mut argv = vec!["xtask", "publish", "--registry-inventory", "inventory.json"];
            argv.extend_from_slice(extra);
            if XtaskCli::try_parse_from(argv).is_ok() {
                bail!("registry inventory must reject mutation option {extra:?}");
            }
        }
        let parsed = XtaskCli::try_parse_from([
            "xtask",
            "publish",
            "--registry-inventory",
            "inventory.json",
        ])?;
        if !matches!(parsed.command, Some(Commands::Publish(_))) {
            bail!("registry inventory should remain a valid publish submode");
        }
        Ok(())
    }

    #[test]
    fn inventory_reconciliation_uses_explicit_authoritative_transitions() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        let first = receipt
            .crates
            .first_mut()
            .ok_or_else(|| anyhow!("receipt test plan should contain a crate"))?;
        first.state = PublishReceiptState::Failed;
        first.attempts = 1;
        first.reason = Some("upload result was uncertain".to_string());
        let inventory = plan
            .publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup("present")))
            .collect();
        reconcile_inventory(&path, &mut receipt, &inventory)?;
        if receipt.crates.first().is_none_or(|entry| {
            entry.state != PublishReceiptState::AlreadyPresent
                || entry.registry_visible != Some(true)
        }) {
            bail!("authoritative live inventory must reconcile an uncertain upload");
        }
        Ok(())
    }

    #[test]
    fn resume_rejects_bootstrap_decision_drift() -> Result<()> {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        let entry = receipt
            .crates
            .first_mut()
            .ok_or_else(|| anyhow!("receipt test plan should contain a crate"))?;
        entry.state = PublishReceiptState::Failed;
        entry.attempts = 1;
        entry.bootstrap = true;
        entry.reason = Some("retryable".to_string());
        let name = entry.name.clone();
        if publish_bootstrap_decision(Some(&mut receipt), &name, false, false).is_ok() {
            bail!("resume must not overwrite a persisted bootstrap decision");
        }
        if !publish_bootstrap_decision(Some(&mut receipt), &name, true, false)? {
            bail!("resume must preserve the matching persisted bootstrap decision");
        }
        Ok(())
    }

    #[test]
    fn cargo_publish_is_bound_to_crates_io_registry() -> Result<()> {
        let args = cargo_publish_args("tokmd", true);
        if !args
            .windows(2)
            .any(|pair| pair == ["--registry", "crates-io"])
            || !args.contains(&"--no-verify")
        {
            bail!("cargo publish must bind mutation to crates-io and preserve bootstrap");
        }
        Ok(())
    }

    #[test]
    fn publisher_fixture_covers_resume_propagation_existing_and_yanked() -> Result<()> {
        let plan = fixture_plan();
        let directory = tempdir().context("create publisher fixture directory")?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        write_publish_receipt(&path, &receipt)?;

        let mut args = PublishArgs {
            continue_on_error: true,
            interval: 0,
            ..PublishArgs::default()
        };
        let bootstrap = BTreeSet::from(["tokmd-types".to_string(), "tokmd-envelope".to_string()]);
        let crates = crates_to_publish(&plan, 0, Some(&receipt));
        let mut first = FixtureBackend::new([
            fixture_attempt(FixturePublish::Success, ["missing", "present"]),
            fixture_attempt(FixturePublish::AlreadyPublished, ["present"]),
            fixture_attempt(FixturePublish::Success, ["yanked"]),
            fixture_attempt(FixturePublish::Failed("simulated partial failure"), []),
        ]);
        let (succeeded, failed) = execute_publish_with_backend(
            &crates,
            &args,
            &plan.workspace_version,
            &bootstrap,
            &plan.predecessors,
            Some(&path),
            Some(&mut receipt),
            &mut first,
        )?;
        if succeeded != ["tokmd-types", "tokmd-envelope"] || failed != ["tokmd-core", "tokmd"] {
            bail!("fixture should record clean, existing, yanked, and failed outcomes");
        }
        if first.publish_calls
            != [
                ("tokmd-types".to_string(), true),
                ("tokmd-envelope".to_string(), true),
                ("tokmd-core".to_string(), false),
                ("tokmd".to_string(), false),
            ]
        {
            bail!("fixture should record the per-crate bootstrap invocation decision");
        }
        if first.visibility_calls
            != [
                "tokmd-types".to_string(),
                "tokmd-envelope".to_string(),
                "tokmd-core".to_string(),
            ]
        {
            bail!("fixture should observe visibility after each non-failed publish");
        }

        receipt = load_publish_receipt(&path, &plan)?;
        let persisted_bootstrap: BTreeMap<_, _> = receipt
            .crates
            .iter()
            .map(|entry| (entry.name.as_str(), entry.bootstrap))
            .collect();
        if persisted_bootstrap
            != BTreeMap::from([
                ("tokmd-types", true),
                ("tokmd-envelope", true),
                ("tokmd-core", false),
                ("tokmd", false),
            ])
        {
            bail!("on-disk receipt must preserve each bootstrap invocation decision");
        }

        let resume = crates_to_publish(&plan, 0, Some(&receipt));
        if resume != ["tokmd"].map(str::to_string) {
            bail!("resume should skip visible published and yanked entries");
        }

        args.continue_on_error = false;
        let mut second = FixtureBackend::new([fixture_attempt(
            FixturePublish::AlreadyPublished,
            ["present"],
        )]);
        let (succeeded, failed) = execute_publish_with_backend(
            &resume,
            &args,
            &plan.workspace_version,
            &BTreeSet::new(),
            &plan.predecessors,
            Some(&path),
            Some(&mut receipt),
            &mut second,
        )?;
        if succeeded != ["tokmd"] || !failed.is_empty() {
            bail!("resume fixture should complete the previously failed suffix");
        }
        if second.publish_calls != [("tokmd".to_string(), false)] {
            bail!("resume must not republish terminal entries or retain bootstrap intent");
        }

        receipt.state = PublishRunState::Complete;
        write_publish_receipt(&path, &receipt)?;
        if load_publish_receipt(&path, &plan).is_ok() {
            bail!("a yanked crate must prevent a complete publication receipt");
        }
        Ok(())
    }

    #[test]
    fn resume_rechecks_visibility_without_republishing_uploaded_crate() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir().context("create visibility resume fixture directory")?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.state = PublishReceiptState::Published;
        entry.attempts = 1;
        write_publish_receipt(&path, &receipt)?;

        let crates = crates_to_publish(&plan, 0, Some(&receipt));
        let mut backend =
            FixtureBackend::new([fixture_attempt(FixturePublish::Success, ["present"])]);
        backend
            .pending_visibility
            .push_back(fixture_lookup("present"));
        let args = PublishArgs {
            interval: 0,
            ..PublishArgs::default()
        };
        let (succeeded, failed) = execute_publish_with_backend(
            &crates,
            &args,
            &plan.workspace_version,
            &BTreeSet::new(),
            &plan.predecessors,
            Some(&path),
            Some(&mut receipt),
            &mut backend,
        )?;

        if succeeded != ["tokmd-core", "tokmd"] || !failed.is_empty() {
            bail!("resume should verify the uploaded crate and publish only the pending crate");
        }
        if backend.publish_calls != [("tokmd".to_string(), false)] {
            bail!("resume must not republish a crate whose upload already succeeded");
        }
        let loaded = load_publish_receipt(&path, &plan)?;
        if loaded
            .crates
            .first()
            .and_then(|entry| entry.registry_visible)
            != Some(true)
        {
            bail!("visibility-only resume should persist the successful observation");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_round_trips_terminal_state_and_attempt_count() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir().context("create receipt test directory")?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        write_publish_receipt(&path, &receipt)?;
        update_publish_receipt(
            &path,
            &mut receipt,
            "tokmd-core",
            PublishReceiptState::InProgress,
            None,
            true,
        )?;
        update_publish_receipt(
            &path,
            &mut receipt,
            "tokmd-core",
            PublishReceiptState::Published,
            None,
            false,
        )?;

        let loaded = load_publish_receipt(&path, &plan)?;
        let Some(entry) = loaded.crates.first() else {
            bail!("receipt should contain the first planned crate");
        };
        if entry.state != PublishReceiptState::Published || entry.attempts != 1 {
            bail!("terminal receipt state and attempt count were not persisted");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_rejects_unbound_legacy_schema() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir().context("create legacy receipt test directory")?;
        let path = directory.path().join("publish.json");
        let mut legacy = serde_json::to_value(new_publish_receipt(&plan))?;
        let object = legacy
            .as_object_mut()
            .ok_or_else(|| anyhow!("receipt should serialize as an object"))?;
        object.insert(
            "schema".to_string(),
            Value::String("tokmd.publish_receipt.v2".to_string()),
        );
        object.insert("schema_version".to_string(), Value::Number(2.into()));
        fs::write(&path, serde_json::to_string_pretty(&legacy)?)?;

        if load_publish_receipt(&path, &plan).is_ok() {
            bail!("legacy receipts without immutable identity must fail closed");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_records_dependency_closure_preflight() -> Result<()> {
        let mut receipt = new_publish_receipt(&receipt_test_plan());
        if receipt
            .crates
            .iter()
            .any(|entry| entry.dependency_closure.is_some())
        {
            bail!("new receipt must not claim dependency closure before preflight");
        }

        mark_dependency_closure_verified(&mut receipt);
        if receipt
            .crates
            .iter()
            .any(|entry| entry.dependency_closure != Some(true))
        {
            bail!("preflight must mark every planned crate as verified");
        }
        Ok(())
    }

    #[test]
    fn bootstrap_selection_is_explicit_and_plan_bound() -> Result<()> {
        let plan = fixture_plan();
        let bootstrap = ["tokmd-types".to_string(), "tokmd-envelope".to_string()];
        let selected = validate_bootstrap_crates(&plan.publish_order, Some(&bootstrap))?;
        assert_eq!(selected, BTreeSet::from(bootstrap.clone()));
        let filtered = crates_to_publish(&plan, 1, None);
        assert!(validate_bootstrap_crates(&filtered, Some(&bootstrap)).is_err());
        assert!(
            validate_bootstrap_crates(&plan.publish_order, Some(&["tokmd".to_string()])).is_err()
        );
        assert!(
            validate_bootstrap_crates(&plan.publish_order, Some(&["not-in-plan".to_string()]))
                .is_err()
        );
        assert!(validate_bootstrap_crates(&plan.publish_order, None)?.is_empty());
        Ok(())
    }

    #[test]
    fn bootstrap_receipt_audit_records_true_and_false_decisions() -> Result<()> {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        publish_bootstrap_decision(Some(&mut receipt), "tokmd-core", true, false)?;
        publish_bootstrap_decision(Some(&mut receipt), "tokmd", false, false)?;
        let core = receipt
            .crates
            .iter()
            .find(|entry| entry.name == "tokmd-core")
            .ok_or_else(|| anyhow!("bootstrap receipt should contain tokmd-core"))?;
        let tokmd = receipt
            .crates
            .iter()
            .find(|entry| entry.name == "tokmd")
            .ok_or_else(|| anyhow!("bootstrap receipt should contain tokmd"))?;
        if !core.bootstrap || tokmd.bootstrap {
            bail!("receipt must preserve both opted-in and ordinary invocation decisions");
        }
        Ok(())
    }

    #[test]
    fn dependency_closure_preflight_accepts_the_current_workspace() -> Result<()> {
        let metadata = MetadataCommand::new()
            .no_deps()
            .exec()
            .context("load workspace metadata for closure fixture")?;
        let workspace_member_ids: HashSet<&PackageId> = metadata.workspace_members.iter().collect();
        let publish_order = metadata
            .packages
            .iter()
            .filter(|package| workspace_member_ids.contains(&package.id))
            .filter(|package| {
                package
                    .publish
                    .as_ref()
                    .is_none_or(|targets| !targets.is_empty())
            })
            .map(|package| package.name.to_string())
            .collect();
        let plan = PublishPlan {
            publish_order,
            inclusion_reasons: BTreeMap::new(),
            exclusion_reasons: BTreeMap::new(),
            workspace_version: "fixture".to_string(),
            predecessors: BTreeMap::new(),
        };

        validate_publish_dependency_closure(&metadata, &plan)?;
        let mut receipt = new_publish_receipt(&plan);
        mark_dependency_closure_verified(&mut receipt);
        if receipt
            .crates
            .iter()
            .any(|entry| entry.dependency_closure != Some(true))
        {
            bail!("validated closure must be recorded for every planned crate");
        }
        Ok(())
    }

    #[test]
    fn dependency_closure_preflight_rejects_an_omitted_workspace_dependency() -> Result<()> {
        let metadata = MetadataCommand::new()
            .no_deps()
            .exec()
            .context("load workspace metadata for negative closure fixture")?;
        let workspace_member_ids: HashSet<&PackageId> = metadata.workspace_members.iter().collect();
        let packages: Vec<&Package> = metadata
            .packages
            .iter()
            .filter(|package| workspace_member_ids.contains(&package.id))
            .filter(|package| {
                package
                    .publish
                    .as_ref()
                    .is_none_or(|targets| !targets.is_empty())
            })
            .collect();
        let dependent = packages
            .iter()
            .find(|package| package.name == "tokmd")
            .ok_or_else(|| anyhow!("workspace fixture must contain the tokmd package"))?;
        let dependency = dependent
            .dependencies
            .iter()
            .find(|candidate| {
                candidate.name == "tokmd-core" && is_publish_dependency(&candidate.kind)
            })
            .map(|candidate| candidate.name.as_str())
            .ok_or_else(|| anyhow!("workspace fixture must contain tokmd -> tokmd-core"))?;
        let dependent = dependent.name.as_str();
        let publish_order = packages
            .iter()
            .filter(|package| package.name != dependency || package.name == dependent)
            .map(|package| package.name.to_string())
            .collect();
        let plan = PublishPlan {
            publish_order,
            inclusion_reasons: BTreeMap::new(),
            exclusion_reasons: BTreeMap::new(),
            workspace_version: "fixture".to_string(),
            predecessors: BTreeMap::new(),
        };

        if validate_publish_dependency_closure(&metadata, &plan).is_ok() {
            bail!("closure preflight must reject an omitted workspace dependency");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_rejects_a_different_publish_plan() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir().context("create receipt test directory")?;
        let path = directory.path().join("publish.json");
        write_publish_receipt(&path, &new_publish_receipt(&plan))?;
        let mut changed = plan;
        changed.publish_order.reverse();
        if load_publish_receipt(&path, &changed).is_ok() {
            bail!("resume must reject a receipt created for a different publish order");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_resume_skips_terminal_entries_and_retries_failed_entries() -> Result<()>
    {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.state = PublishReceiptState::Published;
        entry.attempts = 1;
        entry.registry_visible = Some(true);

        let crates = crates_to_publish(&plan, 0, Some(&receipt));
        if crates != vec!["tokmd".to_string()] {
            bail!("resume should skip only the terminal publication entry");
        }

        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.state = PublishReceiptState::Failed;
        entry.attempts = 1;
        entry.reason = Some("registry unavailable".to_string());
        let crates = crates_to_publish(&plan, 0, Some(&receipt));
        if crates != plan.publish_order {
            bail!("resume should retry a failed publication entry");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_retries_published_entries_without_visibility_proof() -> Result<()> {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.state = PublishReceiptState::Published;
        entry.attempts = 1;
        entry.registry_visible = Some(false);

        let crates = crates_to_publish(&plan, 0, Some(&receipt));
        if crates != plan.publish_order {
            bail!("resume must retry a published entry without visibility proof");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_does_not_retry_yanked_entries() -> Result<()> {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.state = PublishReceiptState::Yanked;
        entry.attempts = 1;
        entry.registry_visible = Some(false);
        entry.reason = Some("registry version is yanked".to_string());

        let crates = crates_to_publish(&plan, 0, Some(&receipt));
        if crates != ["tokmd"].map(str::to_string) {
            bail!("resume must not retry a terminal yanked entry");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_retries_unobserved_registry_visibility() -> Result<()> {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.state = PublishReceiptState::Published;
        entry.attempts = 1;

        let crates = crates_to_publish(&plan, 0, Some(&receipt));
        if crates != plan.publish_order {
            bail!("resume must retry an unobserved registry entry");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_with_all_terminal_entries_has_no_work() -> Result<()> {
        let plan = receipt_test_plan();
        let mut receipt = new_publish_receipt(&plan);
        for entry in &mut receipt.crates {
            entry.state = PublishReceiptState::Published;
            entry.attempts = 1;
            entry.registry_visible = Some(true);
        }

        if !crates_to_publish(&plan, 0, Some(&receipt)).is_empty() {
            bail!("resume should not offer work after every crate is terminal");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_rejects_inconsistent_entry_state() -> Result<()> {
        let mut receipt = new_publish_receipt(&receipt_test_plan());
        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.state = PublishReceiptState::Published;
        if validate_publish_receipt_entry(entry).is_ok() {
            bail!("inconsistent published entry should be rejected");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_rejects_impossible_evidence_fields() -> Result<()> {
        let mut receipt = new_publish_receipt(&receipt_test_plan());
        let Some(entry) = receipt.crates.get_mut(0) else {
            bail!("receipt test plan should contain a first crate");
        };
        entry.registry_visible = Some(true);
        if validate_publish_receipt_entry(entry).is_ok() {
            bail!("unattempted receipt entry must not claim registry visibility");
        }
        entry.registry_visible = None;
        entry.dependency_closure = Some(false);
        if validate_publish_receipt_entry(entry).is_ok() {
            bail!("receipt must not accept a failed dependency-closure proof");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_state_types_reject_cross_level_values() -> Result<()> {
        let receipt = new_publish_receipt(&receipt_test_plan());
        let mut crate_value = serde_json::to_value(
            receipt
                .crates
                .first()
                .ok_or_else(|| anyhow!("receipt test plan should contain a crate"))?,
        )?;
        *crate_value
            .get_mut("state")
            .ok_or_else(|| anyhow!("crate receipt should serialize a state field"))? =
            Value::String("complete".to_string());
        if serde_json::from_value::<PublishCrateReceipt>(crate_value).is_ok() {
            bail!("crate receipt must reject a run-level state");
        }

        let mut run_value = serde_json::to_value(&receipt)?;
        *run_value
            .get_mut("state")
            .ok_or_else(|| anyhow!("run receipt should serialize a state field"))? =
            Value::String("published".to_string());
        if serde_json::from_value::<PublishReceipt>(run_value).is_ok() {
            bail!("run receipt must reject a crate-level state");
        }
        Ok(())
    }

    #[test]
    fn verify_alias_normalizes_to_dry_run() -> Result<()> {
        let args = PublishArgs {
            verify: true,
            ..PublishArgs::default()
        };
        let normalized = normalize_publish_args(args);
        if !normalized.dry_run || normalized.verify {
            bail!("--verify should behave as a hidden --dry-run alias");
        }
        Ok(())
    }

    #[test]
    fn dry_run_rejects_publication_receipt() -> Result<()> {
        let args = PublishArgs {
            dry_run: true,
            receipt: Some(std::path::PathBuf::from("publish.json")),
            ..PublishArgs::default()
        };
        if validate_publish_mode(&args).is_ok() {
            bail!("dry-run must not create a publication receipt");
        }
        Ok(())
    }

    #[test]
    fn incomplete_resume_cannot_report_success_without_work() -> Result<()> {
        let args = PublishArgs {
            resume: true,
            ..PublishArgs::default()
        };
        let mut receipt = new_publish_receipt(&receipt_test_plan());
        receipt.state = PublishRunState::Incomplete;
        if validate_no_work_resume(&args, Some(&receipt)).is_ok() {
            bail!("an incomplete no-work resume must fail closed");
        }
        for entry in &mut receipt.crates {
            entry.state = PublishReceiptState::Published;
            entry.attempts = 1;
            entry.registry_visible = Some(true);
        }
        validate_no_work_resume(&args, Some(&receipt))?;
        receipt.state = PublishRunState::Complete;
        validate_no_work_resume(&args, Some(&receipt))?;
        Ok(())
    }

    #[test]
    fn missing_inventory_round_trips_and_does_not_claim_completion() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        let inventory = plan
            .publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup("missing")))
            .collect();
        reconcile_inventory(&path, &mut receipt, &inventory)?;
        let loaded = load_publish_receipt(&path, &plan)?;
        if loaded.state == PublishRunState::Complete
            || loaded.crates.iter().any(|entry| {
                entry.state != PublishReceiptState::Planned || entry.registry_visible != Some(false)
            })
        {
            bail!("missing inventory must remain a valid, resumable planned receipt");
        }
        Ok(())
    }

    #[test]
    fn missing_inventory_preserves_retry_history_and_persists_blockers() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        let failed = receipt
            .crates
            .first_mut()
            .ok_or_else(|| anyhow!("fixture receipt has no crates"))?;
        failed.state = PublishReceiptState::Failed;
        failed.attempts = 1;
        failed.reason = Some("publish command failed".to_string());
        let in_progress = receipt
            .crates
            .get_mut(1)
            .ok_or_else(|| anyhow!("fixture receipt has fewer than two crates"))?;
        in_progress.state = PublishReceiptState::InProgress;
        in_progress.attempts = 1;

        let inventory = plan
            .publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup("missing")))
            .collect();
        if reconcile_inventory(&path, &mut receipt, &inventory).is_ok() {
            bail!("an uncertain in-progress attempt must block on missing inventory");
        }

        let loaded = load_publish_receipt(&path, &plan)?;
        let failed = loaded
            .crates
            .first()
            .ok_or_else(|| anyhow!("loaded receipt has no crates"))?;
        if failed.state != PublishReceiptState::Failed
            || failed.attempts != 1
            || failed.reason.as_deref() != Some("publish command failed")
        {
            bail!("missing inventory must preserve failed-attempt audit history");
        }
        let blocked = loaded
            .crates
            .get(1)
            .ok_or_else(|| anyhow!("loaded receipt has fewer than two crates"))?;
        if blocked.state != PublishReceiptState::Blocked
            || blocked.attempts != 1
            || blocked
                .reason
                .as_deref()
                .is_none_or(|reason| !reason.contains("do not re-upload blindly"))
        {
            bail!("missing uncertain attempts must persist an actionable blocker");
        }
        Ok(())
    }

    #[test]
    fn unavailable_inventory_persists_a_reloadable_blocker() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let mut receipt = new_publish_receipt(&plan);
        let inventory = plan
            .publish_order
            .iter()
            .map(|name| (name.clone(), fixture_lookup("unavailable")))
            .collect();

        if reconcile_inventory(&path, &mut receipt, &inventory).is_ok() {
            bail!("unavailable inventory must stop publication");
        }

        let loaded = load_publish_receipt(&path, &plan)?;
        if loaded.crates.iter().any(|entry| {
            entry.state != PublishReceiptState::Blocked
                || entry.registry_visible.is_some()
                || entry.reason.as_deref().is_none_or(|reason| {
                    !reason.contains("registry inventory is unavailable")
                        || !reason.contains("fixture state: unavailable")
                })
        }) {
            bail!("unavailable inventory must persist a valid actionable blocker");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_identity_mismatch_fails_closed() -> Result<()> {
        let plan = receipt_test_plan();
        let directory = tempdir()?;
        let path = directory.path().join("publish.json");
        let receipt = new_publish_receipt(&plan);
        write_publish_receipt(&path, &receipt)?;
        let mut changed = fixture_publish_identity(&plan);
        changed.source_tree = "changed-tree".to_string();
        if load_publish_receipt_for_identity(&path, &plan, &changed).is_ok() {
            bail!("changed immutable source identity must reject resume");
        }
        Ok(())
    }

    #[test]
    fn publication_receipt_lock_is_exclusive() -> Result<()> {
        let directory = tempdir()?;
        let path = directory.path().join("nested").join("publish.json");
        let identity = fixture_publish_identity(&receipt_test_plan());
        let first = acquire_publish_receipt_lock(&path, Some(&identity))?;
        let lock_path = PathBuf::from(format!("{}.lock", path.display()));
        let evidence = fs::read_to_string(&lock_path)?;
        if !evidence.contains(&format!("pid={}", std::process::id()))
            || !evidence.contains("lock_nonce=")
            || !evidence.contains(&format!("receipt_path={}", path.display()))
            || !evidence.contains(&format!("identity_digest={}", canonical_digest(&identity)?))
        {
            bail!("the fail-closed lock must carry operator-verifiable ownership evidence");
        }
        if acquire_publish_receipt_lock(&path, Some(&identity)).is_ok() {
            bail!("a concurrent publisher must not acquire the same receipt lock");
        }
        drop(first);
        acquire_publish_receipt_lock(&path, Some(&identity))?;
        Ok(())
    }

    #[test]
    fn publication_receipt_path_rejects_unignored_worktree_locations() -> Result<()> {
        let parent = tempdir()?;
        let root = parent.path().join("repo");
        fs::create_dir_all(&root)?;
        let outside = parent.path().join("outside").join("receipt.json");
        let relative =
            validated_publish_receipt_path(Path::new("target/publishing/receipt.json"), &root)?;
        if relative != root.canonicalize()?.join("target/publishing/receipt.json") {
            bail!("relative target receipt must normalize against the workspace root");
        }
        validated_publish_receipt_path(&outside, &root)?;
        if validated_publish_receipt_path(Path::new("receipt.json"), &root).is_ok()
            || validated_publish_receipt_path(Path::new("docs/receipt.json"), &root).is_ok()
            || validated_publish_receipt_path(&root.join("receipt.json"), &root).is_ok()
        {
            bail!("receipt paths inside the worktree must stay under ignored target/");
        }
        Ok(())
    }

    #[test]
    fn noninteractive_publication_requires_explicit_yes() -> Result<()> {
        let args = PublishArgs::default();
        if validate_publish_authorization(&args, false).is_ok() {
            bail!("CI or redirected stdin must not authorize publication");
        }
        let authorized = PublishArgs {
            yes: true,
            ..PublishArgs::default()
        };
        validate_publish_authorization(&authorized, false)?;
        Ok(())
    }

    #[test]
    fn continue_on_error_blocks_descendants_but_runs_independent_branch() -> Result<()> {
        let crates = vec![
            "base".to_string(),
            "dependent".to_string(),
            "independent".to_string(),
        ];
        let predecessors = BTreeMap::from([
            ("base".to_string(), BTreeSet::new()),
            (
                "dependent".to_string(),
                BTreeSet::from(["base".to_string()]),
            ),
            ("independent".to_string(), BTreeSet::new()),
        ]);
        let args = PublishArgs {
            continue_on_error: true,
            ..PublishArgs::default()
        };
        let mut backend = FixtureBackend::new([
            fixture_attempt(FixturePublish::Failed("base failed"), []),
            fixture_attempt(FixturePublish::Success, ["present"]),
        ]);
        let (succeeded, failed) = execute_publish_with_backend(
            &crates,
            &args,
            "1.15.0",
            &BTreeSet::new(),
            &predecessors,
            None,
            None,
            &mut backend,
        )?;
        if succeeded != ["independent"] || failed != ["base", "dependent"] {
            bail!("only the failed prerequisite and its descendants should be unavailable");
        }
        if backend.publish_calls
            != [
                ("base".to_string(), false),
                ("independent".to_string(), false),
            ]
        {
            bail!("dependent must not upload, while the independent branch may continue");
        }
        Ok(())
    }
}
