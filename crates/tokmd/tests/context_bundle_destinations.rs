//! Drive destination conflicts through the binary, including paths that do not yet exist.
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, ensure};
use assert_cmd::Command;

fn bundle(root: &Path, command: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .timeout(Duration::from_secs(10))
        .args([
            "--no-progress",
            "--config",
            "none",
            command,
            "--no-git",
            "--force",
            "--output-dir",
            "out",
        ]);
    cmd
}

fn expect_conflict(cmd: &mut Command, detail: &str) -> Result<()> {
    let result = cmd.output()?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    ensure!(
        result.status.code() == Some(1),
        "expected local output failure, got {result:?}"
    );
    ensure!(stderr.contains(detail), "expected {detail} in {stderr}");
    ensure!(
        !stderr.contains("Hints:"),
        "unrelated retry advice: {stderr}"
    );
    ensure!(result.stdout.is_empty());
    Ok(())
}

#[test]
fn a_separate_log_in_the_bundle_directory_can_be_appended() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let out = root.join("out");
    fs::write(root.join("input.rs"), "fn demo() {}")?;
    for _ in 0..2 {
        bundle(root, "context")
            .args(["input.rs", "--log", "out/notes.jsonl"])
            .assert()
            .success();
    }
    ensure!(fs::read_to_string(out.join("notes.jsonl"))?.lines().count() == 2);
    ensure!(out.join("manifest.json").is_file());
    ensure!(!out.join(".tokmd-bundle-stage").exists());
    Ok(())
}

#[test]
fn nonempty_handoff_directory_with_a_remote_sounding_name_gets_local_advice() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("input.rs"), "fn demo() {}")?;
    for name in ["timeout", "rate_limit"] {
        let dir = root.join(name);
        fs::create_dir(&dir)?;
        fs::write(dir.join("notes"), "keep")?;
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        cmd.current_dir(root)
            .timeout(Duration::from_secs(10))
            .args(["--no-progress", "--config", "none", "handoff", "input.rs"])
            .args(["--no-git", "--output-dir", name]);
        expect_conflict(&mut cmd, "--force")?;
        assert_eq!(fs::read_to_string(dir.join("notes"))?, "keep");
        assert_eq!(fs::read_dir(dir)?.count(), 1);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn log_cannot_claim_staging_through_an_existing_parent_alias() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let out = root.join("out");
    fs::create_dir(&out)?;
    fs::write(root.join("input.rs"), "fn demo() {}")?;
    fs::write(out.join("manifest.json"), b"old")?;
    std::os::unix::fs::symlink(&out, root.join("alias"))?;
    expect_conflict(
        bundle(root, "context").args(["input.rs", "--log", "alias/.tokmd-bundle-stage"]),
        "staging directory",
    )?;
    assert_eq!(fs::read(out.join("manifest.json"))?, b"old");
    assert_eq!(fs::read_dir(out)?.count(), 1);
    Ok(())
}

#[test]
fn handoff_cannot_publish_over_an_explicit_input() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let out = root.join("out");
    fs::create_dir(&out)?;
    for member in [
        "code.txt",
        "map.jsonl",
        "manifest.json",
        "work-order.md",
        "intelligence.json",
    ] {
        let path = out.join(member);
        fs::write(&path, "keep this input")?;
        expect_conflict(bundle(root, "handoff").arg(&path), "aliases input")?;
        assert_eq!(fs::read(&path)?, b"keep this input");
        assert_eq!(fs::read_dir(&out)?.count(), 1);
        fs::remove_file(path)?;
    }
    fs::write(root.join("code.txt"), "unrelated input")?;
    bundle(root, "handoff").arg("code.txt").assert().success();
    assert_eq!(fs::read(root.join("code.txt"))?, b"unrelated input");
    Ok(())
}

