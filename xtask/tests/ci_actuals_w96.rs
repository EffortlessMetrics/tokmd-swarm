#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn workflow_step<'a>(job: &'a str, marker: &str) -> Result<&'a str> {
    job.split("\n      - ")
        .find(|step| step.starts_with(marker))
        .with_context(|| format!("missing workflow step {marker}"))
}

fn job_by_key<'a>(jobs: &'a [serde_json::Value], key: &str) -> Result<&'a serde_json::Value> {
    jobs.iter()
        .find(|job| job.get("name").and_then(serde_json::Value::as_str) == Some(key))
        .with_context(|| format!("missing job {key}"))
}

#[test]
fn ci_actuals_help_mentions_receipt_inputs() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["ci-actuals", "--help"])?;

    assert!(success, "ci-actuals --help failed. stderr: {stderr}");
    assert!(stdout.contains("--needs"), "stdout: {stdout}");
    assert!(stdout.contains("--timings"), "stdout: {stdout}");
    assert!(stdout.contains("--output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn ci_actuals_writes_schema_stable_receipt() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let needs = temp.path().join("needs.json");
    let timings = temp.path().join("timings.json");
    let output = temp.path().join("ci-actuals.json");
    let summary = temp.path().join("step-summary.md");
    fs::write(
        &needs,
        r#"{
          "build": {"result": "failure", "outputs": {"actual_lem": "13"}},
          "docs-check": {"result": "success", "outputs": {"docs": "ok", "route_target": "hosted", "estimated_lem": "3", "estimate_source": "static"}},
          "mutation": {"result": "skipped", "outputs": {"skip_reason": "not_selected_by_policy"}}
        }"#,
    )
    .context("needs json")?;
    fs::write(
        &timings,
        r#"{
          "build": {"duration_seconds": 180.0, "queue_seconds": 12.0},
          "docs-check": {"duration_seconds": 75.0, "actual_lem": 1.5, "runner": "ubuntu-latest", "cache_hit": true}
        }"#,
    )
    .context("timings json")?;

    let (stdout, stderr, success) = run_xtask(&[
        "ci-actuals",
        "--needs",
        needs.to_str().context("needs path")?,
        "--timings",
        timings.to_str().context("timings path")?,
        "--output",
        output.to_str().context("output path")?,
        "--github-summary",
        summary.to_str().context("summary path")?,
        "--sha",
        "abc123",
    ])?;

    assert!(success, "ci-actuals failed. stderr: {stderr}");
    assert!(
        stdout.contains("CI actuals receipt written"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("CI actuals summary appended"),
        "stdout: {stdout}"
    );
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(output).context("receipt body")?)
            .context("receipt json")?;
    assert_eq!(value["schema"], "tokmd.ci_actuals.v3");
    assert_eq!(value["schema_version"], 3);
    assert_eq!(value["sha"], "abc123");
    assert_eq!(value["status"]["job_count"], 3);
    assert_eq!(value["status"]["timed_job_count"], 2);
    assert_eq!(
        value["status"]["missing_timing"],
        serde_json::json!(["mutation"])
    );
    let jobs = value
        .get("jobs")
        .and_then(serde_json::Value::as_array)
        .context("jobs array")?;
    let build = job_by_key(jobs, "build")?;
    assert_eq!(build["lane_id"], "build_test_linux");
    assert_eq!(build["selected"].as_bool(), Some(true));
    assert_eq!(build["result"], "failure");
    assert_eq!(build["queue_seconds"].as_f64(), Some(12.0));
    assert_eq!(build["actual_lem"].as_f64(), Some(13.0));

    let docs = job_by_key(jobs, "docs-check")?;
    assert_eq!(docs["summary_key"], "docs-check");
    assert_eq!(docs["lane_id"], "docs_check");
    assert_eq!(
        docs["aliases"],
        serde_json::json!(["docs-check", "docs_check"])
    );
    assert_eq!(docs["selected"].as_bool(), Some(true));
    assert_eq!(docs["route_target"], "hosted");
    assert_eq!(docs["estimated_lem"].as_f64(), Some(3.0));
    assert_eq!(docs["actual_lem"].as_f64(), Some(1.5));
    assert_eq!(docs["estimate_source"], "static");
    assert_eq!(docs["timing_status"], "measured");

    let mutation = job_by_key(jobs, "mutation")?;
    assert_eq!(mutation["lane_id"], "mutation_required");
    assert_eq!(mutation["selected"].as_bool(), Some(false));
    assert_eq!(mutation["skip_reason"], "not_selected_by_policy");
    assert_eq!(mutation["timing_status"], "missing");

    let summary_body = fs::read_to_string(summary).context("summary body")?;
    assert!(summary_body.contains("## CI Actuals (advisory)"));
    assert!(
        summary_body.contains(
            "| `docs_check` | `success` | yes | 3 | 1.5 | 75s | unknown | hosted | no (`static`) |"
        ),
        "{summary_body}"
    );
    assert!(
        summary_body
            .contains("| `mutation` skip reason |  |  |  |  |  |  |  | not_selected_by_policy |"),
        "{summary_body}"
    );
    Ok(())
}

