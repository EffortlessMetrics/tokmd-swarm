use std::fs;
use std::io::{Error, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

fn workspace_root() -> Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| Error::other("missing xtask parent"))
}

fn run_xtask(args: &[&str]) -> Result<(String, String, bool)> {
    let root = workspace_root()?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.args(args).current_dir(root).env_remove("CI");

    let output = command.output()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    Ok((stdout, stderr, output.status.success()))
}

#[test]
fn proof_workflow_status_help_mentions_fast_inputs() -> Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-workflow-status", "--help"])?;

    assert!(
        success,
        "proof-workflow-status --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--workflow-kind"), "stdout: {stdout}");
    assert!(stdout.contains("--status"), "stdout: {stdout}");
    assert!(stdout.contains("--proof-policy"), "stdout: {stdout}");
    assert!(stdout.contains("--proof-plan"), "stdout: {stdout}");
    assert!(stdout.contains("--proof-run-summary"), "stdout: {stdout}");
    assert!(
        stdout.contains("--proof-run-artifacts-check"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("--proof-run-observation"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("--affected"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-summary"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-manifest"), "stdout: {stdout}");
    assert!(
        stdout.contains("--proof-execution-artifacts-check"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("--proof-executor-observation"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("--proof-executor-observation-collection"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("--summary-md"), "stdout: {stdout}");
    assert!(stdout.contains("--env-output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_workflow_status_check_help_mentions_receipt_output() -> Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-workflow-status-check", "--help"])?;

    assert!(
        success,
        "proof-workflow-status-check --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--status"), "stdout: {stdout}");
    assert!(stdout.contains("--json"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_workflow_status_writes_and_checks_fast_packet() -> Result<()> {
    let paths = FixturePaths::new("proof-workflow-status-ok")?;

    let (stdout, stderr, success) = run_xtask(&[
        "proof-workflow-status",
        "--workflow-kind",
        "fast-proof-run",
        "--status",
        "proof_run_status=0",
        "--status",
        "proof_run_artifacts_status=0",
        "--status",
        "proof_run_observation_status=0",
        "--proof-policy",
        rel_str(&paths.proof_policy)?,
        "--proof-plan",
        rel_str(&paths.proof_plan)?,
        "--proof-run-summary",
        rel_str(&paths.proof_run_summary)?,
        "--proof-run-artifacts-check",
        rel_str(&paths.proof_run_artifacts_check)?,
        "--proof-run-observation",
        rel_str(&paths.proof_run_observation)?,
        "--json",
        rel_str(&paths.status)?,
        "--summary-md",
        rel_str(&paths.summary_md)?,
        "--env-output",
        rel_str(&paths.env_output)?,
    ])?;

    assert!(
        success,
        "proof-workflow-status failed. stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("recommended_exit_code=0"),
        "stdout: {stdout}"
    );

    let packet = read_json(&paths.status)?;
    assert_eq!(packet["schema"], "tokmd.proof_workflow_status.v1");
    assert_eq!(packet["mode"], "workflow_status_only");
    assert_eq!(packet["workflow_kind"], "fast_proof_run");
    assert_eq!(packet["advisory"], true);
    assert_eq!(packet["required"], false);
    assert_eq!(packet["policy_guardrails"]["required_gate"], false);
    assert_eq!(packet["policy_guardrails"]["codecov_default_upload"], false);
    assert_eq!(packet["recommended_exit_code"], 0);
    assert_eq!(packet["source_artifacts"].as_array().map(Vec::len), Some(5));
    assert_eq!(packet["command_statuses"].as_array().map(Vec::len), Some(3));

    let markdown = fs::read_to_string(&paths.summary_md)?;
    assert!(markdown.contains("## Fast Proof Run"), "{markdown}");
    assert!(
        markdown.contains("Fast proof-run artifact generation is advisory"),
        "{markdown}"
    );
    assert!(
        markdown.contains("Recommended workflow exit code: 0"),
        "{markdown}"
    );

    let env_output = fs::read_to_string(&paths.env_output)?;
    assert_eq!(
        env_output,
        "ok=true\nrecommended_exit_code=0\nworkflow_kind=fast_proof_run\n"
    );

    let (stdout, stderr, success) = run_xtask(&[
        "proof-workflow-status-check",
        "--status",
        rel_str(&paths.status)?,
        "--json",
        rel_str(&paths.check)?,
    ])?;

    assert!(
        success,
        "proof-workflow-status-check failed. stdout: {stdout}\nstderr: {stderr}"
    );
    let receipt = read_json(&paths.check)?;
    assert_eq!(receipt["schema"], "tokmd.proof_workflow_status_check.v1");
    assert_eq!(receipt["ok"], true);
    assert_eq!(receipt["source_artifacts"], 5);
    assert_eq!(receipt["command_statuses"], 3);
    assert_eq!(receipt["recommended_exit_code"], 0);
    Ok(())
}

#[test]
fn proof_workflow_status_preserves_first_nonzero_fast_status_priority() -> Result<()> {
    let paths = FixturePaths::new("proof-workflow-status-nonzero")?;

    let (stdout, stderr, success) = run_xtask(&[
        "proof-workflow-status",
        "--status",
        "proof_run_status=0",
        "--status",
        "proof_run_artifacts_status=7",
        "--status",
        "proof_run_observation_status=3",
        "--proof-policy",
        rel_str(&paths.proof_policy)?,
        "--proof-plan",
        rel_str(&paths.proof_plan)?,
        "--proof-run-summary",
        rel_str(&paths.proof_run_summary)?,
        "--proof-run-artifacts-check",
        rel_str(&paths.proof_run_artifacts_check)?,
        "--proof-run-observation",
        rel_str(&paths.proof_run_observation)?,
        "--json",
        rel_str(&paths.status)?,
    ])?;

    assert!(
        success,
        "proof-workflow-status failed. stdout: {stdout}\nstderr: {stderr}"
    );

    let packet = read_json(&paths.status)?;
    assert_eq!(packet["recommended_exit_code"], 7);
    Ok(())
}

#[test]
fn proof_workflow_status_writes_and_checks_scoped_executor_packet() -> Result<()> {
    let paths = FixturePaths::new("proof-workflow-status-scoped-ok")?;

    let (stdout, stderr, success) = run_xtask(&[
        "proof-workflow-status",
        "--workflow-kind",
        "scoped-coverage-executor",
        "--status",
        "affected_status=0",
        "--status",
        "executor_status=0",
        "--status",
        "verifier_status=0",
        "--status",
        "observation_status=0",
        "--status",
        "collection_status=0",
        "--proof-policy",
        rel_str(&paths.proof_policy)?,
        "--affected",
        rel_str(&paths.affected)?,
        "--proof-plan",
        rel_str(&paths.proof_plan)?,
        "--executor-summary",
        rel_str(&paths.executor_summary)?,
        "--executor-manifest",
        rel_str(&paths.executor_manifest)?,
        "--proof-execution-artifacts-check",
        rel_str(&paths.proof_execution_artifacts_check)?,
        "--proof-executor-observation",
        rel_str(&paths.proof_executor_observation)?,
        "--proof-executor-observation-collection",
        rel_str(&paths.proof_executor_observation_collection)?,
        "--json",
        rel_str(&paths.status)?,
        "--summary-md",
        rel_str(&paths.summary_md)?,
        "--env-output",
        rel_str(&paths.env_output)?,
    ])?;

    assert!(
        success,
        "proof-workflow-status failed. stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("recommended_exit_code=0"),
        "stdout: {stdout}"
    );

    let packet = read_json(&paths.status)?;
    assert_eq!(packet["schema"], "tokmd.proof_workflow_status.v1");
    assert_eq!(packet["workflow_kind"], "scoped_coverage_executor");
    assert_eq!(packet["advisory"], true);
    assert_eq!(packet["required"], false);
    assert_eq!(packet["policy_guardrails"]["required_gate"], false);
    assert_eq!(packet["policy_guardrails"]["codecov_default_upload"], false);
    assert_eq!(packet["recommended_exit_code"], 0);
    assert_eq!(packet["source_artifacts"].as_array().map(Vec::len), Some(8));
    assert_eq!(packet["command_statuses"].as_array().map(Vec::len), Some(5));

    let markdown = fs::read_to_string(&paths.summary_md)?;
    assert!(
        markdown.contains("## Scoped Coverage Executor"),
        "{markdown}"
    );
    assert!(
        markdown.contains("explicitly non-required PR/manual experiment"),
        "{markdown}"
    );
    assert!(markdown.contains("| proof executor | 0 |"), "{markdown}");

    let env_output = fs::read_to_string(&paths.env_output)?;
    assert_eq!(
        env_output,
        "ok=true\nrecommended_exit_code=0\nworkflow_kind=scoped_coverage_executor\n"
    );

    let (stdout, stderr, success) = run_xtask(&[
        "proof-workflow-status-check",
        "--status",
        rel_str(&paths.status)?,
        "--json",
        rel_str(&paths.check)?,
    ])?;

    assert!(
        success,
        "proof-workflow-status-check failed. stdout: {stdout}\nstderr: {stderr}"
    );
    let receipt = read_json(&paths.check)?;
    assert_eq!(receipt["schema"], "tokmd.proof_workflow_status_check.v1");
    assert_eq!(receipt["ok"], true);
    assert_eq!(receipt["source_artifacts"], 8);
    assert_eq!(receipt["command_statuses"], 5);
    assert_eq!(receipt["recommended_exit_code"], 0);
    Ok(())
}

#[test]
fn proof_workflow_status_preserves_first_nonzero_scoped_status_priority() -> Result<()> {
    let paths = FixturePaths::new("proof-workflow-status-scoped-nonzero")?;

    let (stdout, stderr, success) = run_xtask(&[
        "proof-workflow-status",
        "--workflow-kind",
        "scoped-coverage-executor",
        "--status",
        "affected_status=0",
        "--status",
        "executor_status=0",
        "--status",
        "verifier_status=9",
        "--status",
        "observation_status=7",
        "--status",
        "collection_status=5",
        "--proof-policy",
        rel_str(&paths.proof_policy)?,
        "--affected",
        rel_str(&paths.affected)?,
        "--proof-plan",
        rel_str(&paths.proof_plan)?,
        "--executor-summary",
        rel_str(&paths.executor_summary)?,
        "--executor-manifest",
        rel_str(&paths.executor_manifest)?,
        "--proof-execution-artifacts-check",
        rel_str(&paths.proof_execution_artifacts_check)?,
        "--proof-executor-observation",
        rel_str(&paths.proof_executor_observation)?,
        "--proof-executor-observation-collection",
        rel_str(&paths.proof_executor_observation_collection)?,
        "--json",
        rel_str(&paths.status)?,
    ])?;

    assert!(
        success,
        "proof-workflow-status failed. stdout: {stdout}\nstderr: {stderr}"
    );

    let packet = read_json(&paths.status)?;
    assert_eq!(packet["recommended_exit_code"], 9);
    Ok(())
}

#[test]
fn proof_workflow_status_check_rejects_absolute_source_paths() -> Result<()> {
    let paths = FixturePaths::new("proof-workflow-status-bad-path")?;

    let (_, stderr, success) = run_xtask(&[
        "proof-workflow-status",
        "--status",
        "proof_run_status=0",
        "--status",
        "proof_run_artifacts_status=0",
        "--status",
        "proof_run_observation_status=0",
        "--proof-policy",
        rel_str(&paths.proof_policy)?,
        "--proof-plan",
        rel_str(&paths.proof_plan)?,
        "--proof-run-summary",
        rel_str(&paths.proof_run_summary)?,
        "--proof-run-artifacts-check",
        rel_str(&paths.proof_run_artifacts_check)?,
        "--proof-run-observation",
        rel_str(&paths.proof_run_observation)?,
        "--json",
        rel_str(&paths.status)?,
    ])?;
    assert!(
        success,
        "proof-workflow-status fixture failed. stderr: {stderr}"
    );

    let mut packet = read_json(&paths.status)?;
    *packet
        .pointer_mut("/source_artifacts/0/path")
        .ok_or_else(|| Error::other("first source artifact path"))? = json!(if cfg!(windows) {
        "C:/tmp/proof-policy.json"
    } else {
        "/tmp/proof-policy.json"
    });
    write_json(&paths.status, &packet)?;

    let (stdout, stderr, success) = run_xtask(&[
        "proof-workflow-status-check",
        "--status",
        rel_str(&paths.status)?,
    ])?;

    assert!(!success, "check unexpectedly passed. stdout: {stdout}");
    assert!(stderr.contains("repo-relative"), "stderr: {stderr}");
    Ok(())
}

struct FixturePaths {
    _dir: tempfile::TempDir,
    proof_policy: PathBuf,
    proof_plan: PathBuf,
    proof_run_summary: PathBuf,
    proof_run_artifacts_check: PathBuf,
    proof_run_observation: PathBuf,
    affected: PathBuf,
    executor_summary: PathBuf,
    executor_manifest: PathBuf,
    proof_execution_artifacts_check: PathBuf,
    proof_executor_observation: PathBuf,
    proof_executor_observation_collection: PathBuf,
    status: PathBuf,
    summary_md: PathBuf,
    env_output: PathBuf,
    check: PathBuf,
}

impl FixturePaths {
    fn new(name: &str) -> Result<Self> {
        let target = workspace_root()?.join("target");
        fs::create_dir_all(&target)?;
        let dir = tempfile::Builder::new().prefix(name).tempdir_in(target)?;
        let root = dir.path();
        let paths = Self {
            proof_policy: root.join("proof-policy.json"),
            proof_plan: root.join("proof-plan.json"),
            proof_run_summary: root.join("proof-run-summary.json"),
            proof_run_artifacts_check: root.join("proof-run-artifacts-check.json"),
            proof_run_observation: root.join("proof-run-observation.json"),
            affected: root.join("affected.json"),
            executor_summary: root.join("executor-summary.json"),
            executor_manifest: root.join("executor-manifest.json"),
            proof_execution_artifacts_check: root.join("proof-execution-artifacts-check.json"),
            proof_executor_observation: root.join("proof-executor-observation.json"),
            proof_executor_observation_collection: root
                .join("proof-executor-observation-collection.json"),
            status: root.join("proof-workflow-status.json"),
            summary_md: root.join("proof-workflow-status.md"),
            env_output: root.join("proof-workflow-status.env"),
            check: root.join("proof-workflow-status-check.json"),
            _dir: dir,
        };
        paths.write_sources()?;
        Ok(paths)
    }

    fn write_sources(&self) -> Result<()> {
        write_json(
            &self.proof_policy,
            &json!({
                "schema": "tokmd.proof_policy.v1",
                "proof_run": {
                    "pr": {
                        "default_enabled": true,
                        "profile": "fast",
                        "required": false,
                        "artifact_name": "fast-proof-run"
                    }
                },
                "executor": {
                    "pr": {"required": false, "codecov_upload": false},
                    "promotion": {"default_codecov_upload": false}
                }
            }),
        )?;
        write_json(&self.proof_plan, &json!({"schema": "tokmd.proof_plan.v1"}))?;
        write_json(
            &self.proof_run_summary,
            &json!({"schema": "tokmd.proof_run_summary.v1", "entries": []}),
        )?;
        write_json(
            &self.proof_run_artifacts_check,
            &json!({"schema": "tokmd.proof_run_artifacts_check.v1", "ok": true}),
        )?;
        write_json(
            &self.proof_run_observation,
            &json!({"schema": "tokmd.proof_run_observation.v1", "entries": []}),
        )?;
        write_json(
            &self.affected,
            &json!({"schema": "tokmd.affected.v1", "unknown_files": []}),
        )?;
        write_json(
            &self.executor_summary,
            &json!({"schema": "tokmd.proof_executor_summary.v1", "commands": []}),
        )?;
        write_json(
            &self.executor_manifest,
            &json!({"schema": "tokmd.proof_executor_manifest.v1", "commands": []}),
        )?;
        write_json(
            &self.proof_execution_artifacts_check,
            &json!({"schema": "tokmd.proof_execution_artifacts_check.v1", "ok": true}),
        )?;
        write_json(
            &self.proof_executor_observation,
            &json!({"schema": "tokmd.proof_executor_observation.v1", "entries": []}),
        )?;
        write_json(
            &self.proof_executor_observation_collection,
            &json!({"schema": "tokmd.proof_executor_observation_collection.v1", "entries": []}),
        )?;
        Ok(())
    }
}

fn read_json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn write_json(path: &Path, value: &Value) -> Result<()> {
    fs::write(path, format!("{}\n", serde_json::to_string_pretty(value)?))
}

fn rel_str(path: &Path) -> Result<&str> {
    path.strip_prefix(workspace_root()?)
        .map_err(Error::other)?
        .to_str()
        .ok_or_else(|| Error::other("fixture path must be UTF-8"))
}