#[test]
fn packet_and_linked_files_must_stay_external_to_handoff() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let out = root.join("out");
    fs::create_dir(&out)?;
    fs::write(root.join("demo.rs"), "fn example() {}")?;
    let manifest = out.join("manifest.json");
    fs::write(&manifest, b"{\"packet\":true}")?;
    for (flag, input) in [
        ("--review-packet-dir", "./out"),
        ("--review-packet-check", "out/manifest.json"),
        ("--proof-plan", "out/manifest.json"),
        ("--proof-route", "./out/manifest.json"),
        ("--affected", "out/manifest.json"),
        ("--evidence-packet", "out/manifest.json"),
        ("--proof-plan", "out/proof-links.json"),
    ] {
        expect_conflict(
            bundle(root, "handoff").args(["demo.rs", flag, input]),
            "aliases input",
        )?;
        assert_eq!(fs::read(&manifest)?, b"{\"packet\":true}");
        assert_eq!(fs::read_dir(&out)?.count(), 1);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&out, root.join("alias"))?;
        expect_conflict(
            bundle(root, "handoff").args(["demo.rs", "--review-packet-dir", "alias"]),
            "aliases input",
        )?;
        assert_eq!(fs::read(&manifest)?, b"{\"packet\":true}");
    }
    // External and missing evidence are valid links. An absent optional
    // handoff member should not stop the user linking a file with that name.
    fs::create_dir(root.join("external"))?;
    fs::rename(manifest, root.join("external/manifest.json"))?;
    fs::write(out.join("evidence-packet-links.json"), b"{}")?;
    bundle(root, "handoff")
        .args([
            "demo.rs",
            "--review-packet-dir",
            "external",
            "--proof-plan",
            "out/evidence-packet-links.json",
        ])
        .assert()
        .success();
    assert_eq!(
        fs::read(root.join("external/manifest.json"))?,
        b"{\"packet\":true}"
    );
    assert_eq!(fs::read(out.join("evidence-packet-links.json"))?, b"{}");
    Ok(())
}

#[test]
#[cfg(any(windows, target_os = "macos"))]
fn pending_bundle_paths_reject_ascii_case_aliases() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::write(root.join("input.rs"), "fn example() {}")?;
    for log in ["out/MANIFEST.JSON", "out/.Tokmd-Bundle-Stage"] {
        expect_conflict(
            bundle(root, "context").args(["input.rs", "--log", log]),
            "Output",
        )?;
        ensure!(!root.join("out").exists());
        ensure!(!root.join("OUT").exists());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn proof_link_resolves_the_literal_native_name() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let source = r"out\manifest.json";
    fs::write(root.join("demo.rs"), "fn example() {}")?;
    fs::write(root.join(source), b"{\"plan\":true}")?;
    bundle(root, "handoff")
        .args(["demo.rs", "--proof-plan", source])
        .assert()
        .success();
    let links: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("out/proof-links.json"))?)?;
    let field = |key| links.pointer(key).and_then(serde_json::Value::as_str);
    assert_eq!(field("/artifacts/0/name"), Some("proof_plan"));
    let linked =
        field("/artifacts/0/path").ok_or_else(|| anyhow::anyhow!("missing proof plan path"))?;
    assert_eq!(linked, source);
    assert_eq!(fs::read(root.join(linked))?, b"{\"plan\":true}");
    assert!(fs::read_to_string(root.join("out/work-order.md"))?.contains(source));
    Ok(())
}

#[cfg(unix)]
#[test]
fn refuse_lossy_external_link_before_replacing_a_manifest() -> Result<()> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let source = OsStr::from_bytes(b"timeout-\xff.json");
    fs::write(root.join("demo.rs"), "fn example() {}")?;
    fs::write(root.join(source), b"{}")?;
    fs::create_dir(root.join("out"))?;
    let manifest = root.join("out/manifest.json");
    fs::write(&manifest, b"previous")?;
    expect_conflict(
        bundle(root, "handoff")
            .args(["demo.rs", "--proof-plan"])
            .arg(source),
        "Evidence path is not valid UTF-8",
    )?;
    assert_eq!(fs::read(manifest)?, b"previous");
    assert_eq!(fs::read_dir(root.join("out"))?.count(), 1);
    Ok(())
}