#[test]
fn ci_actuals_matches_proof_and_macos_lanes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let needs = temp.path().join("needs.json");
    let timings = temp.path().join("timings.json");
    let output = temp.path().join("receipt.json");
    fs::write(&needs, r#"{"build-macos":{"result":"success"}}"#)?;
    fs::write(
        &timings,
        r#"{
          "affected-plan": {"observed_result":"success","duration_seconds":82},
          "fast-proof-run": {"observed_result":"success","duration_seconds":88},
          "build-macos": 95,
          "unknown": {"observed_result":"success","duration_seconds":60}
        }"#,
    )?;
    let (_, stderr, success) = run_xtask(&[
        "ci-actuals",
        "--needs",
        needs.to_str().context("needs path")?,
        "--timings",
        timings.to_str().context("timings path")?,
        "--output",
        output.to_str().context("receipt path")?,
    ])?;
    assert!(success, "ci-actuals failed. stderr: {stderr}");
    let receipt: serde_json::Value = serde_json::from_slice(&fs::read(output)?)?;
    let jobs = receipt
        .get("jobs")
        .and_then(serde_json::Value::as_array)
        .context("jobs")?;
    assert_eq!(jobs.len(), 3);
    assert_eq!(receipt["status"]["timed_job_count"], 3);
    assert_eq!(
        receipt["status"]["unused_timing"],
        serde_json::json!(["unknown"])
    );
    for (key, lane, seconds) in [
        ("affected-plan", "affected_proof_plan", 82.0),
        ("fast-proof-run", "fast_proof_run_advisory", 88.0),
        ("build-macos", "build_macos_push", 95.0),
    ] {
        let row = job_by_key(jobs, key)?;
        assert_eq!(row["summary_key"], key);
        assert_eq!(row["lane_id"], lane);
        assert_eq!(row["duration_seconds"].as_f64(), Some(seconds));
        assert_eq!(row["result"], "success");
        assert_eq!(row["selected"], true);
        let aliases = row
            .get("aliases")
            .and_then(serde_json::Value::as_array)
            .context("aliases")?;
        assert!(aliases.iter().any(|v| v == key));
        assert!(aliases.iter().any(|v| v == lane));
        if key == "build-macos" {
            assert!(aliases.iter().any(|v| v == "build_test_macos"));
        }
    }
    Ok(())
}

