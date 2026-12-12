use anyhow::Result;
use assert_cmd::Command;
use assert_cmd::assert::OutputAssertExt;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use std::process::Output;
use std::time::Duration;
use tempfile::tempdir;

const WARNING: &str = "Warning: context budget (1 tokens; per-file cap 0 tokens) leaves no usable file content. Review --budget and --max-file-pct.\n";

fn source(dense: bool) -> String {
    if dense {
        format!(
            "pub fn budget_fixture() {{ let text = \"{}\"; }}\n",
            "x".repeat(400)
        )
    } else {
        "pub fn budget_fixture() {}\n".to_string()
    }
}

fn context(root: &Path, mode: &str, budget: &str, strategy: &str, events: bool) -> Result<Output> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .timeout(Duration::from_secs(15))
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args([
            "context",
            "--no-progress",
            "--no-git",
            "--mode",
            mode,
            "--budget",
            budget,
            "--strategy",
            strategy,
        ]);
    if events {
        // Presence, including an empty value, enables the machine progress stream.
        cmd.env("TOKMD_PROGRESS_EVENTS", "");
    }
    let output = cmd.output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(output)
}

#[test]
fn tiny_budget_names_the_cause_and_larger_budget_recovers_the_same_file() -> Result<()> {
    for dense in [false, true] {
        let dir = tempdir()?;
        let content = source(dense);
        fs::write(dir.path().join("sample.rs"), &content)?;
        for strategy in ["greedy", "spread"] {
            for mode in ["bundle", "list", "json"] {
                let small = context(dir.path(), mode, "1", strategy, false)?;
                // A generic empty/ignore hint or the wrong budget must fail literally.
                small.clone().assert().stderr(predicate::str::diff(WARNING));
                if mode == "json" {
                    let receipt: serde_json::Value = serde_json::from_slice(&small.stdout)?;
                    assert_eq!(receipt["budget_tokens"], 1);
                    assert_eq!(receipt["used_tokens"], 0);
                    assert_eq!(receipt["file_count"], if dense { 0 } else { 1 });
                } else if mode == "bundle" && dense {
                    assert!(small.stdout.is_empty());
                }

                let recovered = context(dir.path(), mode, "1000", strategy, false)?;
                assert!(recovered.stderr.is_empty(), "{recovered:?}");
                if mode == "json" {
                    let receipt: serde_json::Value = serde_json::from_slice(&recovered.stdout)?;
                    assert_eq!(receipt["budget_tokens"], 1000);
                    assert_eq!(receipt["file_count"], 1);
                    assert_eq!(receipt["files"][0]["path"], "sample.rs");
                    assert!(
                        receipt["used_tokens"]
                            .as_u64()
                            .is_some_and(|tokens| tokens > 0)
                    );
                } else {
                    let text = String::from_utf8_lossy(&recovered.stdout);
                    assert!(text.contains("sample.rs"));
                    if mode == "bundle" {
                        assert!(text.contains(content.trim_end()));
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn empty_ignored_unborn_and_smart_excluded_inputs_do_not_claim_a_budget_cause() -> Result<()> {
    for kind in ["empty", "ignored", "unborn", "smart", "empty_file"] {
        let dir = tempdir()?;
        if matches!(kind, "ignored" | "unborn") {
            let status = std::process::Command::new("git")
                .args(["init", "--quiet"])
                .arg(dir.path())
                .status()?;
            assert!(status.success());
        }
        match kind {
            "ignored" => {
                fs::write(dir.path().join(".gitignore"), "*.rs\n")?;
                fs::write(dir.path().join("sample.rs"), source(true))?;
            }
            "smart" => fs::write(dir.path().join("Cargo.lock"), "version = 4\n")?,
            "empty_file" => fs::write(dir.path().join("sample.rs"), "")?,
            _ => {}
        }
        for mode in ["bundle", "json"] {
            let output = context(dir.path(), mode, "1", "greedy", false)?;
            assert!(
                !String::from_utf8_lossy(&output.stderr).contains("--budget"),
                "{kind}: {output:?}"
            );
            if mode == "bundle" && kind != "empty_file" {
                assert!(output.stdout.is_empty());
            } else if mode == "json" {
                let receipt: serde_json::Value = serde_json::from_slice(&output.stdout)?;
                assert_eq!(
                    receipt["file_count"],
                    if kind == "empty_file" { 1 } else { 0 },
                    "{kind}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn explicit_hard_cap_is_not_mislabeled_as_a_small_budget() -> Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("sample.rs"), source(true))?;
    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(15))
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args([
            "context",
            "--mode",
            "json",
            "--budget",
            "1000",
            "--max-file-tokens",
            "1",
        ])
        .output()?;
    assert!(output.status.success());
    assert!(!String::from_utf8_lossy(&output.stderr).contains("--budget"));
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(receipt["file_count"], 0);
    assert_eq!(receipt["excluded_by_policy"][0]["original_tokens"], 110);
    Ok(())
}

#[test]
fn budget_guidance_keeps_machine_progress_json_and_stdout_contracts() -> Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("sample.rs"), source(true))?;
    let output = context(dir.path(), "json", "1", "greedy", true)?;
    let receipt: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(receipt["file_count"], 0);
    let stderr = String::from_utf8(output.stderr)?;
    let events: Vec<serde_json::Value> = stderr
        .lines()
        .map(serde_json::from_str)
        .collect::<serde_json::Result<_>>()?;
    assert_eq!(events.len(), 5);
    for event in &events {
        assert_eq!(event["event"], "tokmd.progress");
        assert_eq!(event["schema_version"], 1);
    }
    assert_eq!(events[4]["kind"], "finish");
    assert_eq!(events[4]["message"], "done");
    Ok(())
}

#[test]
fn budget_guidance_does_not_count_as_saved_bundle_or_log_bytes() -> Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("sample.rs"), source(true))?;
    let output_path = dir.path().join("bundle.txt");
    let log_path = dir.path().join("context.jsonl");
    for budget in ["1", "1000"] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(dir.path())
            .timeout(Duration::from_secs(15))
            .env_remove("TOKMD_PROGRESS_EVENTS")
            .args([
                "context", "--mode", "bundle", "--budget", budget, "--force", "--output",
            ])
            .arg("bundle.txt")
            .arg("--log")
            .arg("context.jsonl")
            .output()?;
        assert!(output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr)?;
        assert_eq!(stderr.matches(WARNING).count(), usize::from(budget == "1"));
        assert!(!stderr.contains("ignore"));
        let bytes = fs::read(&output_path)?;
        let log = fs::read_to_string(&log_path)?;
        let record: serde_json::Value = serde_json::from_str(
            log.lines()
                .last()
                .ok_or_else(|| anyhow::anyhow!("missing log record"))?,
        )?;
        assert_eq!(record["total_bytes"], bytes.len());
        assert_eq!(record["file_count"], usize::from(budget == "1000"));
        if budget == "1" {
            assert!(bytes.is_empty());
        } else {
            assert!(String::from_utf8(bytes)?.contains(source(true).trim_end()));
        }
    }
    Ok(())
}

// The broken implementation streams bundle.txt into itself. Keep even a
// regression tightly bounded, including the first run with an empty budget.
#[cfg(target_os = "linux")]
fn bounded_bundle(root: &Path) -> Command {
    let mut cmd = Command::new("bash");
    cmd.current_dir(root)
        .timeout(Duration::from_secs(5))
        .env("RAYON_NUM_THREADS", "2")
        .env_remove("POSIXLY_CORRECT")
        // LLVM writes a profile larger than 32 KiB at process exit. Keep the
        // file limit on every bundle probe. Only these children discard their
        // counters. The JSON controls below exercise the same checks under
        // normal profiling without streaming a potentially self-reading file.
        .env("LLVM_PROFILE_FILE", "/dev/null")
        .args([
            "-c",
            r#"ulimit -t 2 && ulimit -v 1048576 && ulimit -f 32 && exec "$@""#,
            "bounded-context",
        ])
        .arg(env!("CARGO_BIN_EXE_tokmd"))
        .args(["context", "--mode", "bundle", "--force"]);
    cmd
}

#[cfg(unix)]
#[test]
fn json_destinations_preserve_linked_inputs() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let original = source(false);
    let input = root.join("sample.rs");
    fs::write(&input, &original)?;
    fs::hard_link(&input, root.join("linked.json"))?;
    std::os::unix::fs::symlink(&input, root.join("alias.json"))?;
    for (flag, name, reason) in [
        ("--output", "linked.json", "multiple hard links"),
        ("--log", "alias.json", "symbolic link"),
    ] {
        Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .timeout(Duration::from_secs(5))
            .args(["context", "--mode", "json", "--force", flag, name])
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains(reason));
        assert_eq!(fs::read_to_string(&input)?, original);
    }
    Ok(())
}

#[cfg(any(unix, windows))]
#[test]
fn hard_linked_destinations_preserve_inputs_even_outside_the_budget() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let original = source(true);
    let input = root.join("sample.rs");
    fs::write(&input, &original)?;
    fs::create_dir(root.join("packet"))?;
    let alias = root.join("packet/manifest.json");
    fs::hard_link(&input, &alias)?;
    let run = |scan: &str, budget: &str, flag: &str, path: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        command
            .current_dir(root)
            .timeout(Duration::from_secs(5))
            .args(["context", scan, "--mode", "json", "--force"])
            .args(["--budget", budget, flag, path]);
        command
    };
    // The directory scan leaves sample.rs outside the budget. Checking
    // only the selected rows and explicit input paths would miss this link.
    for (scan, budget) in [(".", "1"), ("sample.rs", "1000")] {
        for (flag, path) in [
            ("--output", "packet/manifest.json"),
            ("--log", "packet/manifest.json"),
            ("--output-dir", "packet"),
        ] {
            run(scan, budget, flag, path)
                .assert()
                .code(1)
                .stdout("")
                .stderr(predicate::str::contains("multiple hard links"));
            assert_eq!(fs::read_to_string(&input)?, original);
            assert!(!root.join("packet/bundle.txt").exists());
            assert!(!root.join("packet/receipt.json").exists());
        }
    }
    fs::remove_file(&alias)?;
    fs::write(&alias, "previous receipt")?;
    run("sample.rs", "1000", "--output", "packet/manifest.json")
        .assert()
        .success();
    assert!(fs::read_to_string(&alias)?.contains("sample.rs"));
    assert_eq!(fs::read_to_string(&input)?, original);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn repeated_absolute_bundle_and_log_never_become_inputs() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let content = source(true);
    fs::write(root.join("sample.rs"), &content)?;
    let bundle = root.join("bundle.txt");
    let log = root.join("context.jsonl");
    let expected = format!("// === sample.rs ===\n{content}\n");
    assert_eq!(expected.len(), 465);
    for (i, budget) in ["1", "1000", "1000"].iter().enumerate() {
        bounded_bundle(root)
            .args(["--budget", budget, "--output"])
            .arg(&bundle)
            .arg("--log")
            .arg(&log)
            .assert()
            .success()
            .stdout("");
        let bytes = fs::read(&bundle)?;
        let wanted = if i == 0 { "" } else { &expected };
        assert_eq!(bytes, wanted.as_bytes());
        let records = fs::read_to_string(&log)?;
        assert_eq!(records.lines().count(), i + 1);
        let last = records
            .lines()
            .last()
            .ok_or_else(|| anyhow::anyhow!("missing log"))?;
        let record: serde_json::Value = serde_json::from_str(last)?;
        assert_eq!(record["total_bytes"], bytes.len());
        assert_eq!(record["file_count"], usize::from(i > 0));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn linked_output_does_not_truncate_the_selected_source() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let input = root.join("sample.rs");
    let content = source(true);
    fs::write(&input, &content)?;
    fs::hard_link(&input, root.join("timeout.txt"))?;
    std::os::unix::fs::symlink(&input, root.join("rate_limit.txt"))?;
    for budget in ["1", "1000"] {
        for (destination, cause) in [
            ("timeout.txt", "multiple hard links"),
            ("rate_limit.txt", "symbolic link"),
        ] {
            for flag in ["--output", "--log"] {
                bounded_bundle(root)
                    .args(["--budget", budget, flag, destination])
                    .assert()
                    .code(1)
                    .stdout("")
                    .stderr(predicate::str::contains(cause))
                    .stderr(predicate::str::contains("Hints:").not());
                assert_eq!(fs::read_to_string(&input)?, content);
            }
        }
    }
    Ok(())
}

#[test]
fn context_only_excludes_exact_destinations_across_root_spellings() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("repo");
    fs::create_dir_all(root.join("sub"))?;
    for file in [
        "[b]undle.rs",
        "bundle.rs",
        "sub/[b]undle.rs",
        "log.rs",
        "sub/log.rs",
    ] {
        fs::write(root.join(file), source(false))?;
    }
    for scan in [Path::new("repo"), root.as_path()] {
        for dest in [Path::new("repo"), root.as_path(), dir.path()] {
            let out = dest.join("[b]undle.rs");
            let log = dest.join("log.rs");
            let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
                .current_dir(dir.path())
                .arg("context")
                .arg(scan)
                .args(["--mode", "json", "--force", "--budget", "100k", "--output"])
                .arg(&out)
                .arg("--log")
                .arg(&log)
                .output()?;
            assert!(output.status.success(), "{output:?}");
            let receipt: tokmd_types::ContextReceipt =
                serde_json::from_slice(&fs::read(dir.path().join(out))?)?;
            let paths: Vec<_> = receipt.files.iter().map(|row| &row.path).collect();
            assert_eq!(
                paths.len(),
                if dest == dir.path() { 5 } else { 3 },
                "{paths:?}"
            );
            for name in ["repo/bundle.rs", "repo/sub/[b]undle.rs", "repo/sub/log.rs"] {
                assert!(paths.iter().any(|path| path.ends_with(name)), "{paths:?}");
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn reject_aliased_destinations_before_opening_any_output() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let content = source(true);
    let source_path = root.join("sample.rs");
    fs::write(&source_path, &content)?;
    fs::create_dir(root.join("packet"))?;
    std::os::unix::fs::symlink(&source_path, root.join("packet/bundle.txt"))?;
    fs::hard_link(&source_path, root.join("log.txt"))?;
    for args in [
        ["--output-dir", "packet"].as_slice(),
        &["--output", "out.txt", "--log", "log.txt"],
        &["--output", "out.txt", "--log", "./out.txt"],
        &["--output-dir", "new/../dest", "--log", "dest/bundle.txt"],
    ] {
        bounded_bundle(root).args(args).assert().code(1).stdout("");
        assert!(!root.join("out.txt").exists());
        assert!(!root.join("new").exists());
        assert!(!root.join("dest").exists());
        assert_eq!(fs::read_to_string(&source_path)?, content);
    }
    fs::create_dir(root.join("sub"))?;
    fs::write(root.join(r"sub\bundle.txt"), "literal backslash\n")?;
    bounded_bundle(root)
        .args(["--output", "sub/bundle.txt"])
        .assert()
        .code(1)
        .stdout("");
    assert!(!root.join("sub/bundle.txt").exists());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn bundle_parent_of_scan_root_preserves_inputs() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path().join("source");
    fs::create_dir(&root)?;
    fs::write(root.join("sample.rs"), source(true))?;
    for _ in 0..2 {
        bounded_bundle(&root)
            .arg("--output-dir")
            .arg(dir.path())
            .assert()
            .success();
        let text = fs::read_to_string(dir.path().join("bundle.txt"))?;
        assert_eq!(text, format!("// === sample.rs ===\n{}\n", source(true)));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn manifest_distinguishes_same_named_outputs_under_different_roots() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("repo"))?;
    fs::write(root.join("repo/sample.rs"), source(false))?;
    bounded_bundle(root)
        .args([
            "repo",
            ".",
            "--output-dir",
            "repo/packet",
            "--log",
            "packet",
        ])
        .assert()
        .success();
    let manifest: tokmd_types::ContextBundleManifest =
        serde_json::from_slice(&fs::read(root.join("repo/packet/manifest.json"))?)?;
    assert_eq!(manifest.excluded_patterns, ["packet", "../packet"]);
    let labels: Vec<_> = manifest
        .excluded_paths
        .iter()
        .map(|item| (item.path.as_str(), item.reason.as_str()))
        .collect();
    assert_eq!(
        labels,
        [("packet", "bundle_dir"), ("../packet", "log_file")]
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn manifest_tracks_the_physical_bundle_path_through_a_parent_alias() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("reports"))?;
    std::os::unix::fs::symlink("reports", root.join("shortcut"))?;
    fs::write(root.join("sample.rs"), source(false))?;
    // The nested output directory exists only on the second scan. Both
    // receipts must describe the same exclusion as the physical walker.
    for _ in 0..2 {
        bounded_bundle(root)
            .args(["--output-dir", "shortcut/new/packet", "--no-smart-exclude"])
            .assert()
            .success();
        let manifest: tokmd_types::ContextBundleManifest =
            serde_json::from_slice(&fs::read(root.join("reports/new/packet/manifest.json"))?)?;
        assert_eq!(manifest.excluded_patterns, ["reports/new/packet"]);
        assert_eq!(manifest.excluded_paths.len(), 1);
        assert_eq!(manifest.excluded_paths[0].path, "reports/new/packet");
        assert_eq!(manifest.included_files.len(), 1);
        assert_eq!(manifest.included_files[0].path, "sample.rs");
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn bundle_manifest_reports_the_exclusions_applied_to_overlapping_roots() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    for path in ["packet/src", "sibling/packet"] {
        fs::create_dir_all(root.join(path))?;
        fs::write(root.join(path).join("manifest.json"), "{}\n")?;
    }

    // First use a dedicated output directory, then explicitly scan inside it.
    // The second run must omit the previous artifacts but keep both input files.
    for (roots, expected_inputs, expected_exclusions) in [
        (
            ["."].as_slice(),
            ["sibling/packet/manifest.json"].as_slice(),
            ["packet"].as_slice(),
        ),
        (
            &[".", "packet/src"],
            &["packet/src/manifest.json", "sibling/packet/manifest.json"],
            &[
                "packet/bundle.txt",
                "packet/receipt.json",
                "packet/manifest.json",
            ],
        ),
    ] {
        bounded_bundle(root)
            .args(roots)
            .args(["--output-dir", "packet", "--no-smart-exclude"])
            .assert()
            .success();
        let manifest: tokmd_types::ContextBundleManifest =
            serde_json::from_slice(&fs::read(root.join("packet/manifest.json"))?)?;
        let mut included: Vec<_> = manifest
            .included_files
            .iter()
            .map(|f| f.path.as_str())
            .collect();
        included.sort_unstable();
        assert_eq!(included, expected_inputs);
        assert_eq!(manifest.excluded_patterns, expected_exclusions);
        let excluded: Vec<_> = manifest
            .excluded_paths
            .iter()
            .map(|p| p.path.as_str())
            .collect();
        assert_eq!(excluded, expected_exclusions);
        assert!(
            manifest
                .excluded_paths
                .iter()
                .all(|p| p.reason == "bundle_dir")
        );
    }
    Ok(())
}

fn bundle_with_log(root: &Path, flag: &str, output: &str, log: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .timeout(Duration::from_secs(5))
        .args(["context", "sample.rs", "--mode", "bundle"])
        .args([flag, output, "--log", log]);
    cmd
}

#[cfg(windows)]
#[test]
fn missing_case_aliases_are_rejected_before_creating_outputs() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("sample.rs"), source(false))?;
    for (flag, output, log, reason) in [
        ("--output", "Report", "REPORT", "same file"),
        ("--output", "Résumé", "RÉSUMÉ", "same file"),
        ("--output", "Report", "REPORT/log.jsonl", "parent directory"),
        ("--bundle-dir", "Packet", "packet/BUNDLE.TXT", "same file"),
        ("--bundle-dir", "Packet", "PACKET", "parent directory"),
    ] {
        bundle_with_log(root, flag, output, log)
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains(reason));
        assert_eq!(fs::read_dir(root)?.count(), 1);
    }
    Ok(())
}

#[test]
fn output_files_cannot_be_parent_directories_for_other_destinations() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("sample.rs"), source(false))?;
    fs::create_dir(root.join("existing"))?;
    for (flag, output, log) in [
        ("--output", "out", "out/log.jsonl"),
        ("--output", "out/report.txt", "out"),
        ("--bundle-dir", "out", "out"),
        ("--bundle-dir", "out", "existing/../out"),
        ("--bundle-dir", "out", "out/manifest.json/log.jsonl"),
    ] {
        let result = bundle_with_log(root, flag, output, log)
            .assert()
            .code(1)
            .stdout("");
        assert!(!root.join("out").exists(), "{output} with log {log}");
        result.stderr(predicate::str::contains("parent directory"));
    }
    Ok(())
}

