//! Deep CLI tests for `tokmd sensor` – conforming sensor producing
//! `sensor.report.v1` envelope.
//!
//! All tests require the `git` feature flag and a working `git` binary.

#![cfg(feature = "git")]
mod common;

#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/sensor_bundle.rs"]
mod sensor_bundle;
use anyhow::Context as _;
use assert_cmd::Command;
use serde_json::Value;

fn tokmd() -> Command {
    let mut command = receipt_cmd::command(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    command
        .env_remove("TOKMD_GIT_BASE_REF")
        .env_remove("GITHUB_BASE_REF");
    Command::from_std(command)
}

fn run_sensor_json(dir: &std::path::Path) -> anyhow::Result<Value> {
    let output_path = dir.join("artifacts").join("tokmd").join("report.json");

    let output = tokmd()
        .current_dir(dir)
        .args(["sensor", "--base", "main", "--head", "HEAD", "--output"])
        .arg(&output_path)
        .arg("--format")
        .arg("json")
        .output()
        .context("run tokmd sensor")?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    Ok(serde_json::from_slice(&output.stdout)?)
}

// ---------------------------------------------------------------------------
// 1. Schema compliance
// ---------------------------------------------------------------------------

#[test]
fn sensor_json_schema_is_report_v1() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { println!(\"hi\"); }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    assert_eq!(json["schema"], "sensor.report.v1");
    Ok(())
}

#[test]
fn sensor_json_has_tool_metadata() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    assert_eq!(json["tool"]["name"], "tokmd");
    assert!(json["tool"]["version"].is_string());
    Ok(())
}

#[test]
fn sensor_json_has_verdict() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    let verdict = json
        .get("verdict")
        .context("missing verdict")?
        .as_str()
        .unwrap_or("");
    let valid = ["pass", "fail", "warn", "skip", "pending"];
    assert!(
        valid.contains(&verdict),
        "verdict should be one of {valid:?}, got: {verdict}"
    );
    Ok(())
}

#[test]
fn sensor_json_has_summary_string() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    assert!(json["summary"].is_string(), "summary should be a string");
    assert!(
        json.get("summary")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty()),
        "summary should not be empty"
    );
    Ok(())
}

#[test]
fn sensor_json_has_findings_array() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    assert!(json["findings"].is_array(), "findings should be an array");
    Ok(())
}

#[test]
fn sensor_json_has_generated_at_timestamp() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    assert!(
        json["generated_at"].is_string(),
        "generated_at should be ISO 8601 string"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// 2. Artifacts
// ---------------------------------------------------------------------------

#[test]
fn sensor_creates_report_and_sidecar_files() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { println!(\"hi\"); }\n")],
    )?;

    let report_path = dir
        .path()
        .join("artifacts")
        .join("tokmd")
        .join("report.json");

    let output = tokmd()
        .current_dir(dir.path())
        .args(["sensor", "--base", "main", "--head", "HEAD", "--output"])
        .arg(&report_path)
        .arg("--format")
        .arg("json")
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    assert!(report_path.exists(), "report.json should be created");

    let comment_path = report_path
        .parent()
        .context("missing parent directory")?
        .join("comment.md");
    assert!(comment_path.exists(), "comment.md should be created");

    let sidecar = report_path
        .parent()
        .context("missing parent directory")?
        .join("extras")
        .join("cockpit_receipt.json");
    assert!(
        sidecar.exists(),
        "cockpit_receipt.json sidecar should be created"
    );
    Ok(())
}