#[test]
fn proof_timings_require_a_measured_success_and_respect_needs() -> Result<()> {
    use serde_json::json;

    let temp = tempfile::tempdir()?;
    let needs = temp.path().join("needs.json");
    let timings = temp.path().join("timings.json");
    let output = temp.path().join("receipt.json");
    fs::write(&needs, r#"{"fast-proof-run":{"result":"skipped"}}"#)?;
    let args = [
        "ci-actuals",
        "--needs",
        needs.to_str().context("needs path")?,
        "--timings",
        timings.to_str().context("timings path")?,
        "--output",
        output.to_str().context("receipt path")?,
    ];
    for observation in [
        json!(42),
        json!({"duration_seconds":42}),
        json!({"observed_result":"failure","duration_seconds":42}),
        json!({"observed_result":"success"}),
    ] {
        let samples = json!({
            "affected-plan": observation,
            "fast-proof-run": {"observed_result":"success","duration_seconds":10},
            "build": {"observed_result":"success","duration_seconds":11}
        });
        fs::write(&timings, serde_json::to_vec(&samples)?)?;
        let (_, stderr, success) = run_xtask(&args)?;
        assert!(success, "{stderr}");
        let receipt: serde_json::Value = serde_json::from_slice(&fs::read(&output)?)?;
        let jobs = receipt
            .get("jobs")
            .and_then(serde_json::Value::as_array)
            .context("jobs")?;
        assert_eq!(jobs.len(), 1);
        let row = job_by_key(jobs, "fast-proof-run")?;
        assert_eq!(row["result"], "skipped");
        assert_eq!(row["selected"], false);
        assert_eq!(row["timing_status"], "missing");
        assert_eq!(receipt["status"]["timed_job_count"], 0);
        assert_eq!(
            receipt["status"]["unused_timing"],
            json!(["affected-plan", "build", "fast-proof-run"])
        );
    }
    fs::write(
        &timings,
        r#"{"affected-plan":{"observed_result":"success","duration_seconds":-1}}"#,
    )?;
    let (_, stderr, success) = run_xtask(&args)?;
    assert!(!success);
    assert!(
        stderr.contains("duration_seconds must be a finite non-negative number"),
        "{stderr}"
    );
    Ok(())
}

#[test]
fn ci_actuals_uploads_receipt_before_advisory_summary() -> Result<()> {
    let workflow = fs::read_to_string(workspace_root().join(".github/workflows/ci.yml"))
        .context("read ci workflow")?;
    let (_, ci_actuals) = workflow
        .split_once("\n  ci-actuals:\n")
        .context("CI actuals job should exist")?;

    // Match the action, not its ref: this test pins step *ordering*, and
    // Dependabot legitimately rewrites version refs (tag -> pinned SHA)
    // underneath it. `dtolnay/rust-toolchain@stable` keeps its ref because
    // `stable` is a branch, not a version the github-actions group rewrites.
    let checkout_idx = ci_actuals
        .find("actions/checkout@")
        .context("CI actuals checkout step")?;
    let toolchain_idx = ci_actuals
        .find("dtolnay/rust-toolchain@stable")
        .context("CI actuals toolchain step")?;
    let cache_idx = ci_actuals
        .find("Swatinem/rust-cache@")
        .context("CI actuals cache step")?;
    let timings_idx = ci_actuals
        .find("Generate CI timings sidecar")
        .context("generate CI timings sidecar step")?;
    let generate_idx = ci_actuals
        .find("Generate CI actuals receipt")
        .context("generate CI actuals receipt step")?;
    let upload_idx = ci_actuals
        .find("Upload CI actuals receipt")
        .context("upload CI actuals receipt step")?;
    let summary_idx = ci_actuals
        .find("Publish advisory lane summary")
        .context("publish advisory lane summary step")?;

    assert!(
        checkout_idx < toolchain_idx && toolchain_idx < cache_idx && cache_idx < timings_idx,
        "setup should happen before timing collection"
    );
    assert!(
        timings_idx < generate_idx,
        "timing collection should happen before receipt generation"
    );
    assert!(
        generate_idx < upload_idx,
        "upload must follow receipt generation"
    );
    assert!(
        upload_idx < summary_idx,
        "receipt upload must happen before advisory summary"
    );
    let setup_block = ci_actuals
        .get(checkout_idx..timings_idx)
        .context("setup step range")?;
    let timings_block = ci_actuals
        .get(timings_idx..generate_idx)
        .context("timings step range")?;
    let generate_block = ci_actuals
        .get(generate_idx..upload_idx)
        .context("generate step range")?;
    let upload_block = ci_actuals
        .get(upload_idx..summary_idx)
        .context("upload step range")?;
    let summary_block = ci_actuals
        .get(summary_idx..)
        .context("summary step range")?;

    for action in [
        "uses: actions/checkout@",
        "uses: dtolnay/rust-toolchain@stable",
        "uses: Swatinem/rust-cache@",
    ] {
        assert!(
            workflow_step(ci_actuals, action)?.contains("continue-on-error: true"),
            "{action} should remain best-effort telemetry setup"
        );
    }
    assert!(setup_block.contains("Reuse an already selected compiler"));
    for (name, phase) in [
        ("Generate CI timings sidecar", "phase_budget_4"),
        ("Generate CI actuals receipt", "phase_budget_5"),
        ("Upload CI actuals receipt", "phase_budget_6"),
    ] {
        let step = workflow_step(ci_actuals, &format!("name: {name}\n"))?;
        let condition = step
            .lines()
            .find(|line| line.trim_start().starts_with("if:"))
            .context("reporting step condition")?;
        assert!(
            condition.contains("always()")
                && condition.contains("steps.job_budget.outcome == 'success'")
                && condition.contains(&format!("steps.{phase}.outcome == 'success'")),
            "{name} must report after source failures only with valid source and phase admission"
        );
        assert!(
            step.contains(&format!("fromJSON(steps.{phase}.outputs.minutes || '1')")),
            "{name} must retain its admitted native timeout"
        );
    }
    assert!(
        ci_actuals.contains("permissions:\n      contents: read\n      actions: read"),
        "CI actuals job should request only read permissions needed for checkout and job timing lookup"
    );
    assert!(ci_actuals.contains("continue-on-error: true"));
    assert!(timings_block.contains("continue-on-error: true"));
    assert!(
        timings_block.contains("GITHUB_TOKEN: ${{ github.token }}"),
        "timing lookup should use the ephemeral workflow token"
    );
    assert!(
        timings_block.contains("/attempts/{run_attempt}/jobs"),
        "timing lookup should read the current run attempt"
    );
    assert!(
        timings_block.contains("if job.get(\"conclusion\") != \"success\":"),
        "timing sidecar should only collect successful job durations"
    );
    assert!(
        timings_block.contains("\"Tokmd Rust Result\": \"tokmd-rust-result\"")
            && timings_block.contains("\"Docs Check\": \"docs-check\""),
        "timing lookup should map hosted job display names back to needs keys"
    );
    assert!(
        timings_block.contains("target/ci/timings.json"),
        "workflow should persist the timing sidecar"
    );
    assert!(
        timings_block.contains("record = {\"duration_seconds\": duration_seconds}")
            && timings_block.contains("record[\"runner\"] = runner"),
        "timing sidecar should preserve duration and runner label observations"
    );
    assert!(generate_block.contains("continue-on-error: true"));
    assert!(
        generate_block.contains("printf '%s\\n' \"${NEEDS_JSON}\" > target/ci/needs.json"),
        "workflow should persist the raw needs payload"
    );
    assert!(
        generate_block.contains("cargo xtask ci-actuals"),
        "workflow should call the ci-actuals command"
    );
    assert!(
        generate_block.contains("timing_args=()")
            && generate_block.contains("if [ -s target/ci/timings.json ]; then")
            && generate_block.contains("timing_args=(--timings target/ci/timings.json)")
            && generate_block.contains("\"${timing_args[@]}\""),
        "workflow should use the timing sidecar only when it exists"
    );
    assert!(
        generate_block.contains("--output target/ci/ci-actuals.json"),
        "workflow should write the stable ci-actuals path"
    );
    assert!(
        generate_block.contains("--github-summary \"$GITHUB_STEP_SUMMARY\""),
        "workflow should publish a human-readable CI actuals table"
    );
    assert!(upload_block.contains("continue-on-error: true"));
    assert!(
        upload_block.contains("name: ci-actuals"),
        "workflow should upload a named ci-actuals artifact"
    );
    assert!(
        upload_block.contains("target/ci/needs.json")
            && upload_block.contains("target/ci/timings.json")
            && upload_block.contains("target/ci/ci-actuals.json"),
        "workflow should upload CI actuals inputs and receipt"
    );
    assert!(
        upload_block.contains("if-no-files-found: warn"),
        "receipt upload should tolerate missing timing sidecars"
    );
    assert!(
        summary_block.contains("continue-on-error: true"),
        "advisory lane summary must not block merge"
    );
    assert!(
        summary_block.contains("Branch protection uses `Tokmd Rust Result` only"),
        "advisory summary should document the single required check"
    );
    assert!(
        !summary_block.contains("sys.exit(1)"),
        "advisory summary must not fail the job"
    );
    Ok(())
}

#[test]
fn pr_plan_downloads_ci_actuals_cache_before_planning() -> Result<()> {
    let workflow = fs::read_to_string(workspace_root().join(".github/workflows/pr-plan.yml"))
        .context("read PR Plan workflow")?;

    assert!(
        workflow.contains("permissions:\n  actions: read\n  contents: read\n  pull-requests: read"),
        "PR Plan should request only read permissions needed to inspect prior CI actual artifacts"
    );

    let fetch_idx = workflow
        .find("Fetch base ref")
        .context("fetch base step should exist")?;
    let download_idx = workflow
        .find("Download recent CI actuals cache")
        .context("actuals cache download step should exist")?;
    let plan_idx = workflow
        .find("Generate PR plan")
        .context("generate PR plan step should exist")?;
    let verify_idx = workflow
        .find("Verify PR plan receipts")
        .context("verify PR plan receipts step should exist")?;

    assert!(
        fetch_idx < download_idx && download_idx < plan_idx && plan_idx < verify_idx,
        "PR Plan should fetch refs, download actuals cache, plan, then verify receipts"
    );

    let download_block = workflow
        .get(download_idx..plan_idx)
        .context("download step range")?;
    let plan_block = workflow
        .get(plan_idx..verify_idx)
        .context("plan step range")?;

    assert!(download_block.contains("continue-on-error: true"));
    assert!(
        download_block.contains("GH_TOKEN: ${{ github.token }}"),
        "actuals cache download should use the ephemeral workflow token"
    );
    assert!(
        download_block.contains("target/ci/actuals-cache"),
        "actuals cache should be local to target/ci"
    );
    assert!(
        download_block
            .contains("gh run list --workflow CI --branch main --status success --limit 5")
            && download_block.contains("gh run download \"${run_id}\" --name ci-actuals"),
        "PR Plan should read recent successful main CI actuals artifacts"
    );
    assert!(
        download_block.contains("Downloaded ${count} CI actuals receipt(s)"),
        "workflow summary should expose how many actuals receipts were available"
    );
    assert!(
        download_block.contains("## CI actuals cache (advisory)")
            && download_block.contains("Downloaded ${count} recent \\`ci-actuals\\` receipt(s)")
            && download_block.contains("falls back to static \\`base_lem\\` estimates")
            && download_block.contains(">> \"$GITHUB_STEP_SUMMARY\""),
        "PR Plan step summary should make actuals-cache availability visible"
    );

    assert!(
        plan_block.contains("actuals_args=()")
            && plan_block.contains("if [ -d target/ci/actuals-cache ] && find target/ci/actuals-cache -name '*.json' -print -quit | grep -q .; then")
            && plan_block.contains("actuals_args=(--actuals-dir target/ci/actuals-cache)")
            && plan_block.contains("\"${actuals_args[@]}\""),
        "ci-plan should receive --actuals-dir only when cached receipts exist"
    );
    Ok(())
}

#[test]
fn ci_actuals_docs_explain_receipt_status_and_timing_semantics() -> Result<()> {
    let root = workspace_root();
    let artifacts = fs::read_to_string(root.join("docs/artifacts.md"))
        .context("artifact glossary should be readable")?;
    let ci_actuals = fs::read_to_string(root.join("docs/ci/ci-actuals.md"))
        .context("CI actuals docs should be readable")?;
    let pr_plan = fs::read_to_string(root.join("docs/ci/pr-plan.md"))
        .context("PR Plan docs should be readable")?;
    let learned_estimates = fs::read_to_string(root.join("docs/ci/learned-estimates.md"))
        .context("learned estimates docs should be readable")?;
    let budget_guard = fs::read_to_string(root.join("docs/ci/budget-guard.md"))
        .context("budget guard docs should be readable")?;

    assert!(
        artifacts.contains("Read CI actuals")
            && artifacts.contains("target/ci/ci-actuals.json")
            && artifacts.contains("target/ci/needs.json")
            && artifacts.contains("target/ci/timings.json"),
        "artifact glossary should name the CI actuals receipt and source inputs as the first reading surface"
    );
    assert!(
        artifacts.contains("canonical lane id")
            && artifacts.contains("selected/skipped status")
            && artifacts.contains("optional skip reason"),
        "artifact glossary should summarize stabilized CI actuals fields"
    );

    for text in [
        "`summary_key`",
        "`lane_id`",
        "`aliases`",
        "`selected`",
        "`skip_reason`",
        "`route_target`",
        "`estimated_lem`",
        "`actual_lem`",
        "`queue_seconds`",
        "`estimate_source`",
        "This is an execution skip reason, not proof-policy authorization",
    ] {
        assert!(
            ci_actuals.contains(text),
            "CI actuals docs should explain stabilized field `{text}`"
        );
    }

    for text in [
        "`status.ok` means the receipt was generated successfully",
        "every CI job passed",
        "`jobs[].result` is the per-required-job result",
        "`jobs[].summary_key`",
        "`jobs[].lane_id`",
        "`jobs[].aliases`",
        "`jobs[].selected`",
        "`skip_reason`",
        "`route_target`",
        "`estimated_lem`",
        "`actual_lem`",
        "`queue_seconds`",
        "`estimate_source`",
        "`status.missing_timing` means timing telemetry was unavailable",
        "It is not a zero-second duration",
        "`duration_seconds`",
        "`duration_minutes`",
        "`runner`",
        "`cache_hit`",
        "They do not promote learned estimates",
        "`status.unused_timing` records timing sidecar entries",
        "downloads recent successful `CI` run",
        "`ci-actuals` artifacts from `main`",
        "falls back to static `base_lem` values",
    ] {
        assert!(
            pr_plan.contains(text),
            "PR Plan docs should explain CI actuals reader guidance `{text}`"
        );
    }

    for text in [
        "best-effort cache of recent successful",
        "passes `--actuals-dir target/ci/actuals-cache`",
        "When no receipt is available",
        "`base_lem` estimates remain the fallback",
    ] {
        assert!(
            learned_estimates.contains(text),
            "learned-estimates docs should explain hosted actuals-cache behavior `{text}`"
        );
    }

    for text in [
        "best-effort cache of recent successful `main` CI",
        "When no cache receipt is available",
        "the static floor is",
        "the estimate",
    ] {
        assert!(
            budget_guard.contains(text),
            "budget guard docs should explain learned/static estimate fallback `{text}`"
        );
    }

    for stale in [
        "hosted PR Plan workflow currently uses static estimates",
        "hosted PR Plan workflow currently uses static `base_lem`",
        "must wire that directory in before hosted PRs use learned estimates",
        "unless a future workflow change provides",
    ] {
        assert!(
            !pr_plan.contains(stale)
                && !learned_estimates.contains(stale)
                && !budget_guard.contains(stale),
            "docs should not retain stale hosted-static wording: {stale}"
        );
    }
    Ok(())
}
