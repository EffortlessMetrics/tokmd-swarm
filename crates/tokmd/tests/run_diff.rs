#![cfg(feature = "analysis")]

mod common;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;

use anyhow::Context;
use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use std::fs;
use tempfile::tempdir;

#[test]
fn test_run_generates_artifacts() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let output_dir = dir.path().join("run1");

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(common::fixture_root()) // Run on test data so it's small and predictable
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg(".") // path to scan
        .assert()
        .success();

    assert!(
        output_dir.join("receipt.json").exists(),
        "receipt.json missing"
    );
    assert!(output_dir.join("lang.json").exists(), "lang.json missing");
    assert!(
        output_dir.join("module.json").exists(),
        "module.json missing"
    );
    assert!(
        output_dir.join("export.jsonl").exists(),
        "export.jsonl missing"
    );

    // Check content of receipt.json
    let receipt_content = fs::read_to_string(output_dir.join("receipt.json"))?;
    assert!(receipt_content.contains("lang.json"));
    assert!(receipt_content.contains("schema_version"));

    Ok(())
}

#[test]
fn run_analysis_uses_the_inventory_written_to_the_export() -> anyhow::Result<()> {
    use anyhow::Context;

    let dir = tempdir()?;
    let root = dir.path();
    let output = root.join("out");
    fs::create_dir(root.join("src"))?;
    fs::write(
        root.join("src/alpha.rs"),
        "// note\npub fn alpha() {}\n\npub fn beta() {}\n",
    )?;
    fs::write(root.join("src/gamma.py"), "def gamma():\n    return 3\n")?;
    cargo_bin_cmd!("tokmd")
        .current_dir(root)
        .args([
            "--no-progress",
            "--config",
            "none",
            "run",
            "src",
            "--output-dir",
            "out",
            "--analysis",
            "receipt",
        ])
        .assert()
        .success();

    let run: tokmd_types::RunReceipt =
        serde_json::from_slice(&fs::read(output.join("receipt.json"))?)?;
    let export = fs::read_to_string(output.join(&run.export_file))?;
    let mut lines = export.lines();
    let meta: serde_json::Value = serde_json::from_str(lines.next().context("export metadata")?)?;
    let rows = lines
        .map(serde_json::from_str)
        .collect::<Result<Vec<tokmd_types::FileRow>, _>>()?;
    let mut paths: Vec<_> = rows.iter().map(|row| row.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(paths, ["src/alpha.rs", "src/gamma.py"]);

    let analysis: tokmd_analysis_types::AnalysisReceipt =
        serde_json::from_slice(&fs::read(output.join("analysis.json"))?)?;
    let source = analysis.source;
    assert_eq!(source.inputs, ["src"]);
    assert_eq!(
        source.export_path.as_deref(),
        Some(run.export_file.as_str())
    );
    assert_eq!(source.export_schema_version, Some(run.schema_version));
    assert_eq!(
        meta["args"]["module_roots"],
        serde_json::json!(source.module_roots)
    );
    let report = analysis.derived.context("analysis totals")?;
    let totals = report.totals;
    assert_eq!(
        (
            totals.files,
            totals.code,
            totals.comments,
            totals.blanks,
            totals.lines
        ),
        (2, 4, 1, 1, 6)
    );
    assert_eq!(report.max_file.overall.path, "src/alpha.rs");
    let markdown = fs::read_to_string(output.join("analysis.md"))?;
    assert!(markdown.contains("|2|4|1|1|6|"));
    Ok(())
}

#[test]
fn run_with_in_tree_output_preserves_inventory_on_identical_retry() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let repo_name = if cfg!(windows) {
        "ordinary[repo]"
    } else {
        "ordinary[repo]\\literal"
    };
    let repo = dir.path().join(repo_name);
    fs::create_dir(&repo)?;
    fs::write(
        repo.join("source.rs"),
        "pub fn first() {}\npub fn second() {}\n",
    )?;
    let selected_config = dir.path().join("selected.toml");
    fs::write(&selected_config, "")?;
    let nested_artifacts = repo.join("nested/artifacts");
    fs::create_dir_all(&nested_artifacts)?;
    fs::write(nested_artifacts.join("keep.rs"), "pub fn keep() {}\n")?;
    let artifacts = repo.join("artifacts");

    let run = || -> anyhow::Result<tokmd_types::LangReceipt> {
        let mut command = cargo_bin_cmd!("tokmd");
        command
            .current_dir(&repo)
            .env("TOKMD_CONFIG", &selected_config)
            .env_remove("TOKMD_PROFILE")
            .env_remove("TOKMD_PROGRESS_EVENTS")
            .args([
                "--no-progress",
                "--config",
                "none",
                "run",
                ".",
                "--output-dir",
                "artifacts",
            ]);
        let output = command.output()?;
        anyhow::ensure!(
            output.status.success() && output.stderr.is_empty(),
            "run failed: {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        anyhow::ensure!(
            artifacts.join("lang.json").is_file()
                && artifacts.join("module.json").is_file()
                && artifacts.join("export.jsonl").is_file()
                && artifacts.join("receipt.json").is_file(),
            "run did not retain its normal artifact set"
        );
        Ok(serde_json::from_slice(&fs::read(
            artifacts.join("lang.json"),
        )?)?)
    };

    let first = run()?;
    let source_row = first
        .report
        .rows
        .first()
        .ok_or_else(|| anyhow::anyhow!("first run has no language rows"))?;
    anyhow::ensure!(
        first.mode == "lang"
            && first.scan.excluded.is_empty()
            && first.report.total.files == 2
            && first.report.total.code == 3
            && first.report.rows.len() == 1
            && source_row.lang == "Rust"
            && source_row.files == 2
            && source_row.code == 3,
        "first run must count both Rust fixtures: {first:?}"
    );
    let second = run()?;
    anyhow::ensure!(
        second.scan.excluded.is_empty()
            && second.report.total.files == 2
            && second.report.rows == first.report.rows
            && second.report.total == first.report.total,
        "same-argv retry counted retained artifacts or changed inventory: first={first:?}, second={second:?}"
    );
    Ok(())
}

