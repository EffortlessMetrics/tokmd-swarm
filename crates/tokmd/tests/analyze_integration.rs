#![cfg(feature = "analysis")]

mod common;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    // Point to hermetic copy of test fixtures with .git/ marker
    cmd.current_dir(common::fixture_root());
    cmd
}

#[test]
fn analyze_receipt_preset_json_smoke() {
    let output = tokmd_cmd()
        .arg("analyze")
        .arg(".")
        .arg("--preset")
        .arg("receipt")
        .arg("--format")
        .arg("json")
        .output()
        .expect("failed to execute tokmd analyze");

    assert!(
        output.status.success(),
        "tokmd analyze failed: {:?}",
        output.status
    );

    let stdout = String::from_utf8(output.stdout).expect("invalid UTF-8");
    let json: Value = serde_json::from_str(&stdout).expect("invalid JSON output");

    assert_eq!(json["mode"], "analysis");
    assert_eq!(json["schema_version"], 9);
    assert!(json["generated_at_ms"].is_number());

    // A couple of stable "shape" checks
    assert!(json.get("source").is_some());
    assert!(json.get("args").is_some());
}

#[test]
fn analyze_duplicate_scans_only_compare_whole_files_within_the_budget() -> anyhow::Result<()> {
    use anyhow::Context;

    let dir = tempdir()?;
    let source: String = (0..24)
        .map(|i| format!("pub fn f_{i}() -> usize {{ {i} }}\n"))
        .collect();
    let bytes = source.len() as u64;
    for path in ["c.rs", "a.rs", "b.rs"] {
        std::fs::write(dir.path().join(path), &source)?;
    }
    for (total, per_file, file_cap, analyzed, pairs) in [
        (0, bytes * 2, 3, 0, 0),
        (2 * bytes - 1, bytes * 2, 3, 1, 0),
        (2 * bytes, bytes, 3, 2, 1),
        (3 * bytes, bytes - 1, 3, 0, 0),
        (3 * bytes, bytes, 3, 3, 3),
        (3 * bytes, bytes, 0, 0, 0),
        (3 * bytes, bytes, 2, 2, 1),
    ] {
        let stdout = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(dir.path())
            .args([
                "--no-progress",
                "--config",
                "none",
                "analyze",
                ".",
                "--preset",
                "deep",
                "--format",
                "json",
                "--no-git",
                "--near-dup",
                "--max-bytes",
            ])
            .arg(total.to_string())
            .arg("--max-file-bytes")
            .arg(per_file.to_string())
            .arg("--max-files")
            .arg(file_cap.to_string())
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        let receipt: Value = serde_json::from_slice(&stdout)?;
        let groups = receipt
            .pointer("/dup/groups")
            .and_then(Value::as_array)
            .context("exact groups")?;
        assert_eq!(
            groups.len(),
            usize::from(pairs > 0),
            "total {total} per file {per_file}"
        );
        if pairs == 1 {
            assert_eq!(
                receipt.pointer("/dup/groups/0/files"),
                Some(&serde_json::json!(["a.rs", "b.rs"]))
            );
        }
        if analyzed == 3 {
            assert_eq!(
                receipt
                    .pointer("/dup/density/wasted_pct_of_codebase")
                    .and_then(Value::as_f64),
                Some(0.6667)
            );
            assert_eq!(
                receipt
                    .pointer("/dup/density/by_module/0/module_bytes")
                    .and_then(Value::as_u64),
                Some(3 * bytes)
            );
        }
        let near = receipt.pointer("/dup/near").context("near duplicates")?;
        assert_eq!(
            near.get("pairs").and_then(Value::as_array).map(Vec::len),
            Some(pairs)
        );
        assert_eq!(
            near.get("files_analyzed").and_then(Value::as_u64),
            Some(analyzed)
        );
        assert_eq!(
            near.pointer("/stats/bytes_processed")
                .and_then(Value::as_u64),
            Some(bytes * analyzed)
        );
        if total < 3 * bytes {
            let warnings = receipt
                .get("warnings")
                .and_then(Value::as_array)
                .context("warnings")?;
            assert!(
                warnings
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|s| s.contains("duplicate") && s.contains("max_bytes"))
            );
        }
    }
    Ok(())
}

#[test]
fn duplicate_receipts_distinguish_empty_limits_from_non_text() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("sample.rs");
    for (bytes, cap, reason) in [
        (b"".as_slice(), "0", "max_file_bytes=0"),
        (b"fn f() {}\0", "100", "non-text"),
    ] {
        std::fs::write(&path, bytes)?;
        let result = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(dir.path())
            .args([
                "--no-progress",
                "--config",
                "none",
                "analyze",
                ".",
                "--preset",
                "receipt",
                "--format",
                "json",
                "--no-git",
                "--near-dup",
                "--max-file-bytes",
                cap,
            ])
            .assert()
            .success();
        let receipt: Value = serde_json::from_slice(&result.get_output().stdout)?;
        assert_eq!(
            receipt
                .pointer("/dup/near/files_analyzed")
                .and_then(Value::as_u64),
            Some(0)
        );
        assert_eq!(
            receipt
                .pointer("/dup/near/files_skipped")
                .and_then(Value::as_u64),
            Some(1)
        );
        assert_eq!(
            receipt
                .pointer("/dup/near/stats/bytes_processed")
                .and_then(Value::as_u64),
            Some(bytes.len() as u64)
        );
        assert!(
            receipt
                .get("warnings")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|message| message.contains(reason)),
            "{receipt}"
        );
    }
    Ok(())
}

