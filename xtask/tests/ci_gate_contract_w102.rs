#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use std::fs;
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("workspace parent")
        .to_path_buf()
}

#[test]
fn ci_gate_contract_help_documents_workflow_flag() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["ci-gate-contract", "--help"])?;
    assert!(success, "ci-gate-contract --help failed: {stderr}");
    assert!(stdout.contains("--workflow"), "stdout: {stdout}");
    assert!(stdout.contains("--check"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn reference_fixture_satisfies_ub_review_gate_contract() -> std::io::Result<()> {
    let (_, stderr, success) = run_xtask(&[
        "ci-gate-contract",
        "--check",
        "--workflow",
        "fixtures/ci-gate-contract/reference-ci.yml",
    ])?;
    assert!(
        success,
        "reference fixture must satisfy contract. stderr: {stderr}"
    );
    Ok(())
}

#[test]
fn live_ci_yml_satisfies_ub_review_gate_contract() -> std::io::Result<()> {
    let (_, stderr, success) = run_xtask(&[
        "ci-gate-contract",
        "--check",
        "--workflow",
        ".github/workflows/ci.yml",
    ])?;
    assert!(
        success,
        "live ci.yml must satisfy contract after phase 2. stderr: {stderr}"
    );
    Ok(())
}

#[test]
fn checker_rejects_retired_multi_lane_marker() -> std::io::Result<()> {
    let dir = tempfile::tempdir().expect("tempdir");
    let workflow = dir.path().join("bad-ci.yml");
    let mut text =
        fs::read_to_string(workspace_root().join("fixtures/ci-gate-contract/reference-ci.yml"))
            .expect("read reference fixture");
    text.push_str("\n# retired\nname: CI (Required)\n");
    fs::write(&workflow, text).expect("write bad workflow");

    let workflow_arg = workflow.to_string_lossy();
    let (_, stderr, success) =
        run_xtask(&["ci-gate-contract", "--check", "--workflow", &workflow_arg])?;
    assert!(
        !success,
        "retired aggregator marker must fail contract. stderr: {stderr}"
    );
    Ok(())
}
