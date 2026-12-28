//! Actual CLI exit/completion and stable path controls for required bundle reads.

use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, ensure};
use assert_cmd::Command;
use serde_json::Value;

fn run(
    root: &Path,
    command: &str,
    nested: bool,
    input_override: Option<&Path>,
    cap: &str,
    compress: bool,
) -> Result<std::process::Output> {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(if nested {
        root.join("src")
    } else {
        root.to_path_buf()
    })
    .timeout(Duration::from_secs(30))
    .args([
        "--no-progress",
        command,
        if let Some(input) = input_override {
            input
                .to_str()
                .ok_or_else(|| anyhow::anyhow!("fixture path is not UTF-8"))?
        } else if nested {
            ".."
        } else {
            "."
        },
        "--budget",
        "1000",
        "--max-file-pct",
        "1.0",
        "--max-file-tokens",
        cap,
        "--no-git",
        "--force",
        "--output-dir",
    ])
    .arg(
        root.parent()
            .ok_or_else(|| anyhow::anyhow!("missing fixture parent"))?
            .join("out"),
    );
    if compress {
        cmd.arg("--compress");
    }
    Ok(cmd.output()?)
}

#[test]
fn context_pack_cli_required_reads_preserve_failure_exit_and_completion() -> Result<()> {
    for command in ["context", "handoff"] {
        for nested in [false, true] {
            for absolute in [false, true] {
                for cap in ["1000", "4"] {
                    for compress in [false, true] {
                        let temp = tempfile::tempdir()?;
                        let root_buf = temp.path().join("repo");
                        let root = root_buf.as_path();
                        let out = temp.path().join("out");
                        fs::create_dir_all(root.join("src"))?;
                        let input = root.join("src/input.rs");
                        let valid = "fn f() {}\n\n".repeat(20);
                        fs::write(&input, &valid)?;
                        let stable = run(
                            root,
                            command,
                            nested,
                            absolute.then_some(root),
                            cap,
                            compress,
                        )?;
                        ensure!(
                            stable.status.success(),
                            "stable {command} failed: {}",
                            String::from_utf8_lossy(&stable.stderr)
                        );
                        let payload_path = out.clone().join(if command == "context" {
                            "bundle.txt"
                        } else {
                            "code.txt"
                        });
                        let stable_bytes = fs::read(&payload_path)?;
                        let manifest: Value =
                            serde_json::from_slice(&fs::read(out.join("manifest.json"))?)?;
                        let included = manifest
                            .get("included_files")
                            .and_then(Value::as_array)
                            .ok_or_else(|| anyhow::anyhow!("missing inventory"))?;
                        ensure!(included.len() == 1, "unexpected inventory count");
                        let path = included
                            .first()
                            .and_then(|row| row.get("path"))
                            .and_then(Value::as_str)
                            .ok_or_else(|| anyhow::anyhow!("missing selected path"))?;
                        ensure!(
                            !path.contains('\\') && !path.starts_with('/'),
                            "path normalization changed: {path}"
                        );
                        ensure!(
                            String::from_utf8_lossy(&stable_bytes)
                                .contains(&format!("// === {path} ===\n")),
                            "inventory/header mismatch"
                        );
                        // Invalid UTF-8 is a deterministic read fault in text policies;
                        // tokei still selects the source. No permissions or race timing.
                        let mut invalid = valid.as_bytes().to_vec();
                        invalid.push(0xff);
                        fs::write(&input, &invalid)?;
                        let failed = run(
                            root,
                            command,
                            nested,
                            absolute.then_some(root),
                            cap,
                            compress,
                        )?;
                        if command == "context" && cap == "1000" && !compress {
                            ensure!(
                                failed.status.success(),
                                "raw Full context lost its byte-stream contract: {}",
                                String::from_utf8_lossy(&failed.stderr)
                            );
                            ensure!(
                                fs::read(&payload_path)?.contains(&0xff),
                                "raw Full context dropped source byte"
                            );
                        } else {
                            ensure!(
                                failed.status.code() == Some(1),
                                "required read returned wrong exit: {:?}; {}",
                                failed.status.code(),
                                String::from_utf8_lossy(&failed.stderr)
                            );
                            let diagnostic = String::from_utf8(failed.stderr)?;
                            ensure!(
                                diagnostic.contains("input.rs")
                                    && diagnostic.contains("Failed to read"),
                                "missing selected path/read diagnostic: {diagnostic}"
                            );
                            ensure!(fs::read(&payload_path)? == stable_bytes);
                            let retained: Value =
                                serde_json::from_slice(&fs::read(out.join("manifest.json"))?)?;
                            ensure!(retained == manifest, "failure changed prior manifest");
                        }
                        fs::write(&input, &valid)?;
                        let retry = run(
                            root,
                            command,
                            nested,
                            absolute.then_some(root),
                            cap,
                            compress,
                        )?;
                        ensure!(
                            retry.status.success(),
                            "repair failed: {}",
                            String::from_utf8_lossy(&retry.stderr)
                        );
                        ensure!(
                            fs::read(&payload_path)? == stable_bytes,
                            "retry changed successful bytes"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn context_pack_cli_absolute_file_root_reads_selected_input() -> Result<()> {
    for command in ["context", "handoff"] {
        for cap in ["1000", "4"] {
            for compress in [false, true] {
                let temp = tempfile::tempdir()?;
                let root = temp.path().join("repo");
                fs::create_dir_all(root.join("src"))?;
                let input = root.join("src/input.rs");
                fs::write(&input, "fn selected_file() {}\n\n".repeat(20))?;
                let output = run(&root, command, true, Some(&input), cap, compress)?;
                ensure!(
                    output.status.success(),
                    "absolute file root failed: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                let payload = fs::read(temp.path().join("out").join(if command == "context" {
                    "bundle.txt"
                } else {
                    "code.txt"
                }))?;
                // A four-token HeadTail allowance splits 16 source bytes
                // across visible ends. Distinctive content rejects omission.
                let payload = String::from_utf8(payload)?;
                let expected = if cap == "4" {
                    concat!("fn select", "e")
                } else {
                    "fn selected_file() {}"
                };
                ensure!(
                    payload.contains(expected),
                    "absolute file root did not render selected source: {payload:?}"
                );
                if cap == "4" {
                    ensure!(
                        payload.contains(") {}"),
                        "missing visible source tail: {payload:?}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn context_pack_bundle_log_cannot_claim_generation_paths() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let out = dir.join("out");
    let input = dir.join("src");
    fs::create_dir(&input)?;
    fs::write(input.join("main.rs"), "fn original() {}\n")?;
    let write = |log: &str| -> Result<_> {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        cmd.current_dir(dir).timeout(Duration::from_secs(15)).args([
            "--config",
            "none",
            "--no-progress",
            "context",
            "src",
            "--no-git",
            "--force",
            "--budget",
            "1000",
            "--max-file-pct",
            "1.0",
            "--output-dir",
            "out",
            "--log",
            log,
        ]);
        Ok(cmd.output()?)
    };
    let mut conflicts = vec![
        "out",
        "out/.tokmd-bundle-stage",
        "out/.tokmd-bundle-stage/log",
        "out/receipt.json",
        "./out/bundle.txt",
        "out/manifest.json",
    ];
    if cfg!(any(windows, target_os = "macos")) {
        conflicts.extend(["OUT/MANIFEST.JSON", "out/.TOKMD-BUNDLE-STAGE"]);
    }
    for &name in &conflicts {
        let result = write(name)?;
        ensure!(
            result.status.code() == Some(1) && result.stdout.is_empty(),
            "unexpected status or output for {name}: {result:?}"
        );
        if name.to_ascii_lowercase().contains(".tokmd-bundle-stage") {
            assert_local_failure(result, "conflicts with the bundle staging directory")?;
        }
        ensure!(!out.exists(), "created output directory with log {name}");
    }

    let mut nested = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    let result = nested
        .current_dir(dir)
        .timeout(Duration::from_secs(15))
        .args([
            "--config",
            "none",
            "--no-progress",
            "context",
            "src",
            "--no-git",
            "--force",
            "--output-dir",
            "fresh/out",
            "--log",
            "fresh",
        ])
        .output()?;
    ensure!(!dir.join("fresh").exists());
    assert_local_failure(result, "A file cannot also be a parent directory")?;

    let log = "out/usage.jsonl";
    let result = write(log)?;
    ensure!(result.status.success(), "{result:?}");
    let snapshot = || -> Result<_> {
        ["receipt.json", "bundle.txt", "manifest.json", "usage.jsonl"]
            .map(|name| fs::read(out.join(name)))
            .into_iter()
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(Into::into)
    };
    let original = snapshot()?;
    fs::write(input.join("main.rs"), "fn changed() {}\n")?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("out", dir.join("alias"))?;
        conflicts.extend(["alias/.tokmd-bundle-stage", "alias/manifest.json"]);
    }
    for name in conflicts {
        let result = write(name)?;
        ensure!(
            result.status.code() == Some(1) && result.stdout.is_empty(),
            "unexpected status or output for {name}: {result:?}"
        );
        if name.to_ascii_lowercase().contains(".tokmd-bundle-stage") {
            assert_local_failure(result, "conflicts with the bundle staging directory")?;
        }
        ensure!(
            snapshot()? == original,
            "changed generation with log {name}"
        );
        ensure!(!out.join(".tokmd-bundle-stage").exists());
    }
    let result = write(log)?;
    ensure!(result.status.success(), "{result:?}");
    ensure!(fs::read_to_string(out.join("bundle.txt"))?.contains("changed"));
    ensure!(fs::read_to_string(dir.join(log))?.lines().count() == 2);
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
fn assert_log_alias_rejected(file: &str, log: &str, reason: &str) -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("main.rs"), "fn main() {}")?;
    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root.path())
        .timeout(Duration::from_secs(15))
        .args([
            "--config",
            "none",
            "--no-progress",
            "context",
            "main.rs",
            "--no-git",
            "--output",
            file,
            "--log",
            log,
        ])
        .output()?;
    assert_local_failure(output, reason)?;
    ensure!(fs::read_dir(root.path())?.count() == 1);
    ensure!(fs::read_to_string(root.path().join("main.rs"))? == "fn main() {}");
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn context_pack_new_file_and_log_need_distinct_names() -> Result<()> {
    assert_log_alias_rejected("result.json", "RESULT.JSON", "refer to the same file")
}

#[cfg(target_os = "macos")]
#[test]
fn context_pack_new_names_require_distinct_unicode_spellings() -> Result<()> {
    assert_log_alias_rejected(
        "résumé.json",
        "RE\u{301}SUME\u{301}.json",
        "refer to the same file",
    )?;
    assert_log_alias_rejected("ǰ.json", "j\u{30c}.json", "refer to the same file")
}

#[cfg(windows)]
#[test]
fn context_pack_rejects_ambiguous_windows_destinations_before_writing() -> Result<()> {
    for log in ["result.json.", "result.json ", "result.json:log"] {
        assert_log_alias_rejected("result.json", log, "Choose a regular Windows file name")?;
    }
    Ok(())
}

fn attempt_bundle_replacement(root: &Path, dir: &str) -> Result<std::process::Output> {
    fs::write(root.join("sample.rs"), "fn run() {}\n")?;
    Ok(Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .timeout(Duration::from_secs(15))
        .args([
            "--config",
            "none",
            "--no-progress",
            "context",
            "sample.rs",
            "--no-git",
            "--force",
            "--output-dir",
            dir,
        ])
        .output()?)
}

fn assert_local_failure(output: std::process::Output, reason: &str) -> Result<()> {
    let error = String::from_utf8(output.stderr)?;
    ensure!(
        output.status.code() == Some(1) && output.stdout.is_empty(),
        "{error}"
    );
    ensure!(error.contains(reason), "{error}");
    for unrelated in ["upstream", "backoff", "network", "VPN", "provider"] {
        ensure!(!error.contains(unrelated), "{error}");
    }
    Ok(())
}

#[test]
fn context_pack_reserved_generation_reports_a_local_conflict() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let out = tmp.path().join("rate_limit");
    let stage = out.join(".tokmd-bundle-stage");
    fs::create_dir_all(&stage)?;
    fs::write(stage.join("previous-manifest.json"), "preserve")?;
    let result = attempt_bundle_replacement(tmp.path(), "rate_limit")?;
    ensure!(fs::read_to_string(stage.join("previous-manifest.json"))? == "preserve");
    ensure!(!out.join("manifest.json").exists());
    assert_local_failure(result, "Cannot reserve bundle staging directory")
}

#[test]
fn context_pack_readonly_member_reports_a_local_conflict() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let out = tmp.path().join("timeout");
    fs::create_dir(&out)?;
    let receipt = out.join("receipt.json");
    fs::write(&receipt, "previous")?;
    fs::write(out.join("manifest.json"), "marker")?;
    let original = receipt.metadata()?.permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&receipt, permissions)?;
    let result = attempt_bundle_replacement(tmp.path(), "timeout");
    fs::set_permissions(&receipt, original)?;
    ensure!(fs::read_to_string(&receipt)? == "previous");
    ensure!(fs::read_to_string(out.join("manifest.json"))? == "marker");
    ensure!(!out.join(".tokmd-bundle-stage").exists());
    assert_local_failure(result?, "Read-only bundle artifact")
}
