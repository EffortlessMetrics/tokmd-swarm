use crate::cli::{
    ProofArtifactsCheckArgs, ProofExecutionObservationArgs, ProofExecutionObservationsSummaryArgs,
    ProofRunArtifactsCheckArgs, ProofRunObservationArgs, ProofRunObservationsSummaryArgs,
};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const SUMMARY_SCHEMA: &str = "tokmd.proof_executor_summary.v1";
const MANIFEST_SCHEMA: &str = "tokmd.proof_executor_manifest.v1";
const PROOF_RUN_SUMMARY_SCHEMA: &str = "tokmd.proof_run_summary.v1";
const PROOF_RUN_OBSERVATION_SCHEMA: &str = "tokmd.proof_run_observation.v1";
const PROOF_RUN_OBSERVATION_COLLECTION_SCHEMA: &str = "tokmd.proof_run_observation_collection.v1";
const OBSERVATION_SCHEMA: &str = "tokmd.proof_executor_observation.v1";
const OBSERVATION_COLLECTION_SCHEMA: &str = "tokmd.proof_executor_observation_collection.v1";
const PROMOTION_READINESS_SCHEMA: &str = "tokmd.proof_executor_promotion_readiness.v1";
const PROOF_ARTIFACTS_CHECK_SCHEMA: &str = "tokmd.proof_artifacts_check.v1";
const PROOF_EXECUTION_ARTIFACTS_CHECK_SCHEMA: &str = "tokmd.proof_execution_artifacts_check.v1";
const PROOF_RUN_ARTIFACTS_CHECK_SCHEMA: &str = "tokmd.proof_run_artifacts_check.v1";

const SHARED_FIELDS: &[&str] = &[
    "mode",
    "status",
    "execution_status",
    "execution_guard",
    "family",
    "required",
    "profile",
    "base",
    "head",
    "ok",
    "changed_files",
    "unknown_files",
];

const ENTRY_FIELDS: &[&str] = &[
    "scope",
    "kind",
    "required",
    "command",
    "artifact_path",
    "status",
    "skip_reason",
    "exit_code",
];