#[test]
fn missing_log_parent_preserves_previous_output() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("sample.rs"), source(false))?;
    let saved = root.join("saved.txt");
    fs::write(&saved, "previous bundle\n")?;
    for log in ["timeout/run.jsonl", "timeout/", "timeout/."] {
        let result = bundle_with_log(root, "--output", "saved.txt", log)
            .arg("--force")
            .assert()
            .code(1)
            .stdout("");
        assert_eq!(fs::read_to_string(&saved)?, "previous bundle\n", "{log}");
        assert!(!root.join("timeout").exists());
        result
            .stderr(predicate::str::contains(log))
            .stderr(predicate::str::contains("Hints:").not());
    }
    Ok(())
}

#[test]
fn missing_log_parent_prevents_partial_bundle_publication() -> Result<()> {
    for log in [
        "new/packet/nested/run.jsonl",
        "new/packet-extra/run.jsonl",
        "NEW/run.jsonl",
    ] {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(root.join("sample.rs"), source(false))?;
        let result = bundle_with_log(root, "--bundle-dir", "new/packet", log)
            .assert()
            .code(1)
            .stdout("");
        assert!(!root.join("new").exists(), "{log}");
        result.stderr(predicate::str::contains(log));
    }
    Ok(())
}

#[test]
fn log_parent_can_be_created_by_the_bundle_writer() -> Result<()> {
    for log in ["new/packet/run.jsonl", "new/run.jsonl"] {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(root.join("sample.rs"), source(false))?;
        bundle_with_log(root, "--bundle-dir", "new/packet", log)
            .assert()
            .success()
            .stdout("");
        let record: serde_json::Value = serde_json::from_slice(&fs::read(root.join(log))?)?;
        assert_eq!(record["file_count"], 1);
        assert!(root.join("new/packet/manifest.json").is_file());
    }
    Ok(())
}

