#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.parent().unwrap().to_path_buf()
}

#[test]
fn fixture_blobs_check_passes_on_clean_repo() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["fixture-blobs-check"])?;
    assert!(success, "fixture-blobs-check failed. stderr: {stderr}");
    assert!(stdout.contains("No committed crypto fixture blobs found"));
    Ok(())
}

#[test]
fn xtask_help_mentions_fixture_blobs_check() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["--help"])?;
    assert!(success, "xtask --help failed. stderr: {stderr}");
    assert!(stdout.contains("fixture-blobs-check"));
    Ok(())
}

#[test]
fn gate_invokes_fixture_blob_guardrail() {
    let src = std::fs::read_to_string(
        workspace_root()
            .join("xtask")
            .join("src")
            .join("tasks")
            .join("gate.rs"),
    )
    .expect("read gate.rs");

    assert!(src.contains("fixture_blobs_check::run"));
}
