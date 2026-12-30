//! Edge-case and boundary-condition tests for tokmd-scan.

use std::path::PathBuf;
use tokmd_scan::scan;
use tokmd_settings::ScanOptions;
use tokmd_types::ConfigMode;

fn default_opts() -> ScanOptions {
    ScanOptions {
        excluded: vec![],
        config: ConfigMode::None,
        hidden: false,
        no_ignore: false,
        no_ignore_parent: false,
        no_ignore_dot: false,
        no_ignore_vcs: false,
        treat_doc_strings_as_comments: false,
    }
}

// ---------------------------------------------------------------------------
// Non-existent path
// ---------------------------------------------------------------------------

#[test]
fn scan_nonexistent_path_errors_not_panics() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let missing = dir.path().join("missing-child");
    let opts = default_opts();
    let result = scan(&[missing], &opts);
    assert!(result.is_err());
    let msg = result.unwrap_err().to_string();
    assert!(msg.contains("Path not found"), "unexpected error: {msg}");
    Ok(())
}

// ---------------------------------------------------------------------------
// Empty directory
// ---------------------------------------------------------------------------

#[test]
fn scan_empty_directory_succeeds() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let opts = default_opts();
    let result = scan(&[dir.path().to_path_buf()], &opts);
    assert!(result.is_ok());
    let langs = result?;
    // An empty directory should produce an empty languages map
    assert!(langs.is_empty());
    Ok(())
}

// ---------------------------------------------------------------------------
// Path with spaces
// ---------------------------------------------------------------------------

#[test]
fn scan_path_with_spaces() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let spaced = dir.path().join("my project");
    std::fs::create_dir_all(&spaced)?;
    std::fs::write(spaced.join("main.rs"), "fn main() {}\n")?;

    let opts = default_opts();
    let result = scan(&[spaced], &opts);
    assert!(result.is_ok());
    let langs = result?;
    assert!(!langs.is_empty(), "should find at least one file");
    Ok(())
}

// ---------------------------------------------------------------------------
// Very deep directory nesting
// ---------------------------------------------------------------------------

#[test]
fn scan_deep_directory_nesting() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut deep = dir.path().to_path_buf();
    for i in 0..15 {
        deep = deep.join(format!("level_{i}"));
    }
    std::fs::create_dir_all(&deep)?;
    std::fs::write(deep.join("deep.rs"), "fn deep() {}\n")?;

    let opts = default_opts();
    let result = scan(&[dir.path().to_path_buf()], &opts);
    assert!(result.is_ok());
    let langs = result?;
    assert!(!langs.is_empty(), "should find the deeply nested file");
    Ok(())
}

// ---------------------------------------------------------------------------
// Multiple paths, one valid and one invalid
// ---------------------------------------------------------------------------

#[test]
fn scan_mixed_valid_invalid_paths_errors() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("lib.rs"), "// comment\n")?;
    let opts = default_opts();
    let result = scan(
        &[dir.path().to_path_buf(), PathBuf::from("/nonexistent/fake")],
        &opts,
    );
    assert!(result.is_err());
    Ok(())
}

// ---------------------------------------------------------------------------
// Excluded patterns filter results
// ---------------------------------------------------------------------------

#[test]
fn scan_excluded_patterns_applied() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("keep.rs"), "fn keep() {}\n")?;
    std::fs::write(dir.path().join("skip.py"), "print('skip')\n")?;

    let mut opts = default_opts();
    opts.excluded = vec!["*.py".to_string()];
    let result = scan(&[dir.path().to_path_buf()], &opts);
    assert!(result.is_ok());
    let langs = result?;
    assert!(
        langs.get(&tokei::LanguageType::Python).is_none(),
        "python files should be excluded"
    );
    Ok(())
}
