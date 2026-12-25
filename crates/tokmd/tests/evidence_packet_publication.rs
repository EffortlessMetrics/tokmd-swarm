//! Standalone indexing also ships in the CLI without analysis or Git.

use std::fs;
use std::path::Path;

use anyhow::Result;
use assert_cmd::Command;
#[path = "support/scoped.rs"]
mod scoped;

fn index(root: &Path, output: &str) -> Command {
    let mut cmd = Command::from_std(scoped::command(root));
    cmd.args(["evidence-packet", "--output", output, "source.rs"]);
    cmd
}

#[test]
fn indexing_protects_explicit_sources_and_existing_or_missing_artifacts() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for name in [
        "analyze.json",
        "analyze.md",
        "context.md",
        "syntax.json",
        "source.rs",
    ] {
        index(root, name).assert().failure().stdout("");
        assert!(!root.join(name).try_exists()?);
        fs::write(root.join(name), "retained")?;
        index(root, name).assert().failure().stdout("");
        assert_eq!(fs::read(root.join(name))?, b"retained");
        assert!(!root.join(".tokmd-bundle-stage").try_exists()?);
    }
    fs::hard_link(root.join("analyze.json"), root.join("linked.json"))?;
    index(root, "linked.json").assert().failure().stdout("");
    assert_eq!(fs::read(root.join("analyze.json"))?, b"retained");
    Ok(())
}

#[test]
fn indexing_honors_local_and_external_reservations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("artifacts"))?;
    fs::write(root.join("index.json"), "current")?;
    for stage in [".tokmd-bundle-stage", "artifacts/.tokmd-bundle-stage"] {
        let reservation = root.join(stage);
        fs::create_dir(&reservation)?;
        let backup = reservation.join("previous-manifest.json");
        fs::write(&backup, "prior")?;
        index(root, "index.json")
            .args(["--analyze-json", "artifacts/analyze.json"])
            .assert()
            .failure()
            .stdout("");
        assert_eq!(fs::read(root.join("index.json"))?, b"current");
        assert_eq!(fs::read(&backup)?, b"prior");
        fs::remove_file(backup)?;
        fs::remove_dir(reservation)?;
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn indexing_resolves_aliases_on_either_side() -> Result<()> {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("custom.json"), "artifact")?;
    symlink("custom.json", root.join("alias.json"))?;
    symlink(".", root.join("linked-dir"))?;
    for (output, input) in [
        ("alias.json", "analyze.json"),
        ("custom.json", "alias.json"),
        ("linked-dir/custom.json", "custom.json"),
        ("new.json", "linked-dir/new.json"),
    ] {
        index(root, output)
            .args(["--analyze-json", input])
            .assert()
            .failure()
            .stdout("");
        assert_eq!(fs::read(root.join("custom.json"))?, b"artifact");
        assert!(!root.join("new.json").try_exists()?);
        assert!(!root.join(".tokmd-bundle-stage").try_exists()?);
    }
    Ok(())
}

#[test]
fn missing_evidence_still_publishes_a_diagnostic_manifest() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for output in [
        "custom index.json",
        "new/index.json",
        "owner.lock",
        "analysis.xml",
    ] {
        for _ in 0..2 {
            let result = index(root, output).assert().failure();
            assert!(!root.join(".tokmd-bundle-stage").try_exists()?);
            let bytes = fs::read(root.join(output))?;
            assert_eq!(bytes, result.get_output().stdout);
            let manifest: serde_json::Value = serde_json::from_slice(&bytes)?;
            assert_eq!(
                manifest.get("status").and_then(|s| s.as_str()),
                Some("failed")
            );
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_max_length_index_name_can_be_replaced() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let name = format!("{}.json", "x".repeat(250));
    fs::write(root.join(&name), "old index")?;
    let result = index(root, &name).assert().failure();
    let bytes = fs::read(root.join(&name))?;
    assert_eq!(bytes, result.get_output().stdout);
    assert!(!root.join(".tokmd-bundle-stage").try_exists()?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_path_through_a_reservation_cannot_supply_a_permanent_label() -> Result<()> {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("labels/.tokmd-bundle-stage"))?;
    fs::create_dir(root.join("data"))?;
    fs::write(root.join("data/context.md"), "evidence")?;
    symlink("../../data", root.join("labels/.tokmd-bundle-stage/link"))?;
    index(root, "labels/.tokmd-bundle-stage/link/index.json")
        .assert()
        .failure()
        .stdout("");
    index(root, "data/index.json")
        .args(["--context-md", "labels/.tokmd-bundle-stage/link/context.md"])
        .assert()
        .failure()
        .stdout("");
    assert!(!root.join("data/index.json").try_exists()?);
    Ok(())
}

#[test]
fn an_index_cannot_reserve_an_artifact_as_a_directory_or_vice_versa() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for (output, artifact) in [
        ("pending", "pending/analyze.json"),
        ("pending/index.json", "pending"),
    ] {
        index(root, output)
            .args(["--analyze-json", artifact])
            .assert()
            .failure()
            .stdout("");
        assert!(!root.join("pending").try_exists()?);
    }
    index(root, "pending")
        .arg("pending/src")
        .assert()
        .failure()
        .stdout("");
    assert!(!root.join("pending").try_exists()?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn dangling_artifacts_are_missing_unless_the_manifest_would_create_the_target() -> Result<()> {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    symlink("absent", root.join("analyze.json"))?;
    symlink("missing-syntax", root.join("syntax.json"))?;
    let result = index(root, "index.json")
        .args(["--syntax-json", "syntax.json"])
        .assert()
        .failure();
    let bytes = fs::read(root.join("index.json"))?;
    assert_eq!(bytes, result.get_output().stdout);
    let json: serde_json::Value = serde_json::from_slice(&bytes)?;
    for (field, label) in [("warnings", "syntax.json"), ("errors", "analyze.json")] {
        let messages = json
            .get(field)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten();
        assert!(
            messages
                .filter_map(|m| m.as_str())
                .any(|m| m.contains(label))
        );
    }
    for target in ["absent", "missing-syntax"] {
        index(root, target).assert().failure().stdout("");
        assert!(!root.join(target).try_exists()?);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn artifact_aliases_must_survive_staging_directory_cleanup() -> Result<()> {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join("labels/.tokmd-bundle-stage"))?;
    fs::create_dir(root.join("data"))?;
    fs::write(root.join("data/context.md"), "evidence")?;
    symlink(
        "labels/.tokmd-bundle-stage/../../data",
        root.join("transient"),
    )?;
    symlink("transient", root.join("alias"))?;
    index(root, "index.json")
        .args(["--context-md", "alias/context.md"])
        .assert()
        .failure()
        .stdout("");
    assert!(!root.join("index.json").try_exists()?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn missing_directories_behind_links_get_diagnostics_without_becoming_the_output() -> Result<()> {
    use std::os::unix::fs::symlink;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    symlink("missing", root.join("folder"))?;
    symlink("folder/result.json", root.join("leaf"))?;
    symlink("leaf", root.join("chain"))?;
    for input in ["chain", "folder/result.json"] {
        let result = index(root, "index.json")
            .args(["--analyze-json", input])
            .assert()
            .failure();
        assert_eq!(
            fs::read(root.join("index.json"))?,
            result.get_output().stdout
        );
        index(root, "missing/result.json")
            .args(["--analyze-json", input])
            .assert()
            .failure()
            .stdout("");
        assert!(!root.join("missing").try_exists()?);
    }
    Ok(())
}
