//! Output files must not become source inputs on later invocations.
use super::{AnalysisReceipt, Command, Context, FIRST, LAST, Path, Result, counts, ensure, fs};

fn report_after_write(root: &Path, args: &[&str], output: &Path) -> Result<AnalysisReceipt> {
    let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args(["--no-progress", "--config", "none"])
        .args(args)
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(serde_json::from_slice(&fs::read(
        root.join(output).join("analysis.json"),
    )?)?)
}

#[test]
fn named_hidden_runs_never_ingest_their_prior_generation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("x.rs"), LAST)?;
    let dest = Path::new(".runs/tokmd/[demo]");
    let sibling = dir.path().join(".runs/tokmd/d");
    fs::create_dir_all(&sibling)?;
    fs::write(sibling.join("keep.rs"), FIRST)?;
    let args = [
        "run",
        ".",
        "--name",
        "[demo]",
        "--analysis",
        "health",
        "--hidden",
    ];
    for _ in 0..3 {
        assert_eq!(
            counts(report_after_write(dir.path(), &args, dest)?)?,
            (2, 3, 2)
        );
    }
    Ok(())
}

#[test]
fn repeated_analysis_omits_only_the_literal_output_file() -> Result<()> {
    for output in [".", "results [v1]"] {
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join(output))?;
        fs::write(dir.path().join(output).join("keep.rs"), LAST)?;
        let args = [
            "analyze",
            ".",
            "--no-git",
            "--preset",
            "health",
            "--format",
            "json",
            "--output-dir",
            output,
            "--max-files",
            "1",
        ];
        for _ in 0..3 {
            assert_eq!(
                counts(report_after_write(dir.path(), &args, Path::new(output))?)?,
                (1, 1, 1)
            );
        }
    }
    Ok(())
}

#[test]
fn automatic_hidden_runs_skip_prior_local_bundles() -> Result<()> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("x.rs"), LAST)?;
    let previous = Path::new(".runs/tokmd/previous");
    report_after_write(
        dir.path(),
        &["run", ".", "--name", "previous", "--analysis", "health"],
        previous,
    )?;
    assert_eq!(
        new_run_counts(dir.path(), &[], Path::new(".runs/tokmd"))?,
        (1, 1, 1)
    );
    Ok(())
}

fn new_run_counts(root: &Path, args: &[&str], runs: &Path) -> Result<(usize, usize, usize)> {
    let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .env("XDG_STATE_HOME", root.join("state"))
        .args([
            "--no-progress",
            "--config",
            "none",
            "run",
            ".",
            "--hidden",
            "--analysis",
            "health",
        ])
        .args(args)
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let destination = std::str::from_utf8(&result.stdout)?
        .lines()
        .find_map(|line| line.strip_prefix("Writing run artifacts to: "))
        .context("run destination")?;
    let dir = root.join(destination);
    ensure!(
        dir.parent() == Some(root.join(runs).as_path()),
        "unexpected run destination: {destination}"
    );
    counts(serde_json::from_slice(&fs::read(
        dir.join("analysis.json"),
    )?)?)
}

