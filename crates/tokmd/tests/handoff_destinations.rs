//! Repeating a handoff must select the same inputs, without reading its own files.
use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use assert_cmd::Command;
use tokmd_types::HandoffManifest;

fn fixture() -> Result<(tempfile::TempDir, std::path::PathBuf)> {
    let dir = tempfile::tempdir()?;
    let work = dir.path().join("work");
    fs::create_dir(&work)?;
    fs::write(dir.path().join("empty.toml"), "")?;
    Ok((dir, work))
}

fn handoff(root: &Path, inputs: &[&str], out: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .timeout(Duration::from_secs(15))
        .env("TOKMD_CONFIG", root.join("../empty.toml"))
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args([
            "--config",
            "none",
            "--no-progress",
            "handoff",
            "--no-git",
            "--force",
            "--budget",
            "100k",
            "--out-dir",
        ])
        .arg(out)
        .args(inputs);
    cmd
}

fn repeat(root: &Path, inputs: &[&str], out: &Path, expected: &[&str]) -> Result<HandoffManifest> {
    let directory = root.join(out);
    let run = || -> Result<(HandoffManifest, Vec<u8>, Vec<u8>)> {
        handoff(root, inputs, out).assert().success();
        let manifest: HandoffManifest =
            serde_json::from_slice(&fs::read(directory.join("manifest.json"))?)?;
        let mut paths: Vec<_> = manifest
            .included_files
            .iter()
            .map(|row| row.path.as_str())
            .collect();
        paths.sort_unstable();
        assert_eq!(paths, expected);
        assert_eq!(manifest.total_files, expected.len());
        assert_eq!(manifest.bundled_files, expected.len());
        Ok((
            manifest,
            fs::read(directory.join("map.jsonl"))?,
            fs::read(directory.join("code.txt"))?,
        ))
    };
    let (first, map, code) = run()?;
    assert!(std::str::from_utf8(&code)?.contains("fn selected()"));
    let (second, next_map, next_code) = run()?;
    assert_eq!(map, next_map);
    assert_eq!(code, next_code);
    assert_eq!(first.excluded_patterns, second.excluded_patterns);
    Ok(second)
}

#[test]
fn handoff_at_scan_root_excludes_its_artifacts_and_keeps_nested_namesakes() -> Result<()> {
    let (_tmp, cwd) = fixture()?;
    let root = cwd.as_path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/main.rs"), "fn selected() {}\n")?;
    fs::write(root.join("src/manifest.json"), "{}\n")?;
    fs::write(root.join("unrelated.rs"), "fn unrelated() {}\n")?;
    let manifest = repeat(
        root,
        &["."],
        Path::new("."),
        &["src/main.rs", "src/manifest.json", "unrelated.rs"],
    )?;
    for artifact in &manifest.artifacts {
        assert!(
            manifest
                .excluded_paths
                .iter()
                .any(|entry| entry.path == artifact.path),
            "missing exact exclusion for {}",
            artifact.path
        );
    }
    Ok(())
}

#[test]
fn output_parent_preserves_every_explicit_input() -> Result<()> {
    let (_tmp, cwd) = fixture()?;
    let root = cwd.as_path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/main.rs"), "fn selected() {}\n")?;
    fs::write(root.join("other.rs"), "fn other() {}\n")?;
    repeat(root, &["src"], root, &["src/main.rs"])?;
    repeat(
        root,
        &["other.rs", "src"],
        Path::new("src"),
        &["other.rs", "src/main.rs"],
    )?;
    Ok(())
}

#[test]
fn dedicated_output_is_literal_and_does_not_hide_namesakes() -> Result<()> {
    let (_tmp, cwd) = fixture()?;
    let root = cwd.as_path();
    for path in ["report[1]", "report1", "nested/report[1]"] {
        fs::create_dir_all(root.join(path))?;
        fs::write(root.join(path).join("main.rs"), "fn selected() {}\n")?;
    }
    let manifest = repeat(
        root,
        &["."],
        Path::new("report[1]"),
        &["nested/report[1]/main.rs", "report1/main.rs"],
    )?;
    assert_eq!(manifest.excluded_paths.len(), 1);
    assert!(
        manifest
            .excluded_paths
            .iter()
            .any(|item| item.path == "report[1]")
    );
    Ok(())
}

#[test]
fn explicit_input_cannot_be_replaced_by_a_handoff_artifact() -> Result<()> {
    let (_tmp, cwd) = fixture()?;
    let root = cwd.as_path();
    let source = root.join("code.txt");
    let original = "selected explicitly\n";
    fs::write(&source, original)?;
    handoff(root, &["code.txt"], Path::new("."))
        .assert()
        .failure()
        .stdout("");
    assert_eq!(fs::read_to_string(&source)?, original);
    assert!(!root.join("manifest.json").exists());
    assert!(!root.join("map.jsonl").exists());
    Ok(())
}

