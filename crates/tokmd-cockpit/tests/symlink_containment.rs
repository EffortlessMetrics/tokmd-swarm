//! Regression tests for VULN-004 symlink containment in cockpit artifact and
//! review-packet writers (`write_artifacts`, `write_sensor_artifacts`,
//! `write_review_packet*`).

use std::fs;
use std::path::Path;

use anyhow::{Result, ensure};
use tempfile::TempDir;

#[cfg(feature = "git")]
use tokmd_cockpit::render::write_sensor_artifacts;
use tokmd_cockpit::render::{
    write_artifacts, write_review_packet, write_review_packet_with_imported_evidence,
    write_review_packet_with_proof_evidence,
};
use tokmd_cockpit::*;
use tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION;

fn sample_receipt() -> CockpitReceipt {
    CockpitReceipt {
        schema_version: COCKPIT_SCHEMA_VERSION,
        mode: "cockpit".to_string(),
        generated_at_ms: 0,
        base_ref: "main".to_string(),
        head_ref: "HEAD".to_string(),
        change_surface: ChangeSurface {
            commits: 1,
            files_changed: 1,
            insertions: 10,
            deletions: 2,
            net_lines: 8,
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
            score: 90,
            grade: "A".to_string(),
            large_files_touched: 0,
            avg_file_size: 50,
            complexity_indicator: ComplexityIndicator::Low,
            warnings: vec![],
        },
        risk: Risk {
            hotspots_touched: vec![],
            bus_factor_warnings: vec![],
            level: RiskLevel::Low,
            score: 10,
        },
        contracts: Contracts {
            api_changed: false,
            cli_changed: false,
            schema_changed: false,
            breaking_indicators: 0,
        },
        evidence: Evidence {
            overall_status: GateStatus::Pass,
            mutation: MutationGate {
                meta: GateMeta {
                    status: GateStatus::Skipped,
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
                },
                survivors: vec![],
                killed: 0,
                timeout: 0,
                unviable: 0,
            },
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

fn sample_proof_evidence() -> Result<ProofEvidenceInput> {
    tokmd_cockpit::parse_proof_evidence_input(
        r#"{
  "schema": "tokmd.proof_run_observation.v1",
  "status": "passed",
  "execution_status": "executed",
  "profile": "fast",
  "base": "main",
  "head": "feature",
  "ok": true,
  "execution_guard": {
    "enabled": true,
    "ci": true,
    "reason": "required proof-run summary verified"
  },
  "counts": {
    "commands_total": 1,
    "required_planned": 1,
    "advisory_skipped": 0,
    "executed": 1,
    "passed": 1,
    "failed": 0
  },
  "scopes": [
    {
      "name": "tokmd_cockpit",
      "kind": "test",
      "command": "cargo test -p tokmd-cockpit",
      "status": "passed",
      "exit_code": 0
    }
  ],
  "changed_files": ["crates/tokmd-cockpit/src/lib.rs"],
  "unknown_files": []
}"#,
        "proof-run-observation.json",
    )
}

fn sample_doc_artifacts() -> Result<DocArtifactsEvidenceInput> {
    tokmd_cockpit::parse_doc_artifacts_evidence_input(
        r#"{
  "schema": "tokmd.doc_artifacts_check.v1",
  "ok": true,
  "checked": {
    "required_docs": 1,
    "family_files": 11,
    "active_goals": 1,
    "spec_index_artifacts": 9,
    "spec_index_lanes": 2
  },
  "errors": []
}"#,
        "target/docs/doc-artifacts-check.json",
    )
}

fn ensure_dir_is_empty(dir: &Path) -> Result<()> {
    let mut entries = fs::read_dir(dir)?;
    ensure!(
        entries.next().is_none(),
        "expected external directory {} to remain empty",
        dir.display()
    );
    Ok(())
}

#[test]
fn normal_writes_succeed_and_overwrite_regular_files() -> Result<()> {
    let tmp = TempDir::new()?;
    let receipt = sample_receipt();
    let proof = sample_proof_evidence()?;
    let docs = sample_doc_artifacts()?;

    let artifacts_dir = tmp.path().join("artifacts/nested");
    write_artifacts(&artifacts_dir, &receipt)?;
    write_artifacts(&artifacts_dir, &receipt)?;
    ensure!(artifacts_dir.join("cockpit.json").is_file());
    ensure!(artifacts_dir.join("report.json").is_file());
    ensure!(artifacts_dir.join("comment.md").is_file());

    #[cfg(feature = "git")]
    {
        let sensor_dir = tmp.path().join("sensor/nested");
        write_sensor_artifacts(&sensor_dir, &receipt, "main", "HEAD")?;
        write_sensor_artifacts(&sensor_dir, &receipt, "main", "HEAD")?;
        ensure!(sensor_dir.join("report.json").is_file());
    }

    let packet_dir = tmp.path().join("packet/nested");
    write_review_packet_with_imported_evidence(
        &packet_dir,
        &receipt,
        std::slice::from_ref(&proof),
        Some(&docs),
    )?;
    write_review_packet_with_imported_evidence(
        &packet_dir,
        &receipt,
        std::slice::from_ref(&proof),
        Some(&docs),
    )?;
    ensure!(packet_dir.join("cockpit.json").is_file());
    ensure!(packet_dir.join("evidence.json").is_file());
    ensure!(packet_dir.join("review-map.json").is_file());
    ensure!(packet_dir.join("review-map.md").is_file());
    ensure!(packet_dir.join("comment.md").is_file());
    ensure!(packet_dir.join("manifest.json").is_file());
    ensure!(
        packet_dir
            .join("proof/proof-run-observation.json")
            .is_file()
    );
    ensure!(packet_dir.join("docs/doc-artifacts-check.json").is_file());

    Ok(())
}

#[test]
fn rejects_non_regular_entries_in_output_dir() -> Result<()> {
    let tmp = TempDir::new()?;
    let receipt = sample_receipt();
    let proof = sample_proof_evidence()?;
    let docs = sample_doc_artifacts()?;

    let out_dir = tmp.path().join("out-file-as-dir");
    fs::create_dir_all(out_dir.join("cockpit.json"))?;
    ensure!(write_artifacts(&out_dir, &receipt).is_err());
    ensure!(write_review_packet(&out_dir, &receipt).is_err());

    let proof_blocked = tmp.path().join("out-proof-file");
    fs::create_dir_all(&proof_blocked)?;
    fs::write(proof_blocked.join("proof"), "not a directory")?;
    ensure!(write_review_packet_with_proof_evidence(&proof_blocked, &receipt, &[proof]).is_err());

    let docs_blocked = tmp.path().join("out-docs-file");
    fs::create_dir_all(&docs_blocked)?;
    fs::write(docs_blocked.join("docs"), "not a directory")?;
    ensure!(
        write_review_packet_with_imported_evidence(&docs_blocked, &receipt, &[], Some(&docs))
            .is_err()
    );

    Ok(())
}

#[cfg(unix)]
mod unix_symlinks {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn write_artifacts_rejects_symlinked_target_files() -> Result<()> {
        let tmp = TempDir::new()?;
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside)?;
        let sentinel = outside.join("sentinel.txt");
        fs::write(&sentinel, "untouched")?;
        let receipt = sample_receipt();

        for name in ["cockpit.json", "report.json", "comment.md"] {
            let out = tmp.path().join(format!("out-{name}"));
            fs::create_dir_all(&out)?;
            symlink(&sentinel, out.join(name))?;

            ensure!(
                write_artifacts(&out, &receipt).is_err(),
                "write_artifacts must reject symlinked {name}"
            );
            ensure!(
                fs::read_to_string(&sentinel)? == "untouched",
                "outside sentinel was modified via {name}"
            );
        }

        // Dangling symlink must also be rejected without creating the external target.
        let dangling_target = outside.join("created-via-dangling.json");
        let out_dangling = tmp.path().join("out-dangling");
        fs::create_dir_all(&out_dangling)?;
        symlink(&dangling_target, out_dangling.join("cockpit.json"))?;
        ensure!(write_artifacts(&out_dangling, &receipt).is_err());
        ensure!(!dangling_target.exists());

        Ok(())
    }

    #[cfg(feature = "git")]
    #[test]
    fn write_sensor_artifacts_rejects_symlinked_report() -> Result<()> {
        let tmp = TempDir::new()?;
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside)?;
        let sentinel = outside.join("report.json");
        fs::write(&sentinel, "untouched")?;

        let out = tmp.path().join("sensor-out");
        fs::create_dir_all(&out)?;
        symlink(&sentinel, out.join("report.json"))?;

        ensure!(write_sensor_artifacts(&out, &sample_receipt(), "main", "HEAD").is_err());
        ensure!(fs::read_to_string(&sentinel)? == "untouched");
        Ok(())
    }

    #[test]
    fn write_review_packet_rejects_symlinked_files_and_subdirs() -> Result<()> {
        let tmp = TempDir::new()?;
        let receipt = sample_receipt();
        let proof = sample_proof_evidence()?;
        let docs = sample_doc_artifacts()?;

        // Symlinked top-level target file.
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside)?;
        let sentinel = outside.join("sentinel.json");
        fs::write(&sentinel, "untouched")?;

        let out_manifest = tmp.path().join("packet-manifest-link");
        fs::create_dir_all(&out_manifest)?;
        symlink(&sentinel, out_manifest.join("manifest.json"))?;
        ensure!(write_review_packet(&out_manifest, &receipt).is_err());
        ensure!(fs::read_to_string(&sentinel)? == "untouched");

        // Symlinked proof/ subdirectory pointing outside.
        let outside_proof = tmp.path().join("outside-proof");
        fs::create_dir_all(&outside_proof)?;
        let out_proof_dir = tmp.path().join("packet-proof-dir-link");
        fs::create_dir_all(&out_proof_dir)?;
        symlink(&outside_proof, out_proof_dir.join("proof"))?;
        ensure!(
            write_review_packet_with_proof_evidence(
                &out_proof_dir,
                &receipt,
                std::slice::from_ref(&proof),
            )
            .is_err()
        );
        ensure_dir_is_empty(&outside_proof)?;

        // Symlinked target file inside proof/.
        let out_proof_file = tmp.path().join("packet-proof-file-link");
        fs::create_dir_all(out_proof_file.join("proof"))?;
        symlink(
            &sentinel,
            out_proof_file.join("proof/proof-run-observation.json"),
        )?;
        ensure!(
            write_review_packet_with_proof_evidence(
                &out_proof_file,
                &receipt,
                std::slice::from_ref(&proof),
            )
            .is_err()
        );
        ensure!(fs::read_to_string(&sentinel)? == "untouched");

        // Symlinked docs/ subdirectory pointing outside.
        let outside_docs = tmp.path().join("outside-docs");
        fs::create_dir_all(&outside_docs)?;
        let out_docs_dir = tmp.path().join("packet-docs-dir-link");
        fs::create_dir_all(&out_docs_dir)?;
        symlink(&outside_docs, out_docs_dir.join("docs"))?;
        ensure!(
            write_review_packet_with_imported_evidence(&out_docs_dir, &receipt, &[], Some(&docs))
                .is_err()
        );
        ensure_dir_is_empty(&outside_docs)?;

        // Symlinked target file inside docs/.
        let out_docs_file = tmp.path().join("packet-docs-file-link");
        fs::create_dir_all(out_docs_file.join("docs"))?;
        symlink(
            &sentinel,
            out_docs_file.join("docs/doc-artifacts-check.json"),
        )?;
        ensure!(
            write_review_packet_with_imported_evidence(&out_docs_file, &receipt, &[], Some(&docs))
                .is_err()
        );
        ensure!(fs::read_to_string(&sentinel)? == "untouched");

        Ok(())
    }
}

