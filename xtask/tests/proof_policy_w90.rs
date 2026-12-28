#[path = "support/xtask.rs"]
mod xtask_cli;
use anyhow::{Context, Result};
use serde_json::{Value as Json, json};
use xtask_cli::run_xtask;

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn repo_policy() -> Result<toml::Value> {
    let path = workspace_root().join("ci").join("proof.toml");
    let policy = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
    toml::from_str(&policy).context("parse ci/proof.toml")
}

fn policy_scopes(policy: &toml::Value) -> Result<&[toml::Value]> {
    let scopes = policy
        .get("scope")
        .and_then(toml::Value::as_array)
        .context("policy scope array")?;
    Ok(scopes)
}

fn scope_items<'a>(
    scopes: &'a [toml::Value],
    name: &str,
    field: &str,
) -> Result<BTreeSet<&'a str>> {
    let scope = scopes
        .iter()
        .find(|scope| scope.get("name").and_then(toml::Value::as_str) == Some(name))
        .with_context(|| format!("missing scope {name}"))?;
    scope
        .get(field)
        .and_then(toml::Value::as_array)
        .with_context(|| format!("missing {name}.{field} array"))?
        .iter()
        .map(|item| {
            item.as_str()
                .with_context(|| format!("non-string {name}.{field} entry"))
        })
        .collect()
}