#[test]
fn run_with_output_equal_to_scan_root_keeps_source_files() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    fs::create_dir(&repo)?;
    fs::write(repo.join("source.rs"), "pub fn source() {}\n")?;
    let selected_config = dir.path().join("selected.toml");
    fs::write(&selected_config, "")?;

    let run = || -> anyhow::Result<tokmd_types::LangReceipt> {
        let mut command = cargo_bin_cmd!("tokmd");
        command
            .current_dir(&repo)
            .env("TOKMD_CONFIG", &selected_config)
            .env_remove("TOKMD_PROFILE")
            .env_remove("TOKMD_PROGRESS_EVENTS")
            .args([
                "--no-progress",
                "--config",
                "none",
                "run",
                ".",
                "--output-dir",
                ".",
            ]);
        let output = command.output()?;
        anyhow::ensure!(
            output.status.success() && output.stderr.is_empty(),
            "run failed: {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&fs::read(repo.join("lang.json"))?)?)
    };

    for receipt in [run()?, run()?] {
        let row = receipt
            .report
            .rows
            .first()
            .ok_or_else(|| anyhow::anyhow!("run has no language rows"))?;
        anyhow::ensure!(
            receipt.mode == "lang"
                && receipt.scan.excluded.is_empty()
                && receipt.report.total.files == 1
                && receipt.report.total.code == 1
                && receipt.report.rows.len() == 1
                && row.lang == "Rust"
                && row.files == 1
                && row.code == 1,
            "output root must not hide source files or count retained artifacts: {receipt:?}"
        );
    }
    Ok(())
}

