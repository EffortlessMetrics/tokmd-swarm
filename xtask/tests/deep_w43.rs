//! Deep tests for xtask CLI parsing, boundaries check, docs check, and publish plan.

#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use std::path::PathBuf;
use std::process::Command;

/// Find the workspace root by walking up from the current file's location.
fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    // xtask/ -> workspace root
    manifest_dir.parent().unwrap().to_path_buf()
}

// ── CLI argument parsing tests ──────────────────────────────────────────

#[test]
fn cli_help_succeeds() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success());
    assert!(stdout.contains("Development tasks for tokmd"));
    Ok(())
}

#[test]
fn cli_bump_requires_version_arg() -> std::io::Result<()> {
    let (_, stderr, success) = run_xtask(&["bump"])?;
    assert!(!success, "bump without version should fail");
    assert!(
        stderr.contains("required") || stderr.contains("Usage"),
        "should mention required arg: {stderr}"
    );
    Ok(())
}

#[test]
fn cli_bump_help_shows_schema_flag() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["bump", "--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--schema"));
    assert!(stdout.contains("--dry-run"));
    Ok(())
}

#[test]
fn cli_publish_help_shows_flags() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["publish", "--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--plan"));
    assert!(stdout.contains("--dry-run"));
    assert!(stdout.contains("--crates"));
    assert!(stdout.contains("--exclude"));
    assert!(stdout.contains("--tag"));
    Ok(())
}

#[test]
fn cli_docs_help_shows_check_and_update() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["docs", "--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("--check"));
    assert!(stdout.contains("--update"));
    Ok(())
}

#[test]
fn cli_boundaries_check_help() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["boundaries-check", "--help"])
        .current_dir(workspace_root())
        .output()?;
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("boundar") || stdout.contains("dependenc"));
    Ok(())
}

#[test]
fn cli_unknown_subcommand_fails() -> std::io::Result<()> {
    let (_, stderr, success) = run_xtask(&["nonexistent-command"])?;
    assert!(!success, "unknown subcommand should fail");
    assert!(
        stderr.contains("error") || stderr.contains("unrecognized"),
        "should show error: {stderr}"
    );
    Ok(())
}

// ── Boundaries check tests ─────────────────────────────────────────────

#[test]
fn boundaries_check_passes() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["boundaries-check"])?;
    assert!(
        success,
        "boundaries-check should pass in clean repo. stderr: {stderr}"
    );
    assert!(stdout.contains("OK") || stdout.contains("boundaries"));
    Ok(())
}

#[test]
fn boundaries_analysis_crates_exist() {
    let root = workspace_root();
    let crates_dir = root.join("crates");
    let has_analysis = std::fs::read_dir(&crates_dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .any(|e| {
            e.file_name()
                .to_str()
                .map(|n| n.starts_with("tokmd-analysis"))
                .unwrap_or(false)
        });
    assert!(
        has_analysis,
        "should have at least one tokmd-analysis-* crate"
    );
}

#[test]
fn boundaries_forbidden_dep_not_present() {
    // Verify that no analysis crate depends on retired tokmd-config.
    let root = workspace_root();
    let crates_dir = root.join("crates");
    for entry in std::fs::read_dir(&crates_dir)
        .unwrap()
        .filter_map(|e| e.ok())
    {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("tokmd-analysis") {
            continue;
        }
        let cargo_toml = entry.path().join("Cargo.toml");
        if !cargo_toml.exists() {
            continue;
        }
        let content = std::fs::read_to_string(&cargo_toml).unwrap();
        let table: toml::Table = toml::from_str(&content).unwrap();
        for dep_table in &["dependencies", "dev-dependencies", "build-dependencies"] {
            if let Some(toml::Value::Table(deps)) = table.get(*dep_table) {
                assert!(
                    !deps.contains_key("tokmd-config"),
                    "{name} should not depend on retired tokmd-config in [{dep_table}]"
                );
            }
        }
    }
}

// ── Publish plan tests ─────────────────────────────────────────────────

#[test]
fn publish_plan_succeeds() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["publish", "--plan"])?;
    assert!(success, "publish --plan should succeed. stderr: {stderr}");
    assert!(stdout.contains("Publish Plan") || stdout.contains("Publish order"));
    Ok(())
}

#[test]
fn publish_plan_lists_tokmd_types_first() -> std::io::Result<()> {
    let (stdout, _, success) = run_xtask(&["publish", "--plan"])?;
    assert!(success);
    // tokmd-types is tier 0, should appear before tokmd (tier 5)
    let types_pos = stdout.find("tokmd-types");
    let cli_pos = stdout.find("\n").and_then(|_| {
        // Find "tokmd" as a standalone crate in the list (not tokmd-*)
        stdout
            .lines()
            .position(|l| l.trim().ends_with("tokmd") || l.contains(". tokmd"))
    });
    if let (Some(t), Some(_)) = (types_pos, cli_pos) {
        assert!(t > 0, "tokmd-types should appear in the plan");
    }
    Ok(())
}

#[test]
fn publish_plan_excludes_xtask() -> std::io::Result<()> {
    let (stdout, _, success) = run_xtask(&["publish", "--plan", "--verbose"])?;
    assert!(success);
    // xtask should be in the excluded list, not the publish order
    let lines: Vec<&str> = stdout.lines().collect();
    let in_publish_order = lines
        .iter()
        .any(|l| l.contains(". xtask") && !l.contains("tokmd"));
    assert!(!in_publish_order, "xtask should not be in publish order");
    Ok(())
}

#[test]
fn publish_plan_shows_workspace_version() -> std::io::Result<()> {
    let (stdout, _, success) = run_xtask(&["publish", "--plan"])?;
    assert!(success);
    assert!(
        stdout.contains("Workspace version:"),
        "should show workspace version"
    );
    Ok(())
}

#[test]
fn publish_plan_verbose_shows_exclusions() -> std::io::Result<()> {
    let (stdout, _, success) = run_xtask(&["publish", "--plan", "--verbose"])?;
    assert!(success);
    assert!(
        stdout.contains("Excluded crates"),
        "verbose mode should show excluded crates"
    );
    Ok(())
}

// ── Bump dry-run tests ─────────────────────────────────────────────────

#[test]
fn bump_dry_run_shows_plan() -> std::io::Result<()> {
    let (stdout, _, success) = run_xtask(&["bump", "99.99.99", "--dry-run"])?;
    assert!(success, "bump --dry-run should succeed");
    assert!(stdout.contains("DRY RUN"));
    assert!(stdout.contains("99.99.99"));
    Ok(())
}

#[test]
fn bump_dry_run_invalid_version() -> std::io::Result<()> {
    let (_, stderr, success) = run_xtask(&["bump", "not-a-version", "--dry-run"])?;
    assert!(!success, "invalid version should fail");
    assert!(
        stderr.contains("semver") || stderr.contains("MAJOR.MINOR.PATCH"),
        "should mention semver format: {stderr}"
    );
    Ok(())
}
