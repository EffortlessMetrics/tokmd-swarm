#![cfg(feature = "analysis")]

//! Cross-crate integration pipeline tests (w70).
//!
//! Exercises interactions between multiple crates across tier boundaries:
//! scan → model → format, scan → export, receipt determinism, schema version
//! consistency, module depth, format roundtrip, badge, config, empty dirs,
//! exclude patterns, children modes, and sort consistency.

mod common;

#[path = "support/lang_exclusion.rs"]
mod lang_exclusion;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/row_totals.rs"]
mod row_totals;
#[path = "support/stability.rs"]
mod stability;
use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::TempDir;
use tokmd_model::create_lang_report;
use tokmd_scan::scan;
use tokmd_settings::ScanOptions;
use tokmd_types::{
    ChildrenMode, ConfigMode, LangArgs, LangReceipt, ModuleReceipt, SCHEMA_VERSION, TableFormat,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Create a temp project with Rust, Python, and JS files across nested dirs.
fn make_project() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    let root = dir.path();

    std::fs::create_dir_all(root.join(".git"))?;

    std::fs::create_dir_all(root.join("src"))?;
    std::fs::write(
        root.join("src/main.rs"),
        "fn main() {\n    println!(\"hello\");\n}\n",
    )?;

    std::fs::write(
        root.join("src/lib.rs"),
        "/// Doc\npub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )?;

    std::fs::create_dir_all(root.join("lib"))?;
    std::fs::write(
        root.join("lib/util.py"),
        "# util\ndef greet(name):\n    return f\"Hello, {name}\"\n",
    )?;

    std::fs::create_dir_all(root.join("web"))?;
    std::fs::write(
        root.join("web/app.js"),
        "// app\nfunction main() {\n  console.log('hi');\n}\nmain();\n",
    )?;

    std::fs::create_dir_all(root.join("src/nested"))?;
    std::fs::write(root.join("src/nested/deep.rs"), "pub fn f() {}\n")?;

    Ok(dir)
}

/// Create a project containing embedded language (Markdown with Rust fence).
fn make_project_with_embedded() -> anyhow::Result<TempDir> {
    let dir = make_project()?;
    std::fs::write(
        dir.path().join("README.md"),
        "# Title\n\nSome text.\n\n```rust\nfn demo() {}\n```\n",
    )?;
    Ok(dir)
}

fn scan_opts() -> ScanOptions {
    ScanOptions {
        config: ConfigMode::None,
        no_ignore_vcs: true,
        no_ignore_parent: true,
        ..Default::default()
    }
}

fn tokmd_at(dir: &std::path::Path) -> Command {
    Command::from_std(receipt_cmd::command(dir))
}

fn receipt(root: &std::path::Path, args: &[&str]) -> anyhow::Result<Value> {
    let out = tokmd_at(root).args(args).output()?;
    anyhow::ensure!(out.status.success(), "tokmd {args:?} failed: {out:?}");
    let value: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(
        value.get("mode").and_then(Value::as_str),
        args.first().copied()
    );
    assert_eq!(
        value.get("status").and_then(Value::as_str),
        Some("complete")
    );
    Ok(value)
}

fn check_export(rows: &[Value], omit_js: bool) -> anyhow::Result<()> {
    use std::collections::BTreeSet;
    let expected: BTreeSet<_> = [
        ("src/lib.rs", "Rust", "parent", 3),
        ("src/lib.rs", "Markdown", "child", 0),
        ("src/main.rs", "Rust", "parent", 3),
        ("src/nested/deep.rs", "Rust", "parent", 1),
        ("lib/util.py", "Python", "parent", 2),
        ("web/app.js", "JavaScript", "parent", 4),
    ]
    .into_iter()
    .filter(|(p, _, _, _)| !omit_js || *p != "web/app.js")
    .collect();
    let mut actual = BTreeSet::new();
    for row in rows {
        let field = |key| {
            row.get(key)
                .and_then(Value::as_str)
                .with_context(|| format!("missing {key} in {row}"))
        };
        let key = (
            field("path")?,
            field("lang")?,
            field("kind")?,
            row.get("code")
                .and_then(Value::as_u64)
                .context("missing code")?,
        );
        anyhow::ensure!(actual.insert(key), "duplicate export row {key:?}");
    }
    assert_eq!(actual, expected);
    Ok(())
}

// ===========================================================================
// 1. Scan -> Model -> Format pipeline (Markdown)
// ===========================================================================

#[test]
fn w70_scan_model_format_md_contains_table_header() -> anyhow::Result<()> {
    let proj = make_project()?;
    let langs = scan(&[proj.path().to_path_buf()], &scan_opts()).context("scan")?;
    let report = create_lang_report(&langs, 0, true, ChildrenMode::Collapse);
    let args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Md,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut buf = Vec::new();
    tokmd_format::write_lang_report_to(&mut buf, &report, &scan_opts(), &args)?;
    let out = String::from_utf8(buf)?;
    assert!(out.contains("|Lang|"), "Markdown must have table header");
    assert!(out.contains("|**Total**|"), "Markdown must have total row");

    Ok(())
}

#[test]
fn w70_scan_model_format_md_includes_all_detected_languages() -> anyhow::Result<()> {
    let proj = make_project()?;
    let langs = scan(&[proj.path().to_path_buf()], &scan_opts()).context("scan")?;
    let report = create_lang_report(&langs, 0, true, ChildrenMode::Collapse);
    let args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Md,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut buf = Vec::new();
    tokmd_format::write_lang_report_to(&mut buf, &report, &scan_opts(), &args)?;
    let out = String::from_utf8(buf)?;
    for row in &report.rows {
        assert!(out.contains(&row.lang), "MD should contain {}", row.lang);
    }

    Ok(())
}

#[test]
fn w70_scan_model_format_json_roundtrips_totals() -> anyhow::Result<()> {
    let proj = make_project()?;
    let langs = scan(&[proj.path().to_path_buf()], &scan_opts()).context("scan")?;
    let report = create_lang_report(&langs, 0, true, ChildrenMode::Collapse);
    let args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Json,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut buf = Vec::new();
    tokmd_format::write_lang_report_to(&mut buf, &report, &scan_opts(), &args)?;
    let receipt: LangReceipt = serde_json::from_slice(&buf)?;
    assert_eq!(receipt.report.total.code, report.total.code);
    assert_eq!(receipt.report.total.files, report.total.files);

    Ok(())
}

// ===========================================================================
// 2. Scan -> Export pipeline (JSONL)
// ===========================================================================

#[test]
fn w70_export_jsonl_each_line_valid_json() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["export", "--format", "jsonl"])
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let mut lines = std::str::from_utf8(&output.stdout)?.lines();
    let meta: Value = serde_json::from_str(lines.next().context("missing metadata")?)?;
    assert_eq!(meta.get("type").and_then(Value::as_str), Some("meta"));
    assert_eq!(meta.get("mode").and_then(Value::as_str), Some("export"));
    assert_eq!(meta.get("status").and_then(Value::as_str), Some("complete"));
    let rows: Vec<Value> = lines.map(serde_json::from_str).collect::<Result<_, _>>()?;
    assert!(
        rows.iter()
            .all(|row| row.get("type").and_then(Value::as_str) == Some("row"))
    );
    check_export(&rows, false)?;
    Ok(())
}

