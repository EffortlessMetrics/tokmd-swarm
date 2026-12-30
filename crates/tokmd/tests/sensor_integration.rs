//! Integration tests for the `tokmd sensor` command.

#![cfg(feature = "git")]
mod common;

#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/sensor_bundle.rs"]
mod sensor_bundle;
use anyhow::Context as _;
use assert_cmd::Command;
use tempfile::tempdir;

#[test]
fn sensor_json_outputs_artifacts_and_data() -> anyhow::Result<()> {
    // Given: A git repository with a main branch and a feature branch with code changes
    // When: User runs `tokmd sensor --base main --head HEAD --output report.json --format json`
    // Then: Output should include sensor report with artifacts (receipt, cockpit, comment)
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;

    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
    common::try_git_add_commit(dir.path(), "Initial commit")?;

    common::try_git_checkout_new_branch(dir.path(), "feature")?;

    std::fs::write(
        dir.path().join("src/lib.rs"),
        "fn main() { println!(\"hi\"); }\n",
    )?;
    std::fs::write(dir.path().join("src/extra.rs"), "fn extra() {}\n")?;
    common::try_git_add_commit(dir.path(), "Add changes")?;

    let output_path = dir
        .path()
        .join("artifacts")
        .join("tokmd")
        .join("report.json");
    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .arg("sensor")
        .arg("--base")
        .arg("main")
        .arg("--head")
        .arg("HEAD")
        .arg("--output")
        .arg(&output_path)
        .arg("--format")
        .arg("json")
        .output()
        .context("run tokmd sensor")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tokmd sensor failed: {stderr}");
    }

    assert!(output_path.exists());
    let comment_path = output_path
        .parent()
        .context("missing parent directory")?
        .join("comment.md");
    let sidecar_path = output_path
        .parent()
        .context("missing parent directory")?
        .join("extras")
        .join("cockpit_receipt.json");
    assert!(comment_path.exists());
    assert!(sidecar_path.exists());

    let stdout = String::from_utf8(output.stdout).context("stdout utf8")?;
    let json: serde_json::Value = serde_json::from_str(&stdout).context("valid JSON")?;
    assert_eq!(json["schema"], "sensor.report.v1");
    assert_eq!(json["tool"]["name"], "tokmd");
    assert!(json.get("data").is_some());

    let artifacts = json
        .get("artifacts")
        .and_then(|v| v.as_array())
        .context("artifacts array")?;
    let ids: std::collections::BTreeSet<_> = artifacts
        .iter()
        .filter_map(|a| a.get("id").and_then(|id| id.as_str()))
        .collect();
    for id in ["receipt", "cockpit", "comment"] {
        assert!(ids.contains(id), "missing artifact id {id}");
    }

    sensor_bundle::verify(dir.path(), &json)?;
    Ok(())
}

#[test]
fn sensor_md_outputs_markdown() -> anyhow::Result<()> {
    // Given: A git repository with a main branch and a feature branch with code changes
    // When: User runs `tokmd sensor --base main --head HEAD --output report.json --format md`
    // Then: Output should include markdown report with "Sensor Report" header
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;

    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
    common::try_git_add_commit(dir.path(), "Initial")?;

    common::try_git_checkout_new_branch(dir.path(), "feature")?;

    std::fs::write(dir.path().join("src/lib.rs"), "fn main() { }\n")?;
    common::try_git_add_commit(dir.path(), "Update")?;

    let output_path = dir
        .path()
        .join("artifacts")
        .join("tokmd")
        .join("report.json");
    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .arg("sensor")
        .arg("--base")
        .arg("main")
        .arg("--head")
        .arg("HEAD")
        .arg("--output")
        .arg(&output_path)
        .arg("--format")
        .arg("md")
        .output()
        .context("run tokmd sensor md")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tokmd sensor failed: {stderr}");
    }

    let stdout = String::from_utf8(output.stdout).context("stdout utf8")?;
    assert!(stdout.contains("## Sensor Report: tokmd"));
    assert!(output_path.exists());

    Ok(())
}

// =============================================================================
// Priority 2: BDD Scenario Tests for 1.6.0 Features
// =============================================================================

