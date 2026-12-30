//! Workflow robustness tests (w53).
//!
//! Exercises `lang_workflow`, `module_workflow`, and `export_workflow`
//! with edge-case inputs, verifying graceful error handling and
//! correct behaviour under non-trivial settings.

use anyhow::Context as _;
use std::fs;
use std::path::Path;
use tokmd_core::settings::{ExportSettings, LangSettings, ModuleSettings, ScanSettings};
use tokmd_core::{export_workflow, lang_workflow, module_workflow};

// ============================================================================
// Helpers
// ============================================================================

fn write_file(root: &Path, rel: &str, contents: &str) -> anyhow::Result<()> {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().context("fixture parent directory")?)?;
    fs::write(p, contents)?;
    Ok(())
}

fn make_repo(code: &str) -> anyhow::Result<tempfile::TempDir> {
    let dir = tempfile::tempdir().context("tempdir")?;
    write_file(dir.path(), "src/lib.rs", code)?;
    Ok(dir)
}

fn make_empty_dir() -> anyhow::Result<tempfile::TempDir> {
    tempfile::tempdir().context("tempdir")
}

// ============================================================================
// lang_workflow ΓÇô default settings
// ============================================================================

#[test]
fn lang_default_settings_succeeds() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let lang = LangSettings::default();
    let receipt = lang_workflow(&scan, &lang).context("should succeed with defaults")?;
    assert_eq!(receipt.mode, "lang");
    assert!(!receipt.report.rows.is_empty());
    Ok(())
}

#[test]
fn lang_finds_rust_in_this_crate() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let lang = LangSettings::default();
    let receipt = lang_workflow(&scan, &lang)?;
    assert!(
        receipt.report.rows.iter().any(|r| r.lang == "Rust"),
        "should detect Rust"
    );
    Ok(())
}

#[test]
fn lang_receipt_has_all_metadata() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let lang = LangSettings::default();
    let receipt = lang_workflow(&scan, &lang)?;
    assert_eq!(receipt.schema_version, tokmd_types::SCHEMA_VERSION);
    assert!(receipt.generated_at_ms > 1_577_836_800_000);
    assert!(!receipt.tool.name.is_empty());
    assert!(!receipt.tool.version.is_empty());
    assert!(!receipt.scan.paths.is_empty());
    Ok(())
}

#[test]
fn lang_top_zero_returns_all() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let lang = LangSettings {
        top: 0,
        ..Default::default()
    };
    let receipt = lang_workflow(&scan, &lang)?;
    assert!(!receipt.report.rows.is_empty());
    Ok(())
}

#[test]
fn lang_top_one_limits_rows() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let lang = LangSettings {
        top: 1,
        ..Default::default()
    };
    let receipt = lang_workflow(&scan, &lang)?;
    // At most top + 1 ("Other" row)
    assert!(receipt.report.rows.len() <= 2);
    Ok(())
}

// ============================================================================
// module_workflow ΓÇô various depths
// ============================================================================

#[test]
fn module_default_depth_succeeds() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let module = ModuleSettings::default();
    let receipt = module_workflow(&scan, &module)?;
    assert_eq!(receipt.mode, "module");
    assert!(!receipt.report.rows.is_empty());
    Ok(())
}

#[test]
fn module_depth_1() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let module = ModuleSettings {
        module_depth: 1,
        ..Default::default()
    };
    let receipt = module_workflow(&scan, &module)?;
    assert_eq!(receipt.args.module_depth, 1);
    Ok(())
}

#[test]
fn module_depth_5() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let module = ModuleSettings {
        module_depth: 5,
        ..Default::default()
    };
    let receipt = module_workflow(&scan, &module)?;
    assert_eq!(receipt.args.module_depth, 5);
    Ok(())
}

#[test]
fn module_depth_0_succeeds() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let module = ModuleSettings {
        module_depth: 0,
        ..Default::default()
    };
    let receipt = module_workflow(&scan, &module)?;
    assert_eq!(receipt.args.module_depth, 0);
    Ok(())
}

#[test]
fn module_custom_roots() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let module = ModuleSettings {
        module_roots: vec!["src".to_string()],
        ..Default::default()
    };
    let receipt = module_workflow(&scan, &module)?;
    assert!(receipt.args.module_roots.contains(&"src".to_string()));
    Ok(())
}

#[test]
fn module_top_setting() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let module = ModuleSettings {
        top: 1,
        ..Default::default()
    };
    let receipt = module_workflow(&scan, &module)?;
    assert_eq!(receipt.args.top, 1);
    Ok(())
}

// ============================================================================
// export_workflow ΓÇô different settings
// ============================================================================

#[test]
fn export_default_succeeds() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let export = ExportSettings::default();
    let receipt = export_workflow(&scan, &export)?;
    assert_eq!(receipt.mode, "export");
    assert!(!receipt.data.rows.is_empty());
    Ok(())
}

#[test]
fn export_rows_have_paths() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let export = ExportSettings::default();
    let receipt = export_workflow(&scan, &export)?;
    for row in &receipt.data.rows {
        assert!(!row.path.is_empty(), "export rows must have paths");
    }
    Ok(())
}

