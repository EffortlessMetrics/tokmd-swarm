#[cfg(feature = "git")]
mod common;

#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use anyhow::Context as _;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::tempdir;

const EVIDENCE_PACKET_SCHEMA_JSON: &str = include_str!("../schemas/evidence-packet.schema.json");

fn write_sensor_artifacts(root: &std::path::Path, analyze_json: &str) -> anyhow::Result<()> {
    let sensor_dir = root.join("sensors").join("tokmd");
    std::fs::create_dir_all(&sensor_dir)?;
    std::fs::write(sensor_dir.join("analyze.md"), "# Bun UB analyze\n")?;
    std::fs::write(sensor_dir.join("analyze.json"), analyze_json)?;
    std::fs::write(sensor_dir.join("context.md"), "# Context\n")?;

    Ok(())
}

#[cfg(feature = "git")]
fn write_syntax_artifact(root: &std::path::Path) -> anyhow::Result<()> {
    write_syntax_artifact_with(
        root,
        "complete",
        &[],
        &[],
        &["src/runtime/api/MarkdownObject.rs"],
    )?;

    Ok(())
}

#[cfg(feature = "git")]
fn write_syntax_artifact_with(
    root: &std::path::Path,
    status: &str,
    warnings: &[&str],
    errors: &[&str],
    paths: &[&str],
) -> anyhow::Result<()> {
    write_syntax_artifact_with_receipts(
        root,
        status,
        warnings,
        errors,
        paths,
        serde_json::json!([]),
    )?;

    Ok(())
}

#[cfg(feature = "git")]
fn write_syntax_artifact_with_receipts(
    root: &std::path::Path,
    status: &str,
    warnings: &[&str],
    errors: &[&str],
    paths: &[&str],
    receipts: Value,
) -> anyhow::Result<()> {
    let sensor_dir = root.join("sensors").join("tokmd");
    std::fs::write(
        sensor_dir.join("syntax.json"),
        serde_json::json!({
            "schema": "tokmd.syntax_receipts.v1",
            "status": status,
            "paths": paths,
            "receipts": receipts,
            "warnings": warnings,
            "errors": errors
        })
        .to_string(),
    )?;

    Ok(())
}

#[cfg(feature = "git")]
fn init_repo_with_scope() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempdir()?;
    common::try_init_git_repo(dir.path())?;
    let scope_dir = dir.path().join("src").join("runtime").join("api");
    std::fs::create_dir_all(&scope_dir)?;
    std::fs::write(scope_dir.join("MarkdownObject.rs"), "pub fn old() {}\n")?;
    common::try_git_add_commit(dir.path(), "initial")?;
    std::fs::write(
        scope_dir.join("MarkdownObject.rs"),
        "pub fn old() {}\npub fn new_boundary() {}\n",
    )?;
    common::try_git_add_commit(dir.path(), "change api")?;
    Ok(dir)
}

fn valid_analyze_json(status: &str, warnings: &[&str], preset: &str) -> String {
    serde_json::json!({
        "status": status,
        "warnings": warnings,
        "args": {
            "preset": preset
        },
        "source": {
            "inputs": ["src/runtime/api/MarkdownObject.rs"]
        }
    })
    .to_string()
}

fn read_manifest(root: &std::path::Path) -> anyhow::Result<Value> {
    serde_json::from_str(&std::fs::read_to_string(
        root.join("sensors").join("tokmd").join("manifest.json"),
    )?)
    .context("parse packet manifest")
}

