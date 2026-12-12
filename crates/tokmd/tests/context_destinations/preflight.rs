use super::*;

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