#[test]
fn run_analysis_keeps_the_full_export_when_ranking_ten_files() -> anyhow::Result<()> {
    use anyhow::Context;
    use std::fs;

    let dir = tempdir()?;
    let source = dir.path().join("src");
    fs::create_dir(&source)?;
    for lines in 1..=12 {
        fs::write(
            source.join(format!("file{lines:02}.rs")),
            "const _: usize = 1;\n".repeat(lines),
        )?;
    }

    Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(dir.path())
        .args([
            "--no-progress",
            "--config",
            "none",
            "run",
            "src",
            "--analysis",
            "receipt",
            "--output-dir",
            "artifacts",
        ])
        .assert()
        .success();

    let artifacts = dir.path().join("artifacts");
    let export = fs::read_to_string(artifacts.join("export.jsonl"))?;
    let rows: Vec<tokmd_types::FileRow> = export
        .lines()
        .skip(1) // export metadata
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    assert_eq!(rows.len(), 12);
    assert_eq!(rows.iter().map(|row| row.code).sum::<usize>(), 78);

    let analysis: tokmd_analysis_types::AnalysisReceipt =
        serde_json::from_slice(&fs::read(artifacts.join("analysis.json"))?)?;
    let derived = analysis.derived.context("missing derived inventory")?;
    assert_eq!(derived.totals.files, 12);
    assert_eq!(derived.totals.code, 78);
    assert_eq!(derived.top.largest_lines.len(), 10);
    for (row, lines) in derived.top.largest_lines.iter().zip((3..=12).rev()) {
        assert_eq!(row.path, format!("src/file{lines:02}.rs"));
        assert_eq!(row.lines, lines);
    }
    Ok(())
}

#[test]
fn analyze_help_lists_bun_ub_preset() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .arg("analyze")
        .arg("--help")
        .output()
        .context("failed to execute tokmd analyze --help")?;

    assert!(
        output.status.success(),
        "tokmd analyze --help failed: {:?}",
        output.status
    );
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    assert!(
        stdout.contains("bun-ub"),
        "help should list bun-ub as an analyze preset:\n{stdout}"
    );

    Ok(())
}

#[test]
fn analyze_marks_default_capped_complexity_as_partial() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let dir = tempdir().context("should create temp dir")?;
    let src_dir = dir.path().join("src");
    std::fs::create_dir_all(&src_dir).context("create src dir")?;
    std::fs::create_dir_all(dir.path().join(".git")).context("create .git marker")?;

    let mut source =
        String::from("pub fn early_branch(x: i32) -> i32 { if x > 0 { x } else { 0 } }\n");
    source
        .push_str(&"// filler keeps the file over the default complexity byte cap\n".repeat(3000));
    std::fs::write(src_dir.join("large.rs"), source).context("write large Rust source")?;

    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(dir.path())
        .arg("--no-progress")
        .arg("analyze")
        .arg("src/large.rs")
        .arg("--preset")
        .arg("receipt")
        .arg("--format")
        .arg("json")
        .arg("--no-git")
        .output()
        .context("failed to execute tokmd analyze")?;

    assert!(
        output.status.success(),
        "tokmd analyze failed: {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(&output.stdout).context("invalid JSON output")?;
    assert_eq!(json["status"], "partial");
    let warnings = json
        .get("warnings")
        .context("missing warnings")?
        .as_array()
        .context("warnings array")?;
    assert!(
        warnings.iter().any(|warning| {
            warning
                .as_str()
                .is_some_and(|text| text.contains("complexity scan bounded"))
        }),
        "{warnings:?}"
    );

    Ok(())
}

#[test]
fn analyze_health_scoped_directory_does_not_scan_unrelated_todos() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let dir = tempdir().context("should create temp dir")?;
    let src_dir = dir.path().join("src");
    let test_dir = dir.path().join("test");
    std::fs::create_dir_all(&src_dir).context("create src dir")?;
    std::fs::create_dir_all(&test_dir).context("create test dir")?;
    std::fs::create_dir_all(dir.path().join(".git")).context("create .git marker")?;
    std::fs::write(src_dir.join("main.rs"), "pub const X: i32 = 1;\n").context("write src file")?;
    std::fs::write(
        test_dir.join("leak.rs"),
        "// TODO unrelated one\n// TODO unrelated two\npub const Y: i32 = 1;\n",
    )
    .context("write unrelated file")?;

    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(dir.path())
        .arg("--no-progress")
        .arg("analyze")
        .arg("src")
        .arg("--preset")
        .arg("health")
        .arg("--format")
        .arg("json")
        .arg("--no-git")
        .output()
        .context("failed to execute tokmd analyze")?;

    assert!(
        output.status.success(),
        "tokmd analyze failed: {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("invalid JSON output")?;

    assert_eq!(json["status"], "complete");
    assert_eq!(json["derived"]["todo"]["total"].as_u64(), Some(0));
    assert_eq!(json["derived"]["totals"]["files"].as_u64(), Some(1));

    Ok(())
}