#[test]
fn sensor_report_with_risk_findings() -> anyhow::Result<()> {
    // Given: A repository with hotspots exceeding thresholds
    // When: User runs `tokmd sensor --base main --head feature --format json`
    // Then: Output should include risk findings with proper severity
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;

    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
    common::try_git_add_commit(dir.path(), "Initial commit")?;

    common::try_git_checkout_new_branch(dir.path(), "feature")?;

    // Add changes that could trigger risk findings
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "fn main() { let mut x = 0; for i in 0..1000 { x += i; } }\n",
    )?;
    common::try_git_add_commit(dir.path(), "Add complex code")?;

    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .arg("sensor")
        .arg("--base")
        .arg("main")
        .arg("--head")
        .arg("HEAD")
        .arg("--format")
        .arg("json")
        .output()
        .context("run tokmd sensor")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tokmd sensor failed: {stderr}");
    }

    let stdout = String::from_utf8(output.stdout).context("stdout utf8")?;
    let json: serde_json::Value = serde_json::from_str(&stdout).context("valid JSON")?;

    // Verify sensor report structure
    assert_eq!(json["schema"], "sensor.report.v1");
    assert_eq!(json["tool"]["name"], "tokmd");

    // Verify data section exists (which may contain risk findings)
    assert!(json.get("data").is_some());

    Ok(())
}

#[test]
fn sensor_report_with_contract_changes() -> anyhow::Result<()> {
    // Given: A repository with changes to codebase structure
    // When: User runs `tokmd sensor --base main --head feature --format json`
    // Then: Output should include contract changes in the data section
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;

    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
    common::try_git_add_commit(dir.path(), "Initial commit")?;

    common::try_git_checkout_new_branch(dir.path(), "feature")?;

    // Add new files and modify existing ones
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "fn main() { println!(\"updated\"); }\n",
    )?;
    std::fs::write(dir.path().join("src/new.rs"), "fn new() {}\n")?;
    common::try_git_add_commit(dir.path(), "Add changes")?;

    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .arg("sensor")
        .arg("--base")
        .arg("main")
        .arg("--head")
        .arg("HEAD")
        .arg("--format")
        .arg("json")
        .output()
        .context("run tokmd sensor")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tokmd sensor failed: {stderr}");
    }

    let stdout = String::from_utf8(output.stdout).context("stdout utf8")?;
    let json: serde_json::Value = serde_json::from_str(&stdout).context("valid JSON")?;

    // Verify sensor report structure with contract-related data
    assert_eq!(json["schema"], "sensor.report.v1");
    assert!(json.get("data").is_some());

    Ok(())
}

#[test]
fn sensor_envelope_verdict_aggregation() -> anyhow::Result<()> {
    // Given: A sensor report with multiple findings
    // When: User runs `tokmd sensor --base main --head feature --format json`
    // Then: Output should include envelope with verdict aggregation
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;

    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
    common::try_git_add_commit(dir.path(), "Initial commit")?;

    common::try_git_checkout_new_branch(dir.path(), "feature")?;

    std::fs::write(dir.path().join("src/lib.rs"), "fn main() { }\n")?;
    common::try_git_add_commit(dir.path(), "Update")?;

    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .arg("sensor")
        .arg("--base")
        .arg("main")
        .arg("--head")
        .arg("HEAD")
        .arg("--format")
        .arg("json")
        .output()
        .context("run tokmd sensor")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tokmd sensor failed: {stderr}");
    }

    let stdout = String::from_utf8(output.stdout).context("stdout utf8")?;
    let json: serde_json::Value = serde_json::from_str(&stdout).context("valid JSON")?;

    // Verify envelope structure exists
    assert_eq!(json["schema"], "sensor.report.v1");
    assert!(json.get("data").is_some());

    // Verify artifacts section (envelope metadata)
    let artifacts = json
        .get("artifacts")
        .and_then(|v| v.as_array())
        .context("artifacts array")?;
    assert!(!artifacts.is_empty(), "artifacts should not be empty");
    let link = artifacts
        .iter()
        .find(|item| item.get("id").and_then(serde_json::Value::as_str) == Some("cockpit"))
        .context("missing cockpit sidecar")?;
    let path = link
        .get("path")
        .and_then(serde_json::Value::as_str)
        .context("missing sidecar path")?;
    assert_eq!(path, "artifacts/tokmd/extras/cockpit_receipt.json");
    let sidecar = serde_json::from_slice(&std::fs::read(dir.path().join(path))?)?;
    sensor_bundle::verify_verdict(&json, &sidecar)?;

    Ok(())
}

// =============================================================================
// Priority 3: High-Signal BDD Scenario Tests
// =============================================================================

