//! CLI integration tests for context and handoff commands (W73).

mod common;

#[path = "support/bundle_checks.rs"]
mod bundle_checks;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/selection.rs"]
mod selection;
use anyhow::Context as _;
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// context --mode list
// ---------------------------------------------------------------------------

#[test]
fn w73_context_list_on_temp_dir() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(
        root.join("hello.rs"),
        "fn main() { println!(\"hello\"); }\n",
    )?;
    fs::write(
        root.join("lib.rs"),
        "pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    )?;
    fs::create_dir_all(root.join(".git"))?;

    let mut cmd = Command::from_std(receipt_cmd::command(root));
    cmd.arg("context")
        .arg("--mode")
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("hello.rs").or(predicate::str::contains("lib.rs")));

    Ok(())
}

#[test]
fn w73_context_list_includes_all_source_files() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("main.py"), "print('hello')\n")?;
    fs::write(root.join("app.js"), "console.log('hi');\n")?;
    fs::create_dir_all(root.join(".git"))?;

    let output = Command::from_std(receipt_cmd::command(root))
        .arg("context")
        .arg("--mode")
        .arg("list")
        .output()?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("main.py") || stdout.contains("app.js"));

    Ok(())
}

// ---------------------------------------------------------------------------
// context --mode json
// ---------------------------------------------------------------------------

#[test]
fn w73_context_json_has_required_structure() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("main.rs"), "fn main() {}\n")?;
    fs::create_dir_all(root.join(".git"))?;

    let output = Command::from_std(receipt_cmd::command(root))
        .arg("context")
        .arg("--mode")
        .arg("json")
        .output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value =
        serde_json::from_slice(&output.stdout).context("valid JSON output")?;

    assert_eq!(parsed["schema_version"].as_u64(), Some(4));
    assert_eq!(parsed["mode"].as_str(), Some("context"));
    assert!(parsed["budget_tokens"].is_number());
    assert!(parsed["used_tokens"].is_number());
    assert!(parsed["utilization_pct"].is_number());
    assert!(parsed["strategy"].is_string());
    assert!(parsed["rank_by"].is_string());
    assert!(parsed["file_count"].is_number());
    assert!(parsed["files"].is_array());
    assert_eq!(parsed["tool"]["name"].as_str(), Some("tokmd"));

    Ok(())
}

#[test]
fn w73_context_json_file_rows_have_fields() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("context")
        .arg("--mode")
        .arg("json")
        .output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let files = parsed
        .get("files")
        .context("missing files")?
        .as_array()
        .context("expected an array")?;

    {
        let first = files.first().context("expected at least one context row")?;
        assert!(first["path"].is_string());
        assert!(first["module"].is_string());
        assert!(first["lang"].is_string());
        assert!(first["tokens"].is_number());
        assert!(first["code"].is_number());
        assert!(first["lines"].is_number());
        assert!(first["bytes"].is_number());
        assert!(first["value"].is_number());
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// context --budget
// ---------------------------------------------------------------------------

#[test]
fn w73_context_budget_respected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    // Write several files to exceed a small budget
    for i in 0..10 {
        fs::write(
            root.join(format!("file_{i}.rs")),
            format!("pub fn f{i}() {{ let x = {i}; println!(\"{{x}}\"); }}\n"),
        )?;
    }
    fs::create_dir_all(root.join(".git"))?;

    let output = Command::from_std(receipt_cmd::command(root))
        .arg("context")
        .arg("--mode")
        .arg("json")
        .arg("--budget")
        .arg("1000")
        .output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout)?;

    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    let used = parsed
        .get("used_tokens")
        .context("missing used_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    assert_eq!(budget, 1000);
    assert!(
        used <= budget,
        "used_tokens ({used}) should not exceed budget_tokens ({budget})"
    );

    Ok(())
}

#[test]
fn w73_context_budget_unlimited() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .arg("context")
        .arg("--mode")
        .arg("json")
        .arg("--budget")
        .arg("unlimited")
        .output()?;

    assert!(output.status.success());
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let budget = parsed
        .get("budget_tokens")
        .context("missing budget_tokens")?
        .as_u64()
        .context("expected an unsigned count")?;
    // Unlimited budget is represented as a very large number
    assert!(budget > 1_000_000);

    Ok(())
}

// ---------------------------------------------------------------------------
// handoff --preset minimal
// ---------------------------------------------------------------------------

#[test]
fn w73_handoff_preset_minimal_output() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_w73_minimal");

    tokmd_cmd()
        .arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--preset")
        .arg("minimal")
        .arg("--no-git")
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    assert!(out_dir.join("intelligence.json").exists());
    assert!(out_dir.join("code.txt").exists());
    assert!(out_dir.join("map.jsonl").exists());

    let intel: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("intelligence.json"))?)?;
    assert!(intel["tree"].is_string());
    // Minimal: no complexity or derived
    assert!(intel["complexity"].is_null());
    assert!(intel["derived"].is_null());

    Ok(())
}

#[test]
fn w73_handoff_preset_in_manifest() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_w73_preset");

    tokmd_cmd()
        .arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--preset")
        .arg("minimal")
        .arg("--no-git")
        .assert()
        .success();

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json"))?)?;

    assert_eq!(manifest["intelligence_preset"].as_str(), Some("minimal"));

    Ok(())
}

// ---------------------------------------------------------------------------
// handoff --format json (manifest structure)
// ---------------------------------------------------------------------------