#[test]
fn analyze_limited_health_receipt_is_independent_of_input_order() -> anyhow::Result<()> {
    use anyhow::Context;

    let dir = tempdir()?;
    std::fs::create_dir_all(dir.path().join(".git"))?;
    // Create the larger path first so directory creation order differs from
    // the canonical selection order as well as the reversed CLI input order.
    for (directory, name, text) in [
        ("z", "last.rs", "// TODO last\npub fn last() {}\n"),
        (
            "a",
            "first.rs",
            "// TODO first\n// TODO second\npub fn first() {}\n",
        ),
    ] {
        let directory = dir.path().join(directory);
        std::fs::create_dir_all(&directory)?;
        std::fs::write(directory.join(name), text)?;
    }

    let mut expected = None;
    for inputs in [["a", "z"], ["z", "a"]] {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(dir.path())
            .args(["--no-progress", "analyze"])
            .args(inputs)
            .args([
                "--preset",
                "health",
                "--format",
                "json",
                "--no-git",
                "--max-files",
                "1",
            ])
            .output()?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut receipt: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(receipt["source"]["inputs"], serde_json::json!(inputs));
        assert!(receipt["generated_at_ms"].is_number());
        assert_eq!(receipt["derived"]["totals"]["files"], 2);
        assert_eq!(receipt["derived"]["todo"]["total"], 2);

        // Generation time and the caller's ordered input provenance are
        // legitimate differences; compare every other receipt field.
        receipt
            .as_object_mut()
            .context("analysis receipt should be an object")?
            .remove("generated_at_ms");
        *receipt
            .pointer_mut("/source/inputs")
            .context("source inputs should be present")? = serde_json::json!(["a", "z"]);
        match &expected {
            None => expected = Some(receipt),
            Some(expected) => assert_eq!(expected, &receipt),
        }
    }
    Ok(())
}

#[test]
fn analyze_health_skips_dangling_symlink_without_partial_status() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let dir = tempdir().context("should create temp dir")?;
    let src_dir = dir.path().join("src");
    let fixture_dir = dir.path().join("test").join("fixtures");
    std::fs::create_dir_all(&src_dir).context("create src dir")?;
    std::fs::create_dir_all(&fixture_dir).context("create fixture dir")?;
    std::fs::create_dir_all(dir.path().join(".git")).context("create .git marker")?;
    std::fs::write(src_dir.join("main.rs"), "pub const X: i32 = 1;\n").context("write src file")?;

    let missing_target = fixture_dir.join("missing-target.rs");
    let dangling_link = fixture_dir.join("broken-link.rs");
    if let Err(err) = create_file_symlink(&missing_target, &dangling_link) {
        // Windows may require the Create symbolic links privilege.
        if cfg!(windows) && err.raw_os_error() == Some(1314) {
            eprintln!("symlink fixture unavailable: {err}");
            return Ok(());
        }
        return Err(err).context("create dangling symlink");
    }

    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(dir.path())
        .arg("--no-progress")
        .arg("analyze")
        .arg(".")
        .arg("--preset")
        .arg("health")
        .arg("--format")
        .arg("json")
        .arg("--no-git")
        .output()
        .context("failed to execute tokmd analyze")?;

    assert!(
        output.status.success(),
        "tokmd analyze failed: {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("invalid JSON output")?;

    assert_eq!(json["status"], "complete");
    assert!(
        json["warnings"].as_array().is_some_and(Vec::is_empty),
        "dangling symlink should not create analysis warnings: {:?}",
        json["warnings"]
    );

    Ok(())
}

fn expect_effort_git_requirement(output: &std::process::Output) -> anyhow::Result<()> {
    let stderr = std::str::from_utf8(&output.stderr)?;
    assert!(!output.status.success(), "effort refs require Git support");
    assert!(output.stdout.is_empty(), "unexpected receipt: {output:?}");
    assert!(
        stderr.contains("effort delta skipped: delta estimation requires the tokmd-git feature"),
        "unexpected diagnostic: {stderr}"
    );
    Ok(())
}

#[test]
fn analyze_effort_bad_base_ref_fails_with_ref_name() -> anyhow::Result<()> {
    #[path = "support/receipt_cmd.rs"]
    mod receipt_cmd;
    use anyhow::Context as _;

    if cfg!(feature = "git") && !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = tempdir().context("should create temp dir")?;
    #[cfg(feature = "git")]
    common::try_init_git_repo(dir.path())?;
    std::fs::create_dir_all(dir.path().join("src")).context("create src dir")?;
    std::fs::write(dir.path().join("src/main.rs"), "pub const X: i32 = 1;\n")
        .context("write src file")?;
    #[cfg(feature = "git")]
    common::try_git_add_commit(dir.path(), "initial")?;

    let output = receipt_cmd::command(dir.path())
        .arg("analyze")
        .arg(".")
        .arg("--preset")
        .arg("estimate")
        .arg("--format")
        .arg("json")
        .arg("--effort-base-ref")
        .arg("nope-xyz-123")
        .arg("--effort-head-ref")
        .arg("HEAD")
        .output()
        .context("failed to execute tokmd analyze")?;

    if !cfg!(feature = "git") {
        return expect_effort_git_requirement(&output);
    }

    assert!(
        !output.status.success(),
        "bad effort ref should fail instead of writing a generic receipt"
    );
    let stderr = String::from_utf8(output.stderr).context("invalid UTF-8")?;
    assert!(
        stderr.contains("could not resolve ref 'nope-xyz-123'"),
        "stderr should name the unresolved ref, got: {stderr}"
    );
    Ok(())
}