#[test]
fn output_files_can_share_directories_and_name_prefixes() -> Result<()> {
    for (flag, log, payload) in [
        ("--output", "out.jsonl", "out"),
        #[cfg(target_os = "linux")]
        ("--output", "OUT", "out"),
        ("--bundle-dir", "out/log.jsonl", "out/bundle.txt"),
    ] {
        let dir = tempdir()?;
        let root = dir.path();
        let content = source(false);
        fs::write(root.join("sample.rs"), &content)?;
        bundle_with_log(root, flag, "out", log)
            .assert()
            .success()
            .stdout("");
        let bundle = fs::read_to_string(root.join(payload))?;
        assert_eq!(bundle, format!("// === sample.rs ===\n{content}\n"));
        let record: serde_json::Value = serde_json::from_slice(&fs::read(root.join(log))?)?;
        assert_eq!(record["total_bytes"], bundle.len());
    }
    Ok(())
}

#[test]
fn explicit_inputs_are_protected_even_when_excluded_or_over_budget() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("packet"))?;
    let content = source(true);
    for (input, options) in [
        (
            "timeout.rs",
            ["--output", "./timeout.rs", "--force"].as_slice(),
        ),
        ("./timeout.rs", &["--log", "timeout.rs"]),
        ("packet/bundle.txt", &["--output-dir", "packet", "--force"]),
    ] {
        fs::write(root.join(input), &content)?;
        for budget in ["1", "1000"] {
            Command::new(env!("CARGO_BIN_EXE_tokmd"))
                .current_dir(root)
                .timeout(Duration::from_secs(5))
                .args(["context", input, "--mode", "json", "--budget", budget])
                .args(options)
                .assert()
                .code(1)
                .stdout("")
                .stderr(predicate::str::contains("aliases input"))
                .stderr(predicate::str::contains("Hints:").not());
            assert_eq!(fs::read_to_string(root.join(input))?, content);
            assert!(!root.join("packet/receipt.json").exists());
        }
    }
    Ok(())
}

