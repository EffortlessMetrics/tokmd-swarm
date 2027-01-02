#![cfg(feature = "analysis")]

//! BDD-style scenario tests for the `analyze` command.
//!
//! Each test follows the Given/When/Then pattern to verify key user-facing
//! workflows of the analysis command.

mod common;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// ---------------------------------------------------------------------------
// Scenario 1: Receipt preset includes derived metrics
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_receipt_then_derived_metrics_present() -> anyhow::Result<()> {
    #[path = "support/receipt_cmd.rs"]
    mod receipt_cmd;
    use anyhow::Context as _;

    // Given: a project with source files
    // When: I analyze with `receipt` preset and JSON format
    let output = receipt_cmd::command(common::fixture_root())
        .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
        .output()
        .context("failed to execute tokmd analyze --preset receipt")?;

    // Then: derived metrics include density and COCOMO fields
    assert!(
        output.status.success(),
        "analyze should succeed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let receipt: tokmd_analysis_types::AnalysisReceipt =
        serde_json::from_str(&stdout).context("expected an analysis receipt")?;
    assert_eq!(receipt.mode, "analysis");
    assert_eq!(receipt.source.inputs, ["."]);
    let derived = receipt.derived.context("missing derived metrics")?;
    // The common inventory includes mixed.md. Embedded rows must not count twice.
    let totals = derived.totals;
    assert_eq!(
        (
            totals.files,
            totals.code,
            totals.comments,
            totals.blanks,
            totals.lines
        ),
        (7, 26, 8, 3, 37)
    );
    let density = derived.doc_density.total;
    assert_eq!(
        (density.numerator, density.denominator, density.ratio),
        (8, 34, 0.2353)
    );
    let estimate = derived.cocomo.context("missing COCOMO estimate")?;
    assert_eq!((estimate.kloc, estimate.effort_pm), (0.026, 0.05));
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 2: JSON output has analysis_schema_version (schema_version=9)
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_json_then_has_schema_version() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project with source files
    // When: I analyze with `receipt` preset and JSON format
    let output = tokmd_cmd()
        .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
        .output()
        .context("failed to execute tokmd analyze --format json")?;

    // Then: output has schema_version matching ANALYSIS_SCHEMA_VERSION
    assert!(output.status.success());
    let json: Value = serde_json::from_str(
        &String::from_utf8(output.stdout).context("should decode stdout as UTF-8")?,
    )
    .context("should decode stdout as UTF-8")?;
    assert_eq!(
        json["schema_version"], 9,
        "analysis schema_version should be 9"
    );
    assert!(
        json["generated_at_ms"].is_number(),
        "should have generated_at_ms"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 3: XML output is valid XML with angle brackets
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_xml_then_valid_xml_structure() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project with source files
    // When: I analyze with `receipt` preset and XML format
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "xml"])
        .output()
        .context("failed to execute tokmd analyze --format xml")?;

    // Then: output is non-empty and contains XML angle brackets
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("should decode stdout as UTF-8")?;
    assert!(!stdout.trim().is_empty(), "XML output should not be empty");
    assert!(
        stdout.contains('<') && stdout.contains('>'),
        "XML output should contain angle brackets"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 4: Analyze writes JSON to output directory
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_with_output_dir_then_file_created() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project and a temporary output directory
    let dir = tempdir().context("should create temp dir")?;

    // When: I analyze with --output-dir
    let output = tokmd_cmd()
        .args([
            "analyze",
            ".",
            "--preset",
            "receipt",
            "--format",
            "json",
            "--output-dir",
        ])
        .arg(dir.path())
        .output()
        .context("failed to execute tokmd analyze --output-dir")?;

    // Then: analysis.json is created in the output directory
    assert!(output.status.success());
    let path = dir.path().join("analysis.json");
    assert!(path.exists(), "analysis.json should be created");

    let content = std::fs::read_to_string(&path).context("read analysis.json")?;
    let json: Value =
        serde_json::from_str(&content).context("analysis.json should be valid JSON")?;
    assert_eq!(json["mode"], "analysis");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 5: Analyze has args metadata
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_json_then_has_args_metadata() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project with source files
    // When: I analyze with JSON format
    let output = tokmd_cmd()
        .args(["analyze", ".", "--preset", "receipt", "--format", "json"])
        .output()
        .context("failed to execute tokmd analyze")?;

    // Then: output has args metadata
    assert!(output.status.success());
    let json: Value = serde_json::from_str(
        &String::from_utf8(output.stdout).context("should decode stdout as UTF-8")?,
    )
    .context("should decode stdout as UTF-8")?;
    assert!(json.get("args").is_some(), "should have args metadata");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 6: Analyze markdown produces table output
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_md_then_markdown_table() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project with source files
    // When: I analyze with markdown format
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "."])
        .output()
        .context("failed to execute tokmd analyze --format md")?;

    // Then: output contains markdown table
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("should decode stdout as UTF-8")?;
    let has_table = stdout
        .lines()
        .any(|line| line.contains("|---") || line.contains("|:--"));
    assert!(has_table, "analyze markdown output should contain a table");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 7: Fun preset returns eco-label
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_fun_then_eco_label_present() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project with source files
    // When: I analyze with `fun` preset and JSON format
    let output = tokmd_cmd()
        .args(["analyze", ".", "--preset", "fun", "--format", "json"])
        .output()
        .context("failed to execute tokmd analyze --preset fun")?;

    // Then: eco_label metadata is present
    assert!(output.status.success());
    let json: Value = serde_json::from_str(
        &String::from_utf8(output.stdout).context("should decode stdout as UTF-8")?,
    )
    .context("should decode stdout as UTF-8")?;
    let eco_label = json
        .get("fun")
        .context("missing fun")?
        .get("eco_label")
        .context("missing eco_label")?
        .as_object()
        .context("eco_label should be object")?;
    assert!(
        eco_label.get("label").is_some(),
        "eco_label should have label"
    );
    assert!(
        eco_label.get("score").is_some(),
        "eco_label should have score"
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 8: Estimate preset returns effort model
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_estimate_then_effort_model_present() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project with source files
    // When: I analyze with `estimate` preset and JSON format
    let output = tokmd_cmd()
        .args([
            "analyze", ".", "--preset", "estimate", "--format", "json", "--no-git",
        ])
        .output()
        .context("failed to execute tokmd analyze --preset estimate")?;

    // Then: effort model and drivers are present
    assert!(
        output.status.success(),
        "analyze should succeed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output should be valid JSON")?;

    let effort = json
        .get("effort")
        .context("missing effort")?
        .as_object()
        .context("effort should be object")?;
    assert!(effort.get("model").is_some(), "effort should have model");
    let drivers = effort
        .get("drivers")
        .and_then(Value::as_array)
        .context("effort drivers should be an array")?;
    assert!(!drivers.is_empty(), "effort should have drivers");

    Ok(())
}

// ---------------------------------------------------------------------------
// Scenario 9: Health preset includes TODO tags and complexity
// ---------------------------------------------------------------------------

#[test]
fn given_project_when_analyze_health_then_todo_and_complexity_present() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a project with source files
    // When: I analyze with `health` preset and JSON format
    let output = tokmd_cmd()
        .args(["analyze", ".", "--preset", "health", "--format", "json"])
        .output()
        .context("failed to execute tokmd analyze --preset health")?;

    // Then: complexity metrics and TODO density are present
    assert!(
        output.status.success(),
        "analyze should succeed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("output should be valid JSON")?;

    assert_eq!(json["mode"], "analysis", "mode should be 'analysis'");
    assert!(
        json.get("complexity").is_some(),
        "should have complexity section"
    );
    assert!(
        json["derived"].get("todo").is_some(),
        "should have derived.todo section"
    );

    Ok(())
}