#[test]
fn analyze_effort_valid_refs_emit_delta() -> anyhow::Result<()> {
    #[path = "support/receipt_cmd.rs"]
    mod receipt_cmd;
    use anyhow::Context as _;

    if cfg!(feature = "git") && !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = tempdir().context("should create temp dir")?;
    #[cfg(feature = "git")]
    common::try_init_git_repo(dir.path())?;
    std::fs::create_dir_all(dir.path().join("src")).context("create src dir")?;
    let file = dir.path().join("src/main.rs");
    std::fs::write(&file, "pub const X: i32 = 1;\n").context("write initial file")?;
    #[cfg(feature = "git")]
    common::try_git_add_commit(dir.path(), "initial")?;
    std::fs::write(&file, "pub const X: i32 = 1;\npub const Y: i32 = 2;\n")
        .context("write changed file")?;
    #[cfg(feature = "git")]
    common::try_git_add_commit(dir.path(), "change")?;

    let output = receipt_cmd::command(dir.path())
        .arg("analyze")
        .arg(".")
        .arg("--preset")
        .arg("estimate")
        .arg("--format")
        .arg("json")
        .arg("--effort-base-ref")
        .arg("HEAD~1")
        .arg("--effort-head-ref")
        .arg("HEAD")
        .output()
        .context("failed to execute tokmd analyze")?;

    if !cfg!(feature = "git") {
        return expect_effort_git_requirement(&output);
    }

    assert!(
        output.status.success(),
        "valid effort refs should succeed: {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("invalid JSON output")?;
    let delta = json
        .pointer("/effort/delta")
        .and_then(Value::as_object)
        .context("effort delta should be present")?;

    assert_eq!(delta.get("base").and_then(Value::as_str), Some("HEAD~1"));
    assert_eq!(delta.get("head").and_then(Value::as_str), Some("HEAD"));
    assert_eq!(
        delta.get("files_changed").and_then(Value::as_u64),
        Some(1),
        "{delta:?}"
    );
    Ok(())
}

#[test]
fn analyze_bun_ub_valid_refs_emit_scoped_review_packet() -> anyhow::Result<()> {
    #[path = "support/receipt_cmd.rs"]
    mod receipt_cmd;
    use anyhow::Context as _;

    if cfg!(feature = "git") && !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = tempdir().context("should create temp dir")?;
    #[cfg(feature = "git")]
    common::try_init_git_repo(dir.path())?;
    let src_dir = dir.path().join("src");
    let test_dir = dir.path().join("test");
    std::fs::create_dir_all(&src_dir).context("create src dir")?;
    std::fs::create_dir_all(&test_dir).context("create test dir")?;
    let file = src_dir.join("main.rs");
    std::fs::write(
        &file,
        "use std::ffi::c_void;\npub unsafe fn native(value: *mut c_void) -> bool { !value.is_null() }\n",
    )
    .context("write initial file")?;
    std::fs::write(test_dir.join("leak.rs"), "pub const UNRELATED: i32 = 1;\n")
        .context("write unrelated file")?;
    #[cfg(feature = "git")]
    common::try_git_add_commit(dir.path(), "initial")?;
    std::fs::write(
        &file,
        "use std::ffi::c_void;\npub unsafe fn native(value: *mut c_void) -> bool { !value.is_null() }\npub fn boundary_name() -> &'static str { \"bun\" }\n",
    )
    .context("write changed file")?;
    #[cfg(feature = "git")]
    common::try_git_add_commit(dir.path(), "change")?;

    let output = receipt_cmd::command(dir.path())
        .arg("analyze")
        .arg("src")
        .arg("--preset")
        .arg("bun-ub")
        .arg("--format")
        .arg("json")
        .arg("--effort-base-ref")
        .arg("HEAD~1")
        .arg("--effort-head-ref")
        .arg("HEAD")
        .output()
        .context("failed to execute tokmd analyze")?;

    if !cfg!(feature = "git") {
        return expect_effort_git_requirement(&output);
    }

    assert!(
        output.status.success(),
        "bun-ub should accept valid refs: {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("invalid JSON output")?;
    assert_eq!(json["args"]["preset"].as_str(), Some("bun-ub"));
    assert_eq!(json["source"]["inputs"], serde_json::json!(["src"]));
    assert_eq!(json["derived"]["totals"]["files"].as_u64(), Some(1));
    assert!(json["effort"]["delta"].is_object(), "effort delta missing");
    assert!(json["imports"].is_object(), "imports signal missing");
    assert!(json["dup"].is_object(), "duplication signal missing");
    assert!(json["complexity"].is_object(), "complexity signal missing");
    assert!(
        json["api_surface"].is_object(),
        "api surface signal missing"
    );
    for key in ["assets", "deps", "license", "fun"] {
        assert_eq!(
            json.get(key),
            Some(&Value::Null),
            "bun-ub should not enable {key}"
        );
    }
    Ok(())
}

#[test]
fn analyze_bun_ub_smoke_emits_scoped_json_and_markdown_artifacts() -> anyhow::Result<()> {
    #[path = "support/receipt_cmd.rs"]
    mod receipt_cmd;
    use anyhow::Context as _;

    if cfg!(feature = "git") && !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = tempdir().context("should create temp dir")?;
    #[cfg(feature = "git")]
    common::try_init_git_repo(dir.path())?;

    let runtime_api_dir = dir.path().join("src").join("runtime").join("api");
    let bindings_dir = dir.path().join("src").join("bun.js").join("bindings");
    let bun_api_dir = dir.path().join("src").join("bun.js").join("api");
    let fixture_dir = dir
        .path()
        .join("test")
        .join("cli")
        .join("install")
        .join("fixtures");
    std::fs::create_dir_all(&runtime_api_dir).context("create runtime api dir")?;
    std::fs::create_dir_all(&bindings_dir).context("create bindings dir")?;
    std::fs::create_dir_all(&bun_api_dir).context("create bun api dir")?;
    std::fs::create_dir_all(&fixture_dir).context("create fixture dir")?;

    let scoped_file = runtime_api_dir.join("MarkdownObject.rs");
    std::fs::write(
        &scoped_file,
        "use std::ffi::c_void;\n\npub unsafe extern \"C\" fn markdown_object(ptr: *mut c_void) -> bool {\n    !ptr.is_null()\n}\n",
    )
    .context("write scoped initial file")?;
    std::fs::write(
        bindings_dir.join("native.rs"),
        "pub unsafe extern \"C\" fn unrelated_binding() {}\n",
    )
    .context("write unrelated binding file")?;
    std::fs::write(
        bun_api_dir.join("api.rs"),
        "pub fn unrelated_api() -> &'static str { \"outside-scope\" }\n",
    )
    .context("write unrelated api file")?;
    #[cfg(feature = "git")]
    common::try_git_add_commit(dir.path(), "initial")?;

    std::fs::write(
        &scoped_file,
        "use std::ffi::c_void;\nuse std::ptr::NonNull;\n\npub unsafe extern \"C\" fn markdown_object(ptr: *mut c_void) -> bool {\n    NonNull::new(ptr).is_some()\n}\n\npub fn markdown_boundary_name() -> &'static str { \"bun-runtime-api\" }\n",
    )
    .context("write scoped changed file")?;
    #[cfg(feature = "git")]
    common::try_git_add_commit(dir.path(), "runtime api change")?;

    let missing_target = fixture_dir.join("missing-target.rs");
    let dangling_link = fixture_dir.join("broken-bun-fixture.rs");
    let dangling_link_created = create_file_symlink(&missing_target, &dangling_link).is_ok();

    let json_output = receipt_cmd::command(dir.path())
        .arg("analyze")
        .arg("src/runtime/api")
        .arg("--preset")
        .arg("bun-ub")
        .arg("--format")
        .arg("json")
        .arg("--effort-base-ref")
        .arg("HEAD~1")
        .arg("--effort-head-ref")
        .arg("HEAD")
        .output()
        .context("failed to execute tokmd analyze json")?;

    let md_output = receipt_cmd::command(dir.path())
        .arg("analyze")
        .arg("src/runtime/api")
        .arg("--preset")
        .arg("bun-ub")
        .arg("--format")
        .arg("md")
        .arg("--effort-base-ref")
        .arg("HEAD~1")
        .arg("--effort-head-ref")
        .arg("HEAD")
        .output()
        .context("failed to execute tokmd analyze md")?;

    if !cfg!(feature = "git") {
        expect_effort_git_requirement(&json_output)?;
        return expect_effort_git_requirement(&md_output);
    }

    assert!(
        json_output.status.success(),
        "bun-ub json smoke should succeed: {:?}\nstderr: {}",
        json_output.status,
        String::from_utf8_lossy(&json_output.stderr)
    );

    let json_stdout = String::from_utf8(json_output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&json_stdout).context("invalid JSON output")?;
    assert_eq!(json["status"], "complete");
    assert_eq!(json["args"]["preset"].as_str(), Some("bun-ub"));
    assert_eq!(
        json["source"]["inputs"],
        serde_json::json!(["src/runtime/api"])
    );
    assert_eq!(json["derived"]["totals"]["files"].as_u64(), Some(1));
    assert!(json["effort"]["delta"].is_object(), "effort delta missing");
    assert!(json["git"].is_object(), "git signal missing");
    assert!(json["predictive_churn"].is_object(), "churn signal missing");
    assert!(json["imports"].is_object(), "imports signal missing");
    assert!(json["complexity"].is_object(), "complexity signal missing");
    assert!(
        json["api_surface"].is_object(),
        "api surface signal missing"
    );

    let warnings_text = json
        .get("warnings")
        .and_then(Value::as_array)
        .context("warnings should be an array")?
        .iter()
        .map(|warning| warning.as_str().context("expected a warning string"))
        .collect::<anyhow::Result<Vec<_>>>()?
        .join("\n");
    assert!(
        !warnings_text.contains("test/cli/install")
            && !warnings_text.contains("broken-bun-fixture"),
        "unrelated dangling fixture leaked into warnings: {warnings_text}"
    );

    let json_text = serde_json::to_string(&json).context("serialize JSON")?;
    assert!(
        !json_text.contains("test/cli/install"),
        "json evidence should not mention unrelated fixture paths: {json_text}"
    );
    assert!(
        !json_text.contains("src/bun.js"),
        "json evidence should not mention sibling Bun paths outside requested scope: {json_text}"
    );
    assert!(
        json_text.contains("src/runtime/api"),
        "json evidence should name the scoped runtime API path: {json_text}"
    );

    assert!(
        md_output.status.success(),
        "bun-ub markdown smoke should succeed: {:?}\nstderr: {}",
        md_output.status,
        String::from_utf8_lossy(&md_output.stderr)
    );

    let md = String::from_utf8(md_output.stdout).context("invalid UTF-8")?;
    for section in [
        "Preset: `bun-ub`",
        "## Effort estimate",
        "### Delta",
        "## Top offenders",
        "### Doc density by language",
        "## Integrity",
    ] {
        assert!(
            md.contains(section),
            "markdown smoke missing section {section:?}:\n{md}"
        );
    }
    assert!(
        md.contains("src/runtime/api"),
        "markdown should name the scoped input path:\n{md}"
    );
    assert!(
        !md.contains("test/cli/install") && !md.contains("src/bun.js"),
        "markdown evidence should stay scoped; dangling link created: {dangling_link_created}\n{md}"
    );
    Ok(())
}

#[test]
fn analyze_writes_json_to_output_dir() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let dir = tempdir().context("should create temp dir")?;
    let out = dir.path();

    let output = tokmd_cmd()
        .arg("analyze")
        .arg(".")
        .arg("--preset")
        .arg("receipt")
        .arg("--format")
        .arg("json")
        .arg("--output-dir")
        .arg(out)
        .output()
        .context("failed to execute tokmd analyze")?;

    assert!(
        output.status.success(),
        "tokmd analyze failed: {:?}",
        output.status
    );

    let path = out.join("analysis.json");
    assert!(path.exists(), "expected analysis.json at {:?}", path);

    let content = std::fs::read_to_string(&path).context("failed to read analysis.json")?;
    let json: Value = serde_json::from_str(&content).context("analysis.json is not valid JSON")?;
    assert_eq!(json["mode"], "analysis");

    Ok(())
}

#[test]
fn analyze_explain_known_metric() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let output = tokmd_cmd()
        .arg("analyze")
        .arg("--explain")
        .arg("avg_cyclomatic")
        .output()
        .context("failed to execute tokmd analyze --explain")?;

    assert!(
        output.status.success(),
        "tokmd analyze --explain failed: {:?}",
        output.status
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    assert!(stdout.contains("avg_cyclomatic"));
    assert!(stdout.contains("complexity"));

    Ok(())
}

#[test]
fn analyze_explain_list() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let output = tokmd_cmd()
        .arg("analyze")
        .arg("--explain")
        .arg("list")
        .output()
        .context("failed to execute tokmd analyze --explain list")?;

    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    assert!(stdout.contains("Available metric/finding keys:"));
    assert!(stdout.contains("maintainability_index"));

    Ok(())
}

