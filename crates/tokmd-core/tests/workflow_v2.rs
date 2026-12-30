//! Additional workflow integration tests for tokmd-core.
//!
//! Focuses on edge cases and cross-workflow invariants NOT covered
//! by existing test files:
//!
//! 1. Cross-workflow consistency: lang vs module vs export totals agree
//! 2. Schema version consistency across all receipts
//! 3. Redaction mode propagation across all workflows
//! 4. Children mode consistency across lang and export
//! 5. Error handling for invalid and edge-case paths
//! 6. Concurrent workflow execution (same data, parallel threads)
//! 7. Large repo simulation with many files
//! 8. All export format options
//! 9. FFI mode=version returns valid version string
//! 10. FFI error messages are helpful and contain context
//! 11. Strip-prefix propagation and redaction interaction
//! 12. Module depth boundary values
//! 13. Diff workflow with receipt files (load_lang_report path)
//! 14. Scan options propagation (hidden, no_ignore)

use anyhow::Context as _;
use std::fs;
use std::sync::Arc;
use std::thread;
use tempfile::TempDir;
use tokmd_core::ffi::run_json;
use tokmd_core::settings::{
    DiffSettings, ExportSettings, LangSettings, ModuleSettings, ScanSettings,
};
use tokmd_core::{diff_workflow, export_workflow, lang_workflow, module_workflow};
use tokmd_types::{ChildIncludeMode, ChildrenMode, ExportFormat, RedactMode};

// ============================================================================
// Fixtures
// ============================================================================

/// Temp dir with Rust, Python, and JavaScript files across nested dirs.
fn fixture_polyglot() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    let src = dir.path().join("src");
    let lib = dir.path().join("lib");
    let scripts = dir.path().join("scripts");
    fs::create_dir_all(&src)?;
    fs::create_dir_all(&lib)?;
    fs::create_dir_all(&scripts)?;

    fs::write(
        src.join("main.rs"),
        "fn main() {\n    println!(\"hello\");\n    let x = 42;\n}\n",
    )?;
    fs::write(
        src.join("util.rs"),
        "pub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n\npub fn sub(a: i32, b: i32) -> i32 {\n    a - b\n}\n",
    )?;
    fs::write(
        lib.join("helpers.py"),
        "def greet(name):\n    return f\"Hello {name}\"\n\ndef farewell():\n    return \"Bye\"\n",
    )?;
    fs::write(
        scripts.join("index.js"),
        "function main() {\n    console.log('hello');\n}\nmodule.exports = { main };\n",
    )?;
    Ok(dir)
}

/// Temp dir with a single file for minimal testing.
fn fixture_single_file() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    fs::write(
        dir.path().join("hello.rs"),
        "fn hello() -> &'static str {\n    \"world\"\n}\n",
    )?;
    Ok(dir)
}

/// Temp dir with many small files to simulate a larger repo.
fn fixture_many_files() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    let src = dir.path().join("src");
    fs::create_dir_all(&src)?;
    for i in 0..50 {
        let content = format!("pub fn func_{i}(x: i32) -> i32 {{\n    x + {i}\n}}\n");
        fs::write(src.join(format!("mod_{i}.rs", i = i)), content)?;
    }
    Ok(dir)
}

/// Temp dir with deeply nested directories.
fn fixture_deep_nesting() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    let deep = dir.path().join("a").join("b").join("c").join("d");
    fs::create_dir_all(&deep)?;
    fs::write(
        deep.join("leaf.rs"),
        "pub fn leaf() -> bool {\n    true\n}\n",
    )?;
    fs::write(
        dir.path().join("a").join("root.rs"),
        "pub fn root() -> bool {\n    false\n}\n",
    )?;
    Ok(dir)
}

/// Temp dir with hidden files.
fn fixture_with_hidden() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("create tempdir")?;
    fs::write(dir.path().join("visible.rs"), "fn visible() {}\n")?;
    fs::write(dir.path().join(".hidden.rs"), "fn hidden() {}\n")?;
    Ok(dir)
}

fn scan_for(dir: &TempDir) -> ScanSettings {
    ScanSettings::for_paths(vec![dir.path().display().to_string()])
}

// Fixed counts should not depend on the caller's Tokei config or parent ignores.
// Keep scan_for at the product defaults for tests that exercise discovery.
fn fixed_inventory(path: &std::path::Path) -> ScanSettings {
    let mut scan = ScanSettings::for_paths(vec![path.display().to_string()]);
    scan.options.config = tokmd_core::settings::ConfigMode::None;
    scan.options.no_ignore_parent = true;
    scan
}

/// Strip volatile fields so two receipts can be structurally compared.
fn strip_volatile(v: &mut serde_json::Value) {
    if let Some(obj) = v.as_object_mut() {
        obj.remove("generated_at_ms");
        obj.remove("scan_duration_ms");
        for (_, child) in obj.iter_mut() {
            strip_volatile(child);
        }
    }
    if let Some(arr) = v.as_array_mut() {
        for child in arr.iter_mut() {
            strip_volatile(child);
        }
    }
}

// ============================================================================
// 1. Cross-workflow consistency: totals agree
// ============================================================================

#[test]
fn cross_workflow_polyglot_lang_export_code_totals_match() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let export = export_workflow(&scan, &ExportSettings::default())?;

    let lang_total: usize = lang.report.rows.iter().map(|r| r.code).sum();
    let export_total: usize = export.data.rows.iter().map(|r| r.code).sum();

    assert_eq!(
        lang_total, export_total,
        "lang total code ({lang_total}) != export total ({export_total})"
    );
    Ok(())
}