#[test]
fn w70_export_jsonl_meta_line_has_schema_version() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["export", "--format", "jsonl"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let first_line = String::from_utf8(output.stdout)?
        .lines()
        .next()
        .context("missing output line")?
        .to_string();
    let meta: Value = serde_json::from_str(&first_line)?;
    assert_eq!(meta["type"].as_str(), Some("meta"));
    assert_eq!(
        meta.get("schema_version")
            .and_then(serde_json::Value::as_u64),
        Some(u64::from(SCHEMA_VERSION))
    );

    Ok(())
}

#[test]
fn w70_export_csv_has_header_and_data_rows() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["export", "--format", "csv"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout)?;
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "CSV should have header + rows");
    assert!(
        lines[0].contains("path") || lines[0].contains("language"),
        "CSV header should name columns"
    );

    Ok(())
}

// ===========================================================================
// 3. Receipt determinism
// ===========================================================================

#[test]
fn w70_lang_json_deterministic_across_three_runs() -> anyhow::Result<()> {
    let proj = make_project()?;
    let root = proj.path();
    let run = || stability::run(root, &["lang", "--format", "json"]);
    let first = run()?;
    let second = run()?;
    let json: Value = serde_json::from_str(&first)?;
    row_totals::check_total(&json, "code")?;
    row_totals::check_total(&json, "files")?;
    assert_eq!(
        json.pointer("/total/files").and_then(Value::as_u64),
        Some(5)
    );
    assert_eq!(first, second);
    assert_eq!(second, run()?);
    Ok(())
}

