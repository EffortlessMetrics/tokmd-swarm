//! Local release facts must describe the discovered workspace, even when the
//! parent process carries Git settings for a different repository.

use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::process::Command;

fn fixture_git(root: &Path, args: &[&str]) -> Result<String> {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
        .args(args);
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        command.env_remove(name);
    }
    let output = command.output().context("run fixture Git")?;
    ensure!(
        output.status.success(),
        "fixture Git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn tagged_workspace(root: &Path, marker: &str) -> Result<String> {
    std::fs::create_dir(root)?;
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.15.1\"\n",
    )?;
    std::fs::write(root.join("identity.txt"), marker)?;
    fixture_git(root, &["init", "--quiet"])?;
    fixture_git(
        root,
        &["config", "core.hooksPath", "disabled-fixture-hooks"],
    )?;
    fixture_git(root, &["add", "--", "Cargo.toml", "identity.txt"])?;
    fixture_git(
        root,
        &[
            "-c",
            "user.name=Release fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--quiet",
            "-m",
            marker,
        ],
    )?;
    fixture_git(root, &["tag", "v1.15.1"])?;
    fixture_git(root, &["rev-parse", "HEAD"])
}

#[test]
fn release_status_rejects_hidden_source_edits_without_changing_the_index() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("workspace");
    let original = "clean tagged source";
    tagged_workspace(&workspace, original)?;
    let file = workspace.join("identity.txt");
    let index = workspace.join(".git/index");
    let inspect = |expected: &str| -> Result<()> {
        let before = std::fs::read(&index)?;
        let path = temp.path().join("status.json");
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&workspace)
            .args(["release-status", "--tag", "v1.15.1", "--json"])
            .arg(&path)
            .output()?;
        ensure!(
            output.status.success(),
            "status inspection failed: {output:?}"
        );
        let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(path)?)?;
        ensure!(receipt["source"]["state"] == expected, "{receipt}");
        ensure!(std::fs::read(&index)? == before, "Git index changed");
        Ok(())
    };
    for flag in ["assume-unchanged", "skip-worktree"] {
        fixture_git(
            &workspace,
            &["update-index", &format!("--{flag}"), "identity.txt"],
        )?;
        inspect("failed")?;
        std::fs::write(&file, "hidden edit")?;
        inspect("failed")?;
        std::fs::write(&file, original)?;
        fixture_git(
            &workspace,
            &["update-index", &format!("--no-{flag}"), "identity.txt"],
        )?;
        inspect("passed")?;
    }
    Ok(())
}

#[test]
fn release_status_ignores_ambient_repository_overrides() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("workspace");
    let foreign = temp.path().join("foreign");
    let expected = tagged_workspace(&workspace, "workspace identity")?;
    let foreign_sha = tagged_workspace(&foreign, "foreign identity")?;
    ensure!(expected != foreign_sha, "fixture commits must differ");
    let receipt_path = temp.path().join("status.json");

    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(&workspace)
        .args(["release-status", "--tag", "v1.15.1", "--json"])
        .arg(&receipt_path)
        .env("GIT_DIR", foreign.join(".git"))
        .env("GIT_WORK_TREE", &foreign)
        .env("GIT_COMMON_DIR", foreign.join(".git"))
        .env("GIT_INDEX_FILE", foreign.join(".git/index"))
        .env("GIT_OBJECT_DIRECTORY", foreign.join(".git/objects"))
        .output()
        .context("run just-built release-status with foreign Git environment")?;
    ensure!(
        output.status.success(),
        "release-status failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(&receipt_path)?)?;
    ensure!(
        receipt
            .pointer("/source/sha")
            .and_then(serde_json::Value::as_str)
            == Some(expected.as_str()),
        "release source must be the discovered workspace, not foreign commit {foreign_sha}: {receipt}"
    );
    ensure!(
        receipt
            .pointer("/source/state")
            .and_then(serde_json::Value::as_str)
            == Some("passed")
    );
    ensure!(receipt.get("complete").and_then(serde_json::Value::as_bool) == Some(false));
    Ok(())
}

#[test]
fn release_status_rejects_staged_and_unstaged_source_changes_at_the_tag() -> Result<()> {
    for staged in [false, true] {
        let temp = tempfile::tempdir()?;
        let workspace = temp.path().join("workspace");
        tagged_workspace(&workspace, "clean tagged source")?;
        std::fs::write(workspace.join("identity.txt"), "modified source")?;
        if staged {
            fixture_git(&workspace, &["add", "--", "identity.txt"])?;
        }
        let before = fixture_git(&workspace, &["diff", "HEAD", "--", "identity.txt"])?;
        let receipt_path = temp.path().join("status.json");
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&workspace)
            .args(["release-status", "--tag", "v1.15.1", "--json"])
            .arg(&receipt_path)
            .output()?;
        ensure!(
            output.status.success(),
            "status inspection failed: {output:?}"
        );
        let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(receipt_path)?)?;
        ensure!(
            receipt
                .pointer("/source/state")
                .and_then(serde_json::Value::as_str)
                == Some("failed"),
            "dirty source (staged={staged}) must not pass: {receipt}"
        );
        ensure!(
            receipt
                .pointer("/source/detail")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|detail| detail.contains("tracked changes")),
            "dirty source needs a specific diagnostic"
        );
        ensure!(fixture_git(&workspace, &["diff", "HEAD", "--", "identity.txt"])? == before);
    }
    Ok(())
}