/// Generate a Rust source file whose single function has cyclomatic complexity 17.
///
/// The function body contains 16 `if` statements (CC = 1 base + 16 branches).
fn high_cc_source(fn_name: &str) -> String {
    let mut body = format!("fn {fn_name}(x: i32) -> i32 {{\n");
    for i in 0..16 {
        body.push_str(&format!("    if x == {i} {{ return {i}; }}\n"));
    }
    body.push_str("    -1\n}\n");
    body
}

#[test]
fn scenario_docs_only_change_verdict_pass() -> anyhow::Result<()> {
    // Given: A git repo on main with src/lib.rs + README.md
    // When:  Feature branch changes ONLY README.md
    // Then:  Sensor should produce verdict=skip, findings=[], mutation gate skip
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;

    // Main branch: one Rust file + one doc file
    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
    std::fs::write(dir.path().join("README.md"), "# My Project\n")?;
    common::try_git_add_commit(dir.path(), "Initial commit")?;

    // Feature branch: change only docs
    common::try_git_checkout_new_branch(dir.path(), "feature")?;

    std::fs::write(
        dir.path().join("README.md"),
        "# My Project\n\nUpdated documentation.\n",
    )?;
    common::try_git_add_commit(dir.path(), "Update docs")?;

    let output_path = dir
        .path()
        .join("artifacts")
        .join("tokmd")
        .join("report.json");

    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .arg("sensor")
        .arg("--base")
        .arg("main")
        .arg("--head")
        .arg("HEAD")
        .arg("--output")
        .arg(&output_path)
        .arg("--format")
        .arg("json")
        .output()
        .context("run tokmd sensor")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tokmd sensor failed: {stderr}");
    }

    let stdout = String::from_utf8(output.stdout).context("stdout utf8")?;
    let json: serde_json::Value = serde_json::from_str(&stdout).context("valid JSON")?;

    // ---- Assertions ----

    // Verdict must be skip (docs-only change triggers no applicable gates)
    assert_eq!(
        json["verdict"], "skip",
        "docs-only change should produce skip verdict, got: {}",
        json["verdict"]
    );

    // Findings must be empty (no risk/contract/gate findings for docs)
    let findings = json
        .get("findings")
        .context("missing findings")?
        .as_array()
        .context("findings should be an array")?;
    assert!(
        findings.is_empty(),
        "docs-only change should produce no findings, got: {findings:?}"
    );

    // Mutation gate should be skipped (no .rs files in changeset)
    let gates = json
        .get("data")
        .context("missing data")?
        .get("gates")
        .context("missing gates")?;
    let items = gates
        .get("items")
        .context("missing items")?
        .as_array()
        .context("gate items array")?;
    let mutation_gate = items
        .iter()
        .find(|g| g.get("id").and_then(serde_json::Value::as_str) == Some("mutation"));
    {
        let mg = mutation_gate.context("missing mutation gate for docs-only change")?;
        assert_eq!(
            items
                .iter()
                .filter(|g| g.get("id").and_then(serde_json::Value::as_str) == Some("mutation"))
                .count(),
            1
        );
        assert_eq!(
            mg["status"], "skip",
            "mutation gate should be skip for docs-only change, got: {}",
            mg["status"]
        );
    }

    // Report artefact should exist on disk
    assert!(
        output_path.exists(),
        "report.json should be written to artifacts dir"
    );

    // Verify the on-disk report matches stdout
    let disk_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&output_path)?)
            .context("valid JSON on disk")?;
    assert_eq!(
        disk_json["verdict"], json["verdict"],
        "on-disk report verdict should match stdout"
    );

    Ok(())
}

