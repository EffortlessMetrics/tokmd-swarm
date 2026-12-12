use super::*;

// The broken implementation streams bundle.txt into itself. Keep even a
// regression tightly bounded, including the first run with an empty budget.
#[cfg(target_os = "linux")]
fn bounded_bundle(root: &Path) -> Command {
    let mut cmd = Command::new("bash");
    cmd.current_dir(root)
        .timeout(Duration::from_secs(5))
        .env("RAYON_NUM_THREADS", "2")
        .env_remove("POSIXLY_CORRECT")
        .env("TOKMD_CONFIG", "/dev/null")
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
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
        .args(["--config", "none", "context", "--mode", "bundle", "--force"]);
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
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn unix_literal_backslash_is_not_a_directory_separator() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("sub"))?;
    let input = root.join(r"sub\bundle.txt");
    let original = "literal backslash\n";
    fs::write(&input, original)?;
    let inventory = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .env("TOKMD_CONFIG", "/dev/null")
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args(["--config", "none", "context", "--mode", "json"])
        .assert()
        .success();
    let receipt: tokmd_types::ContextReceipt =
        serde_json::from_slice(&inventory.get_output().stdout)?;
    let [only] = receipt.files.as_slice() else {
        anyhow::bail!("expected exactly one source before writing the output");
    };
    // Check the advertised label and the real bytes independently.
    let mut previous = None;
    for _ in 0..2 {
        bounded_bundle(root)
            .args(["--output", "sub/bundle.txt"])
            .assert()
            .success()
            .stdout("");
        assert_eq!(fs::read_to_string(&input)?, original);
        let content = fs::read_to_string(root.join("sub/bundle.txt"))?;
        let (header, payload) = content
            .split_once('\n')
            .ok_or_else(|| anyhow::anyhow!("missing bundle header"))?;
        assert_eq!(header, format!("// === {} ===", only.path));
        assert_eq!(payload, format!("{original}\n"));
        if let Some(first) = &previous {
            assert_eq!(&content, first, "the second write included its own output");
        }
        previous = Some(content);
    }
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
