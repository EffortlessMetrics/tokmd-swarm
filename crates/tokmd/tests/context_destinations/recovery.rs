use super::*;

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