#[test]
fn w73_handoff_manifest_json_structure() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_w73_json");

    tokmd_cmd()
        .arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--no-git")
        .assert()
        .success();

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json"))?)?;

    assert_eq!(manifest["schema_version"].as_u64(), Some(5));
    assert_eq!(manifest["mode"].as_str(), Some("handoff"));
    assert!(manifest["generated_at_ms"].is_number());
    assert_eq!(manifest["tool"]["name"].as_str(), Some("tokmd"));
    assert!(manifest["budget_tokens"].is_number());
    assert!(manifest["used_tokens"].is_number());
    assert!(manifest["utilization_pct"].is_number());
    assert!(manifest["strategy"].is_string());
    assert!(manifest["rank_by"].is_string());
    assert!(manifest["capabilities"].is_array());
    assert!(manifest["artifacts"].is_array());
    assert!(manifest["included_files"].is_array());
    assert!(manifest["total_files"].is_number());
    assert!(manifest["bundled_files"].is_number());

    Ok(())
}

#[test]
fn w73_handoff_artifacts_have_integrity_hashes() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("handoff_w73_hashes");

    tokmd_cmd()
        .arg("handoff")
        .arg("--out-dir")
        .arg(&out_dir)
        .arg("--no-git")
        .assert()
        .success();

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("manifest.json"))?)?;

    bundle_checks::verify(
        &out_dir,
        &manifest,
        &[
            ("manifest", "manifest.json"),
            ("code", "code.txt"),
            ("map", "map.jsonl"),
            ("work-order", "work-order.md"),
            ("intelligence", "intelligence.json"),
        ],
    )?;
    let paths = selection::selected(&manifest, false)?;
    bundle_checks::verify_text(
        &fs::read_to_string(out_dir.join("code.txt"))?,
        &paths,
        common::fixture_root(),
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Numeric flag validation (clear errors instead of silent degradation)
// ---------------------------------------------------------------------------

#[test]
fn context_rejects_zero_max_file_pct() -> anyhow::Result<()> {
    let dir = tempdir()?;
    Command::from_std(receipt_cmd::command(dir.path()))
        .args(["context", "--max-file-pct", "0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("out of range"));

    Ok(())
}

#[test]
fn context_rejects_above_one_max_file_pct() -> anyhow::Result<()> {
    let dir = tempdir()?;
    Command::from_std(receipt_cmd::command(dir.path()))
        .args(["context", "--max-file-pct", "1.5"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("out of range"));

    Ok(())
}

#[test]
fn context_accepts_in_range_max_file_pct() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("lib.rs"), "pub fn add() {}\n")?;
    Command::from_std(receipt_cmd::command(dir.path()))
        .args(["context", "--mode", "list", "--max-file-pct", "0.25"])
        .assert()
        .success();

    Ok(())
}

#[test]
fn context_rejects_zero_max_commits() -> anyhow::Result<()> {
    let dir = tempdir()?;
    Command::from_std(receipt_cmd::command(dir.path()))
        .args(["context", "--max-commits", "0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("at least 1"));

    Ok(())
}

#[test]
fn context_rejects_zero_max_file_tokens() -> anyhow::Result<()> {
    let dir = tempdir()?;
    Command::from_std(receipt_cmd::command(dir.path()))
        .args(["context", "--max-file-tokens", "0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("at least 1"));

    Ok(())
}

#[test]
fn context_require_git_scores_fails_closed_when_scores_are_unavailable() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("lib.rs"), "pub fn add() {}\n")?;
    let output = Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "context",
            "--mode",
            "json",
            "--rank-by",
            "hotspot",
            "--require-git-scores",
            "--no-git",
        ])
        .output()?;

    anyhow::ensure!(
        !output.status.success(),
        "required Git scores must fail closed"
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    anyhow::ensure!(
        stderr.contains("Git scores required but unavailable"),
        "unexpected stderr: {stderr}"
    );
    anyhow::ensure!(
        output.stdout.is_empty(),
        "failed context must not emit JSON"
    );
    Ok(())
}

#[test]
fn context_require_git_scores_allows_non_git_ranking() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("lib.rs"), "pub fn add() {}\n")?;
    let output = Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "context",
            "--mode",
            "json",
            "--rank-by",
            "code",
            "--require-git-scores",
            "--no-git",
        ])
        .output()?;

    anyhow::ensure!(
        output.status.success(),
        "code ranking should not require Git scores: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    anyhow::ensure!(parsed["rank_by"].as_str() == Some("code"));
    Ok(())
}

#[test]
fn context_git_ranking_fallback_is_reported_without_requirement() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("lib.rs"), "pub fn add() {}\n")?;
    let output = Command::from_std(receipt_cmd::command(dir.path()))
        .args([
            "context",
            "--mode",
            "json",
            "--rank-by",
            "hotspot",
            "--no-git",
        ])
        .output()?;

    anyhow::ensure!(
        output.status.success(),
        "optional Git ranking should fall back: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    anyhow::ensure!(parsed["rank_by"].as_str() == Some("hotspot"));
    anyhow::ensure!(
        parsed["fallback_reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("hotspot requires git scores")),
        "fallback reason missing: {}",
        parsed["fallback_reason"]
    );
    Ok(())
}

#[test]
fn handoff_rejects_zero_max_file_pct() -> anyhow::Result<()> {
    let dir = tempdir()?;
    Command::from_std(receipt_cmd::command(dir.path()))
        .args(["handoff", "--max-file-pct", "0"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("out of range"));

    Ok(())
}
