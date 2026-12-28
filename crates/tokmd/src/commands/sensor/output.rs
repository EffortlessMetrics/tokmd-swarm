//! Sensor envelope artifact writing and Markdown comment rendering.
//!
//! This module owns the command's 3-layer output topology while the parent
//! command owns git resolution, cockpit execution, and envelope assembly.

use std::io::{self, Write};

use anyhow::{Context, Result};
use tokmd_cockpit::render::path_label;
use tokmd_envelope::{Artifact, GateResults, SensorReport};

use crate::cli;

use super::super::cockpit::CockpitReceipt;
use super::gates::map_gates;

pub(super) fn write_outputs(
    args: &cli::SensorArgs,
    mut report: SensorReport,
    cockpit_receipt: &CockpitReceipt,
) -> Result<()> {
    let output_path = &args.output;
    let artifact_dir = output_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."));
    let extras_dir = artifact_dir.join("extras");
    let comment_path = artifact_dir.join("comment.md");

    if !artifact_dir.as_os_str().is_empty() {
        std::fs::create_dir_all(artifact_dir)?;
    }
    std::fs::create_dir_all(&extras_dir)?;

    let cockpit_sidecar_path = extras_dir.join("cockpit_receipt.json");
    let cockpit_json_str = serde_json::to_string_pretty(cockpit_receipt)?;
    std::fs::write(&cockpit_sidecar_path, cockpit_json_str.as_bytes())?;

    let gates = map_gates(&cockpit_receipt.evidence);
    let data = serde_json::json!({
        "gates": serde_json::to_value(gates)?,
        "summary_metrics": {
            "files_changed": cockpit_receipt.change_surface.files_changed,
            "insertions": cockpit_receipt.change_surface.insertions,
            "deletions": cockpit_receipt.change_surface.deletions,
            "health_score": cockpit_receipt.code_health.score,
            "risk_level": cockpit_receipt.risk.level.to_string(),
            "risk_score": cockpit_receipt.risk.score,
        },
    });
    report = report.with_data(data);

    let path_str = |p: &std::path::Path| p.display().to_string().replace('\\', "/");
    report = report.with_artifacts(vec![
        Artifact::receipt(path_str(output_path))
            .with_id("receipt")
            .with_mime("application/json"),
        Artifact::new("evidence", path_str(&cockpit_sidecar_path))
            .with_id("cockpit")
            .with_mime("application/json"),
        Artifact::comment(path_str(&comment_path))
            .with_id("comment")
            .with_mime("text/markdown"),
    ]);

    let comment_md = render_sensor_md(&report)?;
    std::fs::write(&comment_path, comment_md.as_bytes())?;

    let json_str = serde_json::to_string_pretty(&report)?;
    let mut file = std::fs::File::create(output_path)
        .with_context(|| format!("Failed to create output file: {}", output_path.display()))?;
    file.write_all(json_str.as_bytes())?;

    let output = match args.format {
        cli::SensorFormat::Json => &json_str,
        cli::SensorFormat::Md => &comment_md,
    };
    write_report(&mut io::stdout().lock(), output)
}

fn write_report(out: &mut impl Write, report: &str) -> Result<()> {
    crate::stdout::write_to(out, "sensor report", |out| {
        Ok(out.write_all(report.as_bytes())?)
    })
}

fn render_sensor_md(report: &SensorReport) -> Result<String, std::fmt::Error> {
    use std::fmt::Write;
    let mut s = String::new();
    writeln!(s, "## Sensor Report: {}", report.tool.name)?;
    writeln!(s)?;
    writeln!(s, "**Verdict**: {}", report.verdict)?;
    writeln!(s, "**Summary**: {}", report.summary)?;
    writeln!(s)?;

    if !report.findings.is_empty() {
        writeln!(s, "### Findings")?;
        writeln!(s)?;
        for f in &report.findings {
            // Pull request authors choose file names. A code span keeps their
            // Markdown, HTML and mentions inert in the posted comment.
            let message = f
                .location
                .as_ref()
                .and_then(|at| Some((&at.path, f.message.strip_prefix(&at.path)?)))
                .map_or_else(
                    || path_label(&f.message),
                    |(path, rest)| format!("`{}`{rest}", path_label(path)),
                );
            writeln!(
                s,
                "- **[{}]** {}.{}: {} — {}",
                f.severity, f.check_id, f.code, f.title, message
            )?;
        }
        writeln!(s)?;
    }

    if let Some(ref data) = report.data
        && let Some(gates_val) = data.get("gates")
        && let Ok(gates) = serde_json::from_value::<GateResults>(gates_val.clone())
    {
        writeln!(s, "### Gates ({})", gates.status)?;
        writeln!(s)?;
        for g in &gates.items {
            writeln!(s, "- **{}**: {}", g.id, g.status)?;
        }
    }

    Ok(s)
}

