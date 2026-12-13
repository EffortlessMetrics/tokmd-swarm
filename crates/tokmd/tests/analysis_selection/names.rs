//! Explicit roots and optional reports in a shared directory.
use super::{Command, FIRST, Result, ensure, fs};

#[test]
fn omitted_optional_report_names_remain_available_as_sources() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("analysis.md"), "# Project notes\n")?;
    fs::write(root.join("analysis.json"), r#"{"title":"user data"}"#)?;
    for (input, expected) in [
        ("analysis.md", vec!["analysis.md"]),
        ("analysis.json", vec!["analysis.json"]),
        (".", vec!["analysis.json", "analysis.md"]),
    ] {
        for _ in 0..2 {
            let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
                .current_dir(root)
                .args([
                    "--config",
                    "none",
                    "--no-progress",
                    "run",
                    input,
                    "--output-dir",
                    ".",
                ])
                .output()?;
            ensure!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let rows = fs::read_to_string(root.join("export.jsonl"))?;
            let mut names = rows
                .lines()
                .skip(1)
                .map(|line| serde_json::from_str::<tokmd_types::FileRow>(line).map(|row| row.path))
                .collect::<Result<Vec<_>, _>>()?;
            names.sort();
            assert_eq!(names, expected);
        }
    }
    Ok(())
}

#[test]
fn an_explicit_input_cannot_be_replaced_by_an_active_output() -> Result<()> {
    for (name, args) in [
        (
            "analysis.md",
            ["run", "analysis.md", "--analysis", "health"].as_slice(),
        ),
        ("lang.json", ["run", "lang.json"].as_slice()),
        (
            "analysis.json",
            ["analyze", "analysis.json", "--format", "json"].as_slice(),
        ),
    ] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let original = if name.ends_with(".json") {
            "[]"
        } else {
            "# Source\n"
        };
        fs::write(root.join(name), original)?;
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args(["--config", "none", "--no-progress"])
            .args(args)
            .args(["--output-dir", "."])
            .output()?;
        ensure!(
            !output.status.success() && output.stdout.is_empty(),
            "replaced {name}"
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains(name));
        assert_eq!(fs::read_to_string(root.join(name))?, original);
        assert_eq!(fs::read_dir(root)?.count(), 1);
    }
    Ok(())
}

#[test]
fn a_prior_run_report_stays_out_of_implicit_scans_but_can_be_requested_directly() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("x.rs"), FIRST)?;
    for (args, expected) in [
        ([".", "--analysis", "health"].as_slice(), "x.rs"),
        (["."].as_slice(), "x.rs"),
        (["analysis.md"].as_slice(), "analysis.md"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args(["--config", "none", "--no-progress", "run"])
            .args(args)
            .args(["--output-dir", "."])
            .output()?;
        ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let rows = fs::read_to_string(root.join("export.jsonl"))?;
        let names = rows
            .lines()
            .skip(1)
            .map(|line| serde_json::from_str::<tokmd_types::FileRow>(line).map(|row| row.path))
            .collect::<Result<Vec<_>, _>>()?;
        assert_eq!(names, [expected]);
    }
    Ok(())
}

#[test]
fn unresolved_output_directories_cannot_hide_source_conflicts() -> Result<()> {
    for (name, command, flag, out) in [
        ("lang.json", "run", "--output-dir", "missing/.."),
        ("analysis.json", "analyze", "--output-dir", "missing/.."),
        ("lang.json", "run", "--name", "../.."),
    ] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join(name), "[]")?;
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
        cmd.current_dir(root).args([
            "--config",
            "none",
            "--no-progress",
            command,
            name,
            flag,
            out,
        ]);
        if command == "analyze" {
            cmd.args(["--format", "json"]);
        }
        let output = cmd.output()?;
        ensure!(
            !output.status.success(),
            "unexpectedly replaced {name} via {out}"
        );
        assert_eq!(fs::read_to_string(root.join(name))?, "[]");
        assert_eq!(fs::read_dir(root)?.count(), 1);
    }
    Ok(())
}

#[test]
fn report_cannot_replace_an_indirect_export_or_intermediate_manifest() -> Result<()> {
    for intermediate in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let link = |name| {
            serde_json::json!({
                "schema_version": 2, "generated_at_ms": 0,
                "lang_file": "lang.json", "module_file": "module.json", "export_file": name
            })
            .to_string()
        };
        fs::write(root.join("receipt.json"), link("analysis.json"))?;
        fs::write(root.join("chain.json"), link("receipt.json"))?;
        fs::write(root.join("data.json"), "[]")?;
        let original = if intermediate {
            link("data.json")
        } else {
            "[]".into()
        };
        fs::write(root.join("analysis.json"), &original)?;
        for entry in [".", "receipt.json", "chain.json"] {
            let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
                .current_dir(root)
                .args([
                    "--config",
                    "none",
                    "--no-progress",
                    "analyze",
                    entry,
                    "--output-dir",
                    ".",
                    "--format",
                    "json",
                ])
                .output()?;
            ensure!(
                !output.status.success() && output.stdout.is_empty(),
                "overwrote {entry} input"
            );
            assert!(String::from_utf8_lossy(&output.stderr).contains("analysis.json"));
            assert_eq!(fs::read_to_string(root.join("analysis.json"))?, original);
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn directory_discovered_export_links_protect_their_data_file() -> Result<()> {
    for (alias, format) in [("export.json", "json"), ("export.jsonl", "jsonl")] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join("x.rs"), FIRST)?;
        let data = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args([
                "--config",
                "none",
                "--no-progress",
                "export",
                "x.rs",
                "--format",
                format,
            ])
            .output()?;
        ensure!(data.status.success(), "could not prepare {alias}");
        fs::write(root.join("analysis.json"), &data.stdout)?;
        std::os::unix::fs::symlink("analysis.json", root.join(alias))?;
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .args([
                "--config",
                "none",
                "--no-progress",
                "analyze",
                ".",
                "--format",
                "json",
                "--output-dir",
                ".",
            ])
            .output()?;
        ensure!(
            !output.status.success() && output.stdout.is_empty(),
            "replaced {alias}"
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("analysis.json"));
        assert_eq!(fs::read(root.join("analysis.json"))?, data.stdout);
    }
    Ok(())
}
