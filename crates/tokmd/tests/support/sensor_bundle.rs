//! Verify the sensor output bundle against what a receiver opens.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{fs, path::Path};

pub(super) fn verify(root: &Path, report: &Value) -> Result<()> {
    let expected = [
        (
            "receipt",
            "receipt",
            "artifacts/tokmd/report.json",
            "application/json",
        ),
        (
            "cockpit",
            "evidence",
            "artifacts/tokmd/extras/cockpit_receipt.json",
            "application/json",
        ),
        (
            "comment",
            "comment",
            "artifacts/tokmd/comment.md",
            "text/markdown",
        ),
    ];
    let links = report
        .get("artifacts")
        .and_then(Value::as_array)
        .context("no sensor artifacts")?;
    ensure!(
        links.len() == expected.len(),
        "unexpected artifacts {links:?}"
    );
    for (id, kind, path, mime) in expected {
        let item = links
            .iter()
            .find(|row| row.get("id").and_then(Value::as_str) == Some(id))
            .with_context(|| format!("missing artifact {id}"))?;
        let expected_path = root.join(path).display().to_string().replace('\\', "/");
        ensure!(
            item.get("type").and_then(Value::as_str) == Some(kind)
                && item.get("path").and_then(Value::as_str) == Some(expected_path.as_str())
                && item.get("mime").and_then(Value::as_str) == Some(mime),
            "incorrect artifact {item}"
        );
        let payload = fs::read(root.join(path)).with_context(|| format!("opening {path}"))?;
        if id == "comment" {
            ensure!(
                !std::str::from_utf8(&payload)?.trim().is_empty(),
                "empty sensor comment"
            );
            continue;
        }
        let value: Value = serde_json::from_slice(&payload)?;
        if id == "receipt" {
            ensure!(&value == report, "sensor stdout and published JSON differ");
        } else {
            verify_verdict(report, &value)?;
            let summary = report
                .pointer("/data/summary_metrics")
                .context("missing summary")?;
            for (field, source) in [
                ("files_changed", "/change_surface/files_changed"),
                ("insertions", "/change_surface/insertions"),
                ("deletions", "/change_surface/deletions"),
                ("health_score", "/code_health/score"),
                ("risk_score", "/risk/score"),
            ] {
                let metric = value
                    .pointer(source)
                    .and_then(Value::as_u64)
                    .with_context(|| format!("missing {source}"))?;
                ensure!(
                    summary.get(field).and_then(Value::as_u64) == Some(metric),
                    "incorrect {field}"
                );
            }
            let risk = value
                .pointer("/risk/level")
                .and_then(Value::as_str)
                .context("missing risk level")?;
            ensure!(
                summary.get("risk_level").and_then(Value::as_str) == Some(risk),
                "incorrect risk level"
            );
        }
    }
    Ok(())
}

pub(super) fn verify_verdict(report: &Value, sidecar: &Value) -> Result<()> {
    use tokmd_cockpit::{CockpitReceipt, GateStatus};
    let cockpit: CockpitReceipt =
        serde_json::from_value(sidecar.clone()).context("invalid cockpit sidecar")?;
    ensure!(
        cockpit.schema_version == 3 && cockpit.mode == "cockpit",
        "unexpected sidecar contract"
    );
    ensure!(
        cockpit.base_ref == "main" && cockpit.head_ref == "HEAD",
        "unexpected sensor range"
    );
    let expected = match cockpit.evidence.overall_status {
        GateStatus::Pass => "pass",
        GateStatus::Fail => "fail",
        GateStatus::Warn => "warn",
        GateStatus::Skipped => "skip",
        GateStatus::Pending => "pending",
    };
    for field in ["/verdict", "/data/gates/status"] {
        ensure!(
            report.pointer(field).and_then(Value::as_str) == Some(expected),
            "expected {field} to agree with the cockpit status ({expected})"
        );
    }
    Ok(())
}