#[test]
fn cross_workflow_polyglot_lang_export_lines_match() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let export = export_workflow(&scan, &ExportSettings::default())?;

    let lang_lines: usize = lang.report.rows.iter().map(|r| r.lines).sum();
    let export_lines: usize = export.data.rows.iter().map(|r| r.lines).sum();

    assert_eq!(
        lang_lines, export_lines,
        "lang total lines ({lang_lines}) != export total ({export_lines})"
    );
    Ok(())
}

#[test]
fn cross_workflow_polyglot_export_blanks_and_comments_nonnegative() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let export = export_workflow(&scan, &ExportSettings::default())?;

    for row in &export.data.rows {
        // blanks and comments are usize so always >= 0, but verify they sum correctly
        assert!(
            row.blanks + row.comments + row.code <= row.lines,
            "blanks ({}) + comments ({}) + code ({}) should be <= lines ({}) for {}",
            row.blanks,
            row.comments,
            row.code,
            row.lines,
            row.path
        );
    }
    Ok(())
}

#[test]
fn cross_workflow_lang_file_count_matches_export_rows() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(
        &scan,
        &LangSettings {
            files: true,
            ..Default::default()
        },
    )?;
    let export = export_workflow(&scan, &ExportSettings::default())?;

    let lang_file_count: usize = lang.report.rows.iter().map(|r| r.files).sum();
    let export_file_count = export.data.rows.len();

    assert_eq!(
        lang_file_count, export_file_count,
        "lang file count ({lang_file_count}) != export row count ({export_file_count})"
    );
    Ok(())
}

#[test]
fn cross_workflow_module_total_code_matches_lang_total() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let module = module_workflow(&scan, &ModuleSettings::default())?;

    let lang_total: usize = lang.report.rows.iter().map(|r| r.code).sum();
    let module_total: usize = module.report.rows.iter().map(|r| r.code).sum();

    assert_eq!(
        lang_total, module_total,
        "lang total code ({lang_total}) != module total code ({module_total})"
    );
    Ok(())
}

// ============================================================================
// 2. Schema version consistency
// ============================================================================

#[test]
fn schema_version_consistent_across_all_workflows() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let module = module_workflow(&scan, &ModuleSettings::default())?;
    let export = export_workflow(&scan, &ExportSettings::default())?;

    let p = dir.path().display().to_string();
    let diff = diff_workflow(&DiffSettings {
        from: p.clone(),
        to: p,
    })?;

    assert_eq!(lang.schema_version, tokmd_types::SCHEMA_VERSION);
    assert_eq!(module.schema_version, tokmd_types::SCHEMA_VERSION);
    assert_eq!(export.schema_version, tokmd_types::SCHEMA_VERSION);
    assert_eq!(diff.schema_version, tokmd_types::SCHEMA_VERSION);
    assert_eq!(lang.schema_version, module.schema_version);
    assert_eq!(lang.schema_version, export.schema_version);
    assert_eq!(lang.schema_version, diff.schema_version);
    Ok(())
}

#[test]
fn schema_version_matches_core_constant() {
    assert_eq!(tokmd_core::CORE_SCHEMA_VERSION, tokmd_types::SCHEMA_VERSION);
}

// ============================================================================
// 3. Redaction mode propagation
// ============================================================================

#[test]
fn redact_paths_hides_filenames_in_export() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        redact: RedactMode::Paths,
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    assert!(!receipt.data.rows.is_empty());

    for row in &receipt.data.rows {
        assert!(
            !row.path.contains("hello.rs"),
            "redacted path should not contain original filename: {}",
            row.path
        );
    }
    Ok(())
}

#[test]
fn redact_all_hides_filenames_and_modules_in_export() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        redact: RedactMode::All,
        module_roots: vec![r"literal\root".into(), "literal/root".into()],
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    assert!(!receipt.data.rows.is_empty());
    assert_eq!(receipt.args.module_roots, receipt.data.module_roots);
    assert_eq!(receipt.args.module_roots.len(), 2);
    assert_ne!(receipt.args.module_roots[0], receipt.args.module_roots[1]);
    assert!(
        receipt
            .args
            .module_roots
            .iter()
            .all(|root| root.len() == 16)
    );

    for row in &receipt.data.rows {
        assert!(
            !row.path.contains("main.rs"),
            "redacted path should not contain original filename: {}",
            row.path
        );
    }
    Ok(())
}

#[test]
fn redact_none_preserves_all_paths() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        redact: RedactMode::None,
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    let has_hello = receipt
        .data
        .rows
        .iter()
        .any(|r| r.path.contains("hello.rs"));
    assert!(has_hello, "unredacted paths should preserve filenames");
    Ok(())
}

#[test]
fn redact_paths_vs_none_same_code_totals() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let none = export_workflow(
        &scan,
        &ExportSettings {
            redact: RedactMode::None,
            ..Default::default()
        },
    )?;

    let paths = export_workflow(
        &scan,
        &ExportSettings {
            redact: RedactMode::Paths,
            ..Default::default()
        },
    )?;

    let none_total: usize = none.data.rows.iter().map(|r| r.code).sum();
    let paths_total: usize = paths.data.rows.iter().map(|r| r.code).sum();
    assert_eq!(
        none_total, paths_total,
        "redaction should not change code totals"
    );
    assert_eq!(
        none.data.rows.len(),
        paths.data.rows.len(),
        "redaction should not change row count"
    );
    Ok(())
}