#[test]
fn sensor_json_artifacts_list_has_expected_ids() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { println!(\"hello\"); }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    let artifacts = json
        .get("artifacts")
        .context("missing artifacts")?
        .as_array()
        .context("artifacts array")?;
    let ids: Vec<&str> = artifacts
        .iter()
        .filter_map(|a| a.get("id").and_then(serde_json::Value::as_str))
        .collect();

    for expected in ["receipt", "cockpit", "comment"] {
        assert!(
            ids.contains(&expected),
            "artifacts should contain '{expected}', got: {ids:?}"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Markdown format
// ---------------------------------------------------------------------------

#[test]
fn sensor_md_produces_markdown_report() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let report_path = dir
        .path()
        .join("artifacts")
        .join("tokmd")
        .join("report.json");

    let output = tokmd()
        .current_dir(dir.path())
        .args(["sensor", "--base", "main", "--head", "HEAD", "--output"])
        .arg(&report_path)
        .arg("--format")
        .arg("md")
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains("## Sensor Report: tokmd"),
        "markdown should contain Sensor Report header"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// 4. Data section contains gates
// ---------------------------------------------------------------------------

#[test]
fn sensor_data_section_has_gates() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { println!(\"hello\"); }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    assert!(json["data"].is_object(), "data should be present");
    assert!(
        json["data"]["gates"].is_object(),
        "data.gates should be present"
    );
    assert!(
        json["data"]["gates"]["items"].is_array(),
        "data.gates.items should be an array"
    );
    Ok(())
}

#[test]
fn sensor_gates_contain_mutation_gate() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { println!(\"hi\"); }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    let items = json
        .get("data")
        .context("missing data")?
        .get("gates")
        .context("missing gates")?
        .get("items")
        .context("missing items")?
        .as_array()
        .context("gate items")?;
    let mutation = items
        .iter()
        .find(|g| g.get("id").and_then(serde_json::Value::as_str) == Some("mutation"));
    assert!(mutation.is_some(), "mutation gate should always be present");
    Ok(())
}

// ---------------------------------------------------------------------------
// 5. On-disk report matches stdout
// ---------------------------------------------------------------------------

#[test]
fn sensor_on_disk_report_matches_stdout() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let report_path = dir
        .path()
        .join("artifacts")
        .join("tokmd")
        .join("report.json");

    let output = tokmd()
        .current_dir(dir.path())
        .args(["sensor", "--base", "main", "--head", "HEAD", "--output"])
        .arg(&report_path)
        .arg("--format")
        .arg("json")
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let stdout_json: Value =
        serde_json::from_slice(&output.stdout).context("valid JSON from stdout")?;
    let disk_json: Value = serde_json::from_str(&std::fs::read_to_string(&report_path)?)
        .context("valid JSON on disk")?;

    assert_eq!(
        stdout_json["schema"], disk_json["schema"],
        "schema should match between stdout and disk"
    );
    assert_eq!(
        stdout_json["verdict"], disk_json["verdict"],
        "verdict should match between stdout and disk"
    );

    sensor_bundle::verify(dir.path(), &stdout_json)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 6. Docs-only change scenario
// ---------------------------------------------------------------------------

#[test]
fn sensor_docs_only_change_produces_skip_verdict() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[
            ("src/lib.rs", "fn main() {}\n"),
            ("README.md", "# Project\n"),
        ],
        &[("README.md", "# Project\n\nUpdated docs.\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    assert_eq!(
        json["verdict"], "skip",
        "docs-only change should produce skip verdict, got: {}",
        json["verdict"]
    );

    let findings = json
        .get("findings")
        .context("missing findings")?
        .as_array()
        .context("findings array")?;
    assert!(
        findings.is_empty(),
        "docs-only change should have no findings"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// 7. Capabilities section
// ---------------------------------------------------------------------------

#[test]
fn sensor_json_has_capabilities_or_null() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let json = run_sensor_json(dir.path())?;

    // A missing or null optional map decodes as None. Validate every
    // reported value against the same envelope type used by consumers.
    let report: tokmd_envelope::SensorReport = serde_json::from_value(json.clone())?;
    assert_eq!(
        report.capabilities.is_some(),
        json.get("capabilities").is_some_and(Value::is_object)
    );
    Ok(())
}