#[test]
fn destination_recovery_uses_the_native_cause_instead_of_the_filename() {
    use std::io::ErrorKind;
    use tokmd_scan::exclude::DestinationError;

    for kind in [
        ErrorKind::TimedOut,
        ErrorKind::ConnectionReset,
        ErrorKind::PermissionDenied,
    ] {
        let error = anyhow::Error::new(std::io::Error::new(kind, "operation impossible")).context(
            DestinationError("Failed to resolve output path: rate_limit/timeout.json".into()),
        );
        let rendered = tokmd::format_error(&error);
        assert!(rendered.contains("operation impossible"));
        let hints: Vec<_> = rendered
            .lines()
            .filter(|line| line.starts_with("- "))
            .collect();
        if kind == ErrorKind::PermissionDenied {
            assert!(hints.is_empty(), "{rendered}");
        } else {
            assert_eq!(
                hints,
                [
                    "- This looks transient. Retry with backoff after network or service health recovers.",
                    "- Check network, VPN, or proxy settings if retries keep failing.",
                ],
                "{kind:?}"
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn destination_inspection_keeps_the_local_bundle_parent_error() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("sample.rs"), source(false))?;
    fs::write(root.join("timeout"), "keep")?;
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .timeout(Duration::from_secs(5))
        .args(["context", ".", "--output-dir", "timeout"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("timeout/bundle.txt"))
        .stderr(predicate::str::contains("os error"))
        .stderr(predicate::str::contains("Hints:").not());
    assert_eq!(fs::read_to_string(root.join("timeout"))?, "keep");
    Ok(())
}

#[cfg(unix)]
#[test]
fn destination_label_rejects_non_unicode_names_without_provider_advice() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;

    let dir = tempdir()?;
    let path = std::ffi::OsStr::from_bytes(b"rate_limit.\xff.json");
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(dir.path())
        .timeout(Duration::from_secs(5))
        .args(["context", ".", "--output"])
        .arg(path)
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("Output path is not valid UTF-8"))
        .stderr(predicate::str::contains("Hints:").not());
    assert!(!dir.path().join(path).exists());
    Ok(())
}

#[test]
fn destination_overwrite_refusal_keeps_local_advice() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("sample.rs"), source(false))?;
    fs::create_dir(root.join("rate_limit"))?;
    fs::write(root.join("rate_limit/timeout.txt"), "keep")?;
    for (mode, flag, path) in [
        ("bundle", "--output-dir", "rate_limit"),
        ("json", "--output", "rate_limit/timeout.txt"),
        ("bundle", "--output", "rate_limit/timeout.txt"),
    ] {
        Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .timeout(Duration::from_secs(5))
            .args(["context", "sample.rs", "--mode", mode, flag, path])
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains("Use --force to overwrite"))
            .stderr(predicate::str::contains("Hints:").not());
        assert_eq!(
            fs::read_to_string(root.join("rate_limit/timeout.txt"))?,
            "keep"
        );
    }
    Ok(())
}