#[test]
fn redact_export_args_meta_reflects_mode() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);

    let receipt_none = export_workflow(
        &scan,
        &ExportSettings {
            redact: RedactMode::None,
            ..Default::default()
        },
    )?;
    let receipt_paths = export_workflow(
        &scan,
        &ExportSettings {
            redact: RedactMode::Paths,
            ..Default::default()
        },
    )?;
    let receipt_all = export_workflow(
        &scan,
        &ExportSettings {
            redact: RedactMode::All,
            ..Default::default()
        },
    )?;

    assert_eq!(receipt_none.args.redact, RedactMode::None);
    assert_eq!(receipt_paths.args.redact, RedactMode::Paths);
    assert_eq!(receipt_all.args.redact, RedactMode::All);
    Ok(())
}

// ============================================================================
// 4. Children mode consistency
// ============================================================================

#[test]
fn children_collapse_vs_separate_same_total_code() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let collapse = lang_workflow(
        &scan,
        &LangSettings {
            children: ChildrenMode::Collapse,
            ..Default::default()
        },
    )?;

    let separate = lang_workflow(
        &scan,
        &LangSettings {
            children: ChildrenMode::Separate,
            ..Default::default()
        },
    )?;

    let collapse_total: usize = collapse.report.rows.iter().map(|r| r.code).sum();
    let separate_total: usize = separate.report.rows.iter().map(|r| r.code).sum();

    assert_eq!(
        collapse_total, separate_total,
        "total code should be same regardless of children mode"
    );
    Ok(())
}

#[test]
fn children_mode_recorded_in_args() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);

    let collapse = lang_workflow(
        &scan,
        &LangSettings {
            children: ChildrenMode::Collapse,
            ..Default::default()
        },
    )?;
    let separate = lang_workflow(
        &scan,
        &LangSettings {
            children: ChildrenMode::Separate,
            ..Default::default()
        },
    )?;

    assert_eq!(collapse.args.children, ChildrenMode::Collapse);
    assert_eq!(separate.args.children, ChildrenMode::Separate);
    Ok(())
}

#[test]
fn child_include_mode_recorded_in_module_args() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);

    let sep = module_workflow(
        &scan,
        &ModuleSettings {
            children: ChildIncludeMode::Separate,
            ..Default::default()
        },
    )?;
    let parents = module_workflow(
        &scan,
        &ModuleSettings {
            children: ChildIncludeMode::ParentsOnly,
            ..Default::default()
        },
    )?;

    assert_eq!(sep.args.children, ChildIncludeMode::Separate);
    assert_eq!(parents.args.children, ChildIncludeMode::ParentsOnly);
    Ok(())
}

// ============================================================================
// 5. Error handling for edge-case paths
// ============================================================================

#[test]
fn workflow_empty_paths_vec_handled() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec![]);
    let receipt = lang_workflow(&scan, &LangSettings::default())
        .context("empty paths should fall back to current directory")?;
    assert_eq!(receipt.mode, "lang");
    Ok(())
}

#[test]
fn workflow_empty_paths_vec_handled_for_module_and_export() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec![]);

    let module = module_workflow(&scan, &ModuleSettings::default())
        .context("empty paths should fall back to current directory for module workflow")?;
    assert_eq!(module.mode, "module");

    let export = export_workflow(&scan, &ExportSettings::default())
        .context("empty paths should fall back to current directory for export workflow")?;
    assert_eq!(export.mode, "export");
    Ok(())
}

#[test]
fn workflow_dot_path_succeeds() {
    let scan = ScanSettings::current_dir();
    let result = lang_workflow(&scan, &LangSettings::default());
    assert!(result.is_ok(), "scanning '.' should succeed");
}

#[test]
fn workflow_path_with_spaces() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let spaced = dir.path().join("my project");
    fs::create_dir_all(&spaced)?;
    fs::write(spaced.join("app.rs"), "fn main() {}\n")?;

    let scan = ScanSettings::for_paths(vec![spaced.display().to_string()]);
    let result = lang_workflow(&scan, &LangSettings::default());
    assert!(result.is_ok(), "paths with spaces should work");
    let receipt = result?;
    assert!(!receipt.report.rows.is_empty());
    Ok(())
}

#[test]
fn workflow_unicode_path() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let unicode_dir = dir.path().join("données");
    fs::create_dir_all(&unicode_dir)?;
    fs::write(unicode_dir.join("code.rs"), "fn test() -> i32 { 1 }\n")?;

    let scan = fixed_inventory(&unicode_dir);
    let receipt = lang_workflow(&scan, &LangSettings::default())?;
    let row = receipt
        .report
        .rows
        .first()
        .context("missing Unicode path result")?;
    assert_eq!(row.lang, "Rust");
    assert_eq!(row.files, 1);
    assert_eq!(row.code, 1);
    Ok(())
}

// ============================================================================
// 6. Concurrent workflow execution
// ============================================================================