#[test]
fn automatic_runs_preserve_inputs_inside_the_run_collection() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let runs = root.join(".runs/tokmd");
    fs::create_dir_all(runs.join("keep"))?;
    fs::write(root.join("x.rs"), LAST)?;
    fs::write(runs.join("keep/other.rs"), FIRST)?;
    for _ in 0..3 {
        assert_eq!(
            new_run_counts(root, &[".runs/tokmd/keep"], &runs)?,
            (2, 3, 2)
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn fallback_runs_exclude_their_actual_destination() -> Result<()> {
    for named in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join("x.rs"), LAST)?;
        fs::write(root.join(".runs"), "")?;
        let runs = root.join("state/tokmd/runs");
        for _ in 0..3 {
            let args = if named {
                ["--name", "again"].as_slice()
            } else {
                &[]
            };
            assert_eq!(new_run_counts(root, args, &runs)?, (1, 1, 1));
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn relative_outputs_below_a_non_unicode_ancestor_are_repeatable() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    for command in ["analyze", "run"] {
        let dir = tempfile::tempdir()?;
        let root = dir
            .path()
            .join(std::ffi::OsStr::from_bytes(b"private-\xff"))
            .join("repo");
        fs::create_dir_all(root.join("nested/out"))?;
        fs::write(root.join("x.rs"), LAST)?;
        fs::write(root.join("nested/out/other.rs"), FIRST)?;
        let args = if command == "run" {
            ["run", ".", "--output-dir", "out", "--analysis", "health"].as_slice()
        } else {
            [
                "analyze",
                ".",
                "--output-dir",
                "out",
                "--no-git",
                "--format",
                "json",
                "--preset",
                "health",
            ]
            .as_slice()
        };
        for _ in 0..3 {
            assert_eq!(
                counts(report_after_write(&root, args, Path::new("out"))?)?,
                (2, 3, 2)
            );
        }
    }
    Ok(())
}

#[cfg(any(unix, windows))]
#[test]
fn linked_analysis_output_does_not_replace_source_bytes() -> Result<()> {
    #[cfg(unix)]
    let links = ["hard", "symbolic"];
    #[cfg(windows)]
    let links = ["hard"];
    for kind in links {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("x.rs");
        fs::write(&source, LAST)?;
        let output = dir.path().join("analysis.json");
        if kind == "hard" {
            fs::hard_link(&source, &output)?;
        } else {
            #[cfg(unix)]
            std::os::unix::fs::symlink("x.rs", &output)?;
        }
        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(dir.path())
            .args([
                "--config",
                "none",
                "analyze",
                ".",
                "--format",
                "json",
                "--output-dir",
                ".",
            ])
            .output()?;
        let bytes = fs::read(&source)?;
        ensure!(
            bytes == LAST.as_bytes(),
            "{kind} linked source was overwritten"
        );
        ensure!(!result.status.success());
        let message = String::from_utf8_lossy(&result.stderr);
        ensure!(
            message.contains("analysis.json") && message.contains("link"),
            "{message}"
        );
    }
    Ok(())
}

#[test]
fn mixed_run_collections_only_omit_generated_bundle_members() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let runs = root.join(".runs/tokmd");
    fs::create_dir_all(runs.join("keep"))?;
    fs::write(root.join("x.rs"), LAST)?;
    fs::write(runs.join("keep/other.rs"), FIRST)?;
    let named = runs.join("nested/latest");
    let args = [
        "run",
        ".",
        "--name",
        "nested/latest",
        "--analysis",
        "health",
        "--hidden",
    ];
    assert_eq!(counts(report_after_write(root, &args, &named)?)?, (2, 3, 2));
    let selected = [".runs/tokmd/keep"];
    assert_eq!(new_run_counts(root, &selected, &runs)?, (2, 3, 2));
    // A valid prior bundle can contain other sources. Similarly named JSON
    // files in a different directory need not be a run at all.
    fs::write(named.join("source.rs"), FIRST)?;
    let other = runs.join("fixture");
    fs::create_dir(&other)?;
    fs::write(other.join("source.rs"), FIRST)?;
    fs::write(other.join("receipt.json"), "{}\n")?;
    fs::write(other.join("export.jsonl"), "{}\n")?;
    for _ in 0..2 {
        assert_eq!(new_run_counts(root, &selected, &runs)?, (5, 7, 4));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn prior_runs_do_not_exclude_member_alias_targets_or_source_directories() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let runs = root.join(".runs/tokmd");
    fs::create_dir_all(runs.join("keep"))?;
    fs::write(root.join("a.rs"), LAST)?;
    fs::write(runs.join("keep/x.rs"), FIRST)?;
    let old = runs.join("nested/old");
    let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args([
            "--config",
            "none",
            "--no-progress",
            "run",
            ".",
            "--name",
            "nested/old",
        ])
        .output()?;
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    std::os::unix::fs::symlink(root.join("a.rs"), old.join("analysis.json"))?;
    fs::create_dir(old.join("analysis.md"))?;
    fs::write(old.join("analysis.md/keep.rs"), LAST)?;
    for _ in 0..2 {
        assert_eq!(
            new_run_counts(root, &[".runs/tokmd/keep"], &runs)?,
            (3, 4, 3)
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_run_without_analysis_preserves_sources_named_like_optional_reports() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("keep.rs"), LAST)?;
    fs::create_dir(root.join("analysis.md"))?;
    fs::write(root.join("analysis.md/inside.rs"), FIRST)?;
    std::os::unix::fs::symlink("keep.rs", root.join("analysis.json"))?;
    for _ in 0..2 {
        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args([
                "--no-progress",
                "--config",
                "none",
                "run",
                ".",
                "--output-dir",
                ".",
            ])
            .output()?;
        ensure!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        let lines = fs::read_to_string(root.join("export.jsonl"))?;
        let mut names = lines
            .lines()
            .skip(1)
            .map(|line| serde_json::from_str::<tokmd_types::FileRow>(line).map(|row| row.path))
            .collect::<Result<Vec<_>, _>>()?;
        names.sort();
        assert_eq!(names, ["analysis.md/inside.rs", "keep.rs"]);
        assert_eq!(fs::read_to_string(root.join("analysis.json"))?, LAST);
    }
    Ok(())
}

#[test]
fn mixed_collections_and_analysis_writers_respect_run_reservations() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let collection = root.join(".runs/tokmd");
    let previous = collection.join("previous");
    let stage = previous.join(".tokmd-bundle-stage");
    fs::create_dir_all(&stage)?;
    fs::create_dir(collection.join("selected"))?;
    fs::write(root.join("x.rs"), LAST)?;
    fs::write(collection.join("selected/b.rs"), FIRST)?;
    fs::write(previous.join("analysis.json"), "previous analysis")?;
    fs::write(stage.join("original-receipt.json"), "{}")?;
    fs::write(stage.join("previous-analysis.json"), "reserved backup")?;
    for args in [
        [
            "run",
            ".",
            ".runs/tokmd/selected",
            "--hidden",
            "--analysis",
            "health",
        ]
        .as_slice(),
        &[
            "analyze",
            "x.rs",
            "--output-dir",
            ".runs/tokmd/previous",
            "--format",
            "json",
        ],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args(["--no-progress", "--config", "none"])
            .args(args)
            .output()?;
        ensure!(
            !result.status.success() && result.stdout.is_empty(),
            "{args:?} ignored an active reservation"
        );
        let error = String::from_utf8_lossy(&result.stderr);
        ensure!(error.contains(".tokmd-bundle-stage"), "{error}");
        assert_eq!(
            fs::read_to_string(previous.join("analysis.json"))?,
            "previous analysis"
        );
        assert_eq!(
            fs::read_to_string(stage.join("previous-analysis.json"))?,
            "reserved backup"
        );
    }
    assert_eq!(fs::read_dir(&collection)?.count(), 2);
    Ok(())
}

#[cfg(unix)]
#[test]
fn analysis_output_rejects_a_fifo_without_waiting_for_a_reader() -> Result<()> {
    use assert_cmd::cargo::cargo_bin_cmd;
    use std::time::Duration;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("x.rs"), LAST)?;
    let status = Command::new("mkfifo")
        .arg(root.join("analysis.json"))
        .status()?;
    ensure!(status.success());
    cargo_bin_cmd!("tokmd")
        .current_dir(root)
        .args([
            "--no-progress",
            "--config",
            "none",
            "analyze",
            "x.rs",
            "--format",
            "json",
            "--output-dir",
            ".",
        ])
        .timeout(Duration::from_secs(5))
        .assert()
        .failure()
        .stdout("")
        .stderr(predicates::str::contains("analysis.json"));
    assert!(!root.join(".tokmd-bundle-stage").try_exists()?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn non_unicode_output_ancestors_do_not_hide_an_unrelated_absolute_input() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir()?;
    let root = dir.path().canonicalize()?;
    let caller = root.join(std::ffi::OsStr::from_bytes(b"private-\xff/repo"));
    let sibling = root.join("sibling/source.rs");
    fs::create_dir_all(&caller)?;
    fs::create_dir(root.join("sibling"))?;
    fs::write(caller.join("x.rs"), LAST)?;
    fs::write(&sibling, FIRST)?;
    for _ in 0..2 {
        let args = [
            "analyze",
            ".",
            sibling.to_str().context("sibling")?,
            "--output-dir",
            "report",
            "--no-git",
            "--format",
            "json",
            "--preset",
            "health",
        ];
        assert_eq!(
            counts(report_after_write(&caller, &args, Path::new("report"))?)?,
            (2, 3, 2)
        );
    }
    Ok(())
}

#[test]
fn saved_parent_rows_cannot_be_replaced_by_the_report() -> Result<()> {
    for fmt in ["json", "jsonl"] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("out"))?;
        let source = root.join("out/analysis.json");
        fs::write(&source, r#"{"note":"TODO"}"#)?;
        let exported = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args([
                "--no-progress",
                "export",
                "./out/analysis.json",
                "--format",
                fmt,
            ])
            .output()?;
        ensure!(
            exported.status.success(),
            "{}",
            String::from_utf8_lossy(&exported.stderr)
        );
        let input = format!("parents.{fmt}");
        fs::write(root.join(&input), exported.stdout)?;
        let args = [
            "analyze",
            &input,
            "--preset",
            "health",
            "--no-git",
            "--format",
            "json",
            "--output-dir",
        ];
        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args(args)
            .arg("./out")
            .output()?;
        ensure!(!result.status.success(), "overwrote a {fmt} parent row");
        let error = String::from_utf8_lossy(&result.stderr);
        ensure!(error.contains("saved source"), "{error}");
        assert_eq!(fs::read_to_string(&source)?, r#"{"note":"TODO"}"#);
        assert!(!root.join("out/.tokmd-bundle-stage").try_exists()?);
        let other = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args(args)
            .arg("other")
            .output()?;
        ensure!(
            other.status.success(),
            "{}",
            String::from_utf8_lossy(&other.stderr)
        );
        assert!(root.join("other/analysis.json").is_file());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn saved_file_and_directory_aliases_cannot_be_overwritten() -> Result<()> {
    use std::os::unix::fs::symlink;
    for source in ["selected.md", "alias/analysis.json"] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir(root.join("out"))?;
        let destination = root.join("out/analysis.json");
        fs::write(&destination, r#"{"note":"TODO"}"#)?;
        symlink("out/analysis.json", root.join("selected.md"))?;
        symlink("out", root.join("alias"))?;
        let export = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args(["export", "--format", "jsonl", source])
            .output()?;
        ensure!(
            export.status.success(),
            "{}",
            String::from_utf8_lossy(&export.stderr)
        );
        fs::write(root.join("selected.jsonl"), export.stdout)?;
        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args([
                "analyze",
                "selected.jsonl",
                "--preset",
                "health",
                "--no-git",
                "--format",
                "json",
                "--output-dir",
                "out",
            ])
            .output()?;
        let error = String::from_utf8_lossy(&result.stderr);
        ensure!(
            !result.status.success() && error.contains("saved source"),
            "{source}: {error}"
        );
        assert_eq!(fs::read_to_string(&destination)?, r#"{"note":"TODO"}"#);
        assert!(!root.join("out/.tokmd-bundle-stage").try_exists()?);
    }
    Ok(())
}