#[test]
fn output_and_log_collision_does_not_suggest_retrying_a_network_request() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("sample.rs"), source(false))?;
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .timeout(Duration::from_secs(5))
        .args([
            "context",
            "--mode",
            "json",
            "--output",
            "rate_limit.json",
            "--log",
            "./rate_limit.json",
        ])
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("Choose distinct paths"))
        .stderr(predicate::str::contains("Hints:").not());
    assert!(!root.join("rate_limit.json").exists());
    Ok(())
}

#[test]
fn valid_destination_does_not_hide_a_missing_scan_root() -> Result<()> {
    let dir = tempdir()?;
    for path in ["missing", "missing/src"] {
        Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(dir.path())
            .timeout(Duration::from_secs(5))
            .args(["context", path, "--output", "valid.json"])
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains("Path not found:"))
            .stderr(predicate::str::contains("Verify the input path"))
            .stderr(predicate::str::contains("Invalid output path").not())
            .stderr(predicate::str::contains("Unrecognized subcommand").not());
        assert!(!dir.path().join("valid.json").exists());
    }
    Ok(())
}

#[test]
#[cfg(unix)]
fn unresolved_output_parent_keeps_the_local_repair() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("sample.rs"), source(false))?;
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .timeout(Duration::from_secs(5))
        .args(["context", "--mode", "json", "--output", "timeout/../dest"])
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicate::str::contains("Use a direct output path"))
        .stderr(predicate::str::contains("Hints:").not());
    assert!(!root.join("dest").exists());
    assert!(!root.join("timeout").exists());

    fs::write(root.join("timeout"), "keep")?;
    std::os::unix::fs::symlink("missing", root.join("broken"))?;
    for (path, cause) in [
        ("timeout/out.json", "os error"),
        ("broken/out.json", "symbolic link with a missing target"),
    ] {
        Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .timeout(Duration::from_secs(5))
            .args(["context", ".", "--output", path])
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains(path))
            .stderr(predicate::str::contains(cause))
            .stderr(predicate::str::contains("Hints:").not());
    }
    assert_eq!(fs::read_to_string(root.join("timeout"))?, "keep");
    Ok(())
}