#[test]
fn concurrent_lang_workflows_produce_same_results() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = Arc::new(fixed_inventory(dir.path()));
    let lang = Arc::new(LangSettings::default());

    let handles: Vec<_> = (0..4)
        .map(|_| {
            let s = Arc::clone(&scan);
            let l = Arc::clone(&lang);
            thread::spawn(move || lang_workflow(&s, &l))
        })
        .collect();

    // Join every reader before propagating a failure and dropping the fixture.
    let joined: Vec<_> = handles.into_iter().map(|handle| handle.join()).collect();
    let mut results = Vec::with_capacity(joined.len());
    for result in joined {
        results.push(result.map_err(|_| anyhow::anyhow!("language worker panicked"))??);
    }
    assert_eq!(results.len(), 4);

    // All results should have same row count and values
    let first = results
        .first()
        .context("expected at least one worker result")?;
    assert!(
        !first.report.rows.is_empty(),
        "the polyglot fixture must yield rows"
    );
    for (i, r) in results.iter().enumerate().skip(1) {
        assert_eq!(
            first.report.rows.len(),
            r.report.rows.len(),
            "thread {i} row count differs"
        );
        for (a, b) in first.report.rows.iter().zip(r.report.rows.iter()) {
            assert_eq!(a.lang, b.lang, "thread {i} lang differs");
            assert_eq!(a.code, b.code, "thread {i} code differs");
        }
    }
    Ok(())
}

#[test]
fn concurrent_mixed_workflows_all_succeed() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = Arc::new(fixed_inventory(dir.path()));

    let scan_l = Arc::clone(&scan);
    let h_lang = thread::spawn(move || lang_workflow(&scan_l, &LangSettings::default()));

    let scan_m = Arc::clone(&scan);
    let h_module = thread::spawn(move || module_workflow(&scan_m, &ModuleSettings::default()));

    let scan_e = Arc::clone(&scan);
    let h_export = thread::spawn(move || export_workflow(&scan_e, &ExportSettings::default()));

    let (lang, module, export) = (h_lang.join(), h_module.join(), h_export.join());
    let lang_r = lang.map_err(|_| anyhow::anyhow!("lang worker panicked"))??;
    let module_r = module.map_err(|_| anyhow::anyhow!("module worker panicked"))??;
    let export_r = export.map_err(|_| anyhow::anyhow!("export worker panicked"))??;

    // All should complete with correct modes
    assert_eq!(lang_r.mode, "lang");
    assert_eq!(module_r.mode, "module");
    assert_eq!(export_r.mode, "export");

    // Cross-workflow totals should still agree
    let lang_total: usize = lang_r.report.rows.iter().map(|r| r.code).sum();
    let export_total: usize = export_r.data.rows.iter().map(|r| r.code).sum();
    assert!(lang_total > 0, "the polyglot fixture must include code");
    assert_eq!(lang_total, export_total);
    Ok(())
}

// ============================================================================
// 7. Large repo simulation
// ============================================================================

#[test]
fn many_files_lang_workflow_produces_results() -> anyhow::Result<()> {
    let dir = fixture_many_files()?;
    let scan = scan_for(&dir);

    let receipt = lang_workflow(&scan, &LangSettings::default())?;
    assert!(!receipt.report.rows.is_empty());

    let rust_row = receipt.report.rows.iter().find(|r| r.lang == "Rust");
    assert!(rust_row.is_some(), "should detect Rust");
    assert!(rust_row.unwrap().files >= 50, "should count all 50 files");
    Ok(())
}

#[test]
fn many_files_export_returns_all_rows() -> anyhow::Result<()> {
    let dir = fixture_many_files()?;
    let scan = scan_for(&dir);

    let receipt = export_workflow(&scan, &ExportSettings::default())?;
    assert!(
        receipt.data.rows.len() >= 50,
        "should export all 50 files, got {}",
        receipt.data.rows.len()
    );
    Ok(())
}

#[test]
fn many_files_export_max_rows_limits_output() -> anyhow::Result<()> {
    let dir = fixture_many_files()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        max_rows: 10,
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    assert!(
        receipt.data.rows.len() <= 10,
        "max_rows=10 should limit, got {}",
        receipt.data.rows.len()
    );
    Ok(())
}

#[test]
fn many_files_deterministic() -> anyhow::Result<()> {
    let dir = fixture_many_files()?;
    let scan = scan_for(&dir);
    let lang = LangSettings::default();

    let r1 = lang_workflow(&scan, &lang)?;
    let r2 = lang_workflow(&scan, &lang)?;

    let mut j1 = serde_json::to_value(r1)?;
    let mut j2 = serde_json::to_value(r2)?;
    strip_volatile(&mut j1);
    strip_volatile(&mut j2);
    assert_eq!(j1, j2, "many-files output should be deterministic");
    Ok(())
}

// ============================================================================
// 8. Export format options
// ============================================================================

#[test]
fn export_format_jsonl_recorded_in_args() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        format: ExportFormat::Jsonl,
        ..Default::default()
    };
    let receipt = export_workflow(&scan, &export)?;
    assert_eq!(receipt.args.format, ExportFormat::Jsonl);
    Ok(())
}

#[test]
fn export_format_csv_recorded_in_args() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        format: ExportFormat::Csv,
        ..Default::default()
    };
    let receipt = export_workflow(&scan, &export)?;
    assert_eq!(receipt.args.format, ExportFormat::Csv);
    Ok(())
}

#[test]
fn export_format_json_recorded_in_args() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        format: ExportFormat::Json,
        ..Default::default()
    };
    let receipt = export_workflow(&scan, &export)?;
    assert_eq!(receipt.args.format, ExportFormat::Json);
    Ok(())
}

#[test]
fn export_format_does_not_affect_data() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    let jsonl = export_workflow(
        &scan,
        &ExportSettings {
            format: ExportFormat::Jsonl,
            ..Default::default()
        },
    )?;
    let csv = export_workflow(
        &scan,
        &ExportSettings {
            format: ExportFormat::Csv,
            ..Default::default()
        },
    )?;
    let json = export_workflow(
        &scan,
        &ExportSettings {
            format: ExportFormat::Json,
            ..Default::default()
        },
    )?;

    // All formats should produce identical row data
    assert_eq!(jsonl.data.rows.len(), csv.data.rows.len());
    assert_eq!(jsonl.data.rows.len(), json.data.rows.len());

    for (a, b) in jsonl.data.rows.iter().zip(csv.data.rows.iter()) {
        assert_eq!(a.path, b.path);
        assert_eq!(a.code, b.code);
    }
    Ok(())
}