#[test]
fn test_diff_identical_runs() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run1_dir = dir.path().join("run1");
    let run2_dir = dir.path().join("run2");

    // Run 1
    let mut cmd1: Command = cargo_bin_cmd!("tokmd");
    cmd1.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run1_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    // Run 2 (same data)
    let mut cmd2: Command = cargo_bin_cmd!("tokmd");
    cmd2.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run2_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    // Diff
    let mut cmd_diff: Command = cargo_bin_cmd!("tokmd");
    cmd_diff
        .arg("diff")
        .arg("--from")
        .arg(
            run1_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--to")
        .arg(
            run2_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .assert()
        .success()
        .stdout(predicate::str::contains("## Diff:"));
    // Should produce empty diff table (header only) because counts are identical
    // But headers are always printed.

    Ok(())
}

#[test]
fn test_diff_compact_mode() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run1_dir = dir.path().join("run1");
    let run2_dir = dir.path().join("run2");

    let mut cmd1: Command = cargo_bin_cmd!("tokmd");
    cmd1.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run1_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    let mut cmd2: Command = cargo_bin_cmd!("tokmd");
    cmd2.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run2_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    let mut cmd_diff: Command = cargo_bin_cmd!("tokmd");
    cmd_diff
        .arg("diff")
        .arg("--compact")
        .arg("--from")
        .arg(
            run1_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--to")
        .arg(
            run2_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .assert()
        .success()
        .stdout(predicate::str::contains("|Metric|Value|"))
        .stdout(predicate::str::contains("Languages changed"))
        .stdout(predicate::str::contains("Language Breakdown").not());

    Ok(())
}

#[test]
fn test_diff_full_mode_shows_summary_comparison_rows() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run1_dir = dir.path().join("run1");
    let run2_dir = dir.path().join("run2");

    let mut cmd1: Command = cargo_bin_cmd!("tokmd");
    cmd1.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run1_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    let mut cmd2: Command = cargo_bin_cmd!("tokmd");
    cmd2.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run2_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    let mut cmd_diff: Command = cargo_bin_cmd!("tokmd");
    cmd_diff
        .arg("diff")
        .arg("--from")
        .arg(
            run1_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--to")
        .arg(
            run2_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .assert()
        .success()
        .stdout(predicate::str::contains("|LOC|"))
        .stdout(predicate::str::contains("|Lines|"))
        .stdout(predicate::str::contains("|Files|"))
        .stdout(predicate::str::contains("|Bytes|"))
        .stdout(predicate::str::contains("|Tokens|"))
        .stdout(predicate::str::contains("### Language Movement"));

    Ok(())
}

#[test]
fn test_diff_color_always_emits_ansi() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let run1_dir = dir.path().join("run1");
    let run2_dir = dir.path().join("run2");

    let mut cmd1: Command = cargo_bin_cmd!("tokmd");
    cmd1.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run1_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    let mut cmd2: Command = cargo_bin_cmd!("tokmd");
    cmd2.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(run2_dir.to_str().context("expected a UTF-8 fixture path")?)
        .arg(".")
        .assert()
        .success();

    let mut cmd_diff: Command = cargo_bin_cmd!("tokmd");
    cmd_diff
        .arg("diff")
        .arg("--color")
        .arg("always")
        .arg("--from")
        .arg(
            run1_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--to")
        .arg(
            run2_dir
                .join("receipt.json")
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .assert()
        .success()
        .stdout(predicate::str::contains("\u{1b}["));

    Ok(())
}

#[test]
fn test_run_default_output_creates_local_runs_dir() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let work_dir = dir.path().join("workdir");
    fs::create_dir_all(&work_dir)?;

    // Create a minimal source file to scan
    let src_dir = work_dir.join("src");
    fs::create_dir_all(&src_dir)?;
    fs::write(src_dir.join("lib.rs"), "fn main() {}\n")?;

    // Run without --output-dir (should use .runs/tokmd/<run-id>)
    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(&work_dir)
        .arg("run")
        .arg("--name")
        .arg("test-run")
        .arg(".")
        .assert()
        .success();

    // Verify .runs/tokmd/test-run directory was created
    let expected_dir = work_dir.join(".runs/tokmd/test-run");
    assert!(
        expected_dir.exists(),
        ".runs/tokmd/test-run directory should be created at {:?}",
        expected_dir
    );
    assert!(
        expected_dir.join("receipt.json").exists(),
        "receipt.json should exist in default location"
    );
    assert!(
        expected_dir.join("lang.json").exists(),
        "lang.json should exist in default location"
    );
    assert!(
        expected_dir.join("export.jsonl").exists(),
        "export.jsonl should exist in default location"
    );

    Ok(())
}

#[test]
fn test_run_with_redact_flag() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redacted");

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(common::fixture_root())
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg(".")
        .assert()
        .success();

    // Check that export.jsonl was created and contains redacted paths
    let export_content = fs::read_to_string(output_dir.join("export.jsonl"))?;

    // The meta line should contain "redact": "paths"
    assert!(
        export_content.contains(r#""redact":"paths""#),
        "export.jsonl should indicate redact mode is 'paths'"
    );

    // Paths should be hashed (16 hex chars followed by extension)
    // Check that we don't have the original .rs extension preceded by a recognizable path
    let lines: Vec<&str> = export_content.lines().collect();
    for line in lines.iter().skip(1) {
        // Skip meta line
        if line.contains(r#""type":"row""#) {
            // Paths should be hashed - they should be 16 hex chars followed by extension
            assert!(
                !line.contains("src/") && !line.contains("src\\"),
                "Redacted export should not contain original path segments"
            );
        }
    }

    Ok(())
}

// =============================================================================
// Comprehensive Redaction Leak Tests for `tokmd run` Command
// =============================================================================
// These tests verify that when --redact is used, sensitive paths and patterns
// don't leak into any of the run artifacts (lang.json, module.json, export.jsonl)

#[test]
fn test_run_redact_lang_json_paths_redacted() -> anyhow::Result<()> {
    // Given: A directory with known path names
    // When: We run `tokmd run --redact paths`
    // Then: lang.json should have redacted scan.paths (no raw paths visible)
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-lang");

    let secret_dir = dir.path().join("secret_project");
    fs::create_dir_all(&secret_dir)?;
    fs::write(secret_dir.join("confidential.rs"), "fn secret() {}\n")?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg("secret_project")
        .assert()
        .success();

    // Read lang.json and verify paths are redacted
    let lang_content = fs::read_to_string(output_dir.join("lang.json"))?;

    // The input path "secret_project" should NOT appear in raw form
    assert!(
        !lang_content.contains("secret_project"),
        "lang.json should not contain raw path 'secret_project' when redacted.\nContent: {}",
        lang_content
    );

    // Should have scan.paths field with hashed values (16 hex chars)
    assert!(
        lang_content.contains(r#""paths":["#),
        "lang.json should contain paths array"
    );

    Ok(())
}

#[test]
fn test_run_redact_module_json_scan_paths_redacted() -> anyhow::Result<()> {
    // Given: A directory with known path names
    // When: We run `tokmd run --redact paths`
    // Then: module.json should have redacted scan.paths (no raw paths in scan metadata)
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-module");

    let proprietary_dir = dir.path().join("proprietary_code");
    fs::create_dir_all(&proprietary_dir)?;
    fs::write(proprietary_dir.join("internal.rs"), "fn internal() {}\n")?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg("proprietary_code")
        .assert()
        .success();

    // Read module.json and verify scan.paths are redacted
    let module_content = fs::read_to_string(output_dir.join("module.json"))?;

    // Should have scan.paths field with hashed values (16 hex chars)
    assert!(
        module_content.contains(r#""paths":["#),
        "module.json should contain paths array"
    );

    // Parse JSON to check scan.paths specifically
    let json: serde_json::Value = serde_json::from_str(&module_content)?;
    let scan_paths = json
        .get("scan")
        .context("missing scan")?
        .get("paths")
        .context("missing paths")?
        .as_array()
        .context("scan.paths should be array")?;

    // Each path should be a 16-char hex hash (no raw path like "proprietary_code")
    for path in scan_paths {
        let path_str = path.as_str().context("expected text")?;
        assert!(
            !path_str.contains("proprietary_code"),
            "scan.paths should not contain raw path 'proprietary_code'. Found: {}",
            path_str
        );
        // Hash is 16 hex chars
        assert!(
            path_str.len() >= 16 && path_str.chars().take(16).all(|c| c.is_ascii_hexdigit()),
            "scan.paths should contain hashed values. Found: {}",
            path_str
        );
    }

    // Note: With --redact paths, module names in rows may still be visible
    // This is expected behavior - use --redact all to also hash module names

    Ok(())
}

#[test]
fn test_run_redact_excluded_patterns_in_lang_json() -> anyhow::Result<()> {
    // Given: Sensitive exclude patterns
    // When: We run `tokmd run --exclude <pattern> --redact paths`
    // Then: lang.json should have excluded_redacted: true and hashed patterns
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-excluded-lang");

    let src_dir = dir.path().join("src");
    fs::create_dir_all(&src_dir)?;
    fs::write(src_dir.join("app.rs"), "fn main() {}\n")?;

    let sensitive_dir = dir.path().join("sensitive_data");
    fs::create_dir_all(&sensitive_dir)?;
    fs::write(
        sensitive_dir.join("secrets.rs"),
        "const KEY: &str = \"\";\n",
    )?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("--exclude")
        .arg("**/sensitive_data/**")
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg(".")
        .assert()
        .success();

    let lang_content = fs::read_to_string(output_dir.join("lang.json"))?;

    // The exclude pattern should NOT appear in raw form
    assert!(
        !lang_content.contains("sensitive_data"),
        "lang.json should not contain raw exclude pattern 'sensitive_data'.\nContent: {}",
        lang_content
    );

    // excluded_redacted should be true
    assert!(
        lang_content.contains(r#""excluded_redacted":true"#),
        "lang.json should have excluded_redacted: true when exclude patterns are redacted.\nContent: {}",
        lang_content
    );

    Ok(())
}

#[test]
fn test_run_redact_excluded_patterns_in_module_json() -> anyhow::Result<()> {
    // Given: Sensitive exclude patterns
    // When: We run `tokmd run --exclude <pattern> --redact paths`
    // Then: module.json should have excluded_redacted: true and hashed patterns
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-excluded-module");

    let src_dir = dir.path().join("src");
    fs::create_dir_all(&src_dir)?;
    fs::write(src_dir.join("lib.rs"), "pub fn hello() {}\n")?;

    let private_dir = dir.path().join("private_module");
    fs::create_dir_all(&private_dir)?;
    fs::write(private_dir.join("internal.rs"), "fn private() {}\n")?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("--exclude")
        .arg("**/private_module/**")
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg(".")
        .assert()
        .success();

    let module_content = fs::read_to_string(output_dir.join("module.json"))?;

    // The exclude pattern should NOT appear in raw form
    assert!(
        !module_content.contains("private_module"),
        "module.json should not contain raw exclude pattern 'private_module'.\nContent: {}",
        module_content
    );

    // excluded_redacted should be true
    assert!(
        module_content.contains(r#""excluded_redacted":true"#),
        "module.json should have excluded_redacted: true when exclude patterns are redacted.\nContent: {}",
        module_content
    );

    Ok(())
}

#[test]
fn test_run_redact_all_no_raw_paths_anywhere() -> anyhow::Result<()> {
    // Given: A directory structure with sensitive names
    // When: We run `tokmd run --exclude <pattern> --redact all`
    // Then: No raw path substrings should appear in ANY run artifact
    //       (--redact all hashes both paths AND module names)
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-full-redact");

    // Create structure with identifiable names
    let acme_corp = dir.path().join("acme_corp_internal");
    let secret_project = acme_corp.join("secret_project_x");
    fs::create_dir_all(&secret_project)?;
    fs::write(secret_project.join("classified.rs"), "fn classified() {}\n")?;
    fs::write(acme_corp.join("public.rs"), "fn public_api() {}\n")?;

    let mut cmd = Command::from_std(receipt_cmd::command(dir.path()));
    cmd.arg("--exclude")
        .arg("**/node_modules/**")
        .arg("--exclude")
        .arg("**/vendor/**")
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("all") // Use 'all' to redact module names too
        .arg("acme_corp_internal")
        .assert()
        .success();

    // Check ALL output files for leaks
    let lang_content = fs::read_to_string(output_dir.join("lang.json"))?;
    let export_content = fs::read_to_string(output_dir.join("export.jsonl"))?;
    let receipt_content = fs::read_to_string(output_dir.join("receipt.json"))?;

    let module = fs::read_to_string(output_dir.join("module.json"))?;
    let parsed: serde_json::Value = serde_json::from_str(&module)?;
    assert_eq!(
        parsed
            .pointer("/total/files")
            .and_then(serde_json::Value::as_u64),
        Some(2)
    );
    for name in [
        "acme_corp",
        "secret_project_x",
        "classified.rs",
        "public.rs",
        "node_modules",
        "vendor",
    ] {
        assert!(
            !module.contains(name),
            "unredacted {name} in module.json: {module}"
        );
    }

    // In scan metadata, these should NOT appear (they're hashed in scan.paths and scan.excluded)
    let metadata_sensitive = ["acme_corp", "node_modules", "vendor"];

    for term in &metadata_sensitive {
        assert!(
            !lang_content.contains(term),
            "lang.json should not contain '{}' in scan metadata when redacted.\nContent: {}",
            term,
            lang_content
        );
    }

    // In export.jsonl file paths should be hashed
    assert!(
        !export_content.contains("classified.rs"),
        "export.jsonl should not contain raw filename 'classified.rs' when redacted.\nContent: {}",
        export_content
    );
    assert!(
        !export_content.contains("public.rs"),
        "export.jsonl should not contain raw filename 'public.rs' when redacted.\nContent: {}",
        export_content
    );

    // Exclude patterns should be hashed
    assert!(
        !export_content.contains("node_modules"),
        "export.jsonl should not contain raw exclude pattern when redacted"
    );
    assert!(
        !export_content.contains("vendor"),
        "export.jsonl should not contain raw exclude pattern when redacted"
    );

    // Receipt file should not contain sensitive terms
    for term in &metadata_sensitive {
        assert!(
            !receipt_content.contains(term),
            "receipt.json should not contain '{}' when redacted.\nContent: {}",
            term,
            receipt_content
        );
    }

    Ok(())
}

#[test]
fn test_run_redact_paths_vs_all_difference() -> anyhow::Result<()> {
    // Given: A directory structure with identifiable names
    // This test documents the difference between --redact paths and --redact all
    let dir = tempdir()?;
    let paths_output = dir.path().join("run-paths-only");
    let all_output = dir.path().join("run-all");

    let test_module = dir.path().join("test_module_name");
    fs::create_dir_all(&test_module)?;
    fs::write(test_module.join("code.rs"), "fn code() {}\n")?;

    // Run with --redact paths
    let mut cmd1: Command = cargo_bin_cmd!("tokmd");
    cmd1.current_dir(dir.path())
        .arg("run")
        .arg("--output-dir")
        .arg(
            paths_output
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg("test_module_name")
        .assert()
        .success();

    // Run with --redact all
    let mut cmd2: Command = cargo_bin_cmd!("tokmd");
    cmd2.current_dir(dir.path())
        .arg("run")
        .arg("--output-dir")
        .arg(
            all_output
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("all")
        .arg("test_module_name")
        .assert()
        .success();

    let paths_export = fs::read_to_string(paths_output.join("export.jsonl"))?;
    let all_export = fs::read_to_string(all_output.join("export.jsonl"))?;

    // With --redact paths: file paths are hashed, but module names MAY be visible
    // (Current behavior allows module names to be visible with paths redaction)
    assert!(
        !paths_export.contains("code.rs"),
        "--redact paths should hash file paths"
    );

    // With --redact all: both file paths AND module names are hashed
    assert!(
        !all_export.contains("code.rs"),
        "--redact all should hash file paths"
    );
    assert!(
        !all_export.contains("test_module_name"),
        "--redact all should hash module names in export rows"
    );

    Ok(())
}

#[test]
fn test_run_redact_all_hashes_modules_too() -> anyhow::Result<()> {
    // Given: A module structure
    // When: We run `tokmd run --redact all`
    // Then: Module names in export.jsonl should also be hashed
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-all");

    let identifiable_module = dir.path().join("identifiable_module_name");
    fs::create_dir_all(&identifiable_module)?;
    fs::write(identifiable_module.join("code.rs"), "fn module_code() {}\n")?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("all")
        .arg(".")
        .assert()
        .success();

    let export_content = fs::read_to_string(output_dir.join("export.jsonl"))?;

    // Module name should be hashed (not appear in raw form)
    assert!(
        !export_content.contains("identifiable_module_name"),
        "export.jsonl should not contain raw module name when --redact all is used.\nContent: {}",
        export_content
    );

    // Should contain hash patterns (16 hex chars) in module field
    let has_hashed_module = export_content
        .lines()
        .any(|line| line.contains(r#""module":"#) && line.contains(r#""type":"row""#));
    assert!(
        has_hashed_module,
        "export.jsonl should contain rows with module field"
    );

    Ok(())
}

#[test]
fn test_run_redact_all_hides_module_roots_in_artifacts() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-module-roots");

    let proprietary_module = dir.path().join("proprietary_module");
    fs::create_dir_all(&proprietary_module)?;
    fs::write(proprietary_module.join("secret.rs"), "fn secret() {}\n")?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("all")
        .arg("proprietary_module")
        .assert()
        .success();

    let module_content = fs::read_to_string(output_dir.join("module.json"))?;
    let export_content = fs::read_to_string(output_dir.join("export.jsonl"))?;

    assert!(
        module_content.contains(r#""module_roots""#),
        "module.json should include module_roots metadata"
    );
    assert!(
        export_content.contains(r#""module_roots""#),
        "export.jsonl should include module_roots metadata"
    );
    assert!(
        !module_content.contains("proprietary_module"),
        "module.json should not leak raw module roots when --redact all is used.\nContent: {}",
        module_content
    );
    assert!(
        !export_content.contains("proprietary_module"),
        "export.jsonl should not leak raw module roots when --redact all is used.\nContent: {}",
        export_content
    );

    Ok(())
}

#[test]
fn test_run_redact_consistency_across_artifacts() -> anyhow::Result<()> {
    // Given: Same scan with redaction
    // When: We check lang.json, module.json, and export.jsonl
    // Then: All should have consistent redaction markers in scan metadata
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-consistency");

    let src_dir = dir.path().join("consistent_source");
    fs::create_dir_all(&src_dir)?;
    fs::write(src_dir.join("main.rs"), "fn main() {}\n")?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("--exclude")
        .arg("**/excluded_dir/**")
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg("consistent_source")
        .assert()
        .success();

    let lang_content = fs::read_to_string(output_dir.join("lang.json"))?;
    let module_content = fs::read_to_string(output_dir.join("module.json"))?;
    let export_content = fs::read_to_string(output_dir.join("export.jsonl"))?;

    // All should have excluded_redacted: true
    assert!(
        lang_content.contains(r#""excluded_redacted":true"#),
        "lang.json should have excluded_redacted: true"
    );
    assert!(
        module_content.contains(r#""excluded_redacted":true"#),
        "module.json should have excluded_redacted: true"
    );
    assert!(
        export_content.contains(r#""excluded_redacted":true"#),
        "export.jsonl should have excluded_redacted: true"
    );

    // All should have redact mode indicator in export.jsonl
    assert!(
        export_content.contains(r#""redact":"paths""#),
        "export.jsonl should indicate redact mode is 'paths'"
    );

    // scan.paths should NOT contain raw input path in any file
    assert!(
        !lang_content.contains(r#""paths":["consistent_source"]"#),
        "lang.json scan.paths should not contain raw path"
    );
    assert!(
        !module_content.contains(r#""paths":["consistent_source"]"#),
        "module.json scan.paths should not contain raw path"
    );
    assert!(
        !export_content.contains(r#""paths":["consistent_source"]"#),
        "export.jsonl scan.paths should not contain raw path"
    );

    // scan.excluded should NOT contain raw exclude pattern
    assert!(
        !lang_content.contains("excluded_dir"),
        "lang.json should not contain raw exclude pattern"
    );
    assert!(
        !module_content.contains("excluded_dir"),
        "module.json should not contain raw exclude pattern"
    );
    assert!(
        !export_content.contains("excluded_dir"),
        "export.jsonl should not contain raw exclude pattern"
    );

    // export.jsonl file paths should be hashed
    assert!(
        !export_content.contains("main.rs"),
        "export.jsonl should not contain raw filename when redacted"
    );

    Ok(())
}

#[test]
fn test_run_without_redact_shows_raw_paths() -> anyhow::Result<()> {
    // Given: A directory with identifiable paths
    // When: We run `tokmd run` WITHOUT --redact
    // Then: Raw paths should appear in the output (proving redaction is opt-in)
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-no-redact");

    let visible_dir = dir.path().join("visible_path");
    fs::create_dir_all(&visible_dir)?;
    fs::write(visible_dir.join("exposed.rs"), "fn exposed() {}\n")?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("--exclude")
        .arg("**/should_be_visible/**")
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("visible_path")
        .assert()
        .success();

    let lang_content = fs::read_to_string(output_dir.join("lang.json"))?;
    let module_content = fs::read_to_string(output_dir.join("module.json"))?;
    let export_content = fs::read_to_string(output_dir.join("export.jsonl"))?;

    // Without redaction, raw paths SHOULD appear
    assert!(
        lang_content.contains("visible_path"),
        "lang.json SHOULD contain raw path when not redacted"
    );
    assert!(
        module_content.contains("visible_path"),
        "module.json SHOULD contain raw path when not redacted"
    );
    // export.jsonl contains file paths in rows
    assert!(
        export_content.contains("exposed.rs"),
        "export.jsonl SHOULD contain raw filenames when not redacted"
    );
    // Exclude patterns should be visible
    assert!(
        lang_content.contains("should_be_visible"),
        "lang.json SHOULD contain raw exclude patterns when not redacted"
    );

    Ok(())
}

#[test]
fn test_run_redact_with_absolute_paths() -> anyhow::Result<()> {
    // Given: Absolute paths as input (which might reveal filesystem structure)
    // When: We run `tokmd run --redact paths`
    // Then: Absolute path components should be redacted
    let dir = tempdir()?;
    let output_dir = dir.path().join("run-redact-absolute");

    let src_dir = dir.path().join("src");
    fs::create_dir_all(&src_dir)?;
    fs::write(src_dir.join("lib.rs"), "pub fn lib() {}\n")?;

    // Use absolute path as input
    let absolute_src = src_dir.canonicalize()?;

    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    cmd.current_dir(dir.path())
        .arg("run")
        .arg("--output-dir")
        .arg(
            output_dir
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .arg("--redact")
        .arg("paths")
        .arg(
            absolute_src
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        )
        .assert()
        .success();

    let lang_content = fs::read_to_string(output_dir.join("lang.json"))?;

    // The absolute path should NOT appear (it would reveal filesystem structure)
    // Extract parent directory name from the temp dir to check
    let temp_dir_name = dir
        .path()
        .file_name()
        .context("missing file name")?
        .to_str()
        .context("expected a UTF-8 fixture path")?;
    assert!(
        !lang_content.contains(temp_dir_name),
        "lang.json should not contain temp directory name '{}' when redacted.\nContent: {}",
        temp_dir_name,
        lang_content
    );

    Ok(())
}

#[test]
fn fixture_commits_ignore_caller_identity_and_dates() {
    let command = common::git_in(std::path::Path::new("."));
    for key in [
        "GIT_AUTHOR_NAME",
        "GIT_AUTHOR_EMAIL",
        "GIT_AUTHOR_DATE",
        "GIT_COMMITTER_NAME",
        "GIT_COMMITTER_EMAIL",
        "GIT_COMMITTER_DATE",
    ] {
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == key && value.is_none()),
            "fixture inherits {key}"
        );
    }
}

#[cfg(feature = "git")]
fn isolated_diff(repo: &std::path::Path, empty_config: &std::path::Path) -> Command {
    let mut command = cargo_bin_cmd!("tokmd");
    command.current_dir(repo);
    for (name, _) in std::env::vars_os() {
        let key = name.to_string_lossy();
        if key.starts_with("GIT_") || key.starts_with("TOKMD_") {
            command.env_remove(name);
        }
    }
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_SYSTEM", empty_config)
        .env("GIT_CONFIG_GLOBAL", empty_config)
        .env("XDG_CONFIG_HOME", repo.join(".git/xdg"))
        .env("TOKMD_CONFIG", empty_config)
        .env("LC_ALL", "C")
        .args(["--no-progress", "--config", "none"]);
    command
}

#[test]
#[cfg(feature = "git")]
fn test_diff_git_refs() -> std::io::Result<()> {
    if !common::git_available() {
        return Ok(());
    }

    let dir = tempdir()?;
    let repo = dir.path().join("repo");
    let config = dir.path().join("empty.toml");
    fs::write(&config, "")?;
    let src_dir = repo.join("src");
    fs::create_dir_all(&src_dir)?;
    common::try_init_git_repo(&repo)?;
    fs::write(src_dir.join("lib.rs"), "fn a() {}\n")?;
    common::try_git_add_commit(&repo, "initial")?;
    fs::write(src_dir.join("lib.rs"), "fn a() {}\nfn b() {}\n")?;
    common::try_git_add_commit(&repo, "add b")?;

    isolated_diff(&repo, &config)
        .args(["diff", "HEAD~1", "HEAD"])
        .assert()
        .success()
        .stdout(predicate::str::contains("## Diff:"))
        .stdout(predicate::str::contains("Rust"));
    Ok(())
}

#[cfg(feature = "git")]
mod diff_stdout_contract {
    use super::*;
    use anyhow::{Context, Result, ensure};
    use std::path::{Path, PathBuf};
    use std::process::Output;
    use tempfile::TempDir;

    const OLD_RUST: &str = "pub fn baseline() {}\n";
    const NEW_RUST: &str = "pub fn baseline() {}\npub fn added() {}\n";
    const OLD_PYTHON: &str = "def answer():\n    return 1\n";
    const NEW_PYTHON: &str = "def answer():\n    return 1\n\ndef added():\n    return 2\n";

    struct Fixture {
        dir: TempDir,
        repo: PathBuf,
        empty_config: PathBuf,
    }

    impl Fixture {
        fn new() -> Result<Self> {
            let dir = tempdir()?;
            let repo = dir.path().join("repo");
            fs::create_dir(&repo)?;
            let empty_config = dir.path().join("empty-config");
            fs::write(&empty_config, "")?;
            let fixture = Self {
                dir,
                repo,
                empty_config,
            };
            // Every setup command must succeed; missing Git is a setup failure,
            // not a silently skipped stdout regression.
            fixture.git(&["init", "-q", "--template="])?;
            fixture.git(&["config", "user.name", "Tokmd Diff Test"])?;
            fixture.git(&["config", "user.email", "diff-test@example.invalid"])?;
            fixture.git(&["config", "commit.gpgsign", "false"])?;
            fixture.git(&["config", "core.autocrlf", "false"])?;
            write_sources(&fixture.repo, OLD_RUST, OLD_PYTHON)?;
            fixture.git(&["add", "--", "lib.rs", "app.py"])?;
            fixture.git(&["commit", "-qm", "baseline"])?;
            write_sources(&fixture.repo, NEW_RUST, NEW_PYTHON)?;
            fixture.git(&["add", "--", "lib.rs", "app.py"])?;
            fixture.git(&["commit", "-qm", "add Rust and Python functions"])?;
            Ok(fixture)
        }

        fn git(&self, args: &[&str]) -> Result<Output> {
            let mut command = tokmd_git::git_cmd();
            command.current_dir(&self.repo).args(args);
            // Ignore caller identity, helper, config and repository overrides.
            // The subprocess still uses the fixture's local Git configuration.
            for (name, _) in std::env::vars_os() {
                if name.to_string_lossy().starts_with("GIT_") {
                    command.env_remove(name);
                }
            }
            command
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_SYSTEM", &self.empty_config)
                .env("GIT_CONFIG_GLOBAL", &self.empty_config)
                .env("XDG_CONFIG_HOME", self.repo.join(".git/xdg"))
                .env("LC_ALL", "C");
            let output = command
                .output()
                .with_context(|| format!("failed to run fixture git {args:?}"))?;
            ensure!(output.status.success(), "fixture git {args:?}: {output:?}");
            Ok(output)
        }

        fn tokmd(&self) -> Command {
            super::isolated_diff(&self.repo, &self.empty_config)
        }

        fn worktrees(&self) -> Result<Vec<u8>> {
            Ok(self.git(&["worktree", "list", "--porcelain"])?.stdout)
        }

        fn ensure_worktrees_unchanged(&self, before: &[u8]) -> Result<()> {
            let after = self.worktrees()?;
            ensure!(
                after == before,
                "diff left worktree state behind: before={}, after={}",
                String::from_utf8_lossy(before),
                String::from_utf8_lossy(&after)
            );
            Ok(())
        }

        fn save_lang_receipt(&self, name: &str, rust: &str, python: &str) -> Result<PathBuf> {
            let source = self.dir.path().join(name);
            fs::create_dir(&source)?;
            write_sources(&source, rust, python)?;
            let output = self
                .tokmd()
                .arg("lang")
                .arg(&source)
                .args(["--format", "json"])
                .output()?;
            ensure!(output.status.success(), "lang control failed: {output:?}");
            let _: tokmd_types::LangReceipt = serde_json::from_slice(&output.stdout)
                .context("lang control must produce a complete receipt")?;
            let receipt = self.dir.path().join(format!("{name}-lang.json"));
            fs::write(&receipt, output.stdout)?;
            Ok(receipt)
        }
    }

    fn write_sources(dir: &Path, rust: &str, python: &str) -> Result<()> {
        fs::write(dir.join("lib.rs"), rust)?;
        fs::write(dir.join("app.py"), python)?;
        Ok(())
    }

    fn complete_json_receipt(output: &Output) -> Result<tokmd_types::DiffReceipt> {
        ensure!(output.status.success(), "diff failed: {output:?}");
        serde_json::from_slice(&output.stdout).with_context(|| {
            format!(
                "complete stdout must be one JSON DiffReceipt; stdout={}, stderr={}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
        })
    }

    fn ensure_receipt(receipt: &tokmd_types::DiffReceipt, from: &str, to: &str) -> Result<()> {
        ensure!(
            receipt.schema_version == 2
                && receipt.mode == "diff"
                && receipt.tool.name == "tokmd"
                && receipt.tool.version == env!("CARGO_PKG_VERSION")
                && receipt.generated_at_ms > 0
                && receipt.from_source == from
                && receipt.to_source == to,
            "diff metadata changed: {receipt:?}"
        );
        ensure!(
            receipt.diff_rows.len() == 2,
            "expected both changed languages"
        );
        for (lang, old_code, new_code, old_lines, new_lines) in
            [("Rust", 1, 2, 1, 2), ("Python", 2, 4, 2, 5)]
        {
            let row = receipt
                .diff_rows
                .iter()
                .find(|row| row.lang == lang)
                .with_context(|| format!("missing {lang} diff row: {receipt:?}"))?;
            ensure!(
                (row.old_code, row.new_code, row.delta_code)
                    == (old_code, new_code, new_code as i64 - old_code as i64)
                    && (row.old_lines, row.new_lines, row.delta_lines)
                        == (old_lines, new_lines, new_lines as i64 - old_lines as i64)
                    && (row.old_files, row.new_files, row.delta_files) == (1, 1, 0),
                "unexpected {lang} source delta: {row:?}"
            );
        }
        let totals = &receipt.totals;
        ensure!(
            (
                totals.old_code,
                totals.new_code,
                totals.delta_code,
                totals.old_lines,
                totals.new_lines,
                totals.delta_lines,
                totals.old_files,
                totals.new_files,
                totals.delta_files,
            ) == (3, 6, 3, 3, 7, 4, 2, 2, 0),
            "unexpected source totals: {totals:?}"
        );
        Ok(())
    }

    #[test]
    fn git_json_stdout_is_one_complete_receipt() -> Result<()> {
        let fixture = Fixture::new()?;
        let before = fixture.worktrees()?;
        let output = fixture
            .tokmd()
            .args(["diff", "HEAD~1", "HEAD", "--format", "json"])
            .output()?;
        fixture.ensure_worktrees_unchanged(&before)?;
        let receipt = complete_json_receipt(&output)?;
        ensure_receipt(&receipt, "HEAD~1", "HEAD")
    }

    #[test]
    fn dotted_refs_resolve_as_git_revisions() -> Result<()> {
        let fixture = Fixture::new()?;
        fixture.git(&["tag", "v1.0.0", "HEAD~1"])?;
        fixture.git(&["branch", "release/1.1", "HEAD"])?;
        // A regular file at a prefix cannot contain the selected operand.
        fs::write(fixture.repo.join("release"), "local release notes")?;
        // `git tag` refuses a leading dash, but a fetched ref can still have one.
        fixture.git(&["update-ref", "refs/tags/--force.1", "HEAD"])?;
        let before = fixture.worktrees()?;
        for to in ["HEAD", "release/1.1", "--force.1"] {
            let output = fixture
                .tokmd()
                .args(["diff", "--format", "json", "--", "v1.0.0", to])
                .output()?;
            fixture.ensure_worktrees_unchanged(&before)?;
            let receipt = complete_json_receipt(&output)?;
            ensure_receipt(&receipt, "v1.0.0", to)?;
        }
        Ok(())
    }

    #[test]
    fn dotted_ref_never_overrides_a_selected_receipt() -> Result<()> {
        let fixture = Fixture::new()?;
        fixture.git(&["branch", "old.json", "HEAD"])?;
        let before = fixture.worktrees()?;
        // The branch points at the new code. Only the saved receipt has the old rows.
        let path = fixture.repo.join("old.json");
        fs::copy(
            fixture.save_lang_receipt("saved", OLD_RUST, OLD_PYTHON)?,
            &path,
        )?;
        let output = fixture
            .tokmd()
            .args([
                "diff", "--from", "old.json", "--to", "HEAD", "--format", "json",
            ])
            .output()?;
        fixture.ensure_worktrees_unchanged(&before)?;
        ensure_receipt(&complete_json_receipt(&output)?, "old.json", "HEAD")?;

        fs::write(&path, "{")?;
        ensure_rejected_receipt(&fixture, "old.json", &before, "old.json")
    }

    #[test]
    #[cfg(unix)]
    fn dotted_ref_never_overrides_a_dangling_receipt_link() -> Result<()> {
        let fixture = Fixture::new()?;
        fixture.git(&["branch", "old.json", "HEAD~1"])?;
        let before = fixture.worktrees()?;
        std::os::unix::fs::symlink("gone.json", fixture.repo.join("old.json"))?;
        ensure_rejected_receipt(&fixture, "old.json", &before, "old.json")
    }

    #[test]
    #[cfg(unix)]
    fn dotted_ref_does_not_hide_a_path_inspection_error() -> Result<()> {
        let fixture = Fixture::new()?;
        fixture.git(&["branch", "loop/old.json", "HEAD~1"])?;
        let before = fixture.worktrees()?;
        std::os::unix::fs::symlink("loop", fixture.repo.join("loop"))?;
        ensure_rejected_receipt(&fixture, "loop/old.json", &before, "Failed to inspect")
    }

    #[test]
    fn dotted_ref_never_overrides_a_withdrawn_receipt() -> Result<()> {
        let fixture = Fixture::new()?;
        fixture.git(&["branch", "run/receipt.json", "HEAD~1"])?;
        let before = fixture.worktrees()?;
        fs::create_dir_all(fixture.repo.join("run/.tokmd-bundle-stage"))?;
        ensure_rejected_receipt(&fixture, "run/receipt.json", &before, ".tokmd-bundle-stage")
    }

    fn ensure_rejected_receipt(
        fixture: &Fixture,
        operand: &str,
        before: &[u8],
        expected: &str,
    ) -> Result<()> {
        let output = fixture
            .tokmd()
            .args(["diff", operand, "HEAD", "--format", "json"])
            .output()?;
        fixture.ensure_worktrees_unchanged(before)?;
        let stderr = std::str::from_utf8(&output.stderr)?;
        ensure!(
            output.status.code() == Some(1)
                && output.stdout.is_empty()
                && stderr.contains(operand)
                && stderr.contains(expected)
                && !stderr.contains("Preparing worktree"),
            "selected receipt failure must not fall back to Git: {output:?}"
        );
        Ok(())
    }

    // Windows forbids a colon in a filename, and every platform limits the
    // length of one. Such text cannot name a receipt, but Git accepts it.
    #[test]
    fn revisions_that_are_not_legal_filenames_reach_git() -> Result<()> {
        let fixture = Fixture::new()?;
        let before = fixture.worktrees()?;
        let long = format!("HEAD{}", "~0".repeat(150));
        for (from, to) in [
            ("HEAD~1", long.as_str()),
            (":/baseline", "HEAD"),
            ("HEAD@{2001-01-01 00:00:00}", "HEAD"),
        ] {
            let output = fixture
                .tokmd()
                .args(["diff", "--format", "json", from, to])
                .output()?;
            fixture.ensure_worktrees_unchanged(&before)?;
            ensure_receipt(&complete_json_receipt(&output)?, from, to)?;
        }

        // A name that cannot exist is still a missing path, not a revision,
        // when the caller marks it as a path.
        let path = format!("./{long}");
        let output = fixture.tokmd().args(["diff", &path, "HEAD"]).output()?;
        fixture.ensure_worktrees_unchanged(&before)?;
        let stderr = std::str::from_utf8(&output.stderr)?;
        ensure!(
            output.status.code() == Some(1)
                && output.stdout.is_empty()
                && stderr.contains("path does not exist"),
            "expected a missing-path error: {output:?}"
        );
        Ok(())
    }

    #[test]
    fn unresolved_dotted_inputs_stay_missing_paths() -> Result<()> {
        let fixture = Fixture::new()?;
        fixture.git(&["tag", "v1.0.0", "HEAD~1"])?;
        let before = fixture.worktrees()?;
        let outside = tempdir()?;
        // Explicitly relative inputs never name a revision, and outside a
        // repository the repository precondition must not replace the error.
        for (dir, input) in [
            (fixture.repo.as_path(), "missing.json"),
            (fixture.repo.as_path(), "v9.9.9"),
            (fixture.repo.as_path(), "./v1.0.0"),
            (outside.path(), "missing.json"),
            (outside.path(), "v1.0.0"),
        ] {
            let output = fixture
                .tokmd()
                .current_dir(dir)
                .args(["diff", input, "HEAD"])
                .output()?;
            let stderr = std::str::from_utf8(&output.stderr)?;
            ensure!(
                output.status.code() == Some(1)
                    && output.stdout.is_empty()
                    && stderr.contains(&format!(
                        "invalid reference or path '{input}': path does not exist"
                    ))
                    && stderr.contains("ensure they both exist locally")
                    && stderr.contains("ensure the branch, tag, or commit exists")
                    && !stderr.contains("not inside a git repository"),
                "expected a missing-path error for {input}: {output:?}"
            );
        }
        fixture.ensure_worktrees_unchanged(&before)
    }

    #[test]
    fn git_markdown_stdout_starts_with_report() -> Result<()> {
        let fixture = Fixture::new()?;
        let before = fixture.worktrees()?;
        let output = fixture
            .tokmd()
            .args(["diff", "HEAD~1", "HEAD", "--color", "never"])
            .output()?;
        fixture.ensure_worktrees_unchanged(&before)?;
        ensure!(output.status.success(), "diff failed: {output:?}");
        let stdout = std::str::from_utf8(&output.stdout)?;
        ensure!(
            stdout.starts_with("## Diff: HEAD~1 → HEAD\n"),
            "Markdown must start with the report: {stdout}"
        );
        ensure!(
            stdout.contains("Rust")
                && stdout.contains("Python")
                && !stdout.contains("HEAD is now at")
                && !stdout.contains("Preparing worktree"),
            "Markdown contains worktree chatter or lost a language: {stdout}"
        );
        Ok(())
    }

    #[test]
    fn missing_second_ref_has_empty_stdout_and_same_argv_recovers() -> Result<()> {
        let fixture = Fixture::new()?;
        let before = fixture.worktrees()?;
        let args = ["diff", "HEAD~1", "recover-local", "--format", "json"];
        let failure = fixture.tokmd().args(args).output()?;
        fixture.ensure_worktrees_unchanged(&before)?;
        let stderr = std::str::from_utf8(&failure.stderr)?;
        ensure!(
            failure.status.code() == Some(1),
            "expected diff runtime error exit 1: {failure:?}"
        );
        ensure!(
            failure.stdout.is_empty(),
            "failed second ref must not leave first-ref output: {}",
            String::from_utf8_lossy(&failure.stdout)
        );
        ensure!(
            stderr.contains("Failed to load diff source 'recover-local'")
                && stderr.contains("invalid reference: recover-local")
                && stderr.contains("ensure the branch, tag, or commit exists"),
            "missing selected ref, Git cause, or recovery hint: {stderr}"
        );

        fixture.git(&["branch", "recover-local", "HEAD"])?;
        let retry = fixture.tokmd().args(args).output()?;
        fixture.ensure_worktrees_unchanged(&before)?;
        let receipt = complete_json_receipt(&retry)?;
        ensure_receipt(&receipt, "HEAD~1", "recover-local")
    }

    #[test]
    fn saved_lang_receipts_keep_json_stdout_contract() -> Result<()> {
        let fixture = Fixture::new()?;
        let from = fixture.save_lang_receipt("old", OLD_RUST, OLD_PYTHON)?;
        let to = fixture.save_lang_receipt("new", NEW_RUST, NEW_PYTHON)?;
        let before = fixture.worktrees()?;
        let output = fixture
            .tokmd()
            .args(["diff", "--from"])
            .arg(&from)
            .arg("--to")
            .arg(&to)
            .args(["--format", "json"])
            .output()?;
        fixture.ensure_worktrees_unchanged(&before)?;
        let receipt = complete_json_receipt(&output)?;
        ensure_receipt(
            &receipt,
            from.to_str().context("non-UTF-8 receipt fixture path")?,
            to.to_str().context("non-UTF-8 receipt fixture path")?,
        )
    }
}