#[test]
fn explicit_source_cannot_also_be_a_destination() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let input = root.join("timeout.rs");
    let original = source(false);
    fs::write(&input, &original)?;
    fs::write(root.join("other.rs"), "fn other() {}\n")?;
    for option in ["--output", "--log"] {
        Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args([
                "context",
                "./timeout.rs",
                "other.rs",
                "--mode",
                "json",
                "--force",
                option,
            ])
            .arg(&input)
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains("aliases input"))
            .stderr(predicate::str::contains("Retry with backoff").not())
            .stderr(predicate::str::contains("VPN").not());
        assert_eq!(fs::read_to_string(&input)?, original);
    }
    // An explicit source is still legitimate when the output is distinct.
    let output = root.join("selected.json");
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args([
            "context",
            "./timeout.rs",
            "--mode",
            "json",
            "--force",
            "--output",
        ])
        .arg(&output)
        .assert()
        .success()
        .stdout("");
    assert!(fs::read_to_string(output)?.contains("timeout.rs"));
    assert_eq!(fs::read_to_string(&input)?, original);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn explicit_bundle_artifact_survives_a_forced_write() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    for artifact in ["bundle.txt", "manifest.json", "receipt.json"] {
        let input = root.join(artifact);
        fs::write(&input, "keep this source\n")?;
        bounded_bundle(root)
            .args([artifact, "--output-dir", "."])
            .assert()
            .code(1)
            .stdout("")
            .stderr(predicate::str::contains("aliases input"));
        assert_eq!(fs::read_to_string(&input)?, "keep this source\n");
        assert_eq!(fs::read_dir(root)?.count(), 1);
        fs::remove_file(input)?;
    }
    Ok(())
}