// ============================================================================
// 9. FFI mode=version
// ============================================================================

#[test]
fn ffi_version_returns_semver() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], true);

    let ver = v
        .pointer("/data/version")
        .and_then(serde_json::Value::as_str)
        .context("expected string for data/version")?;
    assert_semver_format(ver)?;
    Ok(())
}

fn assert_semver_format(version: &str) -> anyhow::Result<()> {
    let mut meta_parts = version.split('+');
    let core = meta_parts.next().context("version component")?;
    assert!(
        meta_parts.next().is_none(),
        "version should only have optional +metadata once: {version}"
    );

    let core_version = core.split('-').next().context("version component")?;
    let parts: Vec<&str> = core_version.split('.').collect();
    assert_eq!(
        parts.len(),
        3,
        "version should be MAJOR.MINOR.PATCH[-...][+...], got: {version}"
    );

    for part in &parts {
        assert!(
            part.parse::<u32>().is_ok(),
            "version part should be numeric: {part}"
        );
    }
    Ok(())
}

#[test]
fn ffi_version_schema_version_matches_constant() -> anyhow::Result<()> {
    let result = run_json("version", "{}");
    let v: serde_json::Value = serde_json::from_str(&result)?;
    let sv = v
        .pointer("/data/schema_version")
        .and_then(serde_json::Value::as_u64)
        .context("expected unsigned integer for data/schema_version")?;
    assert_eq!(sv, u64::from(tokmd_types::SCHEMA_VERSION));
    Ok(())
}

#[test]
fn ffi_version_idempotent() {
    let r1 = run_json("version", "{}");
    let r2 = run_json("version", "{}");
    assert_eq!(r1, r2, "version should be byte-identical across calls");
}

// ============================================================================
// 10. FFI error messages are helpful
// ============================================================================

#[test]
fn ffi_error_unknown_mode_includes_mode_name() -> anyhow::Result<()> {
    let result = run_json("quux_mode", "{}");
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], false);
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(
        msg.contains("quux_mode"),
        "error message should mention the invalid mode name: {msg}"
    );
    Ok(())
}

#[test]
fn ffi_error_invalid_json_has_code() -> anyhow::Result<()> {
    let result = run_json("lang", "{{broken}}");
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["code"].as_str(), Some("invalid_json"));
    Ok(())
}

#[test]
fn ffi_error_invalid_children_mentions_field() -> anyhow::Result<()> {
    let result = run_json("lang", r#"{"children": "invalid_value"}"#);
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], false);
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(
        msg.contains("children"),
        "error for bad children should mention 'children': {msg}"
    );
    Ok(())
}

#[test]
fn ffi_error_invalid_redact_mentions_field() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"redact": "maybe"}"#);
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], false);
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(
        msg.contains("redact"),
        "error for bad redact should mention 'redact': {msg}"
    );
    Ok(())
}

#[test]
fn ffi_error_invalid_format_mentions_field() -> anyhow::Result<()> {
    let result = run_json("export", r#"{"format": "yaml"}"#);
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], false);
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(
        msg.contains("format"),
        "error for bad format should mention 'format': {msg}"
    );
    Ok(())
}

#[test]
fn ffi_error_diff_missing_both_mentions_from() -> anyhow::Result<()> {
    let result = run_json("diff", "{}");
    let v: serde_json::Value = serde_json::from_str(&result)?;
    assert_eq!(v["ok"], false);
    let msg = v
        .pointer("/error/message")
        .and_then(serde_json::Value::as_str)
        .context("expected string for error/message")?;
    assert!(
        msg.contains("from"),
        "diff error should mention 'from': {msg}"
    );
    Ok(())
}

// ============================================================================
// 11. Strip-prefix propagation
// ============================================================================

#[test]
fn export_strip_prefix_recorded_in_args() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        strip_prefix: Some("src".to_string()),
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    // When not redacted, strip_prefix should appear as-is
    assert_eq!(receipt.args.strip_prefix, Some("src".to_string()));
    Ok(())
}

#[test]
fn export_strip_prefix_with_redact_paths_is_redacted() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        strip_prefix: Some("src".to_string()),
        redact: RedactMode::Paths,
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    assert!(receipt.args.strip_prefix_redacted);
    // The strip_prefix should be hashed, not contain "src" literally
    if let Some(sp) = &receipt.args.strip_prefix {
        assert!(
            !sp.contains("src") || sp.len() > 10,
            "redacted strip_prefix should be hashed"
        );
    }
    Ok(())
}

// ============================================================================
// 12. Module depth boundary values
// ============================================================================

#[test]
fn module_depth_zero() -> anyhow::Result<()> {
    let dir = fixture_deep_nesting()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings {
        module_depth: 0,
        ..Default::default()
    };

    let receipt = module_workflow(&scan, &module)?;
    assert_eq!(receipt.args.module_depth, 0);
    Ok(())
}

#[test]
fn module_depth_very_large() -> anyhow::Result<()> {
    let dir = fixture_deep_nesting()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings {
        module_depth: 100,
        ..Default::default()
    };

    let receipt = module_workflow(&scan, &module)?;
    assert_eq!(receipt.args.module_depth, 100);
    Ok(())
}