#[test]
fn analyze_explain_unknown_metric_fails() -> anyhow::Result<()> {
    use anyhow::Context as _;
    let output = tokmd_cmd()
        .arg("analyze")
        .arg("--explain")
        .arg("not_a_metric")
        .output()
        .context("failed to execute tokmd analyze --explain unknown")?;

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).context("invalid UTF-8")?;
    assert!(stderr.contains("Unknown metric/finding key"));
    assert!(stderr.contains("--explain list"));

    Ok(())
}

#[test]
fn analyze_fun_preset_returns_eco_label() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: a fixture repository with a small baseline code footprint
    // When: analyze is run with --preset fun and json output
    // Then: eco label metadata is present in the fun section
    let output = tokmd_cmd()
        .arg("analyze")
        .arg(".")
        .arg("--preset")
        .arg("fun")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd analyze")?;

    assert!(
        output.status.success(),
        "tokmd analyze failed: {:?}",
        output.status
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("analysis JSON output is invalid")?;

    let eco_label = json
        .get("fun")
        .context("missing fun")?
        .get("eco_label")
        .context("missing eco_label")?
        .as_object()
        .context("eco_label should be object")?;
    assert!(eco_label.get("label").is_some());
    assert!(eco_label.get("score").is_some());
    assert!(eco_label.get("notes").is_some());

    Ok(())
}