#[test]
fn scenario_four_high_complexity_files_verdict_fail() -> anyhow::Result<()> {
    // Given: A git repo on main with src/lib.rs
    // When:  Feature branch adds 4 .rs files each with CC=17
    // Then:  Sensor should produce verdict=fail with complexity findings
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;

    // Main branch: minimal Rust file
    std::fs::create_dir_all(dir.path().join("src"))?;
    std::fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n")?;
    common::try_git_add_commit(dir.path(), "Initial commit")?;

    // Feature branch: add 4 files each with CC = 17
    common::try_git_checkout_new_branch(dir.path(), "feature")?;

    for i in 1..=4 {
        let name = format!("src/complex_{i}.rs");
        let fn_name = format!("complex_{i}");
        std::fs::write(dir.path().join(&name), high_cc_source(&fn_name))?;
    }

    common::try_git_add_commit(dir.path(), "Add 4 high-complexity files")?;

    let scope = [
        "src/complex_1.rs",
        "src/complex_2.rs",
        "src/complex_3.rs",
        "src/complex_4.rs",
    ];
    let head = common::git_head(dir.path()).context("fixture HEAD")?;
    common::write_mutants_summary(dir.path(), &head, &scope)?;

    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    let output = cmd
        .arg("sensor")
        .arg("--base")
        .arg("main")
        .arg("--head")
        .arg("HEAD")
        .arg("--format")
        .arg("json")
        .output()
        .context("run tokmd sensor")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("tokmd sensor failed: {stderr}");
    }

    let stdout = String::from_utf8(output.stdout).context("stdout utf8")?;
    let json: serde_json::Value = serde_json::from_str(&stdout).context("valid JSON")?;

    // ---- Assertions ----

    // Verdict must be fail (≥4 high-complexity files triggers complexity gate failure)
    assert_eq!(
        json["verdict"], "fail",
        "4 high-CC files should produce fail verdict, got: {}",
        json["verdict"]
    );

    let findings = json
        .get("findings")
        .context("missing findings")?
        .as_array()
        .context("findings should be an array")?;

    // Should contain exactly 1 gate.complexity_failed finding (severity: error)
    let gate_findings: Vec<_> = findings
        .iter()
        .filter(|f| {
            f.get("check_id").and_then(serde_json::Value::as_str) == Some("gate")
                && f.get("code").and_then(serde_json::Value::as_str) == Some("complexity_failed")
        })
        .collect();
    assert_eq!(
        gate_findings.len(),
        1,
        "expected 1 gate.complexity_failed finding, got {}",
        gate_findings.len()
    );
    assert_eq!(
        gate_findings[0]["severity"], "error",
        "gate.complexity_failed should be severity error"
    );

    // Should contain 4 risk.complexity_high findings (severity: warn)
    let risk_findings: Vec<_> = findings
        .iter()
        .filter(|f| {
            f.get("check_id").and_then(serde_json::Value::as_str) == Some("risk")
                && f.get("code").and_then(serde_json::Value::as_str) == Some("complexity_high")
        })
        .collect();
    assert_eq!(
        risk_findings.len(),
        4,
        "expected 4 risk.complexity_high findings, got {}",
        risk_findings.len()
    );
    for rf in &risk_findings {
        assert_eq!(
            rf["severity"], "warn",
            "risk.complexity_high should be severity warn"
        );
    }

    let paths: std::collections::BTreeSet<_> = risk_findings
        .iter()
        .map(|f| {
            f.pointer("/location/path")
                .and_then(serde_json::Value::as_str)
                .context("missing complexity path")
        })
        .collect::<anyhow::Result<_>>()?;
    assert_eq!(paths, scope.into_iter().collect());
    assert_eq!(status_for(&json, "mutation")?, "pass");
    // Complexity gate in data.gates should be fail
    let gates = json
        .get("data")
        .context("missing data")?
        .get("gates")
        .context("missing gates")?;
    let items = gates
        .get("items")
        .context("missing items")?
        .as_array()
        .context("gate items array")?;
    let complexity_gate = items
        .iter()
        .find(|g| g.get("id").and_then(serde_json::Value::as_str) == Some("complexity"));
    assert!(
        complexity_gate.is_some(),
        "complexity gate should be present in gate items"
    );
    assert_eq!(
        complexity_gate.context("missing complexity gate")?["status"],
        "fail",
        "complexity gate should be fail"
    );

    // The same scope and verdict with an unrelated commit must not reuse the pass.
    common::write_mutants_summary(
        dir.path(),
        "0000000000000000000000000000000000000000",
        &scope,
    )?;
    let stale = cmd.output()?;
    assert!(stale.status.success(), "second sensor run failed {stale:?}");
    let report: serde_json::Value = serde_json::from_slice(&stale.stdout)?;
    assert_eq!(report["verdict"], "fail");
    assert_eq!(status_for(&report, "complexity")?, "fail");
    assert_eq!(status_for(&report, "mutation")?, "pending");
    Ok(())
}

fn status_for<'a>(report: &'a serde_json::Value, id: &str) -> anyhow::Result<&'a str> {
    let items = report
        .pointer("/data/gates/items")
        .and_then(serde_json::Value::as_array)
        .context("missing sensor gates")?;
    let mut matching = items
        .iter()
        .filter(|it| it.get("id").and_then(serde_json::Value::as_str) == Some(id));
    let gate = matching
        .next()
        .with_context(|| format!("missing gate {id}"))?;
    anyhow::ensure!(matching.next().is_none(), "duplicate gate {id}");
    gate.get("status")
        .and_then(serde_json::Value::as_str)
        .with_context(|| format!("missing {id} status"))
}