#[cfg(windows)]
mod windows_reparse_points {
    use super::*;
    use std::io;
    use std::os::windows::fs::symlink_file;
    use std::process::Command;

    const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;

    fn create_junction(link: &Path, target: &Path) -> Result<()> {
        let status = Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .status()?;
        ensure!(
            status.success(),
            "mklink /J {} {} failed with status {status}",
            link.display(),
            target.display()
        );
        Ok(())
    }

    #[test]
    fn write_review_packet_rejects_junction_subdirectories() -> Result<()> {
        let tmp = TempDir::new()?;
        let receipt = sample_receipt();
        let proof = sample_proof_evidence()?;
        let docs = sample_doc_artifacts()?;

        // NTFS directory junction at proof/ pointing outside.
        let outside_proof = tmp.path().join("outside-proof");
        fs::create_dir_all(&outside_proof)?;
        let out_proof = tmp.path().join("packet-proof-junction");
        fs::create_dir_all(&out_proof)?;
        create_junction(&out_proof.join("proof"), &outside_proof)?;

        ensure!(
            write_review_packet_with_proof_evidence(&out_proof, &receipt, &[proof]).is_err(),
            "write_review_packet_with_proof_evidence must reject junctioned proof/ directory"
        );
        ensure_dir_is_empty(&outside_proof)?;

        // NTFS directory junction at docs/ pointing outside.
        let outside_docs = tmp.path().join("outside-docs");
        fs::create_dir_all(&outside_docs)?;
        let out_docs = tmp.path().join("packet-docs-junction");
        fs::create_dir_all(&out_docs)?;
        create_junction(&out_docs.join("docs"), &outside_docs)?;

        ensure!(
            write_review_packet_with_imported_evidence(&out_docs, &receipt, &[], Some(&docs))
                .is_err(),
            "write_review_packet_with_imported_evidence must reject junctioned docs/ directory"
        );
        ensure_dir_is_empty(&outside_docs)?;

        Ok(())
    }