#[test]
fn linked_inputs_survive_conflicts_including_missing_paths() -> Result<()> {
    for (flag, value, member) in [
        ("--review-packet-dir", "packet", "manifest.json"),
        (
            "--review-packet-check",
            "packet/review-links.json",
            "review-links.json",
        ),
        (
            "--proof-plan",
            "packet/proof-links.json",
            "proof-links.json",
        ),
        ("--proof-route", "packet/code.txt", "code.txt"),
        ("--affected", "packet/work-order.md", "work-order.md"),
        (
            "--evidence-packet",
            "packet/evidence-packet-links.json",
            "evidence-packet-links.json",
        ),
    ] {
        let (_tmp, root) = fixture()?;
        fs::write(root.join("src.rs"), "fn selected() {}\n")?;
        let output = root.join("packet");
        for exists in [false, true] {
            if exists {
                fs::create_dir(&output)?;
                fs::write(output.join(member), "existing linked input")?;
            }
            handoff(&root, &["src.rs"], &output)
                .args([flag, value])
                .assert()
                .code(1)
                .stdout("")
                .stderr(predicates::str::contains("aliases"));
            if exists {
                assert_eq!(
                    fs::read_to_string(output.join(member))?,
                    "existing linked input"
                );
                assert_eq!(fs::read_dir(&output)?.count(), 1);
            } else {
                assert!(!output.exists());
            }
        }
    }
    Ok(())
}

