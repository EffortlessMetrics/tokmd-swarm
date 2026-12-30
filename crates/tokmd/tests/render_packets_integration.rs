#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use std::path::PathBuf;

use anyhow::Context as _;
use assert_cmd::Command;
use predicates::prelude::*;

const TOKMD_PACKETS_SCHEMA_JSON: &str = include_str!("../schemas/tokmd-packets.schema.json");

fn renderer() -> Command {
    Command::from_std(receipt_cmd::command(std::path::Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))))
}

fn workspace_fixture_bundle() -> anyhow::Result<PathBuf> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/tokmd-packets/minimal")
        .canonicalize()
        .context("workspace fixture bundle exists")
}

#[cfg(feature = "analysis")]
fn sibling_derived_fixture_bundle() -> anyhow::Result<PathBuf> {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/tokmd-packets/sibling-derived")
        .canonicalize()
        .context("sibling-derived fixture bundle exists")
}

#[cfg(feature = "analysis")]
fn write_render_manifest(
    dir: &std::path::Path,
    manifest: &serde_json::Value,
) -> anyhow::Result<()> {
    std::fs::write(
        dir.join("tokmd-packets.json"),
        serde_json::to_string_pretty(manifest)?,
    )?;
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_handoff_preset_from_fixture_bundle() -> anyhow::Result<()> {
    let bundle = workspace_fixture_bundle()?;
    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(&bundle)
        .args(["--preset", "bun-ub-handoff"]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("## Candidate Identity"))
        .stdout(predicate::str::contains("seed-42"))
        .stdout(predicate::str::contains("## Limitations"))
        .stdout(predicate::str::contains(
            "missing required section: test or witness target",
        ))
        .stdout(predicate::str::contains("## Non-claims"))
        .stdout(predicate::str::contains(
            "Does not prove undefined behavior.",
        ));

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_handoff_derives_sections_from_sibling_bundle_files() -> anyhow::Result<()> {
    let bundle = sibling_derived_fixture_bundle()?;
    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(&bundle)
        .args(["--preset", "bun-ub-handoff"]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("## Candidate Identity"))
        .stdout(predicate::str::contains("seed-42"))
        .stdout(predicate::str::contains("## Bundle source inputs"))
        .stdout(predicate::str::contains("manual-candidates.json"))
        .stdout(predicate::str::contains("## Limitations"))
        .stdout(predicate::str::contains("## Non-claims"));

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_review_map_ingests_cards_json() -> anyhow::Result<()> {
    let bundle = sibling_derived_fixture_bundle()?;
    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(&bundle)
        .args(["--preset", "bun-ub-review-map"]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("ReviewCard rc-17"))
        .stdout(predicate::str::contains("Explicit No Posting Boundary"))
        .stdout(predicate::str::contains("## Limitations"));

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_absent_preset_inputs_emits_limitation() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let manifest = serde_json::json!({
        "schema": "tokmd.packets/v1",
        "inputs_absent": ["manual-candidates.json"],
        "non_claims": ["Does not prove UB."],
        "preset_inputs": {}
    });
    std::fs::write(
        dir.path().join("tokmd-packets.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;

    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(dir.path())
        .args(["--preset", "bun-ub-review-map"]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("preset_inputs"))
        .stdout(predicate::str::contains("## Limitations"));

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_declared_missing_manual_candidates_is_bounded() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let manifest = serde_json::json!({
        "schema": "tokmd.packets/v1",
        "inputs_present": ["manual-candidates.json"],
        "inputs_absent": [],
        "non_claims": ["Does not prove UB."],
        "preset_inputs": {}
    });
    write_render_manifest(dir.path(), &manifest)?;

    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(dir.path())
        .args(["--preset", "bun-ub-handoff"]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("## Limitations"))
        .stdout(predicate::str::contains("manual-candidates.json"))
        .stdout(predicate::str::contains(
            "listed in `inputs_present` but could not be read",
        ))
        .stdout(predicate::str::contains("## Non-claims"))
        .stdout(predicate::str::contains("Does not prove UB."))
        .stdout(predicate::str::contains("## Candidate Identity").not());
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_declared_missing_cards_is_bounded() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let manifest = serde_json::json!({
        "schema": "tokmd.packets/v1",
        "inputs_present": ["cards.json"],
        "inputs_absent": [],
        "non_claims": ["Does not prove posting readiness."],
        "preset_inputs": {}
    });
    write_render_manifest(dir.path(), &manifest)?;

    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(dir.path())
        .args(["--preset", "bun-ub-review-map"]);
    cmd.assert()
        .success()
        .stdout(predicate::str::contains("## Limitations"))
        .stdout(predicate::str::contains("cards.json"))
        .stdout(predicate::str::contains(
            "listed in `inputs_present` but could not be read",
        ))
        .stdout(predicate::str::contains("## Non-claims"))
        .stdout(predicate::str::contains(
            "Does not prove posting readiness.",
        ))
        .stdout(predicate::str::contains("ReviewCard rc-17").not());
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_rejects_malformed_declared_sibling_input() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let manifest = serde_json::json!({
        "schema": "tokmd.packets/v1",
        "inputs_present": ["manual-candidates.json"],
        "inputs_absent": [],
        "non_claims": ["Does not prove UB."],
        "preset_inputs": {}
    });
    write_render_manifest(dir.path(), &manifest)?;
    std::fs::write(dir.path().join("manual-candidates.json"), "{not json")?;

    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(dir.path())
        .args(["--preset", "bun-ub-handoff"]);
    cmd.assert().failure().stderr(predicate::str::contains(
        "failed to parse sibling bundle file",
    ));
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_rejects_invalid_manifest_schema() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let manifest = serde_json::json!({
        "schema": "tokmd.packets/v0",
        "non_claims": ["Does not prove UB."]
    });
    std::fs::write(
        dir.path().join("tokmd-packets.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;

    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(dir.path())
        .args(["--preset", "bun-ub-handoff"]);
    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("failed schema validation"));

    Ok(())
}

#[test]
fn render_rejects_unknown_preset() -> anyhow::Result<()> {
    let bundle = workspace_fixture_bundle()?;
    let mut cmd = renderer();
    cmd.args(["render", "--from-packets"])
        .arg(&bundle)
        .args(["--preset", "not-a-real-preset"]);
    cmd.assert()
        .failure()
        .code(2)
        .stderr(predicate::str::contains("invalid value"))
        .stderr(predicate::str::contains("not-a-real-preset"));

    Ok(())
}

#[test]
fn fixture_manifest_matches_schema_id() -> anyhow::Result<()> {
    let manifest_path = workspace_fixture_bundle()?.join("tokmd-packets.json");
    let raw = std::fs::read_to_string(&manifest_path)?;
    let value: serde_json::Value = serde_json::from_str(&raw)?;
    assert_eq!(value["schema"], "tokmd.packets/v1");

    let schema: serde_json::Value = serde_json::from_str(TOKMD_PACKETS_SCHEMA_JSON)?;
    let compiled = jsonschema::validator_for(&schema).context("valid schema")?;
    let output = compiled.validate(&value);
    assert!(
        output.is_ok(),
        "fixture manifest failed schema validation: {output:?}"
    );

    Ok(())
}

#[cfg(not(feature = "analysis"))]
#[test]
fn valid_packet_requires_analysis_to_render() -> anyhow::Result<()> {
    renderer()
        .args(["render", "--from-packets"])
        .arg(workspace_fixture_bundle()?)
        .args(["--preset", "bun-ub-handoff"])
        .assert()
        .failure()
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("analysis feature is not enabled"));
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn render_uses_the_selected_sibling_files() -> anyhow::Result<()> {
    let bundle = sibling_derived_fixture_bundle()?;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    std::fs::copy(
        bundle.join("tokmd-packets.json"),
        root.join("tokmd-packets.json"),
    )?;
    for (file, old, new) in [
        ("cards.json", "rc-17", "rc-28"),
        ("manual-candidates.json", "seed-42", "seed-73"),
    ] {
        let raw = std::fs::read_to_string(bundle.join(file))?;
        assert!(raw.contains(old), "missing fixture identity in {file}");
        std::fs::write(root.join(file), raw.replace(old, new))?;
    }
    renderer()
        .args(["render", "--from-packets"])
        .arg(root)
        .args(["--preset", "bun-ub-handoff"])
        .assert()
        .success()
        .stdout(predicate::str::contains("seed-73"))
        .stdout(predicate::str::contains("seed-42").not());
    renderer()
        .args(["render", "--from-packets"])
        .arg(root)
        .args(["--preset", "bun-ub-review-map"])
        .assert()
        .success()
        .stdout(predicate::str::contains("rc-28"))
        .stdout(predicate::str::contains("rc-17").not());
    Ok(())
}