    #[test]
    fn rejects_windows_file_symlinks_when_permitted() -> Result<()> {
        let tmp = TempDir::new()?;
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside)?;
        let sentinel = outside.join("sentinel.json");
        fs::write(&sentinel, "untouched")?;

        let out = tmp.path().join("out-file-symlink");
        fs::create_dir_all(&out)?;
        match symlink_file(&sentinel, out.join("cockpit.json")) {
            Ok(()) => {}
            Err(err)
                if err.raw_os_error() == Some(ERROR_PRIVILEGE_NOT_HELD)
                    || err.kind() == io::ErrorKind::PermissionDenied =>
            {
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        }

        let receipt = sample_receipt();
        ensure!(write_artifacts(&out, &receipt).is_err());
        ensure!(write_review_packet(&out, &receipt).is_err());
        ensure!(fs::read_to_string(&sentinel)? == "untouched");

        #[cfg(feature = "git")]
        {
            let sensor_out = tmp.path().join("sensor-symlink");
            fs::create_dir_all(&sensor_out)?;
            symlink_file(&sentinel, sensor_out.join("report.json"))?;
            ensure!(write_sensor_artifacts(&sensor_out, &receipt, "main", "HEAD").is_err());
            ensure!(fs::read_to_string(&sentinel)? == "untouched");
        }

        Ok(())
    }
}