#[test]
fn directory_in_place_of_output_or_log_preserves_previous_output() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/sample.rs"), source(false))?;
    fs::create_dir(root.join("timeout"))?;
    let saved = root.join("saved.txt");
    fs::write(&saved, "previous bundle\n")?;

    // An invalid log may be an ancestor of the scan root. Its exclusion
    // must not lead to replacing saved.txt before the append fails.
    for (out, log) in [
        ("saved.txt", "."),
        (".", "saved.txt"),
        ("saved.txt", "timeout"),
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .timeout(Duration::from_secs(5))
            .args([
                "context", "src", "--mode", "bundle", "--force", "--output", out, "--log", log,
            ])
            .assert()
            .code(1)
            .stdout("");
        assert_eq!(fs::read_to_string(&saved)?, "previous bundle\n");
        result
            .stderr(predicate::str::contains("is a directory"))
            .stderr(predicate::str::contains("Hints:").not());
    }
    Ok(())
}

#[test]
fn directory_in_place_of_bundle_artifact_preserves_its_siblings() -> Result<()> {
    for blocked in ["bundle.txt", "receipt.json", "manifest.json"] {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(root.join("sample.rs"), source(false))?;
        let packet = root.join("packet");
        fs::create_dir(&packet)?;
        fs::create_dir(packet.join(blocked))?;
        let siblings = ["bundle.txt", "receipt.json", "manifest.json"]
            .into_iter()
            .filter(|&name| name != blocked);
        for name in siblings.clone() {
            fs::write(packet.join(name), name)?;
        }

        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .timeout(Duration::from_secs(5))
            .args(["context", "--force", "--output-dir", "packet"])
            .assert()
            .code(1)
            .stdout("");
        for name in siblings {
            assert_eq!(fs::read_to_string(packet.join(name))?, name);
        }
        result
            .stderr(predicate::str::contains(blocked))
            .stderr(predicate::str::contains("is a directory"));
    }
    Ok(())
}