#[test]
fn module_depth_one_vs_default() -> anyhow::Result<()> {
    let dir = fixture_deep_nesting()?;
    let scan = scan_for(&dir);

    let depth1 = module_workflow(
        &scan,
        &ModuleSettings {
            module_depth: 1,
            ..Default::default()
        },
    )?;

    let depth_default = module_workflow(&scan, &ModuleSettings::default())?;

    // Both should have correct module_depth in args
    assert_eq!(depth1.args.module_depth, 1);
    assert_eq!(depth_default.args.module_depth, 2); // default is 2
    Ok(())
}

#[test]
fn module_custom_roots_propagated() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);
    let module = ModuleSettings {
        module_roots: vec!["src".to_string(), "lib".to_string()],
        ..Default::default()
    };

    let receipt = module_workflow(&scan, &module)?;
    assert!(receipt.args.module_roots.contains(&"src".to_string()));
    assert!(receipt.args.module_roots.contains(&"lib".to_string()));
    Ok(())
}

// ============================================================================
// 13. Diff workflow with receipt files
// ============================================================================

#[test]
fn diff_workflow_from_receipt_file() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);

    // Generate a lang receipt and save to a separate temp file (not inside scanned dir)
    let receipt = lang_workflow(&scan, &LangSettings::default())?;
    let receipt_dir = TempDir::new()?;
    let receipt_path = receipt_dir.path().join("receipt.json");
    let json = serde_json::to_string(&receipt)?;
    fs::write(&receipt_path, &json)?;

    // Diff from receipt file to live scan of same dir
    let settings = DiffSettings {
        from: receipt_path.display().to_string(),
        to: dir.path().display().to_string(),
    };
    let diff = diff_workflow(&settings)?;

    // Self-diff: all deltas should be zero
    assert_eq!(
        diff.totals.delta_code, 0,
        "self-diff via receipt should have zero delta"
    );
    for row in &diff.diff_rows {
        assert_eq!(
            row.delta_code, 0,
            "self-diff via receipt should have zero delta for {}",
            row.lang
        );
    }
    Ok(())
}

#[test]
fn diff_workflow_receipt_has_mode_and_sources() -> anyhow::Result<()> {
    let dir_a = fixture_single_file()?;
    let dir_b = fixture_polyglot()?;
    let settings = DiffSettings {
        from: dir_a.path().display().to_string(),
        to: dir_b.path().display().to_string(),
    };

    let receipt = diff_workflow(&settings)?;
    assert_eq!(receipt.mode, "diff");
    assert!(!receipt.from_source.is_empty());
    assert!(!receipt.to_source.is_empty());
    Ok(())
}

// ============================================================================
// 14. Scan options propagation
// ============================================================================

#[test]
fn scan_hidden_files_included_when_enabled() -> anyhow::Result<()> {
    let dir = fixture_with_hidden()?;
    let scan = ScanSettings {
        paths: vec![dir.path().display().to_string()],
        options: tokmd_core::settings::ScanOptions {
            hidden: true,
            ..Default::default()
        },
    };

    let receipt = lang_workflow(&scan, &LangSettings::default())?;
    // With hidden=true, should find both visible and hidden files
    let rust_row = receipt.report.rows.iter().find(|r| r.lang == "Rust");
    assert!(rust_row.is_some());
    assert!(
        rust_row.unwrap().files >= 2,
        "with hidden=true, should find both files"
    );
    Ok(())
}

#[test]
fn scan_without_hidden_excludes_dotfiles() -> anyhow::Result<()> {
    let dir = fixture_with_hidden()?;
    let scan = ScanSettings {
        paths: vec![dir.path().display().to_string()],
        options: tokmd_core::settings::ScanOptions {
            hidden: false,
            ..Default::default()
        },
    };

    let receipt = lang_workflow(&scan, &LangSettings::default())?;
    let rust_row = receipt.report.rows.iter().find(|r| r.lang == "Rust");
    // Without hidden, should find only the visible file
    if let Some(row) = rust_row {
        assert!(
            row.files <= 1,
            "with hidden=false, should skip hidden files"
        );
    }
    Ok(())
}

#[test]
fn scan_excluded_patterns_filter_files() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan_all = scan_for(&dir);
    let scan_filtered = ScanSettings {
        paths: vec![dir.path().display().to_string()],
        options: tokmd_core::settings::ScanOptions {
            excluded: vec!["*.py".to_string()],
            ..Default::default()
        },
    };

    let all = lang_workflow(&scan_all, &LangSettings::default())?;
    let filtered = lang_workflow(&scan_filtered, &LangSettings::default())?;

    let all_has_python = all.report.rows.iter().any(|r| r.lang == "Python");
    let filtered_has_python = filtered.report.rows.iter().any(|r| r.lang == "Python");

    assert!(all_has_python, "unfiltered should find Python");
    assert!(!filtered_has_python, "excluded *.py should remove Python");
    Ok(())
}

// ============================================================================
// 15. Additional edge cases
// ============================================================================

#[test]
fn lang_top_exceeds_total_languages_returns_all() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);
    let lang = LangSettings {
        top: 1000,
        ..Default::default()
    };

    let receipt = lang_workflow(&scan, &lang)?;
    // Only Rust in fixture, so should get 1 row regardless of top=1000
    assert!(
        receipt.report.rows.len() <= 2,
        "top=1000 with 1 language should just return that language"
    );
    Ok(())
}