#[test]
fn distinct_missing_advisory_inputs_remain_supported() -> Result<()> {
    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    handoff(&root, &["src.rs"], Path::new("out"))
        .args([
            "--review-packet-dir",
            "packet",
            "--proof-plan",
            "out/missing.json",
        ])
        .assert()
        .success();
    assert!(root.join("out/manifest.json").is_file());
    assert!(!root.join("out/missing.json").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_packet_directories_and_discovered_routes_follow_aliases() -> Result<()> {
    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    let output = root.join("out");
    fs::create_dir(&output)?;
    fs::write(output.join("manifest.json"), "previous")?;
    std::os::unix::fs::symlink(&output, root.join("alias"))?;
    fs::create_dir_all(root.join("review/proof"))?;
    std::os::unix::fs::symlink(
        output.join("manifest.json"),
        root.join("review/proof/proof-pack-route.json"),
    )?;
    for dir in ["alias", "review"] {
        handoff(&root, &["src.rs"], &output)
            .args(["--review-packet-dir", dir])
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicates::str::contains("aliases"));
        assert_eq!(
            fs::read_to_string(output.join("manifest.json"))?,
            "previous"
        );
        assert_eq!(fs::read_dir(&output)?.count(), 1);
    }
    Ok(())
}

#[test]
fn handoff_does_not_truncate_a_hard_link_to_input() -> Result<()> {
    let (_tmp, root) = fixture()?;
    let source = root.join("src.rs");
    let content = "fn selected() {}\n";
    fs::write(&source, content)?;
    let output = root.join("out");
    fs::create_dir(&output)?;
    fs::hard_link(&source, output.join("code.txt"))?;
    handoff(&root, &["src.rs"], &output)
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicates::str::contains("multiple hard links"));
    assert_eq!(fs::read_to_string(&source)?, content);
    assert_eq!(fs::read_dir(&output)?.count(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn non_regular_artifacts_are_rejected_before_starting_a_refresh() -> Result<()> {
    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    let output = root.join("out");
    fs::create_dir(&output)?;
    fs::write(output.join("manifest.json"), "previous")?;
    Command::new("mkfifo")
        .arg(output.join("code.txt"))
        .assert()
        .success();
    handoff(&root, &["src.rs"], &output)
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicates::str::contains("regular file"));
    assert_eq!(
        fs::read_to_string(output.join("manifest.json"))?,
        "previous"
    );
    assert_eq!(fs::read_dir(&output)?.count(), 2);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_literal_backslash_source_cannot_become_the_generated_code_file() -> Result<()> {
    let (_tmp, root) = fixture()?;
    let body = "fn selected() {}\n";
    let name = r"out\code.txt";
    fs::write(root.join(name), body)?;
    for _ in 0..2 {
        handoff(&root, &["."], Path::new("out")).assert().success();
        let code = fs::read_to_string(root.join("out/code.txt"))?;
        assert_eq!(
            code.split_once('\n').map(|(_, v)| v),
            Some("fn selected() {}\n\n")
        );
        assert_eq!(fs::read_to_string(root.join(name))?, body);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn proof_plan_links_preserve_native_file_names() -> Result<()> {
    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    let plan = r"out\manifest.json";
    let body = "{\"commands\":[]}\n";
    fs::write(root.join(plan), body)?;
    handoff(&root, &["src.rs"], Path::new("out"))
        .args(["--proof-plan", plan])
        .assert()
        .success();
    let links: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("out/proof-links.json"))?)?;
    assert_eq!(
        links.get("artifacts"),
        Some(&serde_json::json!([{
            "name": "proof_plan", "path": plan, "exists": true, "bytes": body.len()
        }]))
    );
    let order = fs::read_to_string(root.join("out/work-order.md"))?;
    assert!(order.contains(&format!("Proof plan report: `{plan}`")));
    assert_eq!(fs::read_to_string(root.join(plan))?, body);
    Ok(())
}

#[cfg(unix)]
#[test]
fn proof_plan_links_do_not_open_named_pipes() -> Result<()> {
    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    Command::new("mkfifo")
        .arg(root.join("plan.json"))
        .assert()
        .success();
    handoff(&root, &["src.rs"], Path::new("out"))
        .args(["--proof-plan", "plan.json"])
        .assert()
        .success();
    let links: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("out/proof-links.json"))?)?;
    assert_eq!(
        links.pointer("/artifacts/0/bytes"),
        Some(&serde_json::Value::Null)
    );
    let order = fs::read_to_string(root.join("out/work-order.md"))?;
    assert!(order.contains("Proof plan: linked but not readable"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn proof_plan_links_reject_lossy_labels_before_writing() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;

    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    let plan = std::ffi::OsStr::from_bytes(b"plan\xff.json");
    handoff(&root, &["src.rs"], Path::new("out"))
        .arg("--proof-plan")
        .arg(plan)
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicates::str::contains("UTF-8"));
    assert!(!root.join("out").exists());
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn links_cannot_point_to_case_variants_of_new_outputs() -> Result<()> {
    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    handoff(&root, &["src.rs"], Path::new("out"))
        .args(["--proof-plan", "out/MANIFEST.json"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicates::str::contains("aliases"));
    assert!(!root.join("out").exists());
    Ok(())
}

#[test]
fn links_cannot_claim_a_temporary_payload_as_external_evidence() -> Result<()> {
    for link in [
        ".tokmd-bundle-stage",
        ".tokmd-bundle-stage/intelligence.json",
    ] {
        let (_tmp, root) = fixture()?;
        fs::write(root.join("src.rs"), "fn selected() {}\n")?;
        handoff(&root, &["src.rs"], Path::new("out"))
            .arg("--proof-plan")
            .arg(Path::new("out").join(link))
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicates::str::contains("aliases"));
        assert!(!root.join("out").exists());
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn linked_inputs_reject_ambiguous_windows_names_before_writing() -> Result<()> {
    for link in [
        "out/manifest.json::$DATA",
        "out/manifest.json.",
        "out/manifest.json ",
    ] {
        let (_tmp, root) = fixture()?;
        fs::write(root.join("src.rs"), "fn selected() {}\n")?;
        handoff(&root, &["src.rs"], Path::new("out"))
            .args(["--proof-plan", link])
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicates::str::contains("Ambiguous"));
        assert!(!root.join("out").exists());
    }
    Ok(())
}

#[test]
fn shared_scan_ignores_old_link_receipts_when_the_flags_change() -> Result<()> {
    let (_tmp, root) = fixture()?;
    fs::write(root.join("src.rs"), "fn selected() {}\n")?;
    handoff(&root, &["."], Path::new("."))
        .args([
            "--proof-plan",
            "../plan.json",
            "--review-packet-check",
            "../check.json",
            "--evidence-packet",
            "../packet.json",
        ])
        .assert()
        .success();

    let links = [
        "proof-links.json",
        "review-links.json",
        "evidence-packet-links.json",
    ];
    let previous = links
        .map(|name| fs::read(root.join(name)))
        .into_iter()
        .collect::<std::io::Result<Vec<_>>>()?;
    let manifest = repeat(&root, &["."], Path::new("."), &["src.rs"])?;
    for (name, original) in links.into_iter().zip(previous) {
        assert_eq!(fs::read(root.join(name))?, original);
        assert!(!manifest.artifacts.iter().any(|item| item.path == name));
        assert!(manifest.excluded_paths.iter().any(|item| item.path == name));
    }

    // User content and an explicitly selected source take precedence.
    let content = r#"{"schema":"tokmd.handoff_review_links.v1","example":true}"#;
    fs::write(root.join("review-links.json"), content)?;
    repeat(
        &root,
        &["."],
        Path::new("."),
        &["review-links.json", "src.rs"],
    )?;
    assert_eq!(fs::read_to_string(root.join("review-links.json"))?, content);
    repeat(
        &root,
        &["src.rs", "proof-links.json"],
        Path::new("."),
        &["proof-links.json", "src.rs"],
    )?;
    Ok(())
}
