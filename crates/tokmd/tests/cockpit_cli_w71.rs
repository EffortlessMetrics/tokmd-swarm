//! Deep CLI tests for `tokmd cockpit` – PR change-surface analysis.
//!
//! All tests require the `git` feature flag and a working `git` binary.

#![cfg(feature = "git")]
mod common;

#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use anyhow::Context as _;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn tokmd() -> Command {
    let mut command = receipt_cmd::command(std::path::Path::new(env!("CARGO_MANIFEST_DIR")));
    command
        .env_remove("TOKMD_GIT_BASE_REF")
        .env_remove("GITHUB_BASE_REF");
    Command::from_std(command)
}

// ---------------------------------------------------------------------------
// 1. Help text
// ---------------------------------------------------------------------------

#[test]
fn cockpit_help_shows_expected_flags() {
    tokmd()
        .args(["cockpit", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--base"))
        .stdout(predicate::str::contains("--head"))
        .stdout(predicate::str::contains("--format"));
}

// ---------------------------------------------------------------------------
// 2. JSON output structure
// ---------------------------------------------------------------------------

#[test]
fn cockpit_json_has_schema_version_and_mode() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { println!(\"hi\"); }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args([
            "cockpit", "--base", "main", "--head", "HEAD", "--format", "json",
        ])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    assert!(json["schema_version"].is_number());
    assert_eq!(json["mode"], "cockpit");
    Ok(())
}

#[test]
fn cockpit_json_has_change_surface() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[
            ("src/lib.rs", "fn main() { println!(\"hello\"); }\n"),
            ("src/extra.rs", "fn extra() {}\n"),
        ],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    let cs = json
        .get("change_surface")
        .context("missing change_surface")?;
    assert!(cs.is_object(), "change_surface should be present");
    assert!(cs["commits"].is_number());
    assert!(cs["files_changed"].is_number());
    assert!(cs["insertions"].is_number());
    assert!(cs["deletions"].is_number());
    Ok(())
}

#[test]
fn cockpit_json_has_composition() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["composition"].is_object());
    assert!(json["composition"]["code_pct"].is_number());
    Ok(())
}

#[test]
fn cockpit_json_has_evidence_gates() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["evidence"].is_object(), "evidence should be present");
    assert!(
        json["evidence"]["overall_status"].is_string(),
        "overall_status should be a string"
    );
    Ok(())
}

#[test]
fn cockpit_json_has_review_plan() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[
            ("src/lib.rs", "fn main() { println!(\"changed\"); }\n"),
            ("src/new.rs", "fn new() {}\n"),
        ],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["review_plan"].is_array(),
        "review_plan should be present"
    );
    Ok(())
}

#[test]
fn cockpit_json_has_contracts() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["contracts"].is_object(), "contracts should be present");
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Markdown output
// ---------------------------------------------------------------------------

#[test]
fn cockpit_md_has_expected_sections() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/main.rs", "fn main() {}\n")],
        &[("src/main.rs", "fn main() { println!(\"hello\"); }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "md"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains("## Glass Cockpit"),
        "missing Glass Cockpit header"
    );
    assert!(
        stdout.contains("### Change Surface"),
        "missing Change Surface"
    );
    assert!(stdout.contains("### Composition"), "missing Composition");
    assert!(stdout.contains("### Contracts"), "missing Contracts");
    assert!(stdout.contains("### Review Plan"), "missing Review Plan");
    Ok(())
}

// ---------------------------------------------------------------------------
// 4. Sections output format
// ---------------------------------------------------------------------------

#[test]
fn cockpit_sections_has_markers() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/app.rs", "fn app() {}\n")],
        &[("src/app.rs", "fn app() { }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "sections"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains("<!-- SECTION:COCKPIT -->"));
    assert!(stdout.contains("<!-- SECTION:REVIEW_PLAN -->"));
    assert!(stdout.contains("<!-- SECTION:RECEIPTS -->"));
    Ok(())
}

// ---------------------------------------------------------------------------
// 5. Output to file
// ---------------------------------------------------------------------------

#[test]
fn cockpit_output_file_creates_json() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let output_file = dir.path().join("cockpit_out.json");

    let result = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--output"])
        .arg(&output_file)
        .output()?;

    assert!(result.status.success(), "tokmd failed: {result:?}");

    assert!(output_file.exists(), "output file should be created");
    let content = std::fs::read_to_string(&output_file)?;
    let json: Value = serde_json::from_str(&content).context("valid JSON in output file")?;
    assert!(json["schema_version"].is_number());
    Ok(())
}

// ---------------------------------------------------------------------------
// 6. Env var fallback for --base
// ---------------------------------------------------------------------------

#[test]
fn cockpit_base_from_env_var() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    common::run_git(dir.path(), &["branch", "-m", "main", "fixture-base"])?;
    let output = tokmd()
        .current_dir(dir.path())
        .env("TOKMD_GIT_BASE_REF", "fixture-base")
        .args(["cockpit", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout).context("valid JSON")?;
    assert_eq!(json["schema_version"], 3);
    assert_eq!(json["base_ref"], "fixture-base");
    assert_eq!(json["change_surface"]["files_changed"], 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// 7. Change surface metrics have expected values
// ---------------------------------------------------------------------------

#[test]
fn cockpit_change_surface_files_changed_matches() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[
            ("src/lib.rs", "fn main() { println!(\"updated\"); }\n"),
            ("src/new_module.rs", "fn new_mod() {}\n"),
        ],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["change_surface"]["files_changed"], 2);
    assert_eq!(json["change_surface"]["insertions"], 2);
    assert_eq!(json["change_surface"]["deletions"], 1);
    Ok(())
}

// ---------------------------------------------------------------------------
// 8. Risk section
// ---------------------------------------------------------------------------

#[test]
fn cockpit_json_has_risk_section() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["risk"].is_object(), "risk section should be present");
    assert!(
        json["risk"]["level"].is_string(),
        "risk.level should be a string"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// 9. Code health section
// ---------------------------------------------------------------------------

#[test]
fn cockpit_json_has_code_health() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }

    let dir = common::scaffold_git_repo(
        &[("src/lib.rs", "fn main() {}\n")],
        &[("src/lib.rs", "fn main() { }\n")],
    )?;

    let output = tokmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    assert!(output.status.success(), "tokmd failed: {output:?}");

    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json["code_health"].is_object(),
        "code_health should be present"
    );
    assert!(
        json["code_health"]["grade"].is_string(),
        "grade should be a string"
    );
    Ok(())
}