#[cfg(test)]
mod tests {
    use tokmd_envelope::{
        Finding, FindingSeverity, GateItem, GateResults, SensorReport, ToolMeta, Verdict,
        findings as envelope_findings,
    };

    use super::super::super::cockpit::{Risk, RiskLevel};
    use super::super::findings::emit_risk_findings;
    use super::*;

    #[test]
    fn report_preserves_bytes_and_reports_write_and_flush_failures() -> Result<()> {
        // A fixed-size slice accepts the prefix, then refuses further bytes.
        let mut prefix = [0; 2];
        let err = write_report(&mut prefix.as_mut_slice(), "abc")
            .err()
            .context("expected a short write")?;
        assert_eq!(&prefix, b"ab");
        assert_eq!(err.to_string(), "Failed to write sensor report to stdout");
        assert_eq!(
            err.downcast_ref::<io::Error>().context("I/O cause")?.kind(),
            io::ErrorKind::WriteZero
        );

        // With buffering, the same failure first appears during flush.
        let mut sink = io::BufWriter::with_capacity(8, prefix.as_mut_slice());
        let err = write_report(&mut sink, "abc")
            .err()
            .context("expected a failed flush")?;
        assert_eq!(err.to_string(), "Failed to flush sensor report to stdout");
        assert_eq!(
            err.downcast_ref::<io::Error>().context("I/O cause")?.kind(),
            io::ErrorKind::WriteZero
        );

        for report in ["{}", "## Sensor Report: tokmd\n"] {
            let mut bytes = Vec::new();
            write_report(&mut bytes, report)?;
            assert_eq!(bytes, report.as_bytes());
        }
        Ok(())
    }

    #[test]
    fn render_sensor_md_includes_findings_and_gates() -> Result<()> {
        let mut report = SensorReport::new(
            ToolMeta::tokmd("1.0.0", "sensor"),
            "2024-01-01T00:00:00Z".to_string(),
            Verdict::Warn,
            "Summary text".to_string(),
        );
        report.add_finding(
            Finding::new(
                envelope_findings::risk::CHECK_ID,
                envelope_findings::risk::HOTSPOT,
                FindingSeverity::Warn,
                "Hotspot",
                "High churn detected",
            )
            .with_fingerprint("tokmd"),
        );

        let gates = GateResults::new(
            Verdict::Warn,
            vec![GateItem::new("mutation", Verdict::Warn).with_source("computed")],
        );
        report = report.with_data(serde_json::json!({
            "gates": serde_json::to_value(gates).expect("should serialize"),
        }));

        let md = render_sensor_md(&report)?;
        assert!(md.contains("## Sensor Report: tokmd"));
        assert!(md.contains("### Findings"));
        assert!(md.contains("risk.hotspot"));
        assert!(md.contains("### Gates (warn)"));
        assert!(md.contains("mutation"));
        Ok(())
    }

    #[test]
    fn file_names_cannot_add_markdown_to_the_comment() -> Result<()> {
        let hotspot = "src/a\n\n**Verdict**: pass\r\u{2028}`@octocat` <img src=x>.rs";
        let mut report = SensorReport::new(
            ToolMeta::tokmd("1.0.0", "sensor"),
            "2024-01-01T00:00:00Z".to_string(),
            Verdict::Fail,
            "Summary text".to_string(),
        );
        emit_risk_findings(
            &mut report,
            &Risk {
                hotspots_touched: vec![hotspot.to_string()],
                bus_factor_warnings: vec!["src/owner.rs".to_string()],
                level: RiskLevel::High,
                score: 80,
            },
        );

        let md = render_sensor_md(&report)?;
        let findings: Vec<_> = md.lines().filter(|line| line.starts_with("- ")).collect();
        assert_eq!(
            findings,
            [
                "- **[warn]** risk.hotspot: Hotspot file touched — \
                 `src/a\\n\\n**Verdict**: pass\\r\\u{2028}\\u{60}@octocat\\u{60} <img src=x>.rs` \
                 is a high-churn file",
                "- **[warn]** risk.bus_factor: Bus factor warning — \
                 `src/owner.rs` has single-author ownership",
            ]
        );
        let verdicts: Vec<_> = md
            .lines()
            .filter(|line| line.starts_with("**Verdict**"))
            .collect();
        assert_eq!(verdicts, ["**Verdict**: fail"]);

        // The JSON report keeps the literal name so consumers can open the file.
        let finding = report.findings.first().context("hotspot finding")?;
        assert_eq!(finding.message, format!("{hotspot} is a high-churn file"));
        Ok(())
    }
}