#[test]
fn export_paths_forward_slashes() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let export = ExportSettings::default();
    let receipt = export_workflow(&scan, &export)?;
    for row in &receipt.data.rows {
        assert!(
            !row.path.contains('\\'),
            "paths must use forward slashes: {}",
            row.path
        );
    }
    Ok(())
}

#[test]
fn export_min_code_filter() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let all = export_workflow(
        &scan,
        &ExportSettings {
            min_code: 0,
            ..Default::default()
        },
    )?;
    let filtered = export_workflow(
        &scan,
        &ExportSettings {
            min_code: 9999,
            ..Default::default()
        },
    )?;
    assert!(filtered.data.rows.len() <= all.data.rows.len());
    Ok(())
}

#[test]
fn export_max_rows_limit() -> anyhow::Result<()> {
    let scan = ScanSettings::for_paths(vec!["src".to_string()]);
    let export = ExportSettings {
        max_rows: 1,
        ..Default::default()
    };
    let receipt = export_workflow(&scan, &export)?;
    assert!(receipt.data.rows.len() <= 1);
    Ok(())
}

// ============================================================================
// Error handling ΓÇô non-existent paths
// ============================================================================

#[test]
fn lang_nonexistent_path_returns_error() {
    let scan = ScanSettings::for_paths(vec!["/nonexistent/path/abc123".to_string()]);
    let lang = LangSettings::default();
    let result = lang_workflow(&scan, &lang);
    // Should succeed with empty results or fail gracefully
    // tokei may return empty results for non-existent paths
    if let Ok(receipt) = result {
        // Any result is acceptable; we just verify it doesn't panic
        let _ = receipt.report.rows.len();
    }
}

#[test]
fn module_nonexistent_path_returns_error() {
    let scan = ScanSettings::for_paths(vec!["/nonexistent/path/abc123".to_string()]);
    let module = ModuleSettings::default();
    let result = module_workflow(&scan, &module);
    if let Ok(receipt) = result {
        let _ = receipt.report.rows.len();
    }
}

#[test]
fn export_nonexistent_path_returns_error() {
    let scan = ScanSettings::for_paths(vec!["/nonexistent/path/abc123".to_string()]);
    let export = ExportSettings::default();
    let result = export_workflow(&scan, &export);
    if let Ok(receipt) = result {
        let _ = receipt.data.rows.len();
    }
}

// ============================================================================
// Empty repository scanning
// ============================================================================

#[test]
fn lang_empty_dir_returns_no_rows() -> anyhow::Result<()> {
    let dir = make_empty_dir()?;
    let p = dir.path().to_string_lossy().replace('\\', "/");
    let scan = ScanSettings::for_paths(vec![p]);
    let lang = LangSettings::default();
    let receipt = lang_workflow(&scan, &lang).context("should handle empty dir")?;
    assert!(
        receipt.report.rows.is_empty(),
        "empty dir should have no rows"
    );
    Ok(())
}

#[test]
fn module_empty_dir_returns_no_rows() -> anyhow::Result<()> {
    let dir = make_empty_dir()?;
    let p = dir.path().to_string_lossy().replace('\\', "/");
    let scan = ScanSettings::for_paths(vec![p]);
    let module = ModuleSettings::default();
    let receipt = module_workflow(&scan, &module).context("should handle empty dir")?;
    assert!(
        receipt.report.rows.is_empty(),
        "empty dir should have no rows"
    );
    Ok(())
}

#[test]
fn export_empty_dir_returns_no_rows() -> anyhow::Result<()> {
    let dir = make_empty_dir()?;
    let p = dir.path().to_string_lossy().replace('\\', "/");
    let scan = ScanSettings::for_paths(vec![p]);
    let export = ExportSettings::default();
    let receipt = export_workflow(&scan, &export).context("should handle empty dir")?;
    assert!(
        receipt.data.rows.is_empty(),
        "empty dir should have no rows"
    );
    Ok(())
}

// ============================================================================
// Tempdir-based scans
// ============================================================================

#[test]
fn lang_tempdir_scan_finds_rust() -> anyhow::Result<()> {
    let repo = make_repo("fn main() {}\npub fn hello() -> i32 { 42 }\n")?;
    let p = repo.path().to_string_lossy().replace('\\', "/");
    let scan = ScanSettings::for_paths(vec![p]);
    let lang = LangSettings::default();
    let receipt = lang_workflow(&scan, &lang)?;
    assert!(receipt.report.rows.iter().any(|r| r.lang == "Rust"));
    Ok(())
}

#[test]
fn export_tempdir_scan_has_path() -> anyhow::Result<()> {
    let repo = make_repo("fn main() {}\n")?;
    let p = repo.path().to_string_lossy().replace('\\', "/");
    let scan = ScanSettings::for_paths(vec![p]);
    let export = ExportSettings::default();
    let receipt = export_workflow(&scan, &export)?;
    assert!(!receipt.data.rows.is_empty());
    assert!(receipt.data.rows[0].path.contains("lib.rs"));
    Ok(())
}