#[test]
fn release_status_output_preserves_input_source_and_git_metadata() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let workspace = temp.path().join("workspace");
    tagged_workspace(&workspace, "clean tagged source")?;
    let fixture = workspace.join("sample.json");
    let alias = workspace.join("alias.json");
    let golden = include_bytes!("fixtures/release-status-complete.json");
    std::fs::write(&fixture, golden)?;
    std::fs::hard_link(&fixture, &alias)?;
    let inspect = |path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&workspace)
            .args(["release-status", "--tag", "v1.15.1", "--fixture"])
            .arg(&fixture)
            .arg("--json")
            .arg(path)
            .output()
    };
    for file in [
        "identity.txt",
        "Cargo.toml",
        ".git/HEAD",
        ".git/index",
        "sample.json",
        "alias.json",
    ] {
        let path = workspace.join(file);
        let before = std::fs::read(&path)?;
        ensure!(!inspect(&path)?.status.success(), "accepted {file}");
        ensure!(std::fs::read(&path)? == before, "modified {file}");
    }
    let protected = workspace.join(".git/unused/status.json");
    ensure!(!inspect(&protected)?.status.success());
    ensure!(!workspace.join(".git/unused").exists());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(workspace.join(".git"), temp.path().join("metadata"))?;
        ensure!(
            !inspect(&temp.path().join("metadata/HEAD"))?
                .status
                .success()
        );
        std::os::unix::fs::symlink(&fixture, workspace.join("linked.json"))?;
        ensure!(!inspect(&workspace.join("linked.json"))?.status.success());
    }
    fixture_git(&workspace, &["rm", "--quiet", "identity.txt"])?;
    ensure!(!inspect(&workspace.join("identity.txt"))?.status.success());
    ensure!(
        !inspect(&workspace.join("identity.txt/sub/status.json"))?
            .status
            .success()
    );
    ensure!(!workspace.join("identity.txt").exists());

    let output = workspace.join("target/release/status.json");
    for _ in 0..2 {
        let result = inspect(&output)?;
        ensure!(
            result.status.success(),
            "failed to write an untracked receipt: {result:?}"
        );
        let receipt: serde_json::Value = serde_json::from_slice(&std::fs::read(&output)?)?;
        ensure!(receipt.get("complete").and_then(serde_json::Value::as_bool) == Some(true));
    }
    Ok(())
}

#[test]
fn release_status_diagnostics_omit_private_paths_and_rejected_values() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let secret = "private-value-sentinel";
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace.package]\nversion = \"1.15.1\"\n",
    )?;
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", root.join(secret).display()),
    )?;
    let inspect = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        command
            .current_dir(root)
            .args(["release-status", "--tag", "v1.15.1"]);
        command
    };
    // A broken Git link is an unavailable fact. Write outside that checkout.
    let external = tempfile::tempdir()?;
    let output = external.path().join("status.json");
    let result = inspect().arg("--json").arg(&output).output()?;
    ensure!(result.status.success(), "{result:?}");
    let receipt = std::fs::read_to_string(&output)?;
    ensure!(!receipt.contains(secret) && !receipt.contains(root.to_string_lossy().as_ref()));
    let decoded: serde_json::Value = serde_json::from_str(&receipt)?;
    ensure!(
        decoded
            .pointer("/source/state")
            .and_then(serde_json::Value::as_str)
            == Some("unavailable")
    );

    let fixture = root.join("fixture.json");
    let mut input: serde_json::Value =
        serde_json::from_slice(include_bytes!("fixtures/release-status-complete.json"))?;
    *input
        .pointer_mut("/source/state")
        .context("missing fixture state")? = serde_json::json!(secret);
    std::fs::write(&fixture, serde_json::to_vec(&input)?)?;
    let result = inspect().arg("--fixture").arg(&fixture).output()?;
    let errors = String::from_utf8(result.stderr)?;
    ensure!(!result.status.success() && errors.contains("line") && errors.contains("column"));
    ensure!(!errors.contains(secret) && !errors.contains(root.to_string_lossy().as_ref()));
    Ok(())
}

#[cfg(unix)]
#[test]
fn release_status_temporary_output_errors_omit_paths() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let temp = tempfile::tempdir()?;
    let fixture = temp.path().join("fixture.json");
    std::fs::write(
        &fixture,
        include_bytes!("fixtures/release-status-complete.json"),
    )?;
    let secret = "private-value-sentinel";
    let directory = temp.path().join(secret);
    std::fs::create_dir(&directory)?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o500))?;
    let output = directory.join("status.json");
    let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .current_dir(temp.path())
        .args(["release-status", "--tag", "v1.15.1", "--fixture"])
        .arg(&fixture)
        .arg("--json")
        .arg(&output)
        .output()?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))?;
    // Privileged builders can still create files in a read-only directory.
    if result.status.success() {
        ensure!(output.is_file());
    } else {
        let errors = String::from_utf8(result.stderr)?;
        ensure!(errors.contains("prepare release status temporary file"));
        ensure!(
            !errors.contains(secret) && !errors.contains(temp.path().to_string_lossy().as_ref())
        );
        ensure!(!output.exists());
    }
    Ok(())
}