#[test]
fn analyze_topics_preset_returns_topic_cloud() -> anyhow::Result<()> {
    use anyhow::Context as _;
    // Given: the same fixture repository used by other analysis tests
    // When: analyze is run with --preset topics and json output
    // Then: topic-cloud payload is present and non-empty
    let output = tokmd_cmd()
        .arg("analyze")
        .arg(".")
        .arg("--preset")
        .arg("topics")
        .arg("--format")
        .arg("json")
        .output()
        .context("failed to execute tokmd analyze")?;

    assert!(
        output.status.success(),
        "tokmd analyze failed: {:?}",
        output.status
    );

    let stdout = String::from_utf8(output.stdout).context("invalid UTF-8")?;
    let json: Value = serde_json::from_str(&stdout).context("analysis JSON output is invalid")?;

    let topics = json
        .get("topics")
        .context("missing topics")?
        .as_object()
        .context("topics should be object")?;
    let per_module = topics
        .get("per_module")
        .and_then(Value::as_object)
        .context("topics.per_module should be object")?;
    assert!(!per_module.is_empty());

    let overall = topics
        .get("overall")
        .and_then(Value::as_array)
        .context("topics.overall should be array")?;
    assert!(!overall.is_empty());

    Ok(())
}

#[cfg(unix)]
fn create_file_symlink(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(src, dst)
}

#[cfg(windows)]
fn create_file_symlink(src: &std::path::Path, dst: &std::path::Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(src, dst)
}