fn assert_validates_against_schema(manifest: &Value) -> anyhow::Result<()> {
    let schema: Value = serde_json::from_str(EVIDENCE_PACKET_SCHEMA_JSON)?;
    let validator = jsonschema::validator_for(&schema).map_err(|err| anyhow::anyhow!("{err}"))?;
    if !validator.is_valid(manifest) {
        let errors: Vec<String> = validator
            .iter_errors(manifest)
            .map(|err| format!("{} at {}", err, err.instance_path()))
            .collect();
        anyhow::bail!(
            "evidence packet manifest did not validate:\n{}\n\n{}",
            errors.join("\n"),
            serde_json::to_string_pretty(manifest)?
        );
    }

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_complete_when_artifacts_match() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "bun-ub"))?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"complete\""));

    let manifest = read_manifest(dir.path())?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["schema"], "tokmd.evidence-packet/v1");
    assert_eq!(manifest["preset"], "bun-ub");
    assert_eq!(manifest["base"], "main");
    assert_eq!(manifest["head"], "HEAD");
    assert_eq!(manifest["paths"][0], "src/runtime/api/MarkdownObject.rs");
    assert_eq!(manifest["status"], "complete");
    assert_eq!(
        manifest["artifacts"]["analyze_md"],
        "sensors/tokmd/analyze.md"
    );
    assert!(manifest["artifacts"].get("syntax_json").is_none());
    assert!(
        manifest
            .pointer("/non_claims/0")
            .and_then(Value::as_str)
            .context("missing non-claim")?
            .contains("does not prove UB exists or is absent")
    );
    assert!(
        strings(&manifest, "reproduce")?
            .iter()
            .any(|cmd| { cmd.contains("tokmd analyze --preset bun-ub --format json") })
    );

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_records_optional_syntax_artifact() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "bun-ub"))?;
    write_syntax_artifact(dir.path())?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"complete\""));

    let manifest = read_manifest(dir.path())?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(
        manifest["artifacts"]["syntax_json"],
        "sensors/tokmd/syntax.json"
    );
    assert!(
        strings(&manifest, "reproduce")?
            .iter()
            .any(|cmd| { cmd.contains("tokmd syntax --no-progress") })
    );

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_ranks_syntax_review_signals() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "bun-ub"))?;
    write_syntax_artifact_with_receipts(
        dir.path(),
        "complete",
        &[],
        &[],
        &["src/runtime/api/MarkdownObject.rs"],
        serde_json::json!([
            {
                "schema": "tokmd.syntax_receipt.v1",
                "path": "src/runtime/api/MarkdownObject.rs",
                "status": "complete",
                "review_signals": [
                    {
                        "category": "public_surface",
                        "severity": "medium",
                        "score": 40,
                        "kind": "public_function",
                        "reason": "public or exported symbol changed",
                        "evidence": "pub fn new_boundary"
                    },
                    {
                        "category": "panic_seam",
                        "severity": "high",
                        "score": 95,
                        "kind": "expect_call",
                        "reason": "panic-like seam near review scope",
                        "evidence": "expect"
                    }
                ]
            }
        ]),
    )?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"review_priority\""));

    let manifest = read_manifest(dir.path())?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "complete");
    let items = manifest
        .get("review_priority")
        .context("missing review_priority")?
        .as_array()
        .context("expected an array")?;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["rank"], 1);
    assert_eq!(items[0]["category"], "panic_seam");
    assert_eq!(items[0]["severity"], "high");
    assert_eq!(items[0]["score"], 95);
    assert_eq!(
        items[0]["refs"][0],
        "sensors/tokmd/syntax.json#/receipts/0/review_signals/1"
    );
    assert_eq!(items[1]["rank"], 2);
    assert_eq!(items[1]["category"], "public_surface");

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_preserves_syntax_warnings_as_partial() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "bun-ub"))?;
    write_syntax_artifact_with(
        dir.path(),
        "partial",
        &["parser recovered with syntax errors"],
        &[],
        &["src/runtime/api/MarkdownObject.rs"],
    )?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"partial\""));

    let manifest = read_manifest(dir.path())?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "partial");
    let warnings = strings(&manifest, "warnings")?;
    assert!(warnings.contains(&"syntax_json status is partial"));
    assert!(warnings.contains(&"syntax_json warning: parser recovered with syntax errors"));

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_preserves_failed_syntax_artifact_as_partial() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "bun-ub"))?;
    write_syntax_artifact_with(
        dir.path(),
        "failed",
        &[],
        &["parser unavailable for language"],
        &["src/runtime/api/MarkdownObject.rs"],
    )?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"partial\""));

    let manifest = read_manifest(dir.path())?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "partial");
    assert_eq!(
        manifest["artifacts"]["syntax_json"],
        "sensors/tokmd/syntax.json"
    );
    let warnings = strings(&manifest, "warnings")?;
    assert!(
        warnings.contains(&"syntax_json status is failed"),
        "failed syntax status should be explicit: {warnings:?}"
    );
    assert!(
        warnings.contains(&"syntax_json error: parser unavailable for language"),
        "syntax errors should be preserved in packet warnings: {warnings:?}"
    );
    assert!(
        manifest["errors"]
            .as_array()
            .context("expected array")?
            .is_empty(),
        "advisory syntax failure should not make required analyze/context evidence invalid"
    );

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_preserves_malformed_syntax_artifact_as_partial() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "bun-ub"))?;
    std::fs::write(
        dir.path().join("sensors").join("tokmd").join("syntax.json"),
        "{not json",
    )?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"partial\""));

    let manifest = read_manifest(dir.path())?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "partial");
    assert_eq!(
        manifest["artifacts"]["syntax_json"],
        "sensors/tokmd/syntax.json"
    );
    assert!(
        strings(&manifest, "warnings")?
            .iter()
            .any(|warning| { warning.contains("failed to parse syntax_json") })
    );
    assert!(
        manifest["errors"]
            .as_array()
            .context("expected array")?
            .is_empty(),
        "malformed optional syntax evidence should degrade the packet without hiding required artifact validity"
    );

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_warns_for_explicit_missing_syntax_artifact() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "bun-ub"))?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--syntax-json",
            "sensors/tokmd/syntax.json",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"partial\""));

    let manifest = read_manifest(dir.path())?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "partial");
    assert_eq!(
        manifest["artifacts"]["syntax_json"],
        "sensors/tokmd/syntax.json"
    );
    assert!(
        strings(&manifest, "warnings")?
            .iter()
            .any(|err| { err.contains("optional artifact syntax_json missing") })
    );

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_partial_preserves_analyze_warnings() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(
        dir.path(),
        &valid_analyze_json("partial", &["git scan failed: sample"], "bun-ub"),
    )?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"partial\""));

    let manifest = read_manifest(dir.path())?;
    assert_eq!(manifest["status"], "partial");
    let warnings = strings(&manifest, "warnings")?;
    assert!(warnings.contains(&"analyze.json status is partial"));
    assert!(warnings.contains(&"git scan failed: sample"));

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_failed_when_required_artifact_missing() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    let analyze = ("analyze.md", "analyze_md");
    let context = ("context.md", "context_md");
    let both = [analyze, context];
    for missing in [
        std::slice::from_ref(&analyze),
        std::slice::from_ref(&context),
        both.as_slice(),
    ] {
        write_sensor_artifacts(root, &valid_analyze_json("complete", &[], "bun-ub"))?;
        for (file, _) in missing {
            std::fs::remove_file(root.join("sensors/tokmd").join(file))?;
        }
        let result = Command::from_std(receipt_cmd::command(root))
            .args([
                "evidence-packet",
                "--base",
                "main",
                "--head",
                "HEAD",
                "src/runtime/api/MarkdownObject.rs",
            ])
            .assert()
            .failure()
            .stderr(predicate::str::contains("evidence packet failed"));
        let manifest = read_manifest(root)?;
        assert_eq!(
            serde_json::from_slice::<Value>(&result.get_output().stdout)?,
            manifest
        );
        assert_validates_against_schema(&manifest)?;
        assert_eq!(manifest["status"], "failed");
        let errors = strings(&manifest, "errors")?;
        assert_eq!(errors.len(), missing.len());
        for (file, label) in missing {
            let expected = format!("required artifact {label} missing: ");
            assert!(
                errors
                    .iter()
                    .any(|err| err.starts_with(&expected) && err.ends_with(file)),
                "expected {expected}{file}, got {errors:?}"
            );
        }
    }
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_failed_when_analyze_preset_mismatches() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    write_sensor_artifacts(dir.path(), &valid_analyze_json("complete", &[], "receipt"))?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("preset 'receipt'"));

    let manifest = read_manifest(dir.path())?;
    assert_eq!(manifest["status"], "failed");
    assert!(
        strings(&manifest, "errors")?
            .iter()
            .any(|err| { err.contains("does not match requested preset") })
    );

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn evidence_packet_manifest_failed_when_analyze_json_is_utf16le() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    let sensor_dir = dir.path().join("sensors").join("tokmd");
    std::fs::create_dir_all(&sensor_dir)?;
    std::fs::write(sensor_dir.join("analyze.md"), "# Bun UB analyze\n")?;
    std::fs::write(sensor_dir.join("context.md"), "# Context\n")?;
    std::fs::write(sensor_dir.join("analyze.json"), [0xFF_u8, 0xFE, b'{', b'}'])?;

    Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("evidence packet failed"));

    let manifest = read_manifest(dir.path())?;
    assert_eq!(manifest["status"], "failed");
    assert!(
        strings(&manifest, "errors")?
            .iter()
            .any(|err| { err.contains("UTF-16LE") && err.contains("PowerShell") })
    );

    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn custom_index_names_are_replaceable_and_stdout_matches_disk() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    write_sensor_artifacts(root, &valid_analyze_json("complete", &[], "bun-ub"))?;
    let base = root.join("sensors/tokmd");
    let output = base.join("custom index.json");
    for status in ["complete", "complete", "partial"] {
        if status == "partial" {
            write_sensor_artifacts(
                root,
                &valid_analyze_json("partial", &["second revision"], "bun-ub"),
            )?;
        }
        let result = Command::from_std(receipt_cmd::command(root))
            .args([
                "evidence-packet",
                "--base",
                "main",
                "--head",
                "HEAD",
                "--output",
            ])
            .arg(&output)
            .arg("src/runtime/api/MarkdownObject.rs")
            .assert()
            .success();
        assert_eq!(std::fs::read(&output)?, result.get_output().stdout);
        let fresh: Value = serde_json::from_slice(&result.get_output().stdout)?;
        assert_eq!(fresh["status"], status);
        assert_eq!(
            strings(&fresh, "warnings")?.contains(&"second revision"),
            status == "partial"
        );
        assert!(!base.join(".tokmd-bundle-stage").try_exists()?);
    }
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn a_complete_packet_can_be_indexed_under_the_public_name_owner_lock() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    write_sensor_artifacts(root, &valid_analyze_json("complete", &[], "bun-ub"))?;
    let name = "sensors/tokmd/owner.lock";
    for status in ["complete", "complete", "partial"] {
        if status == "partial" {
            write_sensor_artifacts(
                root,
                &valid_analyze_json("partial", &["second revision"], "bun-ub"),
            )?;
        }
        let result = Command::from_std(receipt_cmd::command(root))
            .args([
                "evidence-packet",
                "--base",
                "main",
                "--head",
                "HEAD",
                "--output",
                name,
                "src/runtime/api/MarkdownObject.rs",
            ])
            .timeout(std::time::Duration::from_secs(15))
            .assert()
            .success();
        let bytes = std::fs::read(root.join(name))?;
        assert_eq!(bytes, result.get_output().stdout);
        let manifest: Value = serde_json::from_slice(&bytes)?;
        assert_validates_against_schema(&manifest)?;
        assert_eq!(manifest.get("status").and_then(Value::as_str), Some(status));
        assert_eq!(
            strings(&manifest, "warnings")?.contains(&"second revision"),
            status == "partial"
        );
        assert!(
            !root
                .join("sensors/tokmd/.tokmd-bundle-stage")
                .try_exists()?
        );
    }
    Ok(())
}

#[cfg(feature = "git")]
fn strings<'a>(manifest: &'a Value, key: &str) -> anyhow::Result<Vec<&'a str>> {
    manifest
        .get(key)
        .and_then(Value::as_array)
        .with_context(|| format!("missing {key}"))?
        .iter()
        .map(|s| s.as_str().with_context(|| format!("non-string in {key}")))
        .collect()
}

#[cfg(not(feature = "git"))]
#[test]
fn indexing_without_git_reports_unverified_revisions() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    write_sensor_artifacts(root, &valid_analyze_json("complete", &[], "bun-ub"))?;
    let result = Command::from_std(receipt_cmd::command(root))
        .args([
            "evidence-packet",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src/runtime/api/MarkdownObject.rs",
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("evidence packet failed"));
    let manifest = read_manifest(root)?;
    assert_eq!(
        serde_json::from_slice::<Value>(&result.get_output().stdout)?,
        manifest
    );
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "failed");
    assert_eq!(
        manifest["errors"],
        serde_json::json!(["base/head validation requires the tokmd git feature"])
    );
    Ok(())
}
