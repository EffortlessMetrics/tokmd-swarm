//! Branch-coverage tests for `tokmd_cockpit::render::write_artifacts` and
//! (under the `git` feature) `write_sensor_artifacts`.
//!
//! `write_artifacts` maps `evidence.overall_status` to an envelope
//! `Verdict` for `report.json`. Of the five `GateStatus` arms only
//! `Pass` and `Skipped` were exercised by existing tests
//! (`cargo llvm-cov` reported `Fail`, `Warn`, `Pending` at 0 hits each).
//! `write_sensor_artifacts` was not exercised at all.
//!
//! These tests assert the artifact files appear on disk and that
//! `report.json` carries the expected `verdict` string for each
//! `GateStatus`.

use anyhow::Context;
use std::fs;

use tempfile::TempDir;

#[cfg(feature = "git")]
use tokmd_cockpit::render::write_sensor_artifacts;
use tokmd_cockpit::render::{render_comment_md, write_artifacts};
use tokmd_cockpit::*;
use tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION;

fn base_meta() -> GateMeta {
    GateMeta {
        status: GateStatus::Pass,
        source: EvidenceSource::RanLocal,
        commit_match: CommitMatch::Exact,
        scope: ScopeCoverage {
            relevant: vec![],
            tested: vec![],
            ratio: 1.0,
            lines_relevant: None,
            lines_tested: None,
        },
        evidence_commit: None,
        evidence_generated_at_ms: None,
    }
}

fn base_mutation() -> MutationGate {
    MutationGate {
        meta: GateMeta {
            status: GateStatus::Skipped,
            ..base_meta()
        },
        survivors: vec![],
        killed: 0,
        timeout: 0,
        unviable: 0,
    }
}

fn receipt_with_status(status: GateStatus) -> CockpitReceipt {
    CockpitReceipt {
        schema_version: COCKPIT_SCHEMA_VERSION,
        mode: "cockpit".to_string(),
        generated_at_ms: 0,
        base_ref: "main".to_string(),
        head_ref: "HEAD".to_string(),
        change_surface: ChangeSurface {
            commits: 1,
            files_changed: 2,
            insertions: 30,
            deletions: 5,
            net_lines: 25,
            churn_velocity: 0.0,
            change_concentration: 0.0,
        },
        composition: Composition {
            code_pct: 1.0,
            test_pct: 0.0,
            docs_pct: 0.0,
            config_pct: 0.0,
            test_ratio: 0.0,
        },
        code_health: CodeHealth {
            score: 80,
            grade: "B".to_string(),
            large_files_touched: 0,
            avg_file_size: 100,
            complexity_indicator: ComplexityIndicator::Low,
            warnings: vec![],
        },
        risk: Risk {
            hotspots_touched: vec![],
            bus_factor_warnings: vec![],
            level: RiskLevel::Medium,
            score: 25,
        },
        contracts: Contracts {
            api_changed: false,
            cli_changed: false,
            schema_changed: false,
            breaking_indicators: 0,
        },
        evidence: Evidence {
            overall_status: status,
            mutation: base_mutation(),
            diff_coverage: None,
            contracts: None,
            supply_chain: None,
            determinism: None,
            complexity: None,
        },
        review_plan: vec![],
        trend: None,
    }
}

fn report_verdict(dir: &std::path::Path) -> anyhow::Result<String> {
    let raw = fs::read_to_string(dir.join("report.json")).context("read report.json")?;
    let v: serde_json::Value = serde_json::from_str(&raw).context("parse report.json")?;
    Ok(v.get("verdict")
        .context("missing verdict")?
        .as_str()
        .context("expected a verdict string")?
        .to_string())
}

// ---------------------------------------------------------------------------
// write_artifacts — verdict mapping for each GateStatus
// ---------------------------------------------------------------------------

#[test]
fn write_artifacts_creates_three_files() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let receipt = receipt_with_status(GateStatus::Pass);

    write_artifacts(tmp.path(), &receipt).context("write_artifacts succeeds")?;

    assert!(tmp.path().join("cockpit.json").is_file());
    assert!(tmp.path().join("report.json").is_file());
    assert!(tmp.path().join("comment.md").is_file());
    Ok(())
}

#[test]
fn write_artifacts_pass_status_maps_to_pass_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_artifacts(tmp.path(), &receipt_with_status(GateStatus::Pass))?;

    assert_eq!(report_verdict(tmp.path())?, "pass");
    Ok(())
}

#[test]
fn write_artifacts_fail_status_maps_to_fail_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_artifacts(tmp.path(), &receipt_with_status(GateStatus::Fail))?;

    assert_eq!(report_verdict(tmp.path())?, "fail");
    Ok(())
}

#[test]
fn write_artifacts_warn_status_maps_to_warn_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_artifacts(tmp.path(), &receipt_with_status(GateStatus::Warn))?;

    assert_eq!(report_verdict(tmp.path())?, "warn");
    Ok(())
}

#[test]
fn write_artifacts_skipped_status_maps_to_skip_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_artifacts(tmp.path(), &receipt_with_status(GateStatus::Skipped))?;

    assert_eq!(report_verdict(tmp.path())?, "skip");
    Ok(())
}

#[test]
fn write_artifacts_pending_status_maps_to_pending_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_artifacts(tmp.path(), &receipt_with_status(GateStatus::Pending))?;

    assert_eq!(report_verdict(tmp.path())?, "pending");
    Ok(())
}

