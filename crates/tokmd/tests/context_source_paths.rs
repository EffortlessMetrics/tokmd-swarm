//! A receipt path is a display label, not necessarily the path to open.

use std::fs;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use assert_cmd::Command;

fn command(root: &Path, kind: &str) -> Result<Command> {
    let config = root.join("empty.toml");
    fs::write(&config, "")?;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(root)
        .timeout(Duration::from_secs(15))
        .env("TOKMD_CONFIG", config)
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args(["--no-progress", "--config", "none", kind, "--no-git"]);
    Ok(cmd)
}

fn directory(root: &Path, kind: &str, output: &Path) -> Result<Command> {
    let mut cmd = command(root, kind)?;
    if kind == "context" {
        cmd.args(["--mode", "bundle", "--output-dir"]);
    } else {
        cmd.args(["--preset", "standard", "--out-dir"]);
    }
    cmd.arg(output);
    Ok(cmd)
}

fn functions(output: &Path) -> Result<usize> {
    let intelligence: tokmd_types::HandoffIntelligence =
        serde_json::from_slice(&fs::read(output.join("intelligence.json"))?)?;
    Ok(intelligence
        .complexity
        .ok_or_else(|| anyhow::anyhow!("missing complexity estimate"))?
        .total_functions)
}

#[test]
fn handoff_reads_absolute_sources_for_complexity() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let input = root.join("input");
    fs::create_dir(&input)?;
    fs::write(input.join("a.rs"), "fn absolute() {}\n")?;
    let output = root.join("out");
    directory(root, "handoff", &output)?
        .arg(input)
        .assert()
        .success();
    assert_eq!(functions(&output)?, 1);
    Ok(())
}

#[cfg(unix)]
mod mixed {
    use super::*;

    enum Namesake {
        Absent,
        Ignored,
        Selected,
    }

    fn exercise(lookalike: Namesake) -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let cwd = root.join("cwd");
        let absolute = root.join("src");
        let relative = absolute.strip_prefix("/")?;
        // These two different directories have the same normalized prefix.
        fs::create_dir(&absolute)?;
        fs::create_dir_all(cwd.join(relative))?;
        fs::write(absolute.join("a.rs"), "fn absolute() {}\n")?;
        let selected = format!("fn relative() {{ /* {} */ }}\n", "x".repeat(100));
        fs::write(cwd.join(relative).join("b.rs"), &selected)?;
        if !matches!(lookalike, Namesake::Absent) {
            // Distinct counts catch an intelligence-only wrong read too.
            fs::write(absolute.join("b.rs"), "fn lookalike() {}\nfn extra() {}\n")?;
            if matches!(lookalike, Namesake::Ignored) {
                fs::write(absolute.join(".tokeignore"), "b.rs\n")?;
            }
        }
        for (i, inputs) in [
            [absolute.as_path(), relative],
            [relative, absolute.as_path()],
        ]
        .into_iter()
        .enumerate()
        {
            for (kind, artifact) in [("context", "bundle.txt"), ("handoff", "code.txt")] {
                let output = cwd.join(format!("{kind}-{i}"));
                let mut cmd = directory(&cwd, kind, &output)?;
                cmd.args(inputs);
                if i == 1 {
                    cmd.arg("--compress");
                }
                if matches!(lookalike, Namesake::Selected) {
                    cmd.assert()
                        .failure()
                        .stderr(predicates::str::contains("ambiguous source path"));
                    assert!(!output.exists(), "refuse before creating a bundle");
                    continue;
                }
                cmd.assert().success();
                let code = fs::read_to_string(output.join(artifact))?;
                assert!(code.contains("fn absolute()"));
                assert!(code.contains(&selected));
                assert!(!code.contains("fn lookalike()"));
                if kind == "context" {
                    let receipt: tokmd_types::ContextReceipt =
                        serde_json::from_slice(&fs::read(output.join("receipt.json"))?)?;
                    assert_eq!(receipt.file_count, 2);
                    let b = receipt
                        .files
                        .iter()
                        .find(|row| row.path.ends_with("/b.rs"))
                        .ok_or_else(|| anyhow::anyhow!("missing relative row"))?;
                    assert_eq!(b.bytes, selected.len());
                    assert_eq!(b.tokens, selected.len() / 4);
                } else {
                    assert_eq!(functions(&output)?, 2);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn stdout_and_single_output_do_not_reinterpret_a_native_filename() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir_all(root.join("src/sub"))?;
        fs::write(root.join(r"src/sub\file.rs"), "fn scanned() {}\n")?;
        fs::write(root.join("src/sub/file.rs"), "fn ignored() {}\n")?;
        fs::write(root.join("src/.tokeignore"), "sub/\n")?;
        let streaming = command(root, "context")?
            .args(["--mode", "bundle", "src"])
            .assert()
            .success();
        let bytes = &streaming.get_output().stdout;
        let text = std::str::from_utf8(bytes)?;
        assert!(text.contains("fn scanned()"));
        assert!(!text.contains("fn ignored()"));
        command(root, "context")?
            .args(["--mode", "bundle", "src", "--output", "out.txt"])
            .assert()
            .success();
        assert_eq!(fs::read(root.join("out.txt"))?, *bytes);
        Ok(())
    }

    #[test]
    fn disjoint_sources_keep_their_original_paths() -> Result<()> {
        exercise(Namesake::Absent)
    }

    #[test]
    fn ignored_namesake_never_supplies_contents_or_estimates() -> Result<()> {
        exercise(Namesake::Ignored)
    }

    #[test]
    fn conflicting_source_labels_fail_before_output() -> Result<()> {
        exercise(Namesake::Selected)
    }

    #[test]
    fn native_backslash_names_have_separate_bundle_entries() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let source = root.join("input");
        fs::create_dir_all(source.join("src"))?;
        fs::write(source.join(r"src\timeout.rs"), "fn literal() {}\n")?;
        fs::write(source.join("src/timeout.rs"), "fn nested() {}\n")?;
        for (kind, artifact) in [("context", "bundle.txt"), ("handoff", "code.txt")] {
            let output = root.join(kind);
            directory(root, kind, &output)?
                .arg("input")
                .assert()
                .success();
            let text = fs::read_to_string(output.join(artifact))?;
            for body in ["fn literal()", "fn nested()"] {
                assert_eq!(text.matches(body).count(), 1, "{kind} {body}");
            }
        }
        Ok(())
    }

    #[test]
    fn ambiguous_source_names_get_local_recovery_before_output() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let cwd = root.join("cwd");
        let absolute = root.join("src");
        let relative = absolute.strip_prefix("/")?;
        fs::create_dir(&absolute)?;
        fs::create_dir_all(cwd.join(relative))?;
        fs::write(absolute.join("timeout.rs"), "fn absolute() {}\n")?;
        fs::write(cwd.join(relative).join("timeout.rs"), "fn relative() {}\n")?;
        for kind in ["context", "handoff"] {
            let output = root.join(kind);
            let result = directory(&cwd, kind, &output)?
                .args([absolute.as_path(), relative])
                .output()?;
            let stderr = String::from_utf8(result.stderr)?;
            assert_eq!(result.status.code(), Some(1), "{stderr}");
            assert!(result.stdout.is_empty());
            assert!(!output.exists());
            assert!(stderr.contains("ambiguous source path"), "{stderr}");
            assert!(stderr.contains("src/timeout.rs"), "{stderr}");
            assert!(stderr.contains("Rename one of the files"), "{stderr}");
            for hint in ["transient", "backoff", "network", "VPN"] {
                assert!(!stderr.contains(hint), "{stderr}");
            }
        }
        Ok(())
    }
}