pub fn run(args: ProofArtifactsCheckArgs) -> Result<()> {
    let outcome = (|| {
        let summary = read_json(&args.executor_summary, "executor summary")?;
        let manifest = read_json(&args.executor_manifest, "executor manifest")?;

        validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution)
    })();
    let receipt = executor_check_receipt(
        PROOF_ARTIFACTS_CHECK_SCHEMA,
        "proof-artifacts-check",
        &args,
        &outcome,
    );
    write_check_receipt(args.json_output.as_deref(), &receipt)?;

    match outcome {
        Ok(report) => {
            println!(
                "Proof artifacts OK: {} command(s), execution_status {}, guard {}",
                report.selected, report.execution_status, report.guard_reason
            );
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub fn run_execution(args: ProofArtifactsCheckArgs) -> Result<()> {
    let outcome = (|| {
        let summary = read_json(&args.executor_summary, "executor summary")?;
        let manifest = read_json(&args.executor_manifest, "executor manifest")?;
        let artifact_root = artifact_root_for(&args.executor_summary);

        validate_executor_artifacts_with_artifact_root(
            &summary,
            &manifest,
            VerificationMode::Execution,
            Some(&artifact_root),
        )
    })();
    let receipt = executor_check_receipt(
        PROOF_EXECUTION_ARTIFACTS_CHECK_SCHEMA,
        "proof-execution-artifacts-check",
        &args,
        &outcome,
    );
    write_check_receipt(args.json_output.as_deref(), &receipt)?;

    match outcome {
        Ok(report) => {
            println!(
                "Proof execution artifacts OK: {} executed command(s), guard {}",
                report.executed, report.guard_reason
            );
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub fn run_proof_run(args: ProofRunArtifactsCheckArgs) -> Result<()> {
    let outcome = (|| {
        let summary = read_json(&args.proof_run_summary, "proof run summary")?;
        validate_proof_run_summary(&summary)
    })();
    let receipt = proof_run_check_receipt(&args, &outcome);
    write_check_receipt(args.json_output.as_deref(), &receipt)?;

    match outcome {
        Ok(report) => {
            println!(
                "Proof run artifacts OK: {} executed required command(s), guard {}",
                report.executed, report.guard_reason
            );
            Ok(())
        }
        Err(error) => Err(error),
    }
}

pub fn run_proof_run_observation(args: ProofRunObservationArgs) -> Result<()> {
    let summary = read_json(&args.proof_run_summary, "proof run summary")?;
    let observation = proof_run_observation(&summary)?;
    write_proof_run_observation(&args.output, &observation)?;
    println!(
        "Proof run observation OK: {} executed required command(s), wrote `{}`",
        observation.counts.executed,
        args.output.display()
    );
    Ok(())
}

pub fn run_proof_run_observations_summary(args: ProofRunObservationsSummaryArgs) -> Result<()> {
    let observations = collect_proof_run_observation_paths(&args)?;
    let source_runs = args
        .source_runs_json
        .as_deref()
        .map(read_source_runs)
        .transpose()?;
    let collection = proof_run_observation_collection(
        &observations,
        args.source_runs_json.as_deref(),
        source_runs.as_deref(),
    )?;
    if let Some(summary_md) = &args.summary_md {
        write_text(
            summary_md,
            &render_proof_run_observation_collection_markdown(&collection),
        )?;
    }
    let json = serde_json::to_string_pretty(&collection)?;

    if let Some(output) = &args.output {
        write_text(output, &json)?;
        let mut written = vec![format!("`{}`", output.display())];
        if let Some(summary_md) = &args.summary_md {
            written.push(format!("`{}`", summary_md.display()));
        }
        println!(
            "Proof run observation collection OK: {} observation(s), {} scope(s), wrote {}",
            collection.counts.observations,
            collection.scopes.len(),
            written.join(", ")
        );
    } else {
        println!("{json}");
    }

    Ok(())
}

pub fn run_observation(args: ProofExecutionObservationArgs) -> Result<()> {
    let summary = read_json(&args.executor_summary, "executor summary")?;
    let manifest = read_json(&args.executor_manifest, "executor manifest")?;
    let artifact_root = artifact_root_for(&args.executor_summary);

    let observation =
        proof_execution_observation_with_artifact_root(&summary, &manifest, Some(&artifact_root))?;
    write_observation(&args.output, &observation)?;
    println!(
        "Proof execution observation OK: {} executed command(s), wrote `{}`",
        observation.counts.executed,
        args.output.display()
    );
    Ok(())
}

pub fn run_observations_summary(args: ProofExecutionObservationsSummaryArgs) -> Result<()> {
    let observations = collect_observation_paths(&args)?;
    let source_runs = args
        .source_runs_json
        .as_deref()
        .map(read_source_runs)
        .transpose()?;
    let collection = proof_execution_observation_collection(
        &observations,
        args.source_runs_json.as_deref(),
        source_runs.as_deref(),
    )?;
    validate_observation_collection_thresholds(&collection, &args)?;
    let readiness = if let Some(path) = &args.promotion_readiness {
        let readiness = proof_executor_promotion_readiness(&collection, &args)?;
        write_text(path, &serde_json::to_string_pretty(&readiness)?)?;
        Some((path, readiness))
    } else {
        None
    };
    if let Some(summary_md) = &args.summary_md {
        write_text(
            summary_md,
            &render_observation_collection_markdown(&collection, &args),
        )?;
    }
    let json = serde_json::to_string_pretty(&collection)?;

    if let Some(output) = &args.output {
        write_text(output, &json)?;
        let mut written = vec![format!("`{}`", output.display())];
        if let Some(summary_md) = &args.summary_md {
            written.push(format!("`{}`", summary_md.display()));
        }
        if let Some((readiness_path, _)) = &readiness {
            written.push(format!("`{}`", readiness_path.display()));
        }
        println!(
            "Proof execution observation collection OK: {} observation(s), {} scope(s), wrote {}",
            collection.counts.observations,
            collection.scopes.len(),
            written.join(", ")
        );
    } else {
        println!("{json}");
    }

    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerificationMode {
    NoExecution,
    Execution,
}

#[derive(Debug, PartialEq, Eq)]
struct ProofArtifactsReport {
    selected: usize,
    executed: usize,
    execution_status: String,
    guard_reason: String,
}

#[derive(Debug, PartialEq, Eq)]
struct ProofRunArtifactsReport {
    executed: usize,
    guard_reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct ProofArtifactsCheckReceipt {
    schema: String,
    ok: bool,
    verifier: String,
    inputs: BTreeMap<String, String>,
    counts: ProofArtifactsCheckCounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    execution_status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    guard_reason: Option<String>,
    errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct ProofArtifactsCheckCounts {
    selected: usize,
    executed: usize,
}

fn executor_check_receipt(
    schema: &str,
    verifier: &str,
    args: &ProofArtifactsCheckArgs,
    outcome: &std::result::Result<ProofArtifactsReport, anyhow::Error>,
) -> ProofArtifactsCheckReceipt {
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "executor_summary".to_string(),
        args.executor_summary.to_string_lossy().to_string(),
    );
    inputs.insert(
        "executor_manifest".to_string(),
        args.executor_manifest.to_string_lossy().to_string(),
    );

    match outcome {
        Ok(report) => ProofArtifactsCheckReceipt {
            schema: schema.to_string(),
            ok: true,
            verifier: verifier.to_string(),
            inputs,
            counts: ProofArtifactsCheckCounts {
                selected: report.selected,
                executed: report.executed,
            },
            execution_status: Some(report.execution_status.clone()),
            guard_reason: Some(report.guard_reason.clone()),
            errors: Vec::new(),
        },
        Err(error) => ProofArtifactsCheckReceipt {
            schema: schema.to_string(),
            ok: false,
            verifier: verifier.to_string(),
            inputs,
            counts: ProofArtifactsCheckCounts {
                selected: 0,
                executed: 0,
            },
            execution_status: None,
            guard_reason: None,
            errors: vec![error.to_string()],
        },
    }
}

fn proof_run_check_receipt(
    args: &ProofRunArtifactsCheckArgs,
    outcome: &std::result::Result<ProofRunArtifactsReport, anyhow::Error>,
) -> ProofArtifactsCheckReceipt {
    let mut inputs = BTreeMap::new();
    inputs.insert(
        "proof_run_summary".to_string(),
        args.proof_run_summary.to_string_lossy().to_string(),
    );

    match outcome {
        Ok(report) => ProofArtifactsCheckReceipt {
            schema: PROOF_RUN_ARTIFACTS_CHECK_SCHEMA.to_string(),
            ok: true,
            verifier: "proof-run-artifacts-check".to_string(),
            inputs,
            counts: ProofArtifactsCheckCounts {
                selected: report.executed,
                executed: report.executed,
            },
            execution_status: Some("executed".to_string()),
            guard_reason: Some(report.guard_reason.clone()),
            errors: Vec::new(),
        },
        Err(error) => ProofArtifactsCheckReceipt {
            schema: PROOF_RUN_ARTIFACTS_CHECK_SCHEMA.to_string(),
            ok: false,
            verifier: "proof-run-artifacts-check".to_string(),
            inputs,
            counts: ProofArtifactsCheckCounts {
                selected: 0,
                executed: 0,
            },
            execution_status: None,
            guard_reason: None,
            errors: vec![error.to_string()],
        },
    }
}

fn write_check_receipt(path: Option<&Path>, receipt: &ProofArtifactsCheckReceipt) -> Result<()> {
    if let Some(path) = path {
        write_text(path, &serde_json::to_string_pretty(receipt)?)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofRunObservation {
    schema: String,
    status: String,
    execution_status: String,
    profile: String,
    base: String,
    head: String,
    ok: bool,
    execution_guard: ProofRunObservationGuard,
    counts: ProofRunObservationCounts,
    scopes: Vec<ProofRunObservationScope>,
    changed_files: Vec<String>,
    unknown_files: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofRunObservationGuard {
    enabled: bool,
    ci: bool,
    reason: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofRunObservationCounts {
    commands_total: usize,
    required_planned: usize,
    advisory_skipped: usize,
    executed: usize,
    passed: usize,
    failed: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofRunObservationScope {
    name: String,
    kind: String,
    command: String,
    status: String,
    exit_code: Option<i64>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofRunObservationCollection {
    schema: String,
    ok: bool,
    counts: ProofRunObservationCollectionCounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<ProofRunObservationWindow>,
    profiles: Vec<ProofRunObservationProfileSummary>,
    scopes: Vec<ProofRunObservationScopeSummary>,
    guards: Vec<ProofRunObservationGuardSummary>,
    sources: Vec<ProofRunObservationSourceSummary>,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
struct ProofRunObservationCollectionCounts {
    observations: usize,
    commands_total: usize,
    required_planned: usize,
    advisory_skipped: usize,
    executed: usize,
    passed: usize,
    failed: usize,
    unknown_files: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofRunObservationWindow {
    source: String,
    expected_runs: usize,
    observed_runs: usize,
    missing_runs: usize,
    unmatched_observations: usize,
    missing: Vec<ProofExecutorSourceRun>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofRunObservationProfileSummary {
    profile: String,
    observations: usize,
    required_planned: usize,
    executed: usize,
    passed: usize,
    failed: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofRunObservationScopeSummary {
    name: String,
    kind: String,
    observations: usize,
    executed: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofRunObservationGuardSummary {
    reason: String,
    observations: usize,
    ci_observations: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofRunObservationSourceSummary {
    path: String,
    status: String,
    execution_status: String,
    profile: String,
    base: String,
    head: String,
    guard_reason: String,
    commands_total: usize,
    required_planned: usize,
    executed: usize,
    passed: usize,
    failed: usize,
}

#[derive(Debug, Clone, Copy)]
struct ExecutionStateContext<'a> {
    execution_status: &'a str,
    guard_enabled: bool,
    selected: usize,
    executed: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofExecutionObservation {
    schema: String,
    status: String,
    execution_status: String,
    profile: String,
    base: String,
    head: String,
    family: String,
    required: bool,
    ok: bool,
    execution_guard: ProofExecutionObservationGuard,
    counts: ProofExecutionObservationCounts,
    scopes: Vec<ProofExecutionObservationScope>,
    changed_files: Vec<String>,
    unknown_files: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationGuard {
    enabled: bool,
    ci: bool,
    reason: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationCounts {
    selected: usize,
    executed: usize,
    passed: usize,
    failed: usize,
    artifacts: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationScope {
    name: String,
    kind: String,
    command: String,
    artifact_path: Option<String>,
    status: String,
    exit_code: Option<i64>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationCollection {
    schema: String,
    ok: bool,
    counts: ProofExecutionObservationCollectionCounts,
    #[serde(skip_serializing_if = "Option::is_none")]
    window: Option<ProofExecutionObservationWindow>,
    families: Vec<ProofExecutionObservationFamilySummary>,
    scopes: Vec<ProofExecutionObservationScopeSummary>,
    sources: Vec<ProofExecutionObservationSourceSummary>,
}

#[derive(Debug, Default, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationCollectionCounts {
    observations: usize,
    selected: usize,
    executed: usize,
    passed: usize,
    failed: usize,
    artifacts: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationWindow {
    source: String,
    expected_runs: usize,
    observed_runs: usize,
    missing_runs: usize,
    unmatched_observations: usize,
    missing: Vec<ProofExecutorSourceRun>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationFamilySummary {
    family: String,
    observations: usize,
    selected: usize,
    executed: usize,
    passed: usize,
    artifacts: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationScopeSummary {
    name: String,
    kind: String,
    family: String,
    observations: usize,
    executed: usize,
    artifacts: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutionObservationSourceSummary {
    path: String,
    status: String,
    execution_status: String,
    profile: String,
    base: String,
    head: String,
    family: String,
    guard_reason: String,
    selected: usize,
    executed: usize,
    passed: usize,
    artifacts: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutorPromotionReadiness {
    schema: String,
    ok: bool,
    thresholds: ProofExecutorPromotionReadinessThresholds,
    actuals: ProofExecutorPromotionReadinessActuals,
    collector_runs: Vec<ProofExecutorPromotionCollectorRun>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutorPromotionReadinessThresholds {
    min_observations: usize,
    min_executed: usize,
    min_scopes: usize,
    min_artifacts: usize,
    min_passing_collector_runs: usize,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutorPromotionReadinessActuals {
    observations: usize,
    executed: usize,
    scopes: usize,
    artifacts: usize,
    passing_collector_runs: usize,
}

#[derive(Debug, Deserialize)]
struct GithubRun {
    #[serde(rename = "databaseId")]
    database_id: u64,

    #[serde(default)]
    event: Option<String>,

    #[serde(rename = "headBranch", default)]
    head_branch: Option<String>,

    #[serde(rename = "headSha", default)]
    head_sha: Option<String>,

    #[serde(rename = "createdAt", default)]
    created_at: Option<String>,

    #[serde(default)]
    url: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct ProofExecutorSourceRun {
    database_id: u64,
    event: Option<String>,
    head_branch: Option<String>,
    head_sha: Option<String>,
    created_at: Option<String>,
    url: Option<String>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
struct ProofExecutorPromotionCollectorRun {
    database_id: u64,
    event: Option<String>,
    head_branch: Option<String>,
    head_sha: Option<String>,
    created_at: Option<String>,
    url: Option<String>,
}

#[derive(Debug)]
struct SourcedProofRunObservation {
    path: PathBuf,
    observation: ProofRunObservation,
}

#[derive(Debug)]
struct SourcedProofExecutionObservation {
    path: PathBuf,
    observation: ProofExecutionObservation,
}

#[derive(Default)]
struct ProofRunProfileAccumulator {
    observations: usize,
    required_planned: usize,
    executed: usize,
    passed: usize,
    failed: usize,
}

#[derive(Default)]
struct ProofRunScopeAccumulator {
    observations: usize,
    executed: usize,
}

#[derive(Default)]
struct ProofRunGuardAccumulator {
    observations: usize,
    ci_observations: usize,
}

#[derive(Default)]
struct FamilyAccumulator {
    observations: usize,
    selected: usize,
    executed: usize,
    passed: usize,
    artifacts: usize,
}

#[derive(Default)]
struct ScopeAccumulator {
    observations: usize,
    executed: usize,
    artifacts: usize,
}

fn read_json(path: &Path, label: &str) -> Result<Value> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read {label} artifact `{}`", path.display()))?;
    serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse {label} artifact `{}`", path.display()))
}

fn artifact_root_for(summary_path: &Path) -> PathBuf {
    summary_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn write_observation(path: &Path, observation: &ProofExecutionObservation) -> Result<()> {
    write_text(path, &serde_json::to_string_pretty(observation)?)
}

fn write_proof_run_observation(path: &Path, observation: &ProofRunObservation) -> Result<()> {
    write_text(path, &serde_json::to_string_pretty(observation)?)
}

fn write_text(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create `{}`", parent.display()))?;
    }
    fs::write(path, text).with_context(|| format!("failed to write `{}`", path.display()))
}

fn proof_run_observation(summary: &Value) -> Result<ProofRunObservation> {
    validate_proof_run_fields(summary)?;
    let entries = expect_array(
        field(summary, "entries", "proof run summary")?,
        "entries",
        "proof run summary",
    )?;
    let mut scopes = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            validate_proof_run_entry(index, entry)?;
            proof_run_observation_scope(entry)
        })
        .collect::<Result<Vec<_>>>()?;
    scopes.sort_by(|left, right| {
        (&left.name, &left.kind, &left.command).cmp(&(&right.name, &right.kind, &right.command))
    });

    let observation = ProofRunObservation {
        schema: PROOF_RUN_OBSERVATION_SCHEMA.to_string(),
        status: expect_string(
            field(summary, "status", "proof run summary")?,
            "status",
            "proof run summary",
        )?,
        execution_status: expect_string(
            field(summary, "execution_status", "proof run summary")?,
            "execution_status",
            "proof run summary",
        )?,
        profile: expect_string(
            field(summary, "profile", "proof run summary")?,
            "profile",
            "proof run summary",
        )?,
        base: expect_string(
            field(summary, "base", "proof run summary")?,
            "base",
            "proof run summary",
        )?,
        head: expect_string(
            field(summary, "head", "proof run summary")?,
            "head",
            "proof run summary",
        )?,
        ok: expect_bool(
            field(summary, "ok", "proof run summary")?,
            "ok",
            "proof run summary",
        )?,
        execution_guard: ProofRunObservationGuard {
            enabled: expect_bool(
                field(summary, "execution_guard.enabled", "proof run summary")?,
                "execution_guard.enabled",
                "proof run summary",
            )?,
            ci: expect_bool(
                field(summary, "execution_guard.ci", "proof run summary")?,
                "execution_guard.ci",
                "proof run summary",
            )?,
            reason: expect_string(
                field(summary, "execution_guard.reason", "proof run summary")?,
                "execution_guard.reason",
                "proof run summary",
            )?,
        },
        counts: ProofRunObservationCounts {
            commands_total: expect_usize(
                field(summary, "counts.commands_total", "proof run summary")?,
                "counts.commands_total",
                "proof run summary",
            )?,
            required_planned: expect_usize(
                field(summary, "counts.required_planned", "proof run summary")?,
                "counts.required_planned",
                "proof run summary",
            )?,
            advisory_skipped: expect_usize(
                field(summary, "counts.advisory_skipped", "proof run summary")?,
                "counts.advisory_skipped",
                "proof run summary",
            )?,
            executed: expect_usize(
                field(summary, "counts.executed", "proof run summary")?,
                "counts.executed",
                "proof run summary",
            )?,
            passed: expect_usize(
                field(summary, "counts.passed", "proof run summary")?,
                "counts.passed",
                "proof run summary",
            )?,
            failed: expect_usize(
                field(summary, "counts.failed", "proof run summary")?,
                "counts.failed",
                "proof run summary",
            )?,
        },
        scopes,
        changed_files: expect_string_array(
            field(summary, "changed_files", "proof run summary")?,
            "changed_files",
            "proof run summary",
        )?,
        unknown_files: expect_string_array(
            field(summary, "unknown_files", "proof run summary")?,
            "unknown_files",
            "proof run summary",
        )?,
    };
    validate_proof_run_observation(&observation)?;
    Ok(observation)
}

fn proof_run_observation_collection(
    paths: &[PathBuf],
    source_runs_path: Option<&Path>,
    source_runs: Option<&[ProofExecutorSourceRun]>,
) -> Result<ProofRunObservationCollection> {
    if paths.is_empty() {
        bail!("at least one --observation path is required");
    }

    let observations = paths
        .iter()
        .map(|path| read_sourced_proof_run_observation(path))
        .collect::<Result<Vec<_>>>()?;

    summarize_proof_run_observations(&observations, source_runs_path, source_runs)
}

fn render_proof_run_observation_collection_markdown(
    collection: &ProofRunObservationCollection,
) -> String {
    let mut out = String::new();
    out.push_str("# Proof Run Observation Collection\n\n");
    out.push_str("| Metric | Count |\n");
    out.push_str("| --- | ---: |\n");
    push_count_row(&mut out, "Observations", collection.counts.observations);
    push_count_row(
        &mut out,
        "Planned commands",
        collection.counts.commands_total,
    );
    push_count_row(
        &mut out,
        "Required commands",
        collection.counts.required_planned,
    );
    push_count_row(
        &mut out,
        "Advisory skipped commands",
        collection.counts.advisory_skipped,
    );
    push_count_row(&mut out, "Executed commands", collection.counts.executed);
    push_count_row(&mut out, "Passed commands", collection.counts.passed);
    push_count_row(&mut out, "Failed commands", collection.counts.failed);
    push_count_row(&mut out, "Unknown files", collection.counts.unknown_files);
    push_count_row(&mut out, "Distinct scopes", collection.scopes.len());

    if let Some(window) = &collection.window {
        out.push_str("\n## Observation Window\n\n");
        out.push_str(&format!("Source: `{}`\n\n", md_cell(&window.source)));
        out.push_str("| Metric | Count |\n");
        out.push_str("| --- | ---: |\n");
        push_count_row(
            &mut out,
            "Expected successful proof runs",
            window.expected_runs,
        );
        push_count_row(
            &mut out,
            "Observed runs with artifacts",
            window.observed_runs,
        );
        push_count_row(&mut out, "Missing runs", window.missing_runs);
        push_count_row(
            &mut out,
            "Unmatched observation artifacts",
            window.unmatched_observations,
        );

        if !window.missing.is_empty() {
            out.push_str("\n| Missing run | Branch | Created | URL |\n");
            out.push_str("| ---: | --- | --- | --- |\n");
            for run in &window.missing {
                out.push_str(&format!(
                    "| {} | `{}` | `{}` | {} |\n",
                    run.database_id,
                    md_cell(run.head_branch.as_deref().unwrap_or("")),
                    md_cell(run.created_at.as_deref().unwrap_or("")),
                    md_cell(run.url.as_deref().unwrap_or(""))
                ));
            }
        }
    }

    if !collection.profiles.is_empty() {
        out.push_str("\n## Profiles\n\n");
        out.push_str("| Profile | Observations | Required | Executed | Passed | Failed |\n");
        out.push_str("| --- | ---: | ---: | ---: | ---: | ---: |\n");
        for profile in &collection.profiles {
            out.push_str(&format!(
                "| `{}` | {} | {} | {} | {} | {} |\n",
                md_cell(&profile.profile),
                profile.observations,
                profile.required_planned,
                profile.executed,
                profile.passed,
                profile.failed
            ));
        }
    }

    if !collection.scopes.is_empty() {
        out.push_str("\n## Scopes\n\n");
        out.push_str("| Scope | Kind | Observations | Executed |\n");
        out.push_str("| --- | --- | ---: | ---: |\n");
        for scope in &collection.scopes {
            out.push_str(&format!(
                "| `{}` | `{}` | {} | {} |\n",
                md_cell(&scope.name),
                md_cell(&scope.kind),
                scope.observations,
                scope.executed
            ));
        }
    }

    if !collection.guards.is_empty() {
        out.push_str("\n## Guards\n\n");
        out.push_str("| Reason | Observations | CI observations |\n");
        out.push_str("| --- | ---: | ---: |\n");
        for guard in &collection.guards {
            out.push_str(&format!(
                "| `{}` | {} | {} |\n",
                md_cell(&guard.reason),
                guard.observations,
                guard.ci_observations
            ));
        }
    }

    if !collection.sources.is_empty() {
        out.push_str("\n## Sources\n\n");
        out.push_str("| Source | Profile | Executed | Passed | Guard |\n");
        out.push_str("| --- | --- | ---: | ---: | --- |\n");
        for source in &collection.sources {
            out.push_str(&format!(
                "| `{}` | `{}` | {} | {} | `{}` |\n",
                md_cell(&source.path),
                md_cell(&source.profile),
                source.executed,
                source.passed,
                md_cell(&source.guard_reason)
            ));
        }
    }

    out
}

#[cfg(test)]
fn proof_execution_observation(
    summary: &Value,
    manifest: &Value,
) -> Result<ProofExecutionObservation> {
    proof_execution_observation_with_artifact_root(summary, manifest, None)
}

fn executor_text(summary: &Value, path: &str) -> Result<String> {
    expect_string(
        field(summary, path, "executor summary")?,
        path,
        "executor summary",
    )
}

fn executor_flag(summary: &Value, path: &str) -> Result<bool> {
    expect_bool(
        field(summary, path, "executor summary")?,
        path,
        "executor summary",
    )
}

fn executor_count(summary: &Value, path: &str) -> Result<usize> {
    expect_usize(
        field(summary, path, "executor summary")?,
        path,
        "executor summary",
    )
}

fn executor_paths(summary: &Value, path: &str) -> Result<Vec<String>> {
    expect_string_array(
        field(summary, path, "executor summary")?,
        path,
        "executor summary",
    )
}

fn proof_execution_observation_with_artifact_root(
    summary: &Value,
    manifest: &Value,
    artifact_root: Option<&Path>,
) -> Result<ProofExecutionObservation> {
    let report = check_executor_pair(summary, manifest, VerificationMode::Execution)?;
    let entries = expect_array(
        field(summary, "entries", "executor summary")?,
        "entries",
        "executor summary",
    )?;
    let scopes = entries
        .iter()
        .map(observation_scope)
        .collect::<Result<Vec<_>>>()?;
    let artifacts = scopes
        .iter()
        .filter(|scope| scope.artifact_path.is_some())
        .count();

    let mut observation = ProofExecutionObservation {
        schema: OBSERVATION_SCHEMA.to_string(),
        status: executor_text(summary, "status")?,
        execution_status: report.execution_status,
        profile: executor_text(summary, "profile")?,
        base: executor_text(summary, "base")?,
        head: executor_text(summary, "head")?,
        family: executor_text(summary, "family")?,
        required: executor_flag(summary, "required")?,
        ok: executor_flag(summary, "ok")?,
        execution_guard: ProofExecutionObservationGuard {
            enabled: executor_flag(summary, "execution_guard.enabled")?,
            ci: executor_flag(summary, "execution_guard.ci")?,
            reason: report.guard_reason,
        },
        counts: ProofExecutionObservationCounts {
            selected: report.selected,
            executed: report.executed,
            passed: executor_count(summary, "counts.passed")?,
            failed: executor_count(summary, "counts.failed")?,
            artifacts,
        },
        scopes,
        changed_files: executor_paths(summary, "changed_files")?,
        unknown_files: executor_paths(summary, "unknown_files")?,
    };
    // Check the recorded command and path together before resolving downloaded files.
    validate_observation(&observation)?;
    for (index, scope) in observation.scopes.iter().enumerate() {
        validate_executed_artifact_path(index, scope, artifact_root)?;
    }
    observation.scopes.sort_by(|left, right| {
        (&left.name, &left.kind, &left.command).cmp(&(&right.name, &right.kind, &right.command))
    });
    Ok(observation)
}

fn proof_execution_observation_collection(
    paths: &[PathBuf],
    source_runs_path: Option<&Path>,
    source_runs: Option<&[ProofExecutorSourceRun]>,
) -> Result<ProofExecutionObservationCollection> {
    if paths.is_empty() {
        bail!("at least one --observation path is required");
    }

    let observations = paths
        .iter()
        .map(|path| read_sourced_observation(path))
        .collect::<Result<Vec<_>>>()?;

    Ok(summarize_observations(
        &observations,
        source_runs_path,
        source_runs,
    ))
}

fn validate_observation_collection_thresholds(
    collection: &ProofExecutionObservationCollection,
    args: &ProofExecutionObservationsSummaryArgs,
) -> Result<()> {
    validate_minimum(
        "--min-observations",
        "observation(s)",
        collection.counts.observations,
        args.min_observations,
    )?;
    validate_minimum(
        "--min-executed",
        "executed command(s)",
        collection.counts.executed,
        args.min_executed,
    )?;
    validate_minimum(
        "--min-scopes",
        "scope(s)",
        collection.scopes.len(),
        args.min_scopes,
    )?;
    validate_minimum(
        "--min-artifacts",
        "artifact(s)",
        collection.counts.artifacts,
        args.min_artifacts,
    )?;
    validate_minimum(
        "--min-passing-collector-runs",
        "passing collector run(s)",
        collector_run_count_for_threshold(args)?,
        args.min_passing_collector_runs,
    )
}

fn collector_run_count_for_threshold(
    args: &ProofExecutionObservationsSummaryArgs,
) -> Result<usize> {
    if args.min_passing_collector_runs == 0 {
        return Ok(0);
    }

    let Some(path) = &args.collector_runs_json else {
        bail!("--min-passing-collector-runs requires --collector-runs-json");
    };

    Ok(read_collector_runs(path)?.len())
}

fn validate_minimum(flag: &str, display_label: &str, actual: usize, required: usize) -> Result<()> {
    if actual < required {
        bail!(
            "proof executor observation collection has {actual} {display_label}, below {flag} {required}"
        );
    }

    Ok(())
}

fn render_observation_collection_markdown(
    collection: &ProofExecutionObservationCollection,
    args: &ProofExecutionObservationsSummaryArgs,
) -> String {
    let mut out = String::new();
    out.push_str("# Proof Executor Observation Collection\n\n");
    out.push_str("| Metric | Count |\n");
    out.push_str("| --- | ---: |\n");
    push_count_row(&mut out, "Observations", collection.counts.observations);
    push_count_row(&mut out, "Selected commands", collection.counts.selected);
    push_count_row(&mut out, "Executed commands", collection.counts.executed);
    push_count_row(&mut out, "Passed commands", collection.counts.passed);
    push_count_row(&mut out, "Failed commands", collection.counts.failed);
    push_count_row(&mut out, "Artifacts", collection.counts.artifacts);
    push_count_row(&mut out, "Distinct scopes", collection.scopes.len());

    if let Some(window) = &collection.window {
        out.push_str("\n## Observation Window\n\n");
        out.push_str(&format!("Source: `{}`\n\n", md_cell(&window.source)));
        out.push_str("| Metric | Count |\n");
        out.push_str("| --- | ---: |\n");
        push_count_row(
            &mut out,
            "Expected successful executor runs",
            window.expected_runs,
        );
        push_count_row(
            &mut out,
            "Observed runs with artifacts",
            window.observed_runs,
        );
        push_count_row(&mut out, "Missing runs", window.missing_runs);
        push_count_row(
            &mut out,
            "Unmatched observation artifacts",
            window.unmatched_observations,
        );

        if !window.missing.is_empty() {
            out.push_str("\n| Missing run | Branch | Created | URL |\n");
            out.push_str("| ---: | --- | --- | --- |\n");
            for run in &window.missing {
                out.push_str(&format!(
                    "| {} | `{}` | `{}` | {} |\n",
                    run.database_id,
                    md_cell(run.head_branch.as_deref().unwrap_or("")),
                    md_cell(run.created_at.as_deref().unwrap_or("")),
                    md_cell(run.url.as_deref().unwrap_or(""))
                ));
            }
        }
    }

    out.push_str("\n## Thresholds\n\n");
    out.push_str("| Threshold | Required | Actual | Status |\n");
    out.push_str("| --- | ---: | ---: | --- |\n");
    push_threshold_row(
        &mut out,
        "Observations",
        args.min_observations,
        collection.counts.observations,
    );
    push_threshold_row(
        &mut out,
        "Executed commands",
        args.min_executed,
        collection.counts.executed,
    );
    push_threshold_row(
        &mut out,
        "Distinct scopes",
        args.min_scopes,
        collection.scopes.len(),
    );
    push_threshold_row(
        &mut out,
        "Artifacts",
        args.min_artifacts,
        collection.counts.artifacts,
    );
    if let Some(collector_runs_json) = &args.collector_runs_json {
        let passing_collector_runs = read_collector_runs(collector_runs_json)
            .map(|runs| runs.len())
            .unwrap_or(0);
        push_threshold_row(
            &mut out,
            "Passing collector runs",
            args.min_passing_collector_runs,
            passing_collector_runs,
        );
    }

    if !collection.families.is_empty() {
        out.push_str("\n## Families\n\n");
        out.push_str("| Family | Observations | Executed | Artifacts |\n");
        out.push_str("| --- | ---: | ---: | ---: |\n");
        for family in &collection.families {
            out.push_str(&format!(
                "| `{}` | {} | {} | {} |\n",
                md_cell(&family.family),
                family.observations,
                family.executed,
                family.artifacts
            ));
        }
    }

    if !collection.scopes.is_empty() {
        out.push_str("\n## Scopes\n\n");
        out.push_str("| Scope | Kind | Family | Observations | Executed | Artifacts |\n");
        out.push_str("| --- | --- | --- | ---: | ---: | ---: |\n");
        for scope in &collection.scopes {
            out.push_str(&format!(
                "| `{}` | `{}` | `{}` | {} | {} | {} |\n",
                md_cell(&scope.name),
                md_cell(&scope.kind),
                md_cell(&scope.family),
                scope.observations,
                scope.executed,
                scope.artifacts
            ));
        }
    }

    if !collection.sources.is_empty() {
        out.push_str("\n## Sources\n\n");
        out.push_str("| Source | Family | Executed | Artifacts | Guard |\n");
        out.push_str("| --- | --- | ---: | ---: | --- |\n");
        for source in &collection.sources {
            out.push_str(&format!(
                "| `{}` | `{}` | {} | {} | `{}` |\n",
                md_cell(&source.path),
                md_cell(&source.family),
                source.executed,
                source.artifacts,
                md_cell(&source.guard_reason)
            ));
        }
    }

    out
}

fn push_count_row(out: &mut String, label: &str, count: usize) {
    out.push_str(&format!("| {label} | {count} |\n"));
}

fn push_threshold_row(out: &mut String, label: &str, required: usize, actual: usize) {
    let status = if actual >= required { "ok" } else { "below" };
    out.push_str(&format!("| {label} | {required} | {actual} | {status} |\n"));
}

fn md_cell(value: &str) -> String {
    value.replace('|', "\\|")
}

fn collect_observation_paths(args: &ProofExecutionObservationsSummaryArgs) -> Result<Vec<PathBuf>> {
    let mut paths = BTreeSet::new();

    if args.observations.is_empty() && args.observation_dirs.is_empty() {
        paths.insert(PathBuf::from(
            "target/proof/proof-executor-observation.json",
        ));
    }

    paths.extend(args.observations.iter().cloned());
    for dir in &args.observation_dirs {
        collect_observation_paths_from_dir(dir, &mut paths)?;
    }

    if paths.is_empty() {
        bail!("no proof executor observation artifacts found");
    }

    Ok(paths.into_iter().collect())
}

fn collect_observation_paths_from_dir(dir: &Path, paths: &mut BTreeSet<PathBuf>) -> Result<()> {
    if !dir.is_dir() {
        bail!(
            "observation directory `{}` is not a directory",
            dir.display()
        );
    }

    for entry in WalkDir::new(dir) {
        let entry = entry
            .with_context(|| format!("failed to scan observation directory `{}`", dir.display()))?;
        if entry.file_type().is_file()
            && entry.file_name().to_string_lossy() == "proof-executor-observation.json"
        {
            paths.insert(entry.path().to_path_buf());
        }
    }

    Ok(())
}

fn collect_proof_run_observation_paths(
    args: &ProofRunObservationsSummaryArgs,
) -> Result<Vec<PathBuf>> {
    let mut paths = BTreeSet::new();

    if args.observations.is_empty() && args.observation_dirs.is_empty() {
        paths.insert(PathBuf::from("target/proof-run/proof-run-observation.json"));
    }

    paths.extend(args.observations.iter().cloned());
    for dir in &args.observation_dirs {
        collect_proof_run_observation_paths_from_dir(dir, &mut paths)?;
    }

    if paths.is_empty() {
        bail!("no proof run observation artifacts found");
    }

    Ok(paths.into_iter().collect())
}

fn collect_proof_run_observation_paths_from_dir(
    dir: &Path,
    paths: &mut BTreeSet<PathBuf>,
) -> Result<()> {
    if !dir.is_dir() {
        bail!(
            "observation directory `{}` is not a directory",
            dir.display()
        );
    }

    for entry in WalkDir::new(dir) {
        let entry = entry
            .with_context(|| format!("failed to scan observation directory `{}`", dir.display()))?;
        if entry.file_type().is_file()
            && entry.file_name().to_string_lossy() == "proof-run-observation.json"
        {
            paths.insert(entry.path().to_path_buf());
        }
    }

    Ok(())
}

fn read_sourced_proof_run_observation(path: &Path) -> Result<SourcedProofRunObservation> {
    let value = read_json(path, "proof run observation")?;
    let observation = read_proof_run_observation_value(&value)
        .with_context(|| format!("invalid proof run observation `{}`", path.display()))?;
    Ok(SourcedProofRunObservation {
        path: path.to_path_buf(),
        observation,
    })
}

fn read_sourced_observation(path: &Path) -> Result<SourcedProofExecutionObservation> {
    let value = read_json(path, "proof executor observation")?;
    let observation = read_observation_value(&value)
        .with_context(|| format!("invalid proof executor observation `{}`", path.display()))?;
    Ok(SourcedProofExecutionObservation {
        path: path.to_path_buf(),
        observation,
    })
}

fn read_collector_runs(path: &Path) -> Result<Vec<ProofExecutorPromotionCollectorRun>> {
    Ok(read_github_runs(path, "collector runs")?
        .into_iter()
        .map(|run| ProofExecutorPromotionCollectorRun {
            database_id: run.database_id,
            event: run.event,
            head_branch: run.head_branch,
            head_sha: run.head_sha,
            created_at: run.created_at,
            url: run.url,
        })
        .collect())
}

fn read_source_runs(path: &Path) -> Result<Vec<ProofExecutorSourceRun>> {
    Ok(read_github_runs(path, "source runs")?
        .into_iter()
        .map(|run| ProofExecutorSourceRun {
            database_id: run.database_id,
            event: run.event,
            head_branch: run.head_branch,
            head_sha: run.head_sha,
            created_at: run.created_at,
            url: run.url,
        })
        .collect())
}

fn read_github_runs(path: &Path, label: &str) -> Result<Vec<GithubRun>> {
    let raw = fs::read_to_string(path)
        .with_context(|| format!("failed to read {label} `{}`", path.display()))?;
    serde_json::from_str(&raw)
        .with_context(|| format!("failed to parse {label} `{}`", path.display()))
}

fn proof_executor_promotion_readiness(
    collection: &ProofExecutionObservationCollection,
    args: &ProofExecutionObservationsSummaryArgs,
) -> Result<ProofExecutorPromotionReadiness> {
    let Some(collector_runs_json) = &args.collector_runs_json else {
        bail!("--promotion-readiness requires --collector-runs-json");
    };
    let collector_runs = read_collector_runs(collector_runs_json)?;

    validate_minimum(
        "--min-passing-collector-runs",
        "passing collector run(s)",
        collector_runs.len(),
        args.min_passing_collector_runs,
    )?;

    Ok(ProofExecutorPromotionReadiness {
        schema: PROMOTION_READINESS_SCHEMA.to_string(),
        ok: true,
        thresholds: ProofExecutorPromotionReadinessThresholds {
            min_observations: args.min_observations,
            min_executed: args.min_executed,
            min_scopes: args.min_scopes,
            min_artifacts: args.min_artifacts,
            min_passing_collector_runs: args.min_passing_collector_runs,
        },
        actuals: ProofExecutorPromotionReadinessActuals {
            observations: collection.counts.observations,
            executed: collection.counts.executed,
            scopes: collection.scopes.len(),
            artifacts: collection.counts.artifacts,
            passing_collector_runs: collector_runs.len(),
        },
        collector_runs,
    })
}

fn read_proof_run_observation_value(value: &Value) -> Result<ProofRunObservation> {
    let observation: ProofRunObservation =
        serde_json::from_value(value.clone()).context("proof run observation shape is invalid")?;
    validate_proof_run_observation(&observation)?;
    Ok(observation)
}

fn require_run_text(field: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        bail!("proof run {field} must not be blank");
    }
    Ok(())
}

fn validate_proof_run_observation(observation: &ProofRunObservation) -> Result<()> {
    if observation.schema != PROOF_RUN_OBSERVATION_SCHEMA {
        bail!(
            "proof run observation schema must be `{PROOF_RUN_OBSERVATION_SCHEMA}`, got `{}`",
            observation.schema
        );
    }
    if observation.status != "passed" {
        bail!(
            "proof run observation status must be `passed`, got `{}`",
            observation.status
        );
    }
    if observation.execution_status != "executed" {
        bail!(
            "proof run observation execution_status must be `executed`, got `{}`",
            observation.execution_status
        );
    }
    if !observation.ok {
        bail!("proof run observation must have ok=true");
    }
    if !observation.execution_guard.enabled {
        bail!("proof run observation guard must be enabled");
    }
    let guard = &observation.execution_guard;
    if guard.reason != super::proof_plan::proof_run_enabled_reason(guard.ci) {
        bail!("proof run observation guard reason disagrees with the recorded context");
    }
    require_run_text("profile", &observation.profile)?;
    require_run_text("base", &observation.base)?;
    require_run_text("head", &observation.head)?;
    let planned_total = observation
        .counts
        .required_planned
        .checked_add(observation.counts.advisory_skipped)
        .context("proof run observation command count overflow")?;
    if observation.counts.commands_total != planned_total {
        bail!(
            "proof run observation command count drift: {} total != {} required + {} advisory",
            observation.counts.commands_total,
            observation.counts.required_planned,
            observation.counts.advisory_skipped
        );
    }
    if observation.counts.failed != 0 {
        bail!(
            "proof run observation reports {} failed command(s)",
            observation.counts.failed
        );
    }
    if observation.counts.required_planned != observation.counts.executed {
        bail!(
            "proof run observation required/executed drift: {} required != {} executed",
            observation.counts.required_planned,
            observation.counts.executed
        );
    }
    if observation.counts.executed != observation.counts.passed {
        bail!(
            "proof run observation executed/passed drift: {} executed != {} passed",
            observation.counts.executed,
            observation.counts.passed
        );
    }
    if observation.scopes.len() != observation.counts.required_planned {
        bail!(
            "proof run observation has {} scope row(s) for {} required command(s)",
            observation.scopes.len(),
            observation.counts.required_planned
        );
    }
    if !observation.unknown_files.is_empty() {
        bail!(
            "proof run observation reports {} unknown file(s)",
            observation.unknown_files.len()
        );
    }
    // The plan deduplicates (scope, kind, required, command). Every row here
    // is required. The same command can legitimately cover several scopes.
    let mut seen = BTreeSet::new();
    for scope in &observation.scopes {
        if !seen.insert((&scope.name, &scope.kind, &scope.command)) {
            bail!(
                "proof run observation repeats a command in scope `{}`",
                scope.name
            );
        }
        require_run_text("scope", &scope.name)?;
        require_run_text("kind", &scope.kind)?;
        require_run_text("command", &scope.command)?;
        if scope.status != "passed" {
            bail!(
                "proof run observation scope `{}` status must be `passed`, got `{}`",
                scope.name,
                scope.status
            );
        }
        if scope.exit_code != Some(0) {
            bail!(
                "proof run observation scope `{}` exit_code must be 0, got {:?}",
                scope.name,
                scope.exit_code
            );
        }
    }

    Ok(())
}

fn read_observation_value(value: &Value) -> Result<ProofExecutionObservation> {
    let observation: ProofExecutionObservation = serde_json::from_value(value.clone())
        .context("proof executor observation shape is invalid")?;
    validate_observation(&observation)?;
    Ok(observation)
}

fn validate_observation(observation: &ProofExecutionObservation) -> Result<()> {
    if observation.schema != OBSERVATION_SCHEMA {
        bail!(
            "proof executor observation schema must be `{OBSERVATION_SCHEMA}`, got `{}`",
            observation.schema
        );
    }
    if observation.status != "passed" {
        bail!(
            "proof executor observation status must be `passed`, got `{}`",
            observation.status
        );
    }
    if observation.execution_status != "executed" {
        bail!(
            "proof executor observation execution_status must be `executed`, got `{}`",
            observation.execution_status
        );
    }
    if !observation.ok {
        bail!("proof executor observation must have ok=true");
    }
    if observation.required {
        bail!("proof executor observation collection only accepts non-required executor evidence");
    }
    let guard = &observation.execution_guard;
    if !guard.enabled {
        bail!("proof executor observation guard must be enabled");
    }
    if guard.reason != super::proof_plan::proof_executor_enabled_reason(guard.ci) {
        bail!("proof executor observation guard reason does not match the recorded context");
    }
    let empty_plan = observation.scopes.is_empty() && observation.changed_files.is_empty();
    match observation.profile.as_str() {
        "affected" => {}
        "fast" | "deep" | "release" if empty_plan => {}
        _ => bail!("executor profile is invalid for its changed files or coverage selection"),
    }
    if observation.base.trim().is_empty() || observation.head.trim().is_empty() {
        bail!("proof executor observation base and head must not be blank");
    }
    if observation.family != "coverage" {
        bail!("proof executor observation family must be `coverage`");
    }
    if !observation.unknown_files.is_empty() {
        bail!(
            "proof executor observation reports {} unknown file(s)",
            observation.unknown_files.len()
        );
    }
    validate_executor_counts(observation)?;
    validate_coverage_scopes(observation)
}

fn validate_executor_counts(observation: &ProofExecutionObservation) -> Result<()> {
    if observation.counts.failed != 0 {
        bail!(
            "proof executor observation reports {} failed command(s)",
            observation.counts.failed
        );
    }
    if observation.counts.selected != observation.counts.executed {
        bail!(
            "proof executor observation selected/executed drift: {} selected != {} executed",
            observation.counts.selected,
            observation.counts.executed
        );
    }
    if observation.counts.executed != observation.counts.passed {
        bail!(
            "proof executor observation executed/passed drift: {} executed != {} passed",
            observation.counts.executed,
            observation.counts.passed
        );
    }
    if observation.scopes.len() != observation.counts.selected {
        bail!(
            "proof executor observation has {} scope row(s) for {} selected command(s)",
            observation.scopes.len(),
            observation.counts.selected
        );
    }
    let artifact_count = observation
        .scopes
        .iter()
        .filter(|scope| scope.artifact_path.is_some())
        .count();
    if artifact_count != observation.counts.artifacts {
        bail!(
            "proof executor observation artifact count drift: {} scope artifact(s) != {} counted artifact(s)",
            artifact_count,
            observation.counts.artifacts
        );
    }
    Ok(())
}

fn validate_coverage_scopes(observation: &ProofExecutionObservation) -> Result<()> {
    let mut seen_scopes = BTreeSet::new();
    let mut seen_outputs = BTreeSet::new();
    for scope in &observation.scopes {
        if scope.kind != observation.family || scope.name.trim().is_empty() {
            bail!("proof executor observation needs a named scope for the selected family");
        }
        if !seen_scopes.insert(&scope.name) {
            bail!(
                "proof executor observation repeats coverage scope `{}`",
                scope.name
            );
        }
        let path = super::proof_plan::coverage_output_path(&scope.name);
        if scope.artifact_path.as_deref() != Some(path.as_str())
            || !seen_outputs.insert(&scope.artifact_path)
        {
            bail!(
                "proof executor observation needs a distinct coverage output for scope `{}`",
                scope.name
            );
        }
        validate_coverage_command(scope, &path)?;
        if scope.status != "passed" {
            bail!(
                "proof executor observation scope `{}` status must be `passed`, got `{}`",
                scope.name,
                scope.status
            );
        }
        if scope.exit_code != Some(0) {
            bail!(
                "proof executor observation scope `{}` exit_code must be 0, got {:?}",
                scope.name,
                scope.exit_code
            );
        }
    }

    Ok(())
}

fn validate_coverage_command(scope: &ProofExecutionObservationScope, path: &str) -> Result<()> {
    let suffix = format!(" --lcov --output-path {path}");
    let command = scope.command.trim_end().strip_suffix(&suffix);
    if command.is_none_or(|prefix| {
        prefix.trim().is_empty()
            || prefix
                .split_whitespace()
                .any(|arg| arg == "--output-path" || arg.starts_with("--output-path="))
    }) {
        bail!(
            "proof executor observation command output disagrees with coverage scope `{}`",
            scope.name
        );
    }
    Ok(())
}

fn summarize_proof_run_observations(
    observations: &[SourcedProofRunObservation],
    source_runs_path: Option<&Path>,
    source_runs: Option<&[ProofExecutorSourceRun]>,
) -> Result<ProofRunObservationCollection> {
    let mut counts = ProofRunObservationCollectionCounts {
        observations: observations.len(),
        ..ProofRunObservationCollectionCounts::default()
    };
    let mut profiles = BTreeMap::<String, ProofRunProfileAccumulator>::new();
    let mut scopes = BTreeMap::<(String, String), ProofRunScopeAccumulator>::new();
    let mut guards = BTreeMap::<String, ProofRunGuardAccumulator>::new();
    let mut sources = Vec::new();

    for sourced in observations {
        let observation = &sourced.observation;
        // Validated subtotals and each profile's counts are bounded by this sum.
        counts.commands_total = counts
            .commands_total
            .checked_add(observation.counts.commands_total)
            .context("proof run collection command count overflow")?;
        counts.required_planned += observation.counts.required_planned;
        counts.advisory_skipped += observation.counts.advisory_skipped;
        counts.executed += observation.counts.executed;
        counts.passed += observation.counts.passed;
        counts.failed += observation.counts.failed;
        counts.unknown_files += observation.unknown_files.len();

        let profile = profiles.entry(observation.profile.clone()).or_default();
        profile.observations += 1;
        profile.required_planned += observation.counts.required_planned;
        profile.executed += observation.counts.executed;
        profile.passed += observation.counts.passed;
        profile.failed += observation.counts.failed;

        let guard = guards
            .entry(observation.execution_guard.reason.clone())
            .or_default();
        guard.observations += 1;
        if observation.execution_guard.ci {
            guard.ci_observations += 1;
        }

        for scope in &observation.scopes {
            let key = (scope.name.clone(), scope.kind.clone());
            let entry = scopes.entry(key).or_default();
            entry.observations += 1;
            entry.executed += 1;
        }

        sources.push(ProofRunObservationSourceSummary {
            path: normalize_path(&sourced.path),
            status: observation.status.clone(),
            execution_status: observation.execution_status.clone(),
            profile: observation.profile.clone(),
            base: observation.base.clone(),
            head: observation.head.clone(),
            guard_reason: observation.execution_guard.reason.clone(),
            commands_total: observation.counts.commands_total,
            required_planned: observation.counts.required_planned,
            executed: observation.counts.executed,
            passed: observation.counts.passed,
            failed: observation.counts.failed,
        });
    }

    sources.sort_by(|left, right| left.path.cmp(&right.path));

    Ok(ProofRunObservationCollection {
        schema: PROOF_RUN_OBSERVATION_COLLECTION_SCHEMA.to_string(),
        ok: true,
        counts,
        window: source_runs
            .zip(source_runs_path)
            .map(|(runs, path)| proof_run_observation_window(path, runs, observations)),
        profiles: profiles
            .into_iter()
            .map(|(profile, entry)| ProofRunObservationProfileSummary {
                profile,
                observations: entry.observations,
                required_planned: entry.required_planned,
                executed: entry.executed,
                passed: entry.passed,
                failed: entry.failed,
            })
            .collect(),
        scopes: scopes
            .into_iter()
            .map(|((name, kind), entry)| ProofRunObservationScopeSummary {
                name,
                kind,
                observations: entry.observations,
                executed: entry.executed,
            })
            .collect(),
        guards: guards
            .into_iter()
            .map(|(reason, entry)| ProofRunObservationGuardSummary {
                reason,
                observations: entry.observations,
                ci_observations: entry.ci_observations,
            })
            .collect(),
        sources,
    })
}

fn proof_run_observation_window(
    source_runs_path: &Path,
    source_runs: &[ProofExecutorSourceRun],
    observations: &[SourcedProofRunObservation],
) -> ProofRunObservationWindow {
    let mut observed = BTreeSet::new();
    let mut unmatched_observations = 0;

    for sourced in observations {
        if let Some(run_id) = source_runs
            .iter()
            .map(|run| run.database_id)
            .find(|run_id| path_contains_component(&sourced.path, &run_id.to_string()))
        {
            observed.insert(run_id);
        } else {
            unmatched_observations += 1;
        }
    }

    let missing = source_runs
        .iter()
        .filter(|run| !observed.contains(&run.database_id))
        .cloned()
        .collect::<Vec<_>>();

    ProofRunObservationWindow {
        source: normalize_path(source_runs_path),
        expected_runs: source_runs.len(),
        observed_runs: observed.len(),
        missing_runs: missing.len(),
        unmatched_observations,
        missing,
    }
}

fn summarize_observations(
    observations: &[SourcedProofExecutionObservation],
    source_runs_path: Option<&Path>,
    source_runs: Option<&[ProofExecutorSourceRun]>,
) -> ProofExecutionObservationCollection {
    let mut counts = ProofExecutionObservationCollectionCounts {
        observations: observations.len(),
        ..ProofExecutionObservationCollectionCounts::default()
    };
    let mut families = BTreeMap::<String, FamilyAccumulator>::new();
    let mut scopes = BTreeMap::<(String, String, String), ScopeAccumulator>::new();
    let mut sources = Vec::new();

    for sourced in observations {
        let observation = &sourced.observation;
        counts.selected += observation.counts.selected;
        counts.executed += observation.counts.executed;
        counts.passed += observation.counts.passed;
        counts.failed += observation.counts.failed;
        counts.artifacts += observation.counts.artifacts;

        let family = families.entry(observation.family.clone()).or_default();
        family.observations += 1;
        family.selected += observation.counts.selected;
        family.executed += observation.counts.executed;
        family.passed += observation.counts.passed;
        family.artifacts += observation.counts.artifacts;

        for scope in &observation.scopes {
            let key = (
                scope.name.clone(),
                scope.kind.clone(),
                observation.family.clone(),
            );
            let entry = scopes.entry(key).or_default();
            entry.observations += 1;
            entry.executed += 1;
            if scope.artifact_path.is_some() {
                entry.artifacts += 1;
            }
        }

        sources.push(ProofExecutionObservationSourceSummary {
            path: normalize_path(&sourced.path),
            status: observation.status.clone(),
            execution_status: observation.execution_status.clone(),
            profile: observation.profile.clone(),
            base: observation.base.clone(),
            head: observation.head.clone(),
            family: observation.family.clone(),
            guard_reason: observation.execution_guard.reason.clone(),
            selected: observation.counts.selected,
            executed: observation.counts.executed,
            passed: observation.counts.passed,
            artifacts: observation.counts.artifacts,
        });
    }

    sources.sort_by(|left, right| left.path.cmp(&right.path));

    ProofExecutionObservationCollection {
        schema: OBSERVATION_COLLECTION_SCHEMA.to_string(),
        ok: true,
        counts,
        window: source_runs
            .zip(source_runs_path)
            .map(|(runs, path)| observation_window(path, runs, observations)),
        families: families
            .into_iter()
            .map(|(family, entry)| ProofExecutionObservationFamilySummary {
                family,
                observations: entry.observations,
                selected: entry.selected,
                executed: entry.executed,
                passed: entry.passed,
                artifacts: entry.artifacts,
            })
            .collect(),
        scopes: scopes
            .into_iter()
            .map(
                |((name, kind, family), entry)| ProofExecutionObservationScopeSummary {
                    name,
                    kind,
                    family,
                    observations: entry.observations,
                    executed: entry.executed,
                    artifacts: entry.artifacts,
                },
            )
            .collect(),
        sources,
    }
}

fn observation_window(
    source_runs_path: &Path,
    source_runs: &[ProofExecutorSourceRun],
    observations: &[SourcedProofExecutionObservation],
) -> ProofExecutionObservationWindow {
    let mut observed = BTreeSet::new();
    let mut unmatched_observations = 0;

    for sourced in observations {
        if let Some(run_id) = source_runs
            .iter()
            .map(|run| run.database_id)
            .find(|run_id| path_contains_component(&sourced.path, &run_id.to_string()))
        {
            observed.insert(run_id);
        } else {
            unmatched_observations += 1;
        }
    }

    let missing = source_runs
        .iter()
        .filter(|run| !observed.contains(&run.database_id))
        .cloned()
        .collect::<Vec<_>>();

    ProofExecutionObservationWindow {
        source: normalize_path(source_runs_path),
        expected_runs: source_runs.len(),
        observed_runs: observed.len(),
        missing_runs: missing.len(),
        unmatched_observations,
        missing,
    }
}

fn path_contains_component(path: &Path, component: &str) -> bool {
    path.components()
        .any(|path_component| path_component.as_os_str().to_string_lossy() == component)
}

fn normalize_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn observation_scope(entry: &Value) -> Result<ProofExecutionObservationScope> {
    Ok(ProofExecutionObservationScope {
        name: expect_string(
            field(entry, "scope", "executor summary entry")?,
            "scope",
            "executor summary entry",
        )?,
        kind: expect_string(
            field(entry, "kind", "executor summary entry")?,
            "kind",
            "executor summary entry",
        )?,
        command: expect_string(
            field(entry, "command", "executor summary entry")?,
            "command",
            "executor summary entry",
        )?,
        artifact_path: expect_optional_string(
            field(entry, "artifact_path", "executor summary entry")?,
            "artifact_path",
            "executor summary entry",
        )?,
        status: expect_string(
            field(entry, "status", "executor summary entry")?,
            "status",
            "executor summary entry",
        )?,
        exit_code: expect_optional_i64(
            field(entry, "exit_code", "executor summary entry")?,
            "exit_code",
            "executor summary entry",
        )?,
    })
}

fn validate_executor_artifacts(
    summary: &Value,
    manifest: &Value,
    mode: VerificationMode,
) -> Result<ProofArtifactsReport> {
    validate_executor_artifacts_with_artifact_root(summary, manifest, mode, None)
}

fn validate_executor_artifacts_with_artifact_root(
    summary: &Value,
    manifest: &Value,
    mode: VerificationMode,
    artifact_root: Option<&Path>,
) -> Result<ProofArtifactsReport> {
    match mode {
        VerificationMode::NoExecution => check_executor_pair(summary, manifest, mode),
        VerificationMode::Execution => {
            // Only accept a pair if the observation writer and collector can also use it.
            let observation =
                proof_execution_observation_with_artifact_root(summary, manifest, artifact_root)?;
            Ok(ProofArtifactsReport {
                selected: observation.counts.selected,
                executed: observation.counts.executed,
                execution_status: observation.execution_status,
                guard_reason: observation.execution_guard.reason,
            })
        }
    }
}

fn check_executor_pair(
    summary: &Value,
    manifest: &Value,
    mode: VerificationMode,
) -> Result<ProofArtifactsReport> {
    expect_schema(summary, SUMMARY_SCHEMA, "executor summary")?;
    expect_schema(manifest, MANIFEST_SCHEMA, "executor manifest")?;

    for field in SHARED_FIELDS {
        expect_equal(summary, manifest, field)?;
    }

    let execution_status = executor_text(summary, "execution_status")?;
    let guard_enabled = executor_flag(summary, "execution_guard.enabled")?;

    let (summary_selected, summary_executed) = executor_selection(summary, manifest)?;
    let entries = expect_array(
        field(summary, "entries", "executor summary")?,
        "entries",
        "executor summary",
    )?;
    let commands = expect_array(
        field(manifest, "commands", "executor manifest")?,
        "commands",
        "executor manifest",
    )?;
    if entries.len() != summary_selected {
        bail!(
            "executor summary entries length {} does not match selected count {summary_selected}",
            entries.len()
        );
    }
    if commands.len() != summary_selected {
        bail!(
            "executor manifest commands length {} does not match selected count {summary_selected}",
            commands.len()
        );
    }

    for (index, (entry, command)) in entries.iter().zip(commands.iter()).enumerate() {
        validate_command_entry(index, entry, command)?;
        if matches!(mode, VerificationMode::Execution) {
            validate_executed_command(index, command)?;
        }
    }

    validate_execution_state(
        summary,
        entries,
        mode,
        ExecutionStateContext {
            execution_status: &execution_status,
            guard_enabled,
            selected: summary_selected,
            executed: summary_executed,
        },
    )?;

    if matches!(mode, VerificationMode::Execution) {
        validate_executor_fields(summary, manifest, summary_selected)?;
    }
    let guard_reason = executor_text(summary, "execution_guard.reason")?;

    Ok(ProofArtifactsReport {
        selected: summary_selected,
        executed: summary_executed,
        execution_status,
        guard_reason,
    })
}

fn executor_selection(summary: &Value, manifest: &Value) -> Result<(usize, usize)> {
    let summary_selected = executor_count(summary, "counts.selected")?;
    let summary_executed = executor_count(summary, "counts.executed")?;
    let manifest_selected = expect_usize(
        field(manifest, "selection.selected", "executor manifest")?,
        "selection.selected",
        "executor manifest",
    )?;
    let manifest_executed = expect_usize(
        field(manifest, "selection.executed", "executor manifest")?,
        "selection.executed",
        "executor manifest",
    )?;

    if summary_selected != manifest_selected {
        bail!(
            "executor artifact mismatch at selected count: summary {summary_selected} != manifest {manifest_selected}"
        );
    }
    if summary_executed != manifest_executed {
        bail!(
            "executor artifact mismatch at executed count: summary {summary_executed} != manifest {manifest_executed}"
        );
    }

    expect_string_value(
        field(manifest, "selection.source", "executor manifest")?,
        "proof_plan",
        "selection.source",
        "executor manifest",
    )?;
    expect_bool_value(
        field(manifest, "selection.required_included", "executor manifest")?,
        false,
        "selection.required_included",
        "executor manifest",
    )?;

    Ok((summary_selected, summary_executed))
}

// The compact observation omits the opt-ins, selection limits and exclusions.
fn validate_executor_fields(summary: &Value, manifest: &Value, selected: usize) -> Result<()> {
    let source = "executor summary";
    if !executor_flag(summary, "execution_guard.required")? {
        bail!("executor summary execution_guard.required must be true");
    }
    expect_string_value(
        field(summary, "execution_guard.ci_execution", source)?,
        "explicit_opt_in",
        "execution_guard.ci_execution",
        source,
    )?;
    let ci = executor_flag(summary, "execution_guard.ci")?;
    let allow_ci = executor_flag(summary, "execution_guard.allow_ci_evidence_execution")?;
    let allow_local = executor_flag(summary, "execution_guard.allow_local_evidence_execution")?;
    let opted_in = if ci { allow_ci } else { allow_local };
    if !opted_in {
        bail!("executor summary has no opt-in for the recorded execution context");
    }

    let planned = executor_count(summary, "counts.family_planned")?;
    let total = executor_count(summary, "counts.commands_total")?;
    if planned.checked_add(executor_count(summary, "counts.non_family_excluded")?) != Some(total) {
        bail!("executor summary family and non-family counts do not match commands_total");
    }
    let required = executor_count(summary, "counts.required_excluded")?;
    let profile = executor_text(summary, "profile")?;
    let expected = super::proof_plan::required_coverage_exclusions(&profile)?;
    if required != expected {
        bail!(
            "{profile} plan excludes {expected} required coverage commands, summary reports {required}"
        );
    }
    let selectable = planned
        .checked_sub(required)
        .context("executor summary excludes more required commands than planned")?;
    let path = "selection.max_dry_run_commands";
    let limit = expect_usize(
        field(manifest, path, "executor manifest")?,
        path,
        "executor manifest",
    )?;
    if limit == 0
        || selected != selectable.min(limit)
        || selected.checked_add(executor_count(summary, "counts.selection_excluded")?)
            != Some(selectable)
    {
        bail!("executor selection does not match the manifest limit and summary exclusions");
    }
    Ok(())
}

fn validate_executed_command(index: usize, command: &Value) -> Result<()> {
    let source = "executor manifest command";
    expect_bool_value(
        field(command, "required", source)?,
        false,
        "required",
        source,
    )?;
    let scope = expect_string(field(command, "scope", source)?, "scope", source)?;
    let kind = expect_string(field(command, "kind", source)?, "kind", source)?;
    let id = super::proof_plan::executor_command_id(index, &scope, &kind);
    expect_string_value(field(command, "id", source)?, &id, "id", source)
}

fn proof_run_observation_scope(entry: &Value) -> Result<ProofRunObservationScope> {
    Ok(ProofRunObservationScope {
        name: expect_string(
            field(entry, "scope", "proof run summary entry")?,
            "scope",
            "proof run summary entry",
        )?,
        kind: expect_string(
            field(entry, "kind", "proof run summary entry")?,
            "kind",
            "proof run summary entry",
        )?,
        command: expect_string(
            field(entry, "command", "proof run summary entry")?,
            "command",
            "proof run summary entry",
        )?,
        status: expect_string(
            field(entry, "status", "proof run summary entry")?,
            "status",
            "proof run summary entry",
        )?,
        exit_code: expect_optional_i64(
            field(entry, "exit_code", "proof run summary entry")?,
            "exit_code",
            "proof run summary entry",
        )?,
    })
}

fn validate_proof_run_summary(summary: &Value) -> Result<ProofRunArtifactsReport> {
    let observation = proof_run_observation(summary)?;
    Ok(ProofRunArtifactsReport {
        executed: observation.counts.executed,
        guard_reason: observation.execution_guard.reason,
    })
}

// The compact format omits execution opt-ins and entry metadata. Check those
// against the original summary before projecting it into an observation.
fn validate_proof_run_fields(summary: &Value) -> Result<()> {
    expect_schema(summary, PROOF_RUN_SUMMARY_SCHEMA, "proof run summary")?;
    expect_string_value(
        field(summary, "status", "proof run summary")?,
        "passed",
        "status",
        "proof run summary",
    )?;
    let guard = |name| {
        expect_bool(
            field(summary, name, "proof run summary")?,
            name,
            "proof run summary",
        )
    };
    if !guard("execution_guard.required")? {
        bail!("proof run summary execution_guard.required must be true");
    }
    let ci = guard("execution_guard.ci")?;
    let allow_ci = guard("execution_guard.allow_ci_required_execution")?;
    let allow_local = guard("execution_guard.allow_local_required_execution")?;
    let opted_in = if ci { allow_ci } else { allow_local };
    if !opted_in {
        bail!("proof run summary has no opt-in for the recorded execution context");
    }
    Ok(())
}

fn validate_execution_state(
    summary: &Value,
    entries: &[Value],
    mode: VerificationMode,
    context: ExecutionStateContext<'_>,
) -> Result<()> {
    match mode {
        VerificationMode::NoExecution => {
            if context.execution_status == "executed" {
                bail!(
                    "executor artifacts report executed commands; use proof-execution-artifacts-check for executed artifacts"
                );
            }
            if context.executed != 0 {
                bail!(
                    "executor artifacts report {} executed command(s); no-execution verifier requires zero",
                    context.executed
                );
            }
        }
        VerificationMode::Execution => {
            expect_string_value(
                field(summary, "mode", "executor summary")?,
                "execute",
                "mode",
                "executor summary",
            )?;
            if context.execution_status != "executed" {
                bail!(
                    "executor artifacts have execution_status `{}`; execution verifier requires `executed`",
                    context.execution_status
                );
            }
            if !context.guard_enabled {
                bail!(
                    "executor artifacts have execution_guard.enabled=false; execution verifier requires explicit opt-in"
                );
            }

            let failed = executor_count(summary, "counts.failed")?;
            if failed != 0 {
                bail!(
                    "executor artifacts report {failed} failed command(s); execution verifier requires zero"
                );
            }

            let skipped = executor_count(summary, "counts.skipped")?;
            let dry_run = executor_count(summary, "counts.dry_run")?;
            let passed = executor_count(summary, "counts.passed")?;
            if skipped != 0 || dry_run != 0 {
                bail!(
                    "executor artifacts report skipped={skipped} dry_run={dry_run}; execution verifier requires executed commands only"
                );
            }
            if context.executed != context.selected {
                bail!(
                    "executor artifacts report {} executed command(s) for {} selected command(s)",
                    context.executed,
                    context.selected
                );
            }
            if passed != context.selected {
                bail!(
                    "executor artifacts report {passed} passed command(s) for {} selected command(s)",
                    context.selected
                );
            }
            expect_string_value(
                field(summary, "status", "executor summary")?,
                "passed",
                "status",
                "executor summary",
            )?;

            for (index, entry) in entries.iter().enumerate() {
                validate_executed_entry(index, entry)?;
            }
        }
    }
    Ok(())
}

fn validate_executed_entry(index: usize, entry: &Value) -> Result<()> {
    let expected_index = index + 1;
    expect_string_value(
        field(entry, "status", "executor summary entry")?,
        "passed",
        "status",
        "executor summary entry",
    )
    .with_context(|| format!("executor summary entry {expected_index} failed status check"))?;
    expect_string_value(
        field(entry, "skip_reason", "executor summary entry")?,
        "",
        "skip_reason",
        "executor summary entry",
    )
    .with_context(|| format!("executor summary entry {expected_index} failed skip check"))?;

    let exit_code = field(entry, "exit_code", "executor summary entry")?;
    if exit_code.as_i64() != Some(0) {
        bail!(
            "executor summary entry {expected_index} exit_code must be 0 for passed execution, got {}",
            render_json(exit_code)
        );
    }
    Ok(())
}

fn validate_proof_run_entry(index: usize, entry: &Value) -> Result<()> {
    let expected_index = index + 1;
    for field_name in ENTRY_FIELDS {
        field(entry, field_name, "proof run summary entry")
            .with_context(|| format!("proof run summary entry {expected_index} is incomplete"))?;
    }
    if let Some(path) = expect_optional_string(
        field(entry, "artifact_path", "proof run summary entry")?,
        "artifact_path",
        "proof run summary entry",
    )? {
        require_run_text("artifact_path", &path)?;
    }
    expect_bool_value(
        field(entry, "required", "proof run summary entry")?,
        true,
        "required",
        "proof run summary entry",
    )
    .with_context(|| format!("proof run summary entry {expected_index} must be required"))?;
    expect_string_value(
        field(entry, "status", "proof run summary entry")?,
        "passed",
        "status",
        "proof run summary entry",
    )
    .with_context(|| format!("proof run summary entry {expected_index} failed status check"))?;
    expect_string_value(
        field(entry, "skip_reason", "proof run summary entry")?,
        "",
        "skip_reason",
        "proof run summary entry",
    )
    .with_context(|| format!("proof run summary entry {expected_index} failed skip check"))?;

    let exit_code = field(entry, "exit_code", "proof run summary entry")?;
    if exit_code.as_i64() != Some(0) {
        bail!(
            "proof run summary entry {expected_index} exit_code must be 0 for passed execution, got {}",
            render_json(exit_code)
        );
    }
    Ok(())
}

fn validate_executed_artifact_path(
    index: usize,
    scope: &ProofExecutionObservationScope,
    artifact_root: Option<&Path>,
) -> Result<()> {
    let expected_index = index + 1;
    let artifact_path = scope
        .artifact_path
        .as_deref()
        .context("missing coverage output")?;
    let resolved_path = resolve_artifact_path(artifact_path, artifact_root);
    let metadata = fs::metadata(&resolved_path).with_context(|| {
        format!("executor summary entry {expected_index} artifact `{artifact_path}` was not found")
    })?;
    if !metadata.is_file() {
        bail!(
            "executor summary entry {expected_index} artifact `{}` is not a file",
            resolved_path.display()
        );
    }
    if metadata.len() == 0 {
        bail!(
            "executor summary entry {expected_index} artifact `{}` is empty",
            resolved_path.display()
        );
    }

    validate_lcov_artifact(expected_index, &resolved_path)
}

fn resolve_artifact_path(artifact_path: &str, artifact_root: Option<&Path>) -> PathBuf {
    let direct = PathBuf::from(artifact_path);
    // Prefer the tree beside the summary, including missing files in that tree.
    // A stale file in the checkout must not shadow a downloaded coverage directory.
    if let Some(root) = artifact_root {
        let rooted = root.join(&direct);
        if rooted.parent().is_some_and(Path::is_dir) {
            return rooted;
        }
        if let Ok(stripped) = direct.strip_prefix("target/proof") {
            let downloaded = root.join(stripped);
            if downloaded.parent().is_some_and(Path::is_dir) {
                return downloaded;
            }
        }
    }
    direct
}

fn validate_lcov_artifact(index: usize, artifact_path: &Path) -> Result<()> {
    let raw = fs::read_to_string(artifact_path).with_context(|| {
        format!(
            "executor summary entry {index} LCOV artifact `{}` is not readable text",
            artifact_path.display()
        )
    })?;

    if !raw.lines().any(|line| line.starts_with("SF:")) {
        bail!(
            "executor summary entry {index} LCOV artifact `{}` has no `SF:` record",
            artifact_path.display()
        );
    }
    if !raw.lines().any(|line| line == "end_of_record") {
        bail!(
            "executor summary entry {index} LCOV artifact `{}` has no `end_of_record`",
            artifact_path.display()
        );
    }

    Ok(())
}

fn validate_command_entry(index: usize, entry: &Value, command: &Value) -> Result<()> {
    let expected_index = index + 1;
    let manifest_index = expect_usize(
        field(command, "index", "executor manifest command")?,
        "index",
        "executor manifest command",
    )?;
    if manifest_index != expected_index {
        bail!(
            "executor manifest command index mismatch at position {expected_index}: got {manifest_index}"
        );
    }

    let id = expect_string(
        field(command, "id", "executor manifest command")?,
        "id",
        "executor manifest command",
    )?;
    let expected_prefix = format!("{expected_index:04}-");
    if !id.starts_with(&expected_prefix) {
        bail!("executor manifest command id `{id}` does not start with `{expected_prefix}`");
    }

    for field_name in ENTRY_FIELDS {
        let entry_value = field(entry, field_name, "executor summary entry")?;
        let command_value = field(command, field_name, "executor manifest command")?;
        if entry_value != command_value {
            bail!(
                "executor command mismatch at `{field_name}` for command {expected_index}: summary {} != manifest {}",
                render_json(entry_value),
                render_json(command_value)
            );
        }
    }
    Ok(())
}

fn expect_schema(value: &Value, expected: &str, label: &str) -> Result<()> {
    expect_string_value(field(value, "schema", label)?, expected, "schema", label)
}

fn expect_equal(summary: &Value, manifest: &Value, path: &str) -> Result<()> {
    let summary_value = field(summary, path, "executor summary")?;
    let manifest_value = field(manifest, path, "executor manifest")?;
    if summary_value != manifest_value {
        bail!(
            "executor artifact mismatch at `{path}`: summary {} != manifest {}",
            render_json(summary_value),
            render_json(manifest_value)
        );
    }
    Ok(())
}

fn field<'a>(value: &'a Value, path: &str, label: &str) -> Result<&'a Value> {
    let mut current = value;
    for segment in path.split('.') {
        current = current
            .get(segment)
            .with_context(|| format!("{label} artifact is missing `{path}`"))?;
    }
    Ok(current)
}

fn expect_array<'a>(value: &'a Value, path: &str, label: &str) -> Result<&'a Vec<Value>> {
    value
        .as_array()
        .with_context(|| format!("{label} `{path}` must be an array"))
}

fn expect_bool(value: &Value, path: &str, label: &str) -> Result<bool> {
    value
        .as_bool()
        .with_context(|| format!("{label} `{path}` must be a boolean"))
}

fn expect_bool_value(value: &Value, expected: bool, path: &str, label: &str) -> Result<()> {
    let actual = expect_bool(value, path, label)?;
    if actual != expected {
        bail!("{label} `{path}` must be {expected}, got {actual}");
    }
    Ok(())
}

fn expect_string(value: &Value, path: &str, label: &str) -> Result<String> {
    value
        .as_str()
        .map(ToOwned::to_owned)
        .with_context(|| format!("{label} `{path}` must be a string"))
}

fn expect_optional_string(value: &Value, path: &str, label: &str) -> Result<Option<String>> {
    if value.is_null() {
        Ok(None)
    } else {
        expect_string(value, path, label).map(Some)
    }
}

fn expect_string_value(value: &Value, expected: &str, path: &str, label: &str) -> Result<()> {
    let actual = expect_string(value, path, label)?;
    if actual != expected {
        bail!("{label} `{path}` must be `{expected}`, got `{actual}`");
    }
    Ok(())
}

fn expect_string_array(value: &Value, path: &str, label: &str) -> Result<Vec<String>> {
    let values = expect_array(value, path, label)?;
    values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            expect_string(value, &format!("{path}[{index}]"), label)
                .with_context(|| format!("{label} `{path}` entry {index} must be a string"))
        })
        .collect()
}

fn expect_optional_i64(value: &Value, path: &str, label: &str) -> Result<Option<i64>> {
    if value.is_null() {
        return Ok(None);
    }
    value
        .as_i64()
        .map(Some)
        .with_context(|| format!("{label} `{path}` must be an integer or null"))
}

fn expect_usize(value: &Value, path: &str, label: &str) -> Result<usize> {
    let number = value
        .as_u64()
        .with_context(|| format!("{label} `{path}` must be a non-negative integer"))?;
    usize::try_from(number).with_context(|| format!("{label} `{path}` is too large"))
}

fn render_json(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "<unrenderable>".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_matching_no_execution_artifacts() -> Result<()> {
        let (summary, manifest) = matching_artifacts();

        let report =
            validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution)?;

        assert_eq!(
            report,
            ProofArtifactsReport {
                selected: 1,
                executed: 0,
                execution_status: "dry_run".to_string(),
                guard_reason: "local_requires_--allow-local-evidence-execution".to_string(),
            }
        );
        Ok(())
    }

    #[test]
    fn builds_no_execution_check_receipt() {
        let (summary, manifest) = matching_artifacts();
        let outcome =
            validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution);
        let args = proof_artifacts_args();

        let receipt = executor_check_receipt(
            PROOF_ARTIFACTS_CHECK_SCHEMA,
            "proof-artifacts-check",
            &args,
            &outcome,
        );

        assert_eq!(receipt.schema, PROOF_ARTIFACTS_CHECK_SCHEMA);
        assert!(receipt.ok);
        assert_eq!(receipt.verifier, "proof-artifacts-check");
        assert_eq!(receipt.counts.selected, 1);
        assert_eq!(receipt.counts.executed, 0);
        assert_eq!(receipt.execution_status.as_deref(), Some("dry_run"));
        assert_eq!(
            receipt.guard_reason.as_deref(),
            Some("local_requires_--allow-local-evidence-execution")
        );
        assert!(receipt.errors.is_empty());
        assert_eq!(
            receipt.inputs.get("executor_summary").map(String::as_str),
            Some("target/proof/executor-summary.json")
        );
    }

    #[test]
    fn builds_failure_check_receipt() -> Result<()> {
        let (summary, mut manifest) = matching_artifacts();
        set_run_field(&mut manifest, "/selection/selected", json!(2))?;
        let outcome =
            validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution);
        let args = proof_artifacts_args();

        let receipt = executor_check_receipt(
            PROOF_ARTIFACTS_CHECK_SCHEMA,
            "proof-artifacts-check",
            &args,
            &outcome,
        );

        assert!(!receipt.ok);
        assert_eq!(receipt.counts.selected, 0);
        assert_eq!(receipt.counts.executed, 0);
        assert_eq!(receipt.execution_status, None);
        assert_eq!(receipt.guard_reason, None);
        assert_eq!(receipt.errors.len(), 1);
        assert!(
            receipt
                .errors
                .first()
                .context("missing receipt error")?
                .contains("selected count")
        );
        Ok(())
    }

    #[test]
    fn builds_proof_run_check_receipt() {
        let summary = proof_run_summary();
        let outcome = validate_proof_run_summary(&summary);
        let args = proof_run_artifacts_args();

        let receipt = proof_run_check_receipt(&args, &outcome);

        assert_eq!(receipt.schema, PROOF_RUN_ARTIFACTS_CHECK_SCHEMA);
        assert!(receipt.ok);
        assert_eq!(receipt.verifier, "proof-run-artifacts-check");
        assert_eq!(receipt.counts.selected, 1);
        assert_eq!(receipt.counts.executed, 1);
        assert_eq!(
            receipt.guard_reason.as_deref(),
            Some("local_explicit_required_opt_in_enabled")
        );
        assert!(receipt.errors.is_empty());
        assert_eq!(
            receipt.inputs.get("proof_run_summary").map(String::as_str),
            Some("target/proof/proof-run-summary.json")
        );
    }

    #[test]
    fn writes_check_receipt_json() -> Result<()> {
        let receipt = ProofArtifactsCheckReceipt {
            schema: PROOF_EXECUTION_ARTIFACTS_CHECK_SCHEMA.to_string(),
            ok: true,
            verifier: "proof-execution-artifacts-check".to_string(),
            inputs: BTreeMap::new(),
            counts: ProofArtifactsCheckCounts {
                selected: 1,
                executed: 1,
            },
            execution_status: Some("executed".to_string()),
            guard_reason: Some("local_explicit_opt_in_enabled".to_string()),
            errors: Vec::new(),
        };
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("proof-artifacts-check-receipt.json");

        write_check_receipt(Some(&path), &receipt)?;

        let written: Value =
            serde_json::from_str(&fs::read_to_string(&path)?).context("valid receipt JSON")?;
        assert_eq!(
            written
                .pointer("/schema")
                .context("receipt missing schema")?
                .as_str()
                .context("schema is not a string")?,
            PROOF_EXECUTION_ARTIFACTS_CHECK_SCHEMA
        );
        assert!(
            written
                .pointer("/ok")
                .context("receipt missing ok")?
                .as_bool()
                .context("ok is not a boolean")?
        );
        assert_eq!(
            written
                .pointer("/counts/executed")
                .context("receipt missing counts.executed")?
                .as_u64()
                .context("executed is not an integer")?,
            1
        );
        Ok(())
    }

    #[test]
    fn rejects_selected_count_drift() -> Result<()> {
        let (summary, mut manifest) = matching_artifacts();
        set_run_field(&mut manifest, "/selection/selected", json!(2))?;

        let error = validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("selected count"));
        Ok(())
    }

    #[test]
    fn rejects_command_payload_drift() -> Result<()> {
        let (summary, mut manifest) = matching_artifacts();
        set_run_field(
            &mut manifest,
            "/commands/0/command",
            json!("cargo llvm-cov -p tokmd-gate"),
        )?;

        let error = validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("executor command mismatch"));
        Ok(())
    }

    #[test]
    fn accepts_enabled_execution_guard_when_no_commands_executed() -> Result<()> {
        let (mut summary, mut manifest) = matching_artifacts();
        set_run_field(&mut summary, "/execution_guard/enabled", json!(true))?;
        set_run_field(&mut manifest, "/execution_guard/enabled", json!(true))?;
        set_run_field(&mut summary, "/execution_guard/ci", json!(true))?;
        set_run_field(&mut manifest, "/execution_guard/ci", json!(true))?;
        set_run_field(
            &mut summary,
            "/execution_guard/allow_ci_evidence_execution",
            json!(true),
        )?;
        set_run_field(
            &mut manifest,
            "/execution_guard/allow_ci_evidence_execution",
            json!(true),
        )?;
        set_run_field(
            &mut summary,
            "/execution_guard/reason",
            json!("ci_explicit_opt_in_enabled"),
        )?;
        set_run_field(
            &mut manifest,
            "/execution_guard/reason",
            json!("ci_explicit_opt_in_enabled"),
        )?;

        let report =
            validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution)?;

        assert_eq!(
            report,
            ProofArtifactsReport {
                selected: 1,
                executed: 0,
                execution_status: "dry_run".to_string(),
                guard_reason: "ci_explicit_opt_in_enabled".to_string(),
            }
        );
        Ok(())
    }

    #[test]
    fn rejects_executed_artifacts_even_when_guard_enabled() -> Result<()> {
        let (mut summary, mut manifest) = matching_artifacts();
        set_run_field(&mut summary, "/execution_status", json!("executed"))?;
        set_run_field(&mut manifest, "/execution_status", json!("executed"))?;
        set_run_field(&mut summary, "/execution_guard/enabled", json!(true))?;
        set_run_field(&mut manifest, "/execution_guard/enabled", json!(true))?;
        set_run_field(&mut summary, "/counts/executed", json!(1))?;
        set_run_field(&mut manifest, "/selection/executed", json!(1))?;

        let error = validate_executor_artifacts(&summary, &manifest, VerificationMode::NoExecution)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("executed commands"));
        Ok(())
    }

    #[test]
    fn accepts_matching_executed_artifacts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;

        let report = checked_execution(temp.path(), &summary, &manifest)?;

        assert_eq!(
            report,
            ProofArtifactsReport {
                selected: 1,
                executed: 1,
                execution_status: "executed".to_string(),
                guard_reason: "local_explicit_opt_in_enabled".to_string(),
            }
        );
        Ok(())
    }

    #[test]
    fn builds_compact_observation_for_executed_artifacts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;

        let observation = executed_observation(temp.path(), &summary, &manifest)?;

        assert_eq!(observation.schema, OBSERVATION_SCHEMA);
        assert_eq!(observation.status, "passed");
        assert_eq!(observation.execution_status, "executed");
        assert_eq!(observation.family, "coverage");
        assert_eq!(
            observation.execution_guard.reason,
            "local_explicit_opt_in_enabled"
        );
        assert_eq!(
            observation.counts,
            ProofExecutionObservationCounts {
                selected: 1,
                executed: 1,
                passed: 1,
                failed: 0,
                artifacts: 1,
            }
        );
        assert_eq!(observation.changed_files, ["crates/tokmd-core/src/ffi.rs"]);
        assert!(observation.unknown_files.is_empty());
        assert_eq!(observation.scopes.len(), 1);
        let scope = observation.scopes.first().context("missing scope")?;
        assert_eq!(scope.name, "tokmd_core_ffi");
        assert_eq!(scope.kind, "coverage");
        assert_eq!(scope.status, "passed");
        assert_eq!(scope.exit_code, Some(0));
        assert_eq!(scope.artifact_path.as_deref(), Some(FIXTURE_LCOV));
        Ok(())
    }

    #[test]
    fn summarizes_successful_observations_by_family_and_scope() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let first = executed_observation(temp.path(), &summary, &manifest)?;
        let mut second = first.clone();
        assign_second_scope(&mut second)?;
        second.changed_files = vec!["crates/tokmd-analysis/src/derived/mod.rs".to_string()];

        let collection = summarize_observations(
            &[
                sourced("target/proof/run-b/proof-executor-observation.json", second),
                sourced("target/proof/run-a/proof-executor-observation.json", first),
            ],
            None,
            None,
        );

        assert_eq!(collection.schema, OBSERVATION_COLLECTION_SCHEMA);
        assert!(collection.ok);
        assert_eq!(
            collection.counts,
            ProofExecutionObservationCollectionCounts {
                observations: 2,
                selected: 2,
                executed: 2,
                passed: 2,
                failed: 0,
                artifacts: 2,
            }
        );
        assert_eq!(collection.families.len(), 1);
        let family = collection.families.first().context("missing family")?;
        assert_eq!(family.family, "coverage");
        assert_eq!(family.observations, 2);
        assert_eq!(
            collection
                .scopes
                .iter()
                .map(|scope| scope.name.as_str())
                .collect::<Vec<_>>(),
            ["analysis_derived", "tokmd_core_ffi"]
        );
        assert_eq!(
            collection
                .sources
                .iter()
                .map(|source| source.path.as_str())
                .collect::<Vec<_>>(),
            [
                "target/proof/run-a/proof-executor-observation.json",
                "target/proof/run-b/proof-executor-observation.json",
            ]
        );
        Ok(())
    }

    #[test]
    fn validates_observation_collection_thresholds() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let first = executed_observation(temp.path(), &summary, &manifest)?;
        let mut second = first.clone();
        assign_second_scope(&mut second)?;

        let collection = summarize_observations(
            &[
                sourced("target/proof/run-a/proof-executor-observation.json", first),
                sourced("target/proof/run-b/proof-executor-observation.json", second),
            ],
            None,
            None,
        );
        let args = summary_args_with_thresholds(2, 2, 2, 2);

        validate_observation_collection_thresholds(&collection, &args)?;
        Ok(())
    }

    #[test]
    fn summarizes_observation_window_against_source_runs() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let first = executed_observation(temp.path(), &summary, &manifest)?;
        let mut second = first.clone();
        assign_second_scope(&mut second)?;

        let source_runs_path = Path::new("target/proof-observations/runs.json");
        let source_runs = [source_run(111), source_run(222)];
        let collection = summarize_observations(
            &[
                sourced(
                    "target/proof-observations/runs/111/proof-executor-observation.json",
                    first,
                ),
                sourced(
                    "target/proof-observations/runs/unmatched/proof-executor-observation.json",
                    second,
                ),
            ],
            Some(source_runs_path),
            Some(&source_runs),
        );

        let window = collection
            .window
            .context("source runs should add a window")?;
        assert_eq!(window.source, "target/proof-observations/runs.json");
        assert_eq!(window.expected_runs, 2);
        assert_eq!(window.observed_runs, 1);
        assert_eq!(window.missing_runs, 1);
        assert_eq!(window.unmatched_observations, 1);
        assert_eq!(window.missing.len(), 1);
        assert_eq!(
            window.missing.first().context("missing run")?.database_id,
            222
        );
        Ok(())
    }

    #[test]
    fn renders_observation_collection_markdown_summary() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let observation = executed_observation(temp.path(), &summary, &manifest)?;
        let source_runs_path = Path::new("target/proof-observations/runs.json");
        let source_runs = [source_run(111), source_run(222)];
        let collection = summarize_observations(
            &[sourced(
                "target/proof-observations/runs/111/proof-executor-observation.json",
                observation,
            )],
            Some(source_runs_path),
            Some(&source_runs),
        );
        let args = summary_args_with_thresholds(1, 1, 1, 1);

        let markdown = render_observation_collection_markdown(&collection, &args);

        assert!(markdown.contains("# Proof Executor Observation Collection"));
        assert!(markdown.contains("| Observations | 1 |"));
        assert!(markdown.contains("| Executed commands | 1 |"));
        assert!(markdown.contains("| Distinct scopes | 1 |"));
        assert!(markdown.contains("## Observation Window"));
        assert!(markdown.contains("| Expected successful executor runs | 2 |"));
        assert!(markdown.contains("| Observed runs with artifacts | 1 |"));
        assert!(markdown.contains("| Missing runs | 1 |"));
        assert!(markdown.contains("| `tokmd_core_ffi` | `coverage` | `coverage` | 1 | 1 | 1 |"));
        assert!(markdown.contains("| Observations | 1 | 1 | ok |"));
        Ok(())
    }

    #[test]
    fn builds_promotion_readiness_receipt_from_collector_runs() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let observation = executed_observation(temp.path(), &summary, &manifest)?;
        let collection = summarize_observations(
            &[sourced(
                "target/proof/run-a/proof-executor-observation.json",
                observation,
            )],
            None,
            None,
        );
        let collector_runs = write_test_collector_runs(
            temp.path(),
            r#"[{"databaseId":25502593070,"event":"workflow_dispatch","headBranch":"main","headSha":"abc123","createdAt":"2026-05-07T14:46:00Z","url":"https://github.com/EffortlessMetrics/tokmd/actions/runs/25502593070"}]"#,
        )?;
        let mut args = summary_args_with_thresholds(1, 1, 1, 1);
        args.min_passing_collector_runs = 1;
        args.collector_runs_json = Some(collector_runs);

        let readiness = proof_executor_promotion_readiness(&collection, &args)?;

        assert_eq!(readiness.schema, PROMOTION_READINESS_SCHEMA);
        assert!(readiness.ok);
        assert_eq!(readiness.thresholds.min_passing_collector_runs, 1);
        assert_eq!(readiness.actuals.passing_collector_runs, 1);
        assert_eq!(readiness.actuals.observations, 1);
        let run = readiness.collector_runs.first().context("missing run")?;
        assert_eq!(run.database_id, 25502593070);
        assert_eq!(run.head_branch.as_deref(), Some("main"));
        Ok(())
    }

    #[test]
    fn rejects_promotion_readiness_below_collector_floor() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let observation = executed_observation(temp.path(), &summary, &manifest)?;
        let collection = summarize_observations(
            &[sourced(
                "target/proof/run-a/proof-executor-observation.json",
                observation,
            )],
            None,
            None,
        );
        let collector_runs = write_test_collector_runs(temp.path(), "[]")?;
        let mut args = summary_args_with_thresholds(1, 1, 1, 1);
        args.min_passing_collector_runs = 1;
        args.collector_runs_json = Some(collector_runs);

        let error = proof_executor_promotion_readiness(&collection, &args)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("--min-passing-collector-runs 1"));
        Ok(())
    }

    #[test]
    fn rejects_observation_collection_below_thresholds() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let observation = executed_observation(temp.path(), &summary, &manifest)?;
        let collection = summarize_observations(
            &[sourced(
                "target/proof/run-a/proof-executor-observation.json",
                observation,
            )],
            None,
            None,
        );
        let args = summary_args_with_thresholds(2, 1, 1, 1);

        let error = validate_observation_collection_thresholds(&collection, &args)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("--min-observations 2"));
        Ok(())
    }

    #[test]
    fn rejects_failed_observation_for_collection() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let mut observation = executed_observation(temp.path(), &summary, &manifest)?;
        observation.status = "failed".to_string();

        let value = serde_json::to_value(observation)?;
        let error = read_observation_value(&value)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("status must be `passed`"));
        Ok(())
    }

    #[test]
    fn rejects_observation_count_drift_for_collection() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let mut observation = executed_observation(temp.path(), &summary, &manifest)?;
        observation.counts.executed = 0;

        let value = serde_json::to_value(observation)?;
        let error = read_observation_value(&value)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("selected/executed drift"));
        Ok(())
    }

    #[test]
    fn rejects_execution_artifacts_without_enabled_guard() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut summary, mut manifest) = executed_artifacts(temp.path())?;
        set_run_field(&mut summary, "/execution_guard/enabled", json!(false))?;
        set_run_field(&mut manifest, "/execution_guard/enabled", json!(false))?;

        let error = checked_execution(temp.path(), &summary, &manifest)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("execution_guard.enabled=false"));
        Ok(())
    }

    #[test]
    fn rejects_execution_artifacts_with_failed_commands() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut summary, mut manifest) = executed_artifacts(temp.path())?;
        set_run_field(&mut summary, "/status", json!("failed"))?;
        set_run_field(&mut manifest, "/status", json!("failed"))?;
        set_run_field(&mut summary, "/counts/passed", json!(0))?;
        set_run_field(&mut summary, "/counts/failed", json!(1))?;
        set_run_field(&mut summary, "/entries/0/status", json!("failed"))?;
        set_run_field(&mut manifest, "/commands/0/status", json!("failed"))?;
        set_run_field(
            &mut summary,
            "/entries/0/skip_reason",
            json!("command_failed"),
        )?;
        set_run_field(
            &mut manifest,
            "/commands/0/skip_reason",
            json!("command_failed"),
        )?;
        set_run_field(&mut summary, "/entries/0/exit_code", json!(1))?;
        set_run_field(&mut manifest, "/commands/0/exit_code", json!(1))?;

        let error = checked_execution(temp.path(), &summary, &manifest)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("failed command"));
        Ok(())
    }

    #[test]
    fn rejects_execution_artifacts_with_missing_output_file() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        fs::remove_file(temp.path().join(FIXTURE_LCOV))?;

        let error = checked_execution(temp.path(), &summary, &manifest)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("was not found"));
        Ok(())
    }

    #[test]
    fn accepts_downloaded_execution_artifacts_with_stripped_workflow_root() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let root = temp.path().join("downloaded");
        fs::create_dir_all(root.join("coverage"))?;
        fs::rename(
            temp.path().join(FIXTURE_LCOV),
            root.join("coverage/tokmd_core_ffi.lcov"),
        )?;

        let report = validate_executor_artifacts_with_artifact_root(
            &summary,
            &manifest,
            VerificationMode::Execution,
            Some(&root),
        )
        .context("downloaded artifacts should resolve under artifact root")?;

        assert_eq!(report.executed, 1);
        Ok(())
    }

    #[test]
    fn rejects_execution_artifacts_with_malformed_lcov_output() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        fs::write(
            temp.path().join(FIXTURE_LCOV),
            "this is not an LCOV payload\n",
        )?;

        let error = checked_execution(temp.path(), &summary, &manifest)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("SF:"));
        Ok(())
    }

    #[test]
    fn rejects_dry_run_artifacts_with_execution_verifier() -> Result<()> {
        let (summary, manifest) = matching_artifacts();

        let error = validate_executor_artifacts(&summary, &manifest, VerificationMode::Execution)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("`mode` must be `execute`"));
        Ok(())
    }

    #[test]
    fn rejects_dry_run_artifacts_for_observation() -> Result<()> {
        let (summary, manifest) = matching_artifacts();

        let error = proof_execution_observation(&summary, &manifest)
            .err()
            .context("expected a validation error")?
            .to_string();

        assert!(error.contains("`mode` must be `execute`"));
        Ok(())
    }

    fn set_run_field(value: &mut Value, path: &str, replacement: Value) -> Result<()> {
        *value
            .pointer_mut(path)
            .with_context(|| format!("missing fixture field {path}"))? = replacement;
        Ok(())
    }

    fn checked_execution(
        root: &Path,
        summary: &Value,
        manifest: &Value,
    ) -> Result<ProofArtifactsReport> {
        validate_executor_artifacts_with_artifact_root(
            summary,
            manifest,
            VerificationMode::Execution,
            Some(root),
        )
    }

    fn executed_observation(
        root: &Path,
        summary: &Value,
        manifest: &Value,
    ) -> Result<ProofExecutionObservation> {
        proof_execution_observation_with_artifact_root(summary, manifest, Some(root))
    }

    fn rejected_by_both(root: &Path, summary: &Value, manifest: &Value, case: &str) {
        assert!(
            checked_execution(root, summary, manifest).is_err(),
            "checker accepted {case}"
        );
        assert!(
            executed_observation(root, summary, manifest).is_err(),
            "observation writer accepted {case}"
        );
    }

    #[test]
    fn executed_pair_requires_consistent_recorded_context() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (original, commands) = executed_artifacts(temp.path())?;
        for (path, value) in [
            ("/execution_guard/ci", json!(true)),
            ("/execution_guard/required", json!(false)),
            (
                "/execution_guard/allow_local_evidence_execution",
                json!(false),
            ),
            (
                "/execution_guard/allow_ci_evidence_execution",
                json!("false"),
            ),
            ("/execution_guard/ci_execution", json!("unknown")),
            (
                "/execution_guard/reason",
                json!("ci_explicit_opt_in_enabled"),
            ),
            ("/ok", json!(false)),
            ("/unknown_files", json!(["unmapped.rs"])),
            ("/required", json!(true)),
            ("/head", json!(" ")),
            ("/base", json!("")),
            ("/profile", json!("\t")),
            ("/family", json!("")),
            ("/family", json!("mutation")),
        ] {
            let (mut summary, mut manifest) = (original.clone(), commands.clone());
            for artifact in [&mut summary, &mut manifest] {
                set_run_field(artifact, path, value.clone())?;
            }
            rejected_by_both(temp.path(), &summary, &manifest, path);
        }
        let (mut summary, mut manifest) = (original, commands);
        for artifact in [&mut summary, &mut manifest] {
            artifact
                .get_mut("execution_guard")
                .and_then(Value::as_object_mut)
                .context("missing guard")?
                .remove("allow_local_evidence_execution")
                .context("missing opt-in")?;
        }
        rejected_by_both(temp.path(), &summary, &manifest, "absent opt-in");
        Ok(())
    }

    #[test]
    fn executed_pair_verifies_ci_opt_in_and_preserves_valid_selection_limits() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut summary, mut manifest) = executed_artifacts(temp.path())?;
        for artifact in [&mut summary, &mut manifest] {
            set_run_field(artifact, "/execution_guard/ci", json!(true))?;
            set_run_field(
                artifact,
                "/execution_guard/reason",
                json!("ci_explicit_opt_in_enabled"),
            )?;
        }
        rejected_by_both(
            temp.path(),
            &summary,
            &manifest,
            "local opt-in only for a CI execution",
        );
        for artifact in [&mut summary, &mut manifest] {
            set_run_field(
                artifact,
                "/execution_guard/allow_ci_evidence_execution",
                json!(true),
            )?;
        }
        set_run_field(&mut summary, "/counts/commands_total", json!(3))?;
        set_run_field(&mut summary, "/counts/family_planned", json!(2))?;
        set_run_field(&mut summary, "/counts/selection_excluded", json!(1))?;
        let report = checked_execution(temp.path(), &summary, &manifest)?;
        assert_eq!(report.executed, 1);
        let observation = executed_observation(temp.path(), &summary, &manifest)?;
        assert!(observation.execution_guard.ci);
        read_observation_value(&serde_json::to_value(observation)?)?;
        set_run_field(&mut manifest, "/selection/max_dry_run_commands", json!(2))?;
        rejected_by_both(temp.path(), &summary, &manifest, "unexplained omission");
        Ok(())
    }

    #[test]
    fn only_advisory_coverage_is_planned_for_affected_execution() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut summary, manifest) = executed_artifacts(temp.path())?;
        set_run_field(&mut summary, "/counts/commands_total", json!(3))?;
        set_run_field(&mut summary, "/counts/family_planned", json!(2))?;
        set_run_field(&mut summary, "/counts/required_excluded", json!(1))?;
        rejected_by_both(
            temp.path(),
            &summary,
            &manifest,
            "affected required coverage",
        );
        Ok(())
    }

    fn deep_execution(root: &Path) -> Result<(Value, Value)> {
        let (mut summary, mut manifest) = executed_artifacts(root)?;
        for artifact in [&mut summary, &mut manifest] {
            set_run_field(artifact, "/profile", json!("deep"))?;
            set_run_field(artifact, "/changed_files", json!([]))?;
        }
        for (key, count) in [
            ("commands_total", 4),
            ("selected", 0),
            ("executed", 0),
            ("passed", 0),
            ("required_excluded", 1),
            ("non_family_excluded", 3),
        ] {
            set_run_field(&mut summary, &format!("/counts/{key}"), json!(count))?;
        }
        set_run_field(&mut summary, "/entries", json!([]))?;
        set_run_field(&mut manifest, "/commands", json!([]))?;
        set_run_field(&mut manifest, "/selection/selected", json!(0))?;
        set_run_field(&mut manifest, "/selection/executed", json!(0))?;
        Ok((summary, manifest))
    }

    #[test]
    fn empty_static_selections_check_the_recorded_coverage_exclusions() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut summary, mut manifest) = deep_execution(temp.path())?;
        for profile in ["fast", "release"] {
            for artifact in [&mut summary, &mut manifest] {
                set_run_field(artifact, "/profile", json!(profile))?;
            }
            rejected_by_both(temp.path(), &summary, &manifest, profile);
        }
        set_run_field(&mut summary, "/counts/family_planned", json!(0))?;
        set_run_field(&mut summary, "/counts/required_excluded", json!(0))?;
        set_run_field(&mut summary, "/counts/non_family_excluded", json!(4))?;
        checked_execution(temp.path(), &summary, &manifest)?;
        for artifact in [&mut summary, &mut manifest] {
            set_run_field(artifact, "/profile", json!("deep"))?;
        }
        rejected_by_both(temp.path(), &summary, &manifest, "missing deep exclusion");
        Ok(())
    }

    #[test]
    fn static_executor_receipts_cannot_claim_changed_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (mut summary, mut manifest) = deep_execution(temp.path())?;
        let observation = executed_observation(temp.path(), &summary, &manifest)?;
        let mut compact = serde_json::to_value(observation)?;
        for artifact in [&mut summary, &mut manifest, &mut compact] {
            set_run_field(artifact, "/changed_files", json!(["xtask/src/main.rs"]))?;
        }
        rejected_by_both(temp.path(), &summary, &manifest, "static change list");
        assert!(read_observation_value(&compact).is_err());
        Ok(())
    }

    #[test]
    fn deep_profile_excludes_its_required_coverage_command() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = deep_execution(temp.path())?;
        let report = checked_execution(temp.path(), &summary, &manifest)?;
        assert_eq!(report.selected, 0);
        let observation = executed_observation(temp.path(), &summary, &manifest)?;
        assert_eq!(observation.counts.executed, 0);
        read_observation_value(&serde_json::to_value(observation)?)?;
        Ok(())
    }

    #[test]
    fn executed_pair_rejects_impossible_plan_counts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        for (path, value) in [
            ("/counts/commands_total", json!(0)),
            ("/counts/family_planned", json!(2)),
            ("/counts/required_excluded", json!(2)),
            ("/counts/non_family_excluded", json!(usize::MAX)),
            ("/counts/selection_excluded", json!(usize::MAX)),
        ] {
            let mut drifted = summary.clone();
            set_run_field(&mut drifted, path, value)?;
            rejected_by_both(temp.path(), &drifted, &manifest, path);
        }
        let mut manifest = manifest;
        set_run_field(&mut manifest, "/selection/max_dry_run_commands", json!(0))?;
        rejected_by_both(temp.path(), &summary, &manifest, "zero selection limit");
        Ok(())
    }

    #[test]
    fn executed_pair_rejects_inconsistent_advisory_rows() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (original, commands) = executed_artifacts(temp.path())?;
        for (field, value) in [
            ("required", json!(true)),
            ("scope", json!(" ")),
            ("kind", json!("proof")),
            ("command", json!(" ")),
            ("artifact_path", Value::Null),
        ] {
            let (mut summary, mut manifest) = (original.clone(), commands.clone());
            set_run_field(&mut summary, &format!("/entries/0/{field}"), value.clone())?;
            set_run_field(&mut manifest, &format!("/commands/0/{field}"), value)?;
            rejected_by_both(temp.path(), &summary, &manifest, field);
        }
        let mut manifest = commands;
        set_run_field(
            &mut manifest,
            "/commands/0/id",
            json!("0001-wrong-coverage"),
        )?;
        rejected_by_both(
            temp.path(),
            &original,
            &manifest,
            "wrong scope in command id",
        );
        Ok(())
    }

    #[test]
    fn collection_rechecks_compact_executor_fields_per_run() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let mut observation = executed_observation(temp.path(), &summary, &manifest)?;
        for (path, value) in [
            ("/execution_guard/ci", json!(true)),
            ("/execution_guard/reason", json!("other")),
            ("/base", json!(" ")),
            ("/head", json!("")),
            ("/profile", json!("\t")),
            ("/family", json!("other")),
            ("/scopes/0/name", json!("")),
            ("/scopes/0/kind", json!("mutation")),
            ("/scopes/0/command", json!(" ")),
            ("/scopes/0/artifact_path", json!("")),
        ] {
            let mut compact = serde_json::to_value(&observation)?;
            set_run_field(&mut compact, path, value)?;
            assert!(read_observation_value(&compact).is_err(), "{path}");
        }
        let duplicate = observation.scopes.first().context("missing scope")?.clone();
        observation.scopes.push(duplicate);
        observation.counts.selected = 2;
        observation.counts.executed = 2;
        observation.counts.passed = 2;
        observation.counts.artifacts = 2;
        assert!(read_observation_value(&serde_json::to_value(observation)?).is_err());
        Ok(())
    }

    #[test]
    fn executed_coverage_rejects_another_valid_file_and_missing_output_argument() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (original, commands) = executed_artifacts(temp.path())?;
        let other = "target/proof/coverage/unrelated.lcov";
        fs::copy(temp.path().join(FIXTURE_LCOV), temp.path().join(other))?;
        for (field, value) in [
            ("artifact_path", other),
            ("command", "cargo llvm-cov -p tokmd-core --lcov"),
            (
                "command",
                "cargo llvm-cov -p tokmd-core --lcov --output-path target/proof/coverage/unrelated.lcov",
            ),
            (
                "command",
                "cargo llvm-cov -p tokmd-core --output-path replacement --lcov --output-path target/proof/coverage/tokmd_core_ffi.lcov",
            ),
        ] {
            let (mut summary, mut manifest) = (original.clone(), commands.clone());
            set_run_field(&mut summary, &format!("/entries/0/{field}"), json!(value))?;
            set_run_field(&mut manifest, &format!("/commands/0/{field}"), json!(value))?;
            rejected_by_both(temp.path(), &summary, &manifest, value);
            let mut compact =
                serde_json::to_value(executed_observation(temp.path(), &original, &commands)?)?;
            set_run_field(&mut compact, &format!("/scopes/0/{field}"), json!(value))?;
            assert!(read_observation_value(&compact).is_err(), "{value}");
        }
        Ok(())
    }

    #[test]
    fn coverage_counts_each_scope_once_per_run() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (summary, manifest) = executed_artifacts(temp.path())?;
        let original = executed_observation(temp.path(), &summary, &manifest)?;
        let mut doubled = original.clone();
        let mut duplicate = original.scopes.first().context("missing scope")?.clone();
        duplicate.command.push(' ');
        doubled.scopes.push(duplicate);
        doubled.counts.selected = 2;
        doubled.counts.executed = 2;
        doubled.counts.passed = 2;
        doubled.counts.artifacts = 2;
        assert!(read_observation_value(&serde_json::to_value(doubled)?).is_err());
        let collection = summarize_observations(
            &[sourced("a", original.clone()), sourced("b", original)],
            None,
            None,
        );
        assert_eq!(collection.counts.observations, 2);
        assert_eq!(collection.counts.artifacts, 2);
        assert_eq!(collection.scopes.len(), 1);
        Ok(())
    }

    #[test]
    fn static_profiles_do_not_select_advisory_coverage() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (original, commands) = executed_artifacts(temp.path())?;
        for profile in ["fast", "deep", "release", "unrecognized"] {
            let (mut summary, mut manifest) = (original.clone(), commands.clone());
            for artifact in [&mut summary, &mut manifest] {
                set_run_field(artifact, "/profile", json!(profile))?;
            }
            rejected_by_both(temp.path(), &summary, &manifest, profile);
        }
        Ok(())
    }

    #[test]
    fn proof_run_readers_agree_on_missing_or_invalid_fields() -> Result<()> {
        for (path, value) in [
            ("/head", json!(null)),
            ("/base", json!(" ")),
            ("/profile", json!(false)),
            ("/entries/0/scope", json!("")),
            ("/entries/0/command", json!(null)),
            ("/entries/0/kind", json!("\t")),
            ("/entries/0/artifact_path", json!(false)),
            (
                "/execution_guard/allow_local_required_execution",
                json!(false),
            ),
            ("/execution_guard/ci", json!(true)),
            (
                "/execution_guard/reason",
                json!("ci_explicit_required_opt_in_enabled"),
            ),
        ] {
            let mut summary = proof_run_summary();
            set_run_field(&mut summary, path, value)?;
            assert!(validate_proof_run_summary(&summary).is_err(), "{path}");
            assert!(proof_run_observation(&summary).is_err(), "{path}");
        }
        let mut summary = proof_run_summary();
        summary
            .as_object_mut()
            .context("missing summary")?
            .remove("head");
        assert!(validate_proof_run_summary(&summary).is_err());
        Ok(())
    }

    #[test]
    fn proof_run_guard_checks_the_recorded_context() -> Result<()> {
        for ci in [true, false] {
            for allow_ci in [true, false] {
                for allow_local in [true, false] {
                    let mut summary = proof_run_summary();
                    let reason = if ci {
                        "ci_explicit_required_opt_in_enabled"
                    } else {
                        "local_explicit_required_opt_in_enabled"
                    };
                    set_run_field(
                        &mut summary,
                        "/execution_guard",
                        json!({
                            "required": true, "enabled": true, "ci": ci, "reason": reason,
                            "allow_ci_required_execution": allow_ci,
                            "allow_local_required_execution": allow_local,
                        }),
                    )?;
                    let expected = if ci { allow_ci } else { allow_local };
                    assert_eq!(validate_proof_run_summary(&summary).is_ok(), expected);
                    assert_eq!(proof_run_observation(&summary).is_ok(), expected);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn proof_run_collection_rechecks_compact_fields() -> Result<()> {
        let observation = proof_run_observation(&proof_run_summary())?;
        for (path, value) in [
            ("/profile", json!("")),
            ("/head", json!(" ")),
            ("/base", json!("")),
            ("/execution_guard/ci", json!(true)),
            ("/scopes/0/name", json!("")),
            ("/scopes/0/kind", json!("")),
            ("/scopes/0/command", json!("\n")),
        ] {
            let mut changed = serde_json::to_value(&observation)?;
            set_run_field(&mut changed, path, value)?;
            assert!(
                read_proof_run_observation_value(&changed).is_err(),
                "{path}"
            );
        }
        Ok(())
    }

    #[test]
    fn proof_run_requires_distinct_entries_within_each_run() -> Result<()> {
        let mut summary = proof_run_summary();
        let entry = summary.pointer("/entries/0").context("missing entry")?;
        let entries = json!([entry, entry]);
        set_run_field(&mut summary, "/entries", entries)?;
        set_run_field(&mut summary, "/counts/commands_total", json!(3))?;
        for field in ["required_planned", "executed", "passed"] {
            set_run_field(&mut summary, &format!("/counts/{field}"), json!(2))?;
        }
        assert!(validate_proof_run_summary(&summary).is_err());

        for field in ["scope", "kind", "command"] {
            let mut different = summary.clone();
            set_run_field(
                &mut different,
                &format!("/entries/1/{field}"),
                json!("other"),
            )?;
            let observation = proof_run_observation(&different)?;
            let mut compact = serde_json::to_value(&observation)?;
            let first = compact.pointer("/scopes/0").context("missing row")?.clone();
            set_run_field(&mut compact, "/scopes/1", first)?;
            assert!(read_proof_run_observation_value(&compact).is_err());
        }
        Ok(())
    }

    #[test]
    fn proof_run_rejects_overflow_in_summary_and_across_observations() -> Result<()> {
        let mut summary = proof_run_summary();
        set_run_field(&mut summary, "/counts/advisory_skipped", json!(usize::MAX))?;
        assert!(validate_proof_run_summary(&summary).is_err());

        let mut large = proof_run_observation(&proof_run_summary())?;
        large.counts.commands_total = usize::MAX;
        large.counts.advisory_skipped = usize::MAX - 1;
        validate_proof_run_observation(&large)?;
        let observed = [
            proof_run_sourced("large.json", large),
            proof_run_sourced("one.json", proof_run_observation(&proof_run_summary())?),
        ];
        assert!(summarize_proof_run_observations(&observed, None, None).is_err());
        Ok(())
    }

    #[test]
    fn accepts_matching_required_proof_run_summary() -> Result<()> {
        let summary = proof_run_summary();

        let report = validate_proof_run_summary(&summary)?;

        assert_eq!(
            report,
            ProofRunArtifactsReport {
                executed: 1,
                guard_reason: "local_explicit_required_opt_in_enabled".to_string(),
            }
        );
        Ok(())
    }

    #[test]
    fn builds_compact_proof_run_observation() -> Result<()> {
        let summary = proof_run_summary();

        let observation = proof_run_observation(&summary)?;

        assert_eq!(observation.schema, PROOF_RUN_OBSERVATION_SCHEMA);
        assert_eq!(observation.status, "passed");
        assert_eq!(observation.execution_status, "executed");
        assert_eq!(observation.profile, "affected");
        assert!(observation.ok);
        assert_eq!(
            observation.execution_guard.reason,
            "local_explicit_required_opt_in_enabled"
        );
        assert_eq!(observation.counts.executed, 1);
        assert_eq!(observation.scopes.len(), 1);
        let scope = observation.scopes.first().context("missing proof scope")?;
        assert_eq!(scope.name, "tokmd_core_ffi");
        assert_eq!(scope.exit_code, Some(0));
        Ok(())
    }

    #[test]
    fn summarizes_successful_proof_run_observations_by_profile_scope_and_guard() -> Result<()> {
        let first = proof_run_observation(&proof_run_summary())?;
        let mut second = first.clone();
        second.profile = "fast".to_string();
        second.execution_guard.ci = true;
        second.execution_guard.reason = "ci_explicit_required_opt_in_enabled".to_string();
        second
            .scopes
            .first_mut()
            .context("missing second-run scope")?
            .name = "tokmd_gate".to_string();
        second.changed_files = vec!["crates/tokmd-gate/src/lib.rs".to_string()];

        let collection = summarize_proof_run_observations(
            &[
                proof_run_sourced("target/proof-run/run-b/proof-run-observation.json", second),
                proof_run_sourced("target/proof-run/run-a/proof-run-observation.json", first),
            ],
            None,
            None,
        )?;

        assert_eq!(collection.schema, PROOF_RUN_OBSERVATION_COLLECTION_SCHEMA);
        assert!(collection.ok);
        assert_eq!(
            collection.counts,
            ProofRunObservationCollectionCounts {
                observations: 2,
                commands_total: 4,
                required_planned: 2,
                advisory_skipped: 2,
                executed: 2,
                passed: 2,
                failed: 0,
                unknown_files: 0,
            }
        );
        assert_eq!(
            collection
                .profiles
                .iter()
                .map(|profile| profile.profile.as_str())
                .collect::<Vec<_>>(),
            ["affected", "fast"]
        );
        assert_eq!(
            collection
                .scopes
                .iter()
                .map(|scope| scope.name.as_str())
                .collect::<Vec<_>>(),
            ["tokmd_core_ffi", "tokmd_gate"]
        );
        assert_eq!(
            collection
                .guards
                .iter()
                .map(|guard| (
                    guard.reason.as_str(),
                    guard.observations,
                    guard.ci_observations
                ))
                .collect::<Vec<_>>(),
            [
                ("ci_explicit_required_opt_in_enabled", 1, 1),
                ("local_explicit_required_opt_in_enabled", 1, 0),
            ]
        );
        assert_eq!(
            collection
                .sources
                .iter()
                .map(|source| source.path.as_str())
                .collect::<Vec<_>>(),
            [
                "target/proof-run/run-a/proof-run-observation.json",
                "target/proof-run/run-b/proof-run-observation.json",
            ]
        );
        Ok(())
    }

    #[test]
    fn summarizes_proof_run_observation_window_against_source_runs() -> Result<()> {
        let first = proof_run_observation(&proof_run_summary())?;
        let mut second = first.clone();
        second
            .scopes
            .first_mut()
            .context("missing second-run scope")?
            .name = "tokmd_gate".to_string();

        let source_runs_path = Path::new("target/proof-run-observations/runs.json");
        let source_runs = [source_run(111), source_run(222)];
        let collection = summarize_proof_run_observations(
            &[
                proof_run_sourced(
                    "target/proof-run-observations/runs/111/proof-run-observation.json",
                    first,
                ),
                proof_run_sourced(
                    "target/proof-run-observations/runs/unmatched/proof-run-observation.json",
                    second,
                ),
            ],
            Some(source_runs_path),
            Some(&source_runs),
        )?;

        let window = collection
            .window
            .context("source runs should add a window")?;
        assert_eq!(window.source, "target/proof-run-observations/runs.json");
        assert_eq!(window.expected_runs, 2);
        assert_eq!(window.observed_runs, 1);
        assert_eq!(window.missing_runs, 1);
        assert_eq!(window.unmatched_observations, 1);
        assert_eq!(window.missing.len(), 1);
        assert_eq!(
            window
                .missing
                .first()
                .context("missing expected source run")?
                .database_id,
            222
        );
        Ok(())
    }

    #[test]
    fn renders_proof_run_observation_collection_markdown_summary() -> Result<()> {
        let observation = proof_run_observation(&proof_run_summary())?;
        let source_runs_path = Path::new("target/proof-run-observations/runs.json");
        let source_runs = [source_run(111), source_run(222)];
        let collection = summarize_proof_run_observations(
            &[proof_run_sourced(
                "target/proof-run-observations/runs/111/proof-run-observation.json",
                observation,
            )],
            Some(source_runs_path),
            Some(&source_runs),
        )?;

        let markdown = render_proof_run_observation_collection_markdown(&collection);

        assert!(markdown.contains("# Proof Run Observation Collection"));
        assert!(markdown.contains("| Observations | 1 |"));
        assert!(markdown.contains("| Required commands | 1 |"));
        assert!(markdown.contains("| Distinct scopes | 1 |"));
        assert!(markdown.contains("## Observation Window"));
        assert!(markdown.contains("| Expected successful proof runs | 2 |"));
        assert!(markdown.contains("| Observed runs with artifacts | 1 |"));
        assert!(markdown.contains("| `affected` | 1 | 1 | 1 | 1 | 0 |"));
        assert!(markdown.contains("| `tokmd_core_ffi` | `proof` | 1 | 1 |"));
        Ok(())
    }

    #[test]
    fn rejects_failed_proof_run_observation_for_collection() -> Result<()> {
        let mut observation = proof_run_observation(&proof_run_summary())?;
        observation.status = "failed".to_string();

        let value = serde_json::to_value(observation)?;
        let error = read_proof_run_observation_value(&value)
            .err()
            .context("expected a rejected proof run")?
            .to_string();

        assert!(error.contains("status must be `passed`"));
        Ok(())
    }

    #[test]
    fn rejects_proof_run_observation_count_drift_for_collection() -> Result<()> {
        let mut observation = proof_run_observation(&proof_run_summary())?;
        observation.counts.executed = 0;

        let value = serde_json::to_value(observation)?;
        let error = read_proof_run_observation_value(&value)
            .err()
            .context("expected a rejected proof run")?
            .to_string();

        assert!(error.contains("required/executed drift"));
        Ok(())
    }

    #[test]
    fn accepts_zero_command_required_proof_run_summary() -> Result<()> {
        let mut summary = proof_run_summary();
        set_run_field(&mut summary, "/counts/commands_total", json!(0))?;
        set_run_field(&mut summary, "/counts/required_planned", json!(0))?;
        set_run_field(&mut summary, "/counts/advisory_skipped", json!(0))?;
        set_run_field(&mut summary, "/counts/executed", json!(0))?;
        set_run_field(&mut summary, "/counts/passed", json!(0))?;
        set_run_field(&mut summary, "/entries", json!([]))?;

        let report = validate_proof_run_summary(&summary)?;

        assert_eq!(report.executed, 0);
        Ok(())
    }

    #[test]
    fn rejects_required_proof_run_summary_with_failed_commands() -> Result<()> {
        let mut summary = proof_run_summary();
        set_run_field(&mut summary, "/status", json!("failed"))?;
        set_run_field(&mut summary, "/counts/passed", json!(0))?;
        set_run_field(&mut summary, "/counts/failed", json!(1))?;
        set_run_field(&mut summary, "/entries/0/status", json!("failed"))?;
        set_run_field(
            &mut summary,
            "/entries/0/skip_reason",
            json!("command_failed"),
        )?;
        set_run_field(&mut summary, "/entries/0/exit_code", json!(1))?;

        let error = validate_proof_run_summary(&summary)
            .err()
            .context("expected a rejected proof run")?
            .to_string();

        assert!(error.contains("`status` must be `passed`"));
        Ok(())
    }

    #[test]
    fn rejects_required_proof_run_summary_with_advisory_entry() -> Result<()> {
        let mut summary = proof_run_summary();
        set_run_field(&mut summary, "/entries/0/required", json!(false))?;

        let error = validate_proof_run_summary(&summary)
            .err()
            .context("expected a rejected proof run")?
            .to_string();

        assert!(error.contains("must be required"));
        Ok(())
    }

    fn assign_second_scope(observation: &mut ProofExecutionObservation) -> Result<()> {
        let scope = observation
            .scopes
            .first_mut()
            .context("missing second scope")?;
        scope.name = "analysis_derived".to_string();
        let path = super::super::proof_plan::coverage_output_path(&scope.name);
        scope.command =
            format!("cargo llvm-cov -p tokmd-analysis --all-features --lcov --output-path {path}");
        scope.artifact_path = Some(path);
        validate_observation(observation)
    }

    const FIXTURE_LCOV: &str = "target/proof/coverage/tokmd_core_ffi.lcov";

    fn executed_artifacts(root: &Path) -> Result<(Value, Value)> {
        let (mut summary, mut manifest) = matching_artifacts();
        fs::create_dir_all(root.join("target/proof/coverage"))?;
        fs::write(
            root.join(FIXTURE_LCOV),
            "TN:\nSF:crates/tokmd-core/src/ffi.rs\nend_of_record\n",
        )
        .context("writing LCOV fixture")?;
        set_run_field(&mut summary, "/mode", json!("execute"))?;
        set_run_field(&mut manifest, "/mode", json!("execute"))?;
        set_run_field(&mut summary, "/status", json!("passed"))?;
        set_run_field(&mut manifest, "/status", json!("passed"))?;
        set_run_field(&mut summary, "/execution_status", json!("executed"))?;
        set_run_field(&mut manifest, "/execution_status", json!("executed"))?;
        set_run_field(&mut summary, "/execution_guard/enabled", json!(true))?;
        set_run_field(&mut manifest, "/execution_guard/enabled", json!(true))?;
        set_run_field(
            &mut summary,
            "/execution_guard/allow_local_evidence_execution",
            json!(true),
        )?;
        set_run_field(
            &mut manifest,
            "/execution_guard/allow_local_evidence_execution",
            json!(true),
        )?;
        set_run_field(
            &mut summary,
            "/execution_guard/reason",
            json!("local_explicit_opt_in_enabled"),
        )?;
        set_run_field(
            &mut manifest,
            "/execution_guard/reason",
            json!("local_explicit_opt_in_enabled"),
        )?;
        set_run_field(&mut summary, "/counts/dry_run", json!(0))?;
        set_run_field(&mut summary, "/counts/executed", json!(1))?;
        set_run_field(&mut summary, "/counts/passed", json!(1))?;
        set_run_field(&mut summary, "/counts/failed", json!(0))?;
        set_run_field(&mut manifest, "/selection/executed", json!(1))?;
        set_run_field(&mut summary, "/entries/0/status", json!("passed"))?;
        set_run_field(&mut manifest, "/commands/0/status", json!("passed"))?;
        set_run_field(&mut summary, "/entries/0/skip_reason", json!(""))?;
        set_run_field(&mut manifest, "/commands/0/skip_reason", json!(""))?;
        set_run_field(&mut summary, "/entries/0/exit_code", json!(0))?;
        set_run_field(&mut manifest, "/commands/0/exit_code", json!(0))?;
        Ok((summary, manifest))
    }

    fn proof_run_summary() -> Value {
        json!({
            "schema": PROOF_RUN_SUMMARY_SCHEMA,
            "status": "passed",
            "execution_status": "executed",
            "execution_guard": {
                "required": true,
                "enabled": true,
                "ci": false,
                "allow_ci_required_execution": false,
                "allow_local_required_execution": true,
                "reason": "local_explicit_required_opt_in_enabled"
            },
            "profile": "affected",
            "base": "origin/main",
            "head": "HEAD",
            "ok": true,
            "changed_files": ["crates/tokmd-core/src/ffi.rs"],
            "counts": {
                "commands_total": 2,
                "required_planned": 1,
                "advisory_skipped": 1,
                "executed": 1,
                "passed": 1,
                "failed": 0
            },
            "entries": [{
                "scope": "tokmd_core_ffi",
                "kind": "proof",
                "required": true,
                "command": "rustc --version",
                "artifact_path": null,
                "status": "passed",
                "skip_reason": "",
                "exit_code": 0
            }],
            "unknown_files": []
        })
    }

    fn proof_artifacts_args() -> ProofArtifactsCheckArgs {
        ProofArtifactsCheckArgs {
            executor_summary: PathBuf::from("target/proof/executor-summary.json"),
            executor_manifest: PathBuf::from("target/proof/executor-manifest.json"),
            json_output: None,
        }
    }

    fn proof_run_artifacts_args() -> ProofRunArtifactsCheckArgs {
        ProofRunArtifactsCheckArgs {
            proof_run_summary: PathBuf::from("target/proof/proof-run-summary.json"),
            json_output: None,
        }
    }

    fn sourced(
        path: &str,
        observation: ProofExecutionObservation,
    ) -> SourcedProofExecutionObservation {
        SourcedProofExecutionObservation {
            path: PathBuf::from(path),
            observation,
        }
    }

    fn proof_run_sourced(
        path: &str,
        observation: ProofRunObservation,
    ) -> SourcedProofRunObservation {
        SourcedProofRunObservation {
            path: PathBuf::from(path),
            observation,
        }
    }

    fn source_run(database_id: u64) -> ProofExecutorSourceRun {
        ProofExecutorSourceRun {
            database_id,
            event: Some("pull_request".to_string()),
            head_branch: Some("main".to_string()),
            head_sha: Some(format!("sha-{database_id}")),
            created_at: Some("2026-05-07T14:46:00Z".to_string()),
            url: Some(format!(
                "https://github.com/EffortlessMetrics/tokmd/actions/runs/{database_id}"
            )),
        }
    }

    fn summary_args_with_thresholds(
        min_observations: usize,
        min_executed: usize,
        min_scopes: usize,
        min_artifacts: usize,
    ) -> ProofExecutionObservationsSummaryArgs {
        ProofExecutionObservationsSummaryArgs {
            observations: Vec::new(),
            observation_dirs: Vec::new(),
            min_observations,
            min_executed,
            min_scopes,
            min_artifacts,
            min_passing_collector_runs: 0,
            output: None,
            summary_md: None,
            collector_runs_json: None,
            source_runs_json: None,
            promotion_readiness: None,
        }
    }

    fn write_test_collector_runs(root: &Path, content: &str) -> Result<PathBuf> {
        let path = root.join("collector-runs.json");
        fs::write(&path, content).context("writing collector runs")?;
        Ok(path)
    }

    fn matching_artifacts() -> (Value, Value) {
        let guard = json!({
            "required": true,
            "enabled": false,
            "ci": false,
            "ci_execution": "explicit_opt_in",
            "allow_ci_evidence_execution": false,
            "reason": "local_requires_--allow-local-evidence-execution",
            "allow_local_evidence_execution": false
        });
        let entry = json!({
            "scope": "tokmd_core_ffi",
            "kind": "coverage",
            "required": false,
            "command": "cargo llvm-cov -p tokmd-core --all-features --lcov --output-path target/proof/coverage/tokmd_core_ffi.lcov",
            "artifact_path": "target/proof/coverage/tokmd_core_ffi.lcov",
            "status": "dry_run",
            "skip_reason": "dry_run_only",
            "exit_code": null
        });
        let summary = json!({
            "schema": SUMMARY_SCHEMA,
            "mode": "dry_run",
            "status": "dry_run",
            "execution_status": "dry_run",
            "execution_guard": guard.clone(),
            "family": "coverage",
            "required": false,
            "profile": "affected",
            "base": "origin/main",
            "head": "HEAD",
            "ok": true,
            "changed_files": ["crates/tokmd-core/src/ffi.rs"],
            "counts": {
                "commands_total": 2,
                "family_planned": 1,
                "selected": 1,
                "skipped": 0,
                "dry_run": 1,
                "executed": 0,
                "passed": 0,
                "failed": 0,
                "required_excluded": 0,
                "selection_excluded": 0,
                "non_family_excluded": 1
            },
            "entries": [entry.clone()],
            "unknown_files": []
        });
        let manifest = json!({
            "schema": MANIFEST_SCHEMA,
            "mode": "dry_run",
            "status": "dry_run",
            "execution_status": "dry_run",
            "execution_guard": guard,
            "family": "coverage",
            "required": false,
            "profile": "affected",
            "base": "origin/main",
            "head": "HEAD",
            "ok": true,
            "changed_files": ["crates/tokmd-core/src/ffi.rs"],
            "selection": {
                "source": "proof_plan",
                "max_dry_run_commands": 1,
                "required_included": false,
                "selected": 1,
                "executed": 0
            },
            "commands": [{
                "id": "0001-tokmd_core_ffi-coverage",
                "index": 1,
                "scope": "tokmd_core_ffi",
                "kind": "coverage",
                "required": false,
                "command": "cargo llvm-cov -p tokmd-core --all-features --lcov --output-path target/proof/coverage/tokmd_core_ffi.lcov",
                "artifact_path": "target/proof/coverage/tokmd_core_ffi.lcov",
                "status": "dry_run",
                "skip_reason": "dry_run_only",
                "exit_code": null
            }],
            "unknown_files": []
        });
        (summary, manifest)
    }
}