// Raw names require a filesystem that accepts non-UTF-8 components.
#[cfg(all(unix, not(target_vendor = "apple"), feature = "walk"))]
#[test]
fn supply_preserves_asset_identities_and_reports_unrepresentable_native_names() -> anyhow::Result<()>
{
    use anyhow::Context;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempdir()?;
    let root = dir.path();
    std::fs::create_dir(root.join("literal"))?;
    std::fs::write(root.join("literal/logo.png"), [1; 5])?;
    std::fs::write(root.join(r"literal\logo.png"), [2; 7])?;
    std::fs::write(root.join("asset-�.png"), [3; 3])?;

    let analyze = |input: &OsStr, preset: &str| {
        Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(root)
            .arg("analyze")
            .arg(input)
            .args(["--preset", preset, "--format", "json", "--no-git"])
            .output()
    };
    let supply = || -> anyhow::Result<Value> {
        let output = analyze(OsStr::new("."), "supply")?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    };

    let receipt = supply()?;
    assert_eq!(receipt.get("status").context("missing status")?, "complete");
    let assets = receipt.get("assets").context("missing assets")?;
    assert_eq!(assets.get("total_files").context("missing total_files")?, 3);
    assert_eq!(
        assets.get("total_bytes").context("missing total_bytes")?,
        15
    );
    let files = assets
        .get("top_files")
        .context("missing top_files")?
        .as_array()
        .context("missing asset files")?;
    assert_eq!(files.len(), 3);
    for (file, (path, bytes)) in files.iter().zip([
        (r"literal\logo.png", 7),
        ("literal/logo.png", 5),
        ("asset-�.png", 3),
    ]) {
        assert_eq!(file.get("path").context("missing path")?, path);
        assert_eq!(file.get("bytes").context("missing bytes")?, bytes);
    }

    #[cfg(feature = "content")]
    {
        let health = analyze(OsStr::new("."), "health")?;
        assert!(!health.status.success());
        assert!(health.stdout.is_empty());
        let error = String::from_utf8(health.stderr)?;
        assert!(
            error.contains("literal backslash") && error.contains("retry"),
            "{error}"
        );
    }

    for (name, expected_hex) in [
        (b"asset-\xff.png".as_slice(), "61737365742dff2e706e67"),
        (b"asset-\xfe.png".as_slice(), "61737365742dfe2e706e67"),
    ] {
        let path = root.join(OsStr::from_bytes(name));
        std::fs::write(&path, [4])?;
        let receipt = supply()?;
        assert_eq!(receipt.get("status").context("missing status")?, "partial");
        assert!(receipt.get("assets").is_none_or(Value::is_null));
        let warnings = receipt
            .get("warnings")
            .context("missing warnings")?
            .as_array()
            .context("missing warnings")?;
        assert!(
            warnings.iter().any(|warning| warning
                .as_str()
                .is_some_and(|text| text.contains(expected_hex)
                    && text.contains("retry")
                    && !text.contains(&root.display().to_string()))),
            "{warnings:?}"
        );
        std::fs::remove_file(path)?;
    }

    // An existing export file bypasses the live scan. Its source label must be representable too.
    let export = OsStr::from_bytes(b"\xff.json");
    std::fs::write(root.join(export), "[]")?;
    let output = analyze(export, "supply")?;
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr)?;
    assert!(
        error.contains("ff2e6a736f6e") && error.contains("retry"),
        "{error}"
    );
    Ok(())
}

#[test]
fn analyze_license_scan_shares_limits_and_reports_partial_data() -> anyhow::Result<()> {
    use anyhow::Context;
    use tokmd_types::ScanStatus;

    let dir = tempdir()?;
    let package = dir.path().join("nested");
    std::fs::create_dir(&package)?;
    let manifest = "[package]\nlicense-file='CUSTOM'\n";
    let text = "Permission is hereby granted, free of charge";
    std::fs::write(package.join("Cargo.toml"), manifest)?;
    std::fs::write(package.join("CUSTOM"), text)?;
    let scan = |flag: &str, max: usize| -> anyhow::Result<tokmd_analysis_types::AnalysisReceipt> {
        let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
            .current_dir(dir.path())
            .args([
                "--no-progress",
                "--config",
                "none",
                "analyze",
                ".",
                "--preset",
                "security",
                "--no-git",
                "--format",
                "json",
                flag,
                &max.to_string(),
            ])
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(serde_json::from_slice(&output.stdout)?)
    };

    let full = manifest.len() + text.len();
    for (flag, size) in [
        ("--max-bytes", 0),
        ("--max-file-bytes", 0),
        ("--max-bytes", full - 1),
        ("--max-file-bytes", text.len() - 1),
    ] {
        let receipt = scan(flag, size)?;
        assert_eq!(receipt.status, ScanStatus::Partial);
        assert!(
            receipt
                .warnings
                .iter()
                .any(|warning| warning.contains("license scan") && warning.contains("byte limit"))
        );
        let license = receipt.license.context("partial license report")?;
        assert!(license.findings.is_empty());
        assert!(license.effective.is_none());
    }
    for (flag, size) in [("--max-bytes", full), ("--max-file-bytes", text.len())] {
        let receipt = scan(flag, size)?;
        assert_eq!(receipt.status, ScanStatus::Complete);
        let license = receipt.license.context("complete license report")?;
        assert_eq!(license.effective.as_deref(), Some("MIT"));
        assert_eq!(
            license.findings.first().map(|f| f.source_path.as_str()),
            Some("nested/CUSTOM")
        );
    }
    Ok(())
}