// ---------------------------------------------------------------------------
// write_artifacts — content shape
// ---------------------------------------------------------------------------

#[test]
fn write_artifacts_cockpit_json_matches_receipt_schema_version() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let receipt = receipt_with_status(GateStatus::Pass);
    write_artifacts(tmp.path(), &receipt)?;

    let raw = fs::read_to_string(tmp.path().join("cockpit.json"))?;
    let v: serde_json::Value = serde_json::from_str(&raw)?;
    assert_eq!(
        v["schema_version"].as_u64(),
        Some(COCKPIT_SCHEMA_VERSION as u64)
    );
    assert_eq!(v["mode"], "cockpit");
    Ok(())
}

#[test]
fn write_artifacts_comment_md_matches_render_comment_md() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let receipt = receipt_with_status(GateStatus::Warn);
    write_artifacts(tmp.path(), &receipt)?;

    let from_file = fs::read_to_string(tmp.path().join("comment.md"))?;
    let direct = render_comment_md(&receipt);
    assert_eq!(from_file, direct);
    Ok(())
}

#[test]
fn write_artifacts_report_summary_mentions_files_changed_and_refs() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let mut receipt = receipt_with_status(GateStatus::Pass);
    receipt.change_surface.files_changed = 7;
    receipt.change_surface.insertions = 42;
    receipt.change_surface.deletions = 3;
    receipt.code_health.score = 91;
    receipt.risk.level = RiskLevel::High;
    receipt.base_ref = "v1.0".to_string();
    receipt.head_ref = "v1.1".to_string();

    write_artifacts(tmp.path(), &receipt)?;

    let raw = fs::read_to_string(tmp.path().join("report.json"))?;
    let v: serde_json::Value = serde_json::from_str(&raw)?;
    let summary = v
        .get("summary")
        .context("missing summary")?
        .as_str()
        .context("summary is string")?;

    assert!(summary.contains("7 files changed"), "summary: {summary}");
    assert!(summary.contains("+42/-3"), "summary: {summary}");
    assert!(summary.contains("health 91/100"), "summary: {summary}");
    assert!(summary.contains("risk high"), "summary: {summary}");
    assert!(summary.contains("v1.0..v1.1"), "summary: {summary}");
    Ok(())
}

#[test]
fn write_artifacts_creates_missing_output_directory() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let nested = tmp.path().join("nested").join("artifacts");
    assert!(!nested.exists());

    write_artifacts(&nested, &receipt_with_status(GateStatus::Pass))?;

    assert!(nested.join("cockpit.json").is_file());
    Ok(())
}

// ---------------------------------------------------------------------------
// write_sensor_artifacts — feature-gated git path
// ---------------------------------------------------------------------------

#[cfg(feature = "git")]
fn sensor_report_verdict(dir: &std::path::Path) -> anyhow::Result<String> {
    let raw = fs::read_to_string(dir.join("report.json")).context("read report.json")?;
    let v: serde_json::Value = serde_json::from_str(&raw).context("parse sensor report.json")?;
    Ok(v.get("verdict")
        .context("missing verdict")?
        .as_str()
        .context("expected a verdict string")?
        .to_string())
}

#[cfg(feature = "git")]
#[test]
fn write_sensor_artifacts_emits_report_json_with_base_head_summary() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let receipt = receipt_with_status(GateStatus::Pass);

    write_sensor_artifacts(tmp.path(), &receipt, "main", "HEAD")?;

    let raw = fs::read_to_string(tmp.path().join("report.json"))?;
    let v: serde_json::Value = serde_json::from_str(&raw)?;
    let summary = v
        .get("summary")
        .context("missing summary")?
        .as_str()
        .context("summary must be a string")?;
    assert!(
        summary.contains("Cockpit run for main..HEAD"),
        "summary: {summary}"
    );
    assert_eq!(v["verdict"].as_str(), Some("pass"));
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn write_sensor_artifacts_fail_status_maps_to_fail_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_sensor_artifacts(
        tmp.path(),
        &receipt_with_status(GateStatus::Fail),
        "base",
        "head",
    )?;
    assert_eq!(sensor_report_verdict(tmp.path())?, "fail");
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn write_sensor_artifacts_warn_status_maps_to_warn_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_sensor_artifacts(
        tmp.path(),
        &receipt_with_status(GateStatus::Warn),
        "base",
        "head",
    )?;
    assert_eq!(sensor_report_verdict(tmp.path())?, "warn");
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn write_sensor_artifacts_skipped_status_maps_to_skip_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_sensor_artifacts(
        tmp.path(),
        &receipt_with_status(GateStatus::Skipped),
        "base",
        "head",
    )?;
    assert_eq!(sensor_report_verdict(tmp.path())?, "skip");
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn write_sensor_artifacts_pending_status_maps_to_pending_verdict() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    write_sensor_artifacts(
        tmp.path(),
        &receipt_with_status(GateStatus::Pending),
        "base",
        "head",
    )?;
    assert_eq!(sensor_report_verdict(tmp.path())?, "pending");
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn write_sensor_artifacts_creates_missing_output_directory() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let nested = tmp.path().join("nested").join("sensor");
    write_sensor_artifacts(
        &nested,
        &receipt_with_status(GateStatus::Pass),
        "main",
        "HEAD",
    )?;
    assert!(nested.join("report.json").is_file());
    Ok(())
}
