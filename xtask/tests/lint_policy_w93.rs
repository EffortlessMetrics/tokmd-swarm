#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().unwrap().to_path_buf()
}

#[test]
fn lint_policy_accepts_repo_policy() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["check-lint-policy"])?;

    assert!(success, "check-lint-policy failed. stderr: {stderr}");
    assert!(stdout.contains("lint policy ok"), "stdout: {stdout}");
    assert!(stdout.contains("MSRV 1.95"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn xtask_help_mentions_lint_policy_gate() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["--help"])?;

    assert!(success, "xtask --help failed. stderr: {stderr}");
    assert!(stdout.contains("check-lint-policy"), "stdout: {stdout}");
    Ok(())
}