#[cfg(all(feature = "walk", feature = "content"))]
#[test]
fn direct_and_run_analysis_keep_absolute_files_scoped_and_linked() -> anyhow::Result<()> {
    use anyhow::Context;
    let dir = tempdir()?;
    let top = dir.path().canonicalize()?;
    let sub = top.join("sub");
    let other = top.join("other");
    std::fs::create_dir(&sub)?;
    std::fs::create_dir(&other)?;
    let file = sub.join("a.rs");
    std::fs::write(&file, "pub fn one() {}\npub fn two() {}\n")?;
    std::fs::write(sub.join("sibling.png"), b"png")?;
    for (i, cwd) in [&top, &sub, &other].into_iter().enumerate() {
        for (preset, group, field, expected) in [
            ("health", "complexity", "total_functions", 2),
            ("supply", "assets", "total_files", 0),
        ] {
            let direct = tokmd_cmd()
                .current_dir(cwd)
                .args([
                    "analyze", "--config", "none", "--no-git", "--preset", preset, "--format",
                    "json",
                ])
                .arg(&file)
                .output()?;
            anyhow::ensure!(
                direct.status.success(),
                "direct analysis failed: {direct:?}"
            );
            let out = top.join(format!("out-{i}-{preset}"));
            tokmd_cmd()
                .current_dir(cwd)
                .args([
                    "run",
                    "--config",
                    "none",
                    "--analysis",
                    preset,
                    "--output-dir",
                ])
                .arg(&out)
                .arg(&file)
                .assert()
                .success();
            let saved: Value = serde_json::from_slice(&std::fs::read(out.join("analysis.json"))?)?;
            let source = saved.get("source").context("saved source")?;
            for key in ["export_path", "base_receipt_path"] {
                assert_eq!(
                    source.get(key).and_then(Value::as_str),
                    Some("export.jsonl")
                );
            }
            assert_eq!(
                source.get("export_schema_version").and_then(Value::as_u64),
                Some(u64::from(tokmd_types::SCHEMA_VERSION))
            );
            for receipt in [serde_json::from_slice::<Value>(&direct.stdout)?, saved] {
                let actual = receipt
                    .get(group)
                    .and_then(|v| v.get(field))
                    .and_then(Value::as_u64);
                assert_eq!(actual, Some(expected), "{preset} from {cwd:?}");
            }
        }
    }
    Ok(())
}

#[cfg(all(feature = "walk", feature = "content"))]
#[test]
fn absolute_analysis_of_two_files_outside_cwd_keeps_both_roots() -> anyhow::Result<()> {
    let temp = tempdir()?;
    let root = temp.path().canonicalize()?;
    let repo = root.join("repo");
    let other = root.join("other");
    std::fs::create_dir_all(repo.join("sub"))?;
    std::fs::create_dir(&other)?;
    let a = repo.join("a.rs");
    let b = repo.join("sub/b.rs");
    std::fs::write(&a, "pub fn one() {}\n")?;
    std::fs::write(&b, "pub fn two() {}\n")?;
    std::fs::write(repo.join("skip.rs"), "pub fn skip() {}\n")?;
    for pair in [[&a, &b], [&b, &a]] {
        let result = tokmd_cmd()
            .current_dir(&other)
            .args([
                "analyze", "--config", "none", "--no-git", "--preset", "health", "--format", "json",
            ])
            .args(pair)
            .output()?;
        anyhow::ensure!(result.status.success(), "analysis failed: {result:?}");
        let receipt: Value = serde_json::from_slice(&result.stdout)?;
        assert_eq!(
            receipt
                .pointer("/complexity/total_functions")
                .and_then(Value::as_u64),
            Some(2)
        );
    }
    Ok(())
}

#[cfg(all(unix, feature = "walk", feature = "content"))]
#[test]
fn a_unicode_scan_alias_does_not_expose_an_unprinted_ancestor() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    // Apple filesystems require a UTF-8 name. Still check that neither
    // spelling of the alias exposes the directory containing the target.
    #[cfg(target_vendor = "apple")]
    let ancestor = "private-λ";
    #[cfg(not(target_vendor = "apple"))]
    let ancestor = {
        use std::os::unix::ffi::OsStrExt;
        std::ffi::OsStr::from_bytes(b"private-\xff")
    };
    let hidden = root.join(ancestor).join("child");
    std::fs::create_dir_all(&hidden)?;
    std::fs::write(hidden.join("good.rs"), "fn kept() {}\n")?;
    std::os::unix::fs::symlink(&hidden, root.join("link"))?;
    for input in ["link", "link/good.rs"] {
        let out = root.join("out");
        tokmd_cmd()
            .current_dir(root)
            .args([
                "run",
                "--config",
                "none",
                "--analysis",
                "health",
                "--output-dir",
            ])
            .arg(&out)
            .arg(input)
            .assert()
            .success();
        let saved: Value = serde_json::from_slice(&std::fs::read(out.join("analysis.json"))?)?;
        assert_eq!(
            saved
                .pointer("/complexity/total_functions")
                .and_then(Value::as_u64),
            Some(1)
        );
        assert!(!std::fs::read_to_string(out.join("export.jsonl"))?.contains("private-"));
    }
    Ok(())
}