#[test]
fn proof_policy_check_accepts_repo_policy() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-policy", "--check"])?;

    assert!(success, "proof-policy --check failed. stderr: {stderr}");
    assert!(stdout.contains("Proof policy OK"), "stdout: {stdout}");
    assert!(stdout.contains("ci/proof.toml"), "stdout: {stdout}");
    assert!(
        stdout.contains("executor coverage/explicit_opt_in/max-dry-run-1"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("pr-default-on"), "stdout: {stdout}");
    assert!(stdout.contains("pr-required-off"), "stdout: {stdout}");
    assert!(stdout.contains("pr-max-commands-2"), "stdout: {stdout}");
    assert!(stdout.contains("pr-codecov-upload-off"), "stdout: {stdout}");
    assert!(
        stdout.contains("promotion-window-last_successful_runs"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("run-limit-100"), "stdout: {stdout}");
    assert!(stdout.contains("min-scopes-4"), "stdout: {stdout}");
    assert!(
        stdout.contains("min-passing-collector-runs-1"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("required-gate-off"), "stdout: {stdout}");
    assert!(
        stdout.contains("proof-run pr-default-on"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("pr-profile-fast"), "stdout: {stdout}");
    assert!(
        stdout.contains("pr-artifact-fast-proof-run"),
        "stdout: {stdout}"
    );
    Ok(())
}

#[test]
fn proof_policy_help_mentions_json_output() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-policy", "--help"])?;

    assert!(success, "proof-policy --help failed. stderr: {stderr}");
    assert!(stdout.contains("--check"), "stdout: {stdout}");
    assert!(stdout.contains("--json"), "stdout: {stdout}");
    assert!(stdout.contains("--json-output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_policy_runs_the_derived_mutant_target() -> Result<()> {
    let policy = repo_policy()?;
    let derived_proof = scope_items(policy_scopes(&policy)?, "analysis_derived", "proof")?;
    assert!(
        derived_proof.contains("cargo test -p tokmd-analysis --all-features derived --verbose")
    );
    // A name filter matches test names, so it can skip the whole integration target.
    assert!(derived_proof.contains(
        "cargo test --locked -p tokmd-analysis --all-features --test mutant_killers --verbose"
    ));
    assert!(
        !derived_proof.contains("cargo test -p tokmd-analysis --all-features mutant --verbose")
    );
    Ok(())
}

#[test]
fn proof_policy_runs_fun_integration_targets() -> Result<()> {
    let policy = repo_policy()?;
    let scopes = policy_scopes(&policy)?;
    assert!(
        scope_items(scopes, "format_fun_outputs", "paths")?
            .contains("crates/tokmd-format/tests/fun_*.rs")
    );
    let proof = scope_items(scopes, "format_fun_outputs", "proof")?;
    // The name filter covers library and analysis tests, but misses properties
    // like render_obj_large_coordinates_no_overflow in the fun_* targets.
    assert!(proof.contains("cargo test -p tokmd-format --features fun fun --verbose"));
    assert!(
        proof.contains("cargo test --locked -p tokmd-format --features fun --test fun_* --verbose")
    );
    Ok(())
}

#[test]
fn proof_policy_includes_current_product_scopes() -> Result<()> {
    let value = repo_policy()?;
    let scopes = policy_scopes(&value)?;
    let names = scopes
        .iter()
        .map(|scope| {
            scope
                .get("name")
                .and_then(toml::Value::as_str)
                .context("scope name")
        })
        .collect::<Result<BTreeSet<_>>>()?;

    for expected in [
        "analysis_api_surface",
        "analysis_complexity",
        "analysis_derived",
        "analysis_receipt_types",
        "analysis_types_api_surface",
        "analysis_types_baseline",
        "analysis_types_complexity",
        "analysis_types_derived",
        "analysis_types_effort",
        "analysis_types_source",
        "analysis_types_topics",
        "agent_guidance_docs",
        "doc_artifacts_policy",
        "format_analysis_rendering",
        "format_core_outputs",
        "format_redaction_scan_args",
        "fuzz_harnesses",
        "jules_workspace",
        "model_scan_path_normalization",
        "no_panic_policy",
        "project_readme",
        "project_truth_docs",
        "tokmd_cli",
        "workspace_dependency_graph",
    ] {
        assert!(
            names.contains(expected),
            "missing expected proof scope {expected}"
        );
    }

    let proof = scope_items(scopes, "format_analysis_rendering", "proof")?;

    assert!(proof.contains("cargo test -p tokmd-format --test analysis_format --verbose"));
    assert!(proof.contains("cargo test -p tokmd-format --test analysis_html --verbose"));

    let no_panic_proof = scope_items(scopes, "no_panic_policy", "proof")?;

    assert!(no_panic_proof.contains("cargo xtask check-no-panic-family --strict"));
    assert!(no_panic_proof.contains("cargo test -p xtask no_panic --verbose"));

    let proof_control_paths = scope_items(scopes, "proof_control_plane", "paths")?;
    let proof_control_proof = scope_items(scopes, "proof_control_plane", "proof")?;

    assert!(proof_control_paths.contains(".github/workflows/mutants.yml"));
    assert!(proof_control_paths.contains(".github/workflows/nix-full.yml"));
    assert!(proof_control_paths.contains(".github/workflows/nix-macos.yml"));
    assert!(proof_control_paths.contains("xtask/src/tasks/workspace.rs"));
    assert!(proof_control_proof.contains("cargo xtask ci-lane-whitelist"));
    assert!(proof_control_paths.contains("xtask/src/tasks/ci_plan.rs"));
    assert!(proof_control_paths.contains("xtask/src/tasks/coverage_receipt.rs"));
    assert!(proof_control_paths.contains("xtask/tests/coverage_receipt_w95.rs"));
    assert!(proof_control_paths.contains("xtask/tests/proof_policy_w90.rs"));
    assert!(proof_control_proof.contains("cargo test --locked -p xtask ci_plan --verbose"));
    assert!(!proof_control_paths.contains("AGENTS.md"));
    assert!(!proof_control_paths.contains("CLAUDE.md"));
    assert!(!proof_control_paths.contains("agents/shared/**"));

    let user_guide_paths = scope_items(scopes, "user_guides", "paths")?;

    assert!(user_guide_paths.contains("docs/analyze/**"));
    assert!(user_guide_paths.contains("docs/integrations/**"));
    assert!(user_guide_paths.contains("docs/packet-workflows.md"));
    assert!(user_guide_paths.contains("docs/recipes.md"));
    assert!(user_guide_paths.contains("docs/user-paths.md"));

    let project_truth_paths = scope_items(scopes, "project_truth_docs", "paths")?;

    assert!(project_truth_paths.contains("CONTRIBUTING.md"));
    assert!(project_truth_paths.contains("docs/agent-workflows/**"));
    assert!(project_truth_paths.contains("docs/contributor-guide.md"));
    assert!(project_truth_paths.contains("docs/debugging.md"));
    assert!(project_truth_paths.contains("docs/ROADMAP.md"));

    let doc_artifacts_paths = scope_items(scopes, "doc_artifacts_policy", "paths")?;
    let doc_artifacts_proof = scope_items(scopes, "doc_artifacts_policy", "proof")?;

    for expected in [
        ".jules/goals/**",
        "docs/adr/**",
        "docs/agent-workflows/**",
        "docs/plans/**",
        "docs/proposals/**",
        "docs/source-of-truth.md",
        "docs/specs/**",
        "docs/templates/**",
        "policy/doc-artifacts.toml",
        "xtask/src/tasks/doc_artifacts.rs",
    ] {
        assert!(
            doc_artifacts_paths.contains(expected),
            "doc_artifacts_policy missing path {expected}"
        );
    }
    assert!(doc_artifacts_proof.contains("cargo xtask doc-artifacts --check"));
    assert!(doc_artifacts_proof.contains("cargo xtask docs --check"));
    assert!(doc_artifacts_proof.contains("cargo xtask proof-policy --check"));
    assert!(doc_artifacts_proof.contains("cargo test -p xtask doc_artifacts --verbose"));

    let dependency_paths = scope_items(scopes, "workspace_dependency_graph", "paths")?;
    let dependency_proof = scope_items(scopes, "workspace_dependency_graph", "proof")?;

    assert!(dependency_paths.contains("Cargo.lock"));
    assert!(dependency_paths.contains("Cargo.toml"));
    assert!(dependency_proof.contains("cargo deny --all-features check"));
    assert!(dependency_proof.contains("cargo xtask boundaries-check"));
    assert!(dependency_proof.contains("cargo xtask publish-surface --json"));

    let fuzz_paths = scope_items(scopes, "fuzz_harnesses", "paths")?;
    let fuzz_proof = scope_items(scopes, "fuzz_harnesses", "proof")?;

    assert!(fuzz_paths.contains(".github/workflows/fuzz.yml"));
    assert!(fuzz_paths.contains("fuzz/Cargo.toml"));
    assert!(fuzz_paths.contains("fuzz/corpus/**"));
    assert!(fuzz_paths.contains("fuzz/dict/**"));
    assert!(fuzz_paths.contains("fuzz/fuzz_targets/**"));
    assert!(fuzz_paths.contains("xtask/tests/fuzz_dict_w100.rs"));
    assert!(fuzz_paths.contains("xtask/tests/fuzz_inventory_w103.rs"));
    assert!(fuzz_proof.contains("cargo +nightly fuzz list"));
    assert!(
        fuzz_proof.contains("cargo test -p xtask --test fuzz_dict_w100 --test fuzz_inventory_w103")
    );

    let tokmd_cli_paths = scope_items(scopes, "tokmd_cli", "paths")?;

    assert!(tokmd_cli_paths.contains("crates/tokmd/tests/cli_*.rs"));
    assert!(tokmd_cli_paths.contains("crates/tokmd/tests/evidence_packet_*.rs"));
    assert!(tokmd_cli_paths.contains("crates/tokmd/src/analysis_utils.rs"));
    assert!(tokmd_cli_paths.contains("crates/tokmd/tests/snapshots/cli_*.snap"));
    assert!(tokmd_cli_paths.contains("crates/tokmd/tests/error_handling.rs"));
    assert!(tokmd_cli_paths.contains("crates/tokmd/tests/error_handling_w70.rs"));

    let ci_economics_paths = scope_items(scopes, "ci_economics_docs", "paths")?;

    assert!(ci_economics_paths.contains(".github/workflows/sync-labels.yml"));

    let release_paths = scope_items(scopes, "release_metadata", "paths")?;
    let release_proof = scope_items(scopes, "release_metadata", "proof")?;

    assert!(release_paths.contains(".github/workflows/release.yml"));
    for expected in [
        "xtask/src/tasks/publish.rs",
        "xtask/src/tasks/publish_surface.rs",
        "xtask/src/tasks/version_consistency.rs",
        "xtask/tests/publish_w71.rs",
    ] {
        assert!(
            release_paths.contains(expected),
            "release_metadata missing release owner path {expected}"
        );
    }
    assert!(
        release_proof.contains("cargo test --locked -p xtask --test publish_w71 --all-features")
    );
    assert!(release_proof.contains("cargo xtask version-consistency"));
    assert!(release_proof.contains("cargo xtask publish-surface --json --verify-publish"));
    assert!(release_proof.contains("cargo xtask docs --check"));

    let agent_guidance_paths = scope_items(scopes, "agent_guidance_docs", "paths")?;
    let agent_guidance_proof = scope_items(scopes, "agent_guidance_docs", "proof")?;
    assert_eq!(
        agent_guidance_paths,
        BTreeSet::from(["AGENTS.md", "CLAUDE.md", "agents/shared/**"])
    );
    assert_eq!(
        agent_guidance_proof,
        BTreeSet::from([
            "cargo xtask docs --check",
            "cargo xtask doc-artifacts --check --json target/docs/doc-artifacts-check.json",
        ])
    );
    Ok(())
}

fn check_settings(section: &toml::Table, fields: &[(&str, toml::Value)]) {
    for (name, expected) in fields {
        assert_eq!(section.get(*name), Some(expected), "policy field {name}");
    }
}

#[test]
fn proof_policy_declares_coverage_executor_promotion_rule() -> Result<()> {
    let value = repo_policy()?;
    let executor = value
        .get("executor")
        .and_then(toml::Value::as_table)
        .context("repo policy should expose executor policy")?;

    check_settings(
        executor,
        &[
            ("family", "coverage".into()),
            ("ci_execution", "explicit_opt_in".into()),
            ("max_dry_run_commands", 1.into()),
        ],
    );

    let pr = executor
        .get("pr")
        .and_then(toml::Value::as_table)
        .context("repo policy should expose executor PR defaults")?;
    check_settings(
        pr,
        &[
            ("default_enabled", true.into()),
            ("required", false.into()),
            ("max_commands", 2.into()),
            ("codecov_upload", false.into()),
        ],
    );

    let promotion = executor
        .get("promotion")
        .and_then(toml::Value::as_table)
        .context("repo policy should expose executor promotion criteria")?;
    check_settings(
        promotion,
        &[
            ("window", "last_successful_runs".into()),
            ("run_limit", 100.into()),
            ("min_observations", 1.into()),
            ("min_executed", 4.into()),
            ("min_scopes", 4.into()),
            ("min_artifacts", 4.into()),
            ("min_passing_collector_runs", 1.into()),
            ("required_gate", false.into()),
            ("default_codecov_upload", false.into()),
        ],
    );
    Ok(())
}

#[test]
fn proof_policy_declares_advisory_fast_proof_run_rule() -> Result<()> {
    let value = repo_policy()?;
    let proof_run = value
        .get("proof_run")
        .and_then(toml::Value::as_table)
        .context("repo policy should expose proof_run policy")?;
    let pr = proof_run
        .get("pr")
        .and_then(toml::Value::as_table)
        .context("repo policy should expose proof_run PR defaults")?;

    check_settings(
        pr,
        &[
            ("default_enabled", true.into()),
            ("profile", "fast".into()),
            ("required", false.into()),
            ("artifact_name", "fast-proof-run".into()),
        ],
    );
    Ok(())
}

#[test]
fn proof_policy_json_reports_current_schema() -> Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-policy", "--json"])?;
    assert!(success, "proof-policy --json failed. stderr: {stderr}");
    let value: Json = serde_json::from_str(&stdout).context("proof-policy --json")?;
    let scope_count = value
        .get("scope_count")
        .and_then(Json::as_u64)
        .context("scope_count should be a JSON number")?;
    assert!(scope_count > 0, "scope_count should report active scopes");

    for (path, expected) in [
        ("/ok", json!(true)),
        ("/schema", json!("tokmd.proof_policy.v1")),
        ("/allowlist_count", json!(1)),
        ("/fixture_blob_rule_count", json!(1)),
        ("/dependency_boundary_count", json!(1)),
        ("/executor/family", json!("coverage")),
        ("/executor/ci_execution", json!("explicit_opt_in")),
        ("/executor/max_dry_run_commands", json!(1)),
        ("/executor/pr/default_enabled", json!(true)),
        ("/executor/pr/required", json!(false)),
        ("/executor/pr/max_commands", json!(2)),
        ("/executor/pr/codecov_upload", json!(false)),
        ("/executor/promotion/window", json!("last_successful_runs")),
        ("/executor/promotion/run_limit", json!(100)),
        ("/executor/promotion/min_observations", json!(1)),
        ("/executor/promotion/min_executed", json!(4)),
        ("/executor/promotion/min_scopes", json!(4)),
        ("/executor/promotion/min_artifacts", json!(4)),
        ("/executor/promotion/min_passing_collector_runs", json!(1)),
        ("/executor/promotion/required_gate", json!(false)),
        ("/executor/promotion/default_codecov_upload", json!(false)),
        ("/proof_run/pr/default_enabled", json!(true)),
        ("/proof_run/pr/profile", json!("fast")),
        ("/proof_run/pr/required", json!(false)),
        ("/proof_run/pr/artifact_name", json!("fast-proof-run")),
    ] {
        assert_eq!(value.pointer(path), Some(&expected), "policy field {path}");
    }
    Ok(())
}

#[test]
fn proof_policy_json_output_writes_report_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp
        .path()
        .join("proof-policy-w90")
        .join("proof-policy.json");
    let path_arg = path.to_str().context("proof-policy output path")?;
    let (stdout, stderr, success) =
        run_xtask(&["proof-policy", "--json", "--json-output", path_arg])?;

    assert!(
        success,
        "proof-policy --json-output failed. stderr: {stderr}"
    );
    assert!(stdout.contains("\"schema\": \"tokmd.proof_policy.v1\""));
    assert!(path.is_file(), "proof-policy artifact should be written");

    let written = fs::read_to_string(&path).context("proof-policy artifact should be readable")?;
    let stdout_json: Json =
        serde_json::from_str(&stdout).context("stdout proof-policy report should be JSON")?;
    let written_json: Json =
        serde_json::from_str(&written).context("written proof-policy report should be JSON")?;

    assert_eq!(
        written_json.get("schema"),
        Some(&json!("tokmd.proof_policy.v1"))
    );
    assert_eq!(written_json, stdout_json);
    Ok(())
}

#[test]
fn xtask_help_mentions_proof_policy() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["--help"])?;

    assert!(success, "xtask --help failed. stderr: {stderr}");
    assert!(stdout.contains("proof-policy"), "stdout: {stdout}");
    Ok(())
}