#[test]
fn w70_module_json_deterministic_across_two_runs() -> anyhow::Result<()> {
    let proj = make_project()?;
    let root = proj.path();
    let run = || stability::run(root, &["module", "--format", "json"]);
    let first = run()?;
    let second = run()?;
    let json: Value = serde_json::from_str(&first)?;
    row_totals::check_total(&json, "code")?;
    row_totals::check_total(&json, "files")?;
    assert_eq!(
        json.pointer("/total/files").and_then(Value::as_u64),
        Some(5)
    );
    assert_eq!(first, second);
    Ok(())
}

#[test]
fn w70_export_json_deterministic_across_two_runs() -> anyhow::Result<()> {
    let proj = make_project()?;
    let root = proj.path();
    let run = || stability::run(root, &["export", "--format", "json"]);
    let first = run()?;
    let second = run()?;
    let json: Value = serde_json::from_str(&first)?;
    check_export(
        json.get("rows")
            .and_then(Value::as_array)
            .context("expected export rows")?,
        false,
    )?;
    assert_eq!(first, second);
    Ok(())
}

// ===========================================================================
// 4. Schema version consistency
// ===========================================================================

#[test]
fn w70_lang_json_schema_version_matches_constant() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64),
        Some(u64::from(SCHEMA_VERSION))
    );

    Ok(())
}

#[test]
fn w70_module_json_schema_version_matches_constant() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64),
        Some(u64::from(SCHEMA_VERSION))
    );

    Ok(())
}

#[test]
fn w70_export_json_schema_version_matches_constant() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.get("schema_version")
            .and_then(serde_json::Value::as_u64),
        Some(u64::from(SCHEMA_VERSION))
    );

    Ok(())
}

#[test]
fn w70_lib_lang_receipt_schema_version_matches() -> anyhow::Result<()> {
    let proj = make_project()?;
    let langs = scan(&[proj.path().to_path_buf()], &scan_opts()).context("scan")?;
    let report = create_lang_report(&langs, 0, true, ChildrenMode::Collapse);
    let args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Json,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut buf = Vec::new();
    tokmd_format::write_lang_report_to(&mut buf, &report, &scan_opts(), &args)?;
    let receipt: LangReceipt = serde_json::from_slice(&buf)?;
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);

    Ok(())
}

// ===========================================================================
// 5. Module depth consistency
// ===========================================================================

#[test]
fn w70_module_depth_1_produces_shallow_keys() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["module", "--format", "json", "--module-depth", "1"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert_eq!(rows.len(), 3);
    for row in rows {
        let module = row
            .get("module")
            .context("missing module")?
            .as_str()
            .context("expected text")?;
        let depth = module.matches('/').count();
        assert!(
            depth == 0,
            "depth-1 module key should have no slashes: {module}"
        );
    }

    Ok(())
}

#[test]
fn w70_module_depth_0_json_field_matches() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["module", "--format", "json", "--module-depth", "0"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.get("module_depth").and_then(serde_json::Value::as_u64),
        Some(0)
    );

    Ok(())
}

#[test]
fn w70_module_depth_2_allows_nested_keys() -> anyhow::Result<()> {
    let proj = make_project()?;
    // src is not a default module root. Select it explicitly to exercise depth.
    for (depth, keys) in [
        ("1", ["src", "web", "lib"].as_slice()),
        ("2", ["src", "web", "lib", "src/nested"].as_slice()),
    ] {
        let json = receipt(
            proj.path(),
            &[
                "module",
                "--format",
                "json",
                "--module-depth",
                depth,
                "--module-roots",
                "src",
            ],
        )?;
        assert_eq!(
            json.get("module_depth").and_then(Value::as_u64),
            Some(depth.parse()?)
        );
        let rows = json
            .get("rows")
            .and_then(Value::as_array)
            .context("missing module rows")?;
        let actual: Vec<_> = rows
            .iter()
            .map(|row| row.get("module").and_then(Value::as_str))
            .collect();
        assert!(
            actual.iter().copied().eq(keys.iter().copied().map(Some)),
            "unexpected modules at depth {depth}: {rows:?}"
        );
        row_totals::check_total(&json, "files")?;
        row_totals::check_total(&json, "code")?;
        assert_eq!(
            json.pointer("/total/files").and_then(Value::as_u64),
            Some(5)
        );
        assert_eq!(
            json.pointer("/total/code").and_then(Value::as_u64),
            Some(13)
        );
    }
    Ok(())
}