#[test]
fn export_min_code_zero_includes_all() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        min_code: 0,
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    assert!(
        receipt.data.rows.len() >= 4,
        "min_code=0 should include all files"
    );
    Ok(())
}

#[test]
fn export_min_code_very_high_filters_all() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        min_code: 1_000_000,
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    assert!(
        receipt.data.rows.is_empty(),
        "min_code=1M should filter all files"
    );
    Ok(())
}

#[test]
fn export_max_rows_zero_means_unlimited() -> anyhow::Result<()> {
    let dir = fixture_many_files()?;
    let scan = scan_for(&dir);
    let export = ExportSettings {
        max_rows: 0,
        ..Default::default()
    };

    let receipt = export_workflow(&scan, &export)?;
    assert!(
        receipt.data.rows.len() >= 50,
        "max_rows=0 means unlimited, should get all files"
    );
    Ok(())
}

#[test]
fn all_workflow_receipts_have_tool_info() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let module = module_workflow(&scan, &ModuleSettings::default())?;
    let export = export_workflow(&scan, &ExportSettings::default())?;

    for (name, tool) in [
        ("lang", &lang.tool),
        ("module", &module.tool),
        ("export", &export.tool),
    ] {
        assert!(!tool.name.is_empty(), "{name} receipt tool.name empty");
        assert!(
            !tool.version.is_empty(),
            "{name} receipt tool.version empty"
        );
    }
    Ok(())
}

#[test]
fn all_workflow_receipts_have_valid_timestamps() -> anyhow::Result<()> {
    let dir = fixture_single_file()?;
    let scan = scan_for(&dir);

    let lang = lang_workflow(&scan, &LangSettings::default())?;
    let module = module_workflow(&scan, &ModuleSettings::default())?;
    let export = export_workflow(&scan, &ExportSettings::default())?;

    for (name, ts) in [
        ("lang", lang.generated_at_ms),
        ("module", module.generated_at_ms),
        ("export", export.generated_at_ms),
    ] {
        assert!(
            ts > 1_577_836_800_000,
            "{name} timestamp should be after 2020-01-01"
        );
    }
    Ok(())
}

#[test]
fn lang_workflow_rows_sorted_by_code_descending() -> anyhow::Result<()> {
    let dir = fixture_polyglot()?;
    let scan = scan_for(&dir);
    let receipt = lang_workflow(&scan, &LangSettings::default())?;

    let codes: Vec<usize> = receipt.report.rows.iter().map(|r| r.code).collect();
    for window in codes.windows(2) {
        assert!(
            window[0] >= window[1],
            "rows should be sorted by code descending: {:?}",
            codes
        );
    }
    Ok(())
}

#[test]
fn export_paths_always_use_forward_slashes() -> anyhow::Result<()> {
    let dir = fixture_deep_nesting()?;
    let scan = scan_for(&dir);
    let receipt = export_workflow(&scan, &ExportSettings::default())?;

    for row in &receipt.data.rows {
        assert!(
            !row.path.contains('\\'),
            "path must use forward slashes: {}",
            row.path
        );
    }
    Ok(())
}

// A downstream 1.15 client may already import a helper with this name.
#[test]
fn existing_glob_imports_remain_unambiguous() {
    mod client {
        pub fn score_repository_rows() {}
        pub fn score() {}
        pub struct RepositoryPaths;
    }
    use client::*;
    use tokmd_core::context_git::*;

    score_repository_rows();
    score();
    let _: RepositoryPaths = RepositoryPaths;
    let _ = compute_git_scores;
}

#[cfg(feature = "analysis")]
#[test]
fn host_analysis_respects_the_selected_file_and_keeps_export_metadata() -> anyhow::Result<()> {
    use tokmd_core::{analyze_workflow, settings::AnalyzeSettings};
    let dir = tempfile::tempdir()?;
    let file = dir.path().canonicalize()?.join("a.rs");
    fs::write(&file, "pub fn one() {}\npub fn two() {}\n")?;
    fs::write(dir.path().join("sibling.png"), b"png")?;
    let scan = ScanSettings::for_paths(vec![file.display().to_string()]);
    let analyze = |preset: &str| {
        analyze_workflow(
            &scan,
            &AnalyzeSettings {
                preset: preset.to_owned(),
                ..Default::default()
            },
        )
    };
    let health = analyze("health")?;
    assert_eq!(health.complexity.map(|c| c.total_functions), Some(2));
    let supply = analyze("supply")?;
    assert_eq!(supply.assets.map(|a| a.total_files), Some(0));
    assert_eq!(supply.source.inputs, scan.paths);
    assert_eq!(
        supply.source.export_schema_version,
        Some(tokmd_types::SCHEMA_VERSION)
    );
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn host_analysis_applies_exclusions_before_capping_sources_and_assets() -> anyhow::Result<()> {
    use anyhow::Context;
    use tokmd_core::{analyze_workflow, settings::AnalyzeSettings};

    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("a.rs"), "fn a() {} // FIXME FIXME\n")?;
    fs::write(dir.path().join("b.rs"), "fn b() {} // TODO\n")?;
    fs::write(dir.path().join("a.png"), "excluded")?;
    fs::write(dir.path().join("b.png"), "selected")?;
    let mut scan = ScanSettings::for_paths(vec![dir.path().display().to_string()]);
    scan.options.excluded = vec!["a.*".into()];
    let analyze = |preset: &str| {
        analyze_workflow(
            &scan,
            &AnalyzeSettings {
                preset: preset.to_owned(),
                git: Some(false),
                max_files: Some(2),
                ..Default::default()
            },
        )
    };
    let health = analyze("health")?;
    let derived = health.derived.context("inventory")?;
    assert_eq!(derived.totals.files, 1);
    assert_eq!(derived.todo.context("tags")?.total, 1);
    let complexity = health.complexity.context("complexity")?;
    assert_eq!(complexity.total_functions, 1);
    // Absolute inputs keep the same caller-visible names as the export.
    let label = |name| tokmd_model::native_report_path(&dir.path().join(name), None);
    assert_eq!(
        complexity.files.first().map(|file| file.path.as_str()),
        Some(label("b.rs")?.as_str())
    );
    let assets = analyze("supply")?.assets.context("assets")?;
    assert_eq!(assets.total_files, 1);
    assert_eq!(assets.total_bytes, 8);
    assert_eq!(
        assets.top_files.first().map(|f| f.path.as_str()),
        Some(label("b.png")?.as_str())
    );
    Ok(())
}

#[cfg(feature = "analysis")]
fn assert_host_effort(
    paths: &[&std::path::Path],
    generated: usize,
    vendored: usize,
    authored: usize,
) -> anyhow::Result<()> {
    use anyhow::Context;
    use tokmd_core::{analyze_workflow, settings::AnalyzeSettings};

    let scan = ScanSettings::for_paths(paths.iter().map(|p| p.display().to_string()).collect());
    let settings = AnalyzeSettings {
        preset: "estimate".to_owned(),
        git: Some(false),
        ..Default::default()
    };
    let effort = analyze_workflow(&scan, &settings)?.effort;
    let basis = effort.context("effort estimate")?.size_basis;
    assert_eq!(
        (
            basis.generated_lines,
            basis.vendored_lines,
            basis.authored_lines
        ),
        (generated, vendored, authored),
        "{paths:?}"
    );

    let options = serde_json::json!({"paths": paths, "preset": "estimate", "git": false});
    let response: serde_json::Value =
        serde_json::from_str(&run_json("analyze", &options.to_string()))?;
    assert_eq!(response["ok"], true, "{response}");
    let ffi = response
        .pointer("/data/effort/size_basis")
        .context("FFI response missing effort size basis")?;
    assert_eq!(ffi["generated_lines"], generated, "{paths:?}");
    assert_eq!(ffi["vendored_lines"], vendored, "{paths:?}");
    assert_eq!(ffi["authored_lines"], authored, "{paths:?}");
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn host_effort_reads_gitattributes_from_the_scanned_repository() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let main = dir.path().join("main.rs");
    let generated = dir.path().join("a.pb.rs");
    fs::write(
        dir.path().join(".gitattributes"),
        "*.pb.rs linguist-generated\n",
    )?;
    fs::write(&generated, "fn a() {}\nfn b() {}\n")?;
    fs::write(&main, "fn main() {}\n")?;
    // A selected file uses the attributes beside it.
    for first in [dir.path(), main.as_path()] {
        assert_host_effort(&[first, &generated], 2, 0, 1)?;
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn host_effort_matches_rules_and_reads_markers_using_selected_files() -> anyhow::Result<()> {
    let cwd = std::env::current_dir()?;
    let dir = tempfile::tempdir_in(&cwd)?;
    let repo = dir.path().join("project");
    fs::create_dir_all(repo.join("models"))?;
    fs::write(repo.join(".gitattributes"), "models/ linguist-generated\n")?;
    fs::write(repo.join("models/schema.rs"), "fn a() {}\nfn b() {}\n")?;
    fs::write(
        repo.join("client.rs"),
        "// Generated by a tool\nfn c() {}\n",
    )?;
    fs::write(repo.join("main.rs"), "fn main() {}\n")?;
    // On Unix the leading slash is absent from display labels.
    for path in [repo.as_path(), repo.strip_prefix(&cwd)?] {
        assert_host_effort(&[path], 3, 0, 1)?;
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn host_effort_keeps_vendor_component_when_a_file_is_the_first_input() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let folder = dir.path().join("vendor/pkg/src");
    fs::create_dir_all(&folder)?;
    // Without a checkout, nothing separates vendor/ from the host folders.
    fs::create_dir(dir.path().join(".git"))?;
    fs::write(dir.path().join(".git/HEAD"), "ref: refs/heads/main\n")?;
    let source = folder.join("lib.rs");
    fs::write(&source, "fn dependency() {}\n")?;
    for path in [&source, &folder] {
        assert_host_effort(&[path], 0, 1, 0)?;
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn host_effort_ignores_folders_above_the_input() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for ancestor in ["build", "target", "dist", "generated", "deps", "vendor"] {
        let repo = dir.path().join(ancestor).join("project");
        fs::create_dir_all(repo.join("vendor"))?;
        fs::create_dir_all(repo.join("src/generated"))?;
        fs::write(repo.join("src/main.rs"), "fn main() {}\n")?;
        fs::write(repo.join("vendor/lib.rs"), "fn a() {}\nfn b() {}\n")?;
        fs::write(
            repo.join("src/generated/api.rs"),
            "fn c() {}\nfn d() {}\nfn e() {}\n",
        )?;
        assert_host_effort(&[&repo], 3, 2, 1)?;
        assert_host_effort(&[&repo.join("src/main.rs")], 0, 0, 1)?;
        // A checkout also gives separately selected folders their context.
        fs::create_dir(repo.join(".git"))?;
        fs::write(repo.join(".git/HEAD"), "ref: refs/heads/main\n")?;
        assert_host_effort(&[&repo.join("src"), &repo.join("vendor")], 3, 2, 1)?;
    }
    Ok(())
}