// ===========================================================================
// 6. Format roundtrip
// ===========================================================================

#[test]
fn w70_lang_json_roundtrip_preserves_rows() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["rows"].is_array());
    assert!(json["total"].is_object());
    assert!(json["total"]["code"].is_number());
    assert_eq!(json["mode"].as_str(), Some("lang"));
    assert!(json["schema_version"].is_number());

    Ok(())
}

#[test]
fn w70_module_json_roundtrip_preserves_structure() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let receipt: ModuleReceipt = serde_json::from_slice(&output.stdout)?;
    assert!(!receipt.report.rows.is_empty());
    assert!(receipt.report.total.code > 0);
    assert_eq!(receipt.schema_version, SCHEMA_VERSION);

    Ok(())
}

#[test]
fn w70_export_json_roundtrip_has_file_rows() -> anyhow::Result<()> {
    let proj = make_project()?;
    let value = receipt(proj.path(), &["export", "--format", "json"])?;
    check_export(
        value
            .get("rows")
            .and_then(Value::as_array)
            .context("missing export rows")?,
        false,
    )?;
    Ok(())
}

// ===========================================================================
// 7. Badge from receipt data
// ===========================================================================

#[test]
fn w70_badge_lines_from_temp_project() -> anyhow::Result<()> {
    let proj = make_project()?;
    tokmd_at(proj.path())
        .args(["badge", "--metric", "lines"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("lines"));

    Ok(())
}

#[test]
fn w70_badge_tokens_from_temp_project() -> anyhow::Result<()> {
    let proj = make_project()?;
    tokmd_at(proj.path())
        .args(["badge", "--metric", "tokens"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("tokens"));

    Ok(())
}

// ===========================================================================
// 8. Config -> Scan integration
// ===========================================================================

#[test]
fn w70_cli_exclude_flag_propagates_to_scan_options() -> anyhow::Result<()> {
    let proj = make_project()?;
    let output = tokmd_at(proj.path())
        .args(["lang", "--format", "json", "--exclude", "*.py"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let scan_info = json.get("scan").context("missing scan")?;
    let excluded = scan_info
        .get("excluded")
        .context("missing excluded")?
        .as_array()
        .context("excluded array")?;
    assert!(
        excluded.iter().any(|e| e.as_str() == Some("*.py")),
        "scan metadata should record the exclude pattern"
    );

    Ok(())
}

#[test]
fn w70_lib_config_parse_exclude_affects_scan() -> anyhow::Result<()> {
    let config = tokmd_settings::TomlConfig::parse("[scan]\nexclude = [\"*.md\"]\n")?;
    let excluded = config
        .scan
        .exclude
        .context("expected parsed exclude patterns")?;
    assert_eq!(excluded, ["*.md"]);
    // Use a fixture with a real Markdown parent, so losing the pattern fails.
    let proj = make_project_with_embedded()?;
    let make_report = |opts: &ScanOptions| -> anyhow::Result<_> {
        let langs = scan(&[proj.path().to_path_buf()], opts)?;
        Ok(create_lang_report(&langs, 0, true, ChildrenMode::Collapse))
    };
    let before = make_report(&scan_opts())?;
    let after = make_report(&ScanOptions {
        excluded,
        ..scan_opts()
    })?;
    assert_eq!(before.total.files, 6);
    assert!(
        before
            .rows
            .iter()
            .any(|row| row.lang == "Markdown" && row.files == 1)
    );
    assert_eq!(after.total.files, 5);
    assert!(after.rows.iter().all(|row| row.lang != "Markdown"));
    assert_eq!(after.total.code, 13);
    Ok(())
}

// ===========================================================================
// 9. Empty directory
// ===========================================================================

#[test]
fn w70_empty_dir_lang_json_valid_with_zero_rows() -> anyhow::Result<()> {
    let dir = TempDir::new().context("tempdir")?;
    std::fs::create_dir(dir.path().join(".git"))?;

    let output = tokmd_at(dir.path())
        .args(["lang", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["schema_version"].is_number());
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert!(rows.is_empty(), "empty dir should have zero rows");

    Ok(())
}

#[test]
fn w70_empty_dir_export_json_valid() -> anyhow::Result<()> {
    let dir = TempDir::new().context("tempdir")?;
    std::fs::create_dir(dir.path().join(".git"))?;

    let output = tokmd_at(dir.path())
        .args(["export", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["schema_version"].is_number());

    Ok(())
}

#[test]
fn w70_empty_dir_module_json_valid() -> anyhow::Result<()> {
    let dir = TempDir::new().context("tempdir")?;
    std::fs::create_dir(dir.path().join(".git"))?;

    let output = tokmd_at(dir.path())
        .args(["module", "--format", "json"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(json["schema_version"].is_number());
    let rows = json
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("rows")?;
    assert!(rows.is_empty());

    Ok(())
}

// ===========================================================================
// 10. Exclude patterns propagate through the pipeline
// ===========================================================================

#[test]
fn w70_cli_exclude_removes_language_from_lang() -> anyhow::Result<()> {
    let proj = make_project()?;
    let before = receipt(proj.path(), &["lang", "--format", "json"])?;
    let after = receipt(
        proj.path(),
        &["lang", "--format", "json", "--exclude", "*.py"],
    )?;
    lang_exclusion::check(&before, &after, "Python")?;
    assert_eq!(
        before.pointer("/total/files").and_then(Value::as_u64),
        Some(5)
    );
    assert_eq!(
        after.pointer("/total/files").and_then(Value::as_u64),
        Some(4)
    );
    Ok(())
}

#[test]
fn w70_cli_exclude_removes_files_from_export() -> anyhow::Result<()> {
    let proj = make_project()?;
    for (args, omit_js) in [
        (["export", "--format", "json"].as_slice(), false),
        (
            ["export", "--format", "json", "--exclude", "*.js"].as_slice(),
            true,
        ),
    ] {
        let data = receipt(proj.path(), args)?;
        check_export(
            data.get("rows")
                .and_then(Value::as_array)
                .context("missing export rows")?,
            omit_js,
        )?;
    }
    Ok(())
}

#[test]
fn w70_lib_exclude_removes_language_from_scan() -> anyhow::Result<()> {
    let proj = make_project()?;
    let opts = ScanOptions {
        excluded: vec!["*.js".to_string()],
        config: ConfigMode::None,
        no_ignore_vcs: true,
        no_ignore_parent: true,
        ..Default::default()
    };
    let langs = scan(&[proj.path().to_path_buf()], &opts).context("scan")?;
    let report = create_lang_report(&langs, 0, false, ChildrenMode::Collapse);
    let has_js = report.rows.iter().any(|r| r.lang == "JavaScript");
    assert!(!has_js, "JavaScript should be excluded");
    let has_rust = report.rows.iter().any(|r| r.lang == "Rust");
    assert!(has_rust, "Rust should still be present");

    Ok(())
}

// ===========================================================================
// 11. Children mode
// ===========================================================================

#[test]
fn w70_children_collapse_vs_separate_differ() -> anyhow::Result<()> {
    let proj = make_project_with_embedded()?;
    for (mode, kind) in [("collapse", "Markdown"), ("separate", "Rust (embedded)")] {
        let value = receipt(
            proj.path(),
            &["lang", "--format", "json", "--children", mode],
        )?;
        assert_eq!(value.get("children").and_then(Value::as_str), Some(mode));
        let rows = value
            .get("rows")
            .and_then(Value::as_array)
            .context("missing rows")?;
        let mut actual = Vec::new();
        for row in rows {
            actual.push((
                row.get("lang")
                    .and_then(Value::as_str)
                    .context("missing language")?,
                row.get("code")
                    .and_then(Value::as_u64)
                    .context("missing code")?,
            ));
        }
        assert_eq!(
            actual,
            [("Rust", 7), ("JavaScript", 4), ("Python", 2), (kind, 1)]
        );
        assert_eq!(
            value.pointer("/total/files").and_then(Value::as_u64),
            Some(6)
        );
        assert_eq!(
            value.pointer("/total/code").and_then(Value::as_u64),
            Some(14)
        );
    }
    Ok(())
}

#[test]
fn w70_children_separate_has_embedded_tag() -> anyhow::Result<()> {
    let proj = make_project_with_embedded()?;
    let output = tokmd_at(proj.path())
        .args(["lang", "--format", "json", "--children", "separate"])
        .output()
        .context("run")?;
    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(json["children"].as_str(), Some("separate"));

    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing separate rows")?;
    let embedded: Vec<_> = rows
        .iter()
        .filter(|r| r.get("lang").and_then(Value::as_str) == Some("Rust (embedded)"))
        .collect();
    let [row] = embedded.as_slice() else {
        anyhow::bail!("expected one embedded Rust row: {rows:?}")
    };
    assert_eq!(row.get("files").and_then(Value::as_u64), Some(1));
    assert_eq!(row.get("code").and_then(Value::as_u64), Some(1));
    Ok(())
}

// ===========================================================================
// 12. Sort consistency
// ===========================================================================

#[test]
fn w70_lang_rows_sorted_descending_by_code() -> anyhow::Result<()> {
    let proj = make_project()?;
    let json = receipt(proj.path(), &["lang", "--format", "json"])?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing rows")?;
    let mut ranked = Vec::new();
    for row in rows {
        let key = row
            .get("lang")
            .and_then(Value::as_str)
            .context("missing name")?;
        let code = row
            .get("code")
            .and_then(Value::as_u64)
            .context("missing code")?;
        ranked.push((key, code));
    }
    assert_eq!(ranked, [("Rust", 7), ("JavaScript", 4), ("Python", 2)]);
    Ok(())
}

#[test]
fn w70_sort_order_consistent_between_md_and_json() -> anyhow::Result<()> {
    let proj = make_project()?;
    let langs = scan(&[proj.path().to_path_buf()], &scan_opts()).context("scan")?;
    let report = create_lang_report(&langs, 0, true, ChildrenMode::Collapse);

    let json_args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Json,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut jbuf = Vec::new();
    tokmd_format::write_lang_report_to(&mut jbuf, &report, &scan_opts(), &json_args)?;
    let receipt: LangReceipt = serde_json::from_slice(&jbuf)?;
    let json_langs: Vec<&str> = receipt
        .report
        .rows
        .iter()
        .map(|r| r.lang.as_str())
        .collect();

    let md_args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Md,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut mbuf = Vec::new();
    tokmd_format::write_lang_report_to(&mut mbuf, &report, &scan_opts(), &md_args)?;
    let md_out = String::from_utf8(mbuf)?;
    let md_langs: Vec<&str> = md_out
        .lines()
        .filter(|l| {
            l.starts_with('|')
                && !l.contains("Lang|")
                && !l.contains("---")
                && !l.contains("**Total**")
        })
        .filter_map(|l| l.split('|').nth(1).map(|s| s.trim()))
        .filter(|s| !s.is_empty())
        .collect();

    assert_eq!(
        json_langs, md_langs,
        "JSON and MD should list languages in the same order"
    );

    Ok(())
}

#[test]
fn w70_sort_order_consistent_between_tsv_and_json() -> anyhow::Result<()> {
    let proj = make_project()?;
    let langs = scan(&[proj.path().to_path_buf()], &scan_opts()).context("scan")?;
    let report = create_lang_report(&langs, 0, true, ChildrenMode::Collapse);

    let json_args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Json,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut jbuf = Vec::new();
    tokmd_format::write_lang_report_to(&mut jbuf, &report, &scan_opts(), &json_args)?;
    let receipt: LangReceipt = serde_json::from_slice(&jbuf)?;
    let json_langs: Vec<&str> = receipt
        .report
        .rows
        .iter()
        .map(|r| r.lang.as_str())
        .collect();

    let tsv_args = LangArgs {
        paths: vec![proj.path().to_path_buf()],
        format: TableFormat::Tsv,
        top: 0,
        files: true,
        children: ChildrenMode::Collapse,
    };
    let mut tbuf = Vec::new();
    tokmd_format::write_lang_report_to(&mut tbuf, &report, &scan_opts(), &tsv_args)?;
    let tsv_out = String::from_utf8(tbuf)?;
    let tsv_langs: Vec<&str> = tsv_out
        .lines()
        .skip(1)
        .filter(|l| !l.is_empty() && !l.starts_with("Total"))
        .filter_map(|l| l.split('\t').next())
        .collect();

    assert_eq!(
        json_langs, tsv_langs,
        "JSON and TSV should list languages in the same order"
    );

    Ok(())
}

#[test]
fn w70_module_rows_sorted_descending_by_code() -> anyhow::Result<()> {
    let proj = make_project()?;
    let json = receipt(proj.path(), &["module", "--format", "json"])?;
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing rows")?;
    let mut ranked = Vec::new();
    for row in rows {
        let key = row
            .get("module")
            .and_then(Value::as_str)
            .context("missing name")?;
        let code = row
            .get("code")
            .and_then(Value::as_u64)
            .context("missing code")?;
        ranked.push((key, code));
    }
    assert_eq!(ranked, [("src", 7), ("web", 4), ("lib", 2)]);
    Ok(())
}
