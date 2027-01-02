//! W54: Comprehensive enricher coverage for `analysis assets module`.
//!
//! Targets asset scanning, dependency lockfile detection, edge cases,
//! nested assets, deterministic ordering, and serialization contracts.

use super::{first_lockfile, write_file};
use anyhow::Context as _;
use std::path::PathBuf;

use crate::assets::{build_assets_report, build_dependency_report};
use tempfile::TempDir;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

// ===========================================================================
// 1. Mixed extensions – only recognized ones counted
// ===========================================================================
#[test]
fn mixed_extensions_only_recognized_counted() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "logo.png", &[0u8; 100])?,
        write_file(tmp.path(), "readme.md", b"# hi")?,
        write_file(tmp.path(), "data.json", b"{}")?,
        write_file(tmp.path(), "music.mp3", &[0u8; 200])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.total_files, 2);
    assert_eq!(report.total_bytes, 300);
    Ok(())
}

// ===========================================================================
// 2. Case-insensitive extension matching
// ===========================================================================
#[test]
fn extensions_case_insensitive() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "IMG.PNG", &[0u8; 50])?,
        write_file(tmp.path(), "VID.MP4", &[0u8; 80])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.total_files, 2);
    assert_eq!(report.categories.len(), 2);
    Ok(())
}

// ===========================================================================
// 3. Deeply nested asset paths normalized
// ===========================================================================
#[test]
fn deeply_nested_asset_paths_normalized() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let rel = write_file(tmp.path(), "a/b/c/d/icon.svg", &[0u8; 32])?;
    let report = build_assets_report(tmp.path(), &[rel])?;
    let first_top_file = report
        .top_files
        .first()
        .context("expected first top file")?;
    assert_eq!(first_top_file.path, "a/b/c/d/icon.svg");
    assert!(!first_top_file.path.contains('\\'));
    Ok(())
}

// ===========================================================================
// 4. Categories sorted by bytes descending, ties broken by name
// ===========================================================================
#[test]
fn categories_deterministic_sort_tiebreak() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.ttf", &[0u8; 50])?,
        write_file(tmp.path(), "b.mp3", &[0u8; 50])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.categories.len(), 2);
    // Same bytes → alphabetical: audio < font
    assert_eq!(report.categories[0].category, "audio");
    assert_eq!(report.categories[1].category, "font");
    Ok(())
}

// ===========================================================================
// 5. Top files tiebreak by path ascending
// ===========================================================================
#[test]
fn top_files_tiebreak_by_path() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "z.png", &[0u8; 100])?,
        write_file(tmp.path(), "a.png", &[0u8; 100])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(
        report
            .top_files
            .first()
            .context("expected first top file")?
            .path,
        "a.png"
    );
    assert_eq!(
        report
            .top_files
            .get(1)
            .context("expected second top file")?
            .path,
        "z.png"
    );
    Ok(())
}

// ===========================================================================
// 6. Extension field on AssetFileRow is lowercase
// ===========================================================================
#[test]
fn asset_file_row_extension_lowercase() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![write_file(tmp.path(), "pic.PNG", &[0u8; 10])?];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(
        report
            .top_files
            .first()
            .context("expected first top file")?
            .extension,
        "png"
    );
    Ok(())
}

// ===========================================================================
// 7. Category field on AssetFileRow matches expected string
// ===========================================================================
#[test]
fn asset_file_row_category_correct() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![write_file(tmp.path(), "app.exe", &[0u8; 10])?];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(
        report
            .top_files
            .first()
            .context("expected first top file")?
            .category,
        "binary"
    );
    Ok(())
}

// ===========================================================================
// 8. All six categories discoverable in single report
// ===========================================================================
#[test]
fn all_six_categories_in_one_report() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.png", &[0u8; 10])?,  // image
        write_file(tmp.path(), "b.mp4", &[0u8; 10])?,  // video
        write_file(tmp.path(), "c.wav", &[0u8; 10])?,  // audio
        write_file(tmp.path(), "d.zip", &[0u8; 10])?,  // archive
        write_file(tmp.path(), "e.dll", &[0u8; 10])?,  // binary
        write_file(tmp.path(), "f.woff", &[0u8; 10])?, // font
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.categories.len(), 6);
    let names: Vec<&str> = report
        .categories
        .iter()
        .map(|c| c.category.as_str())
        .collect();
    for cat in &["image", "video", "audio", "archive", "binary", "font"] {
        assert!(names.contains(cat), "missing category {cat}");
    }
    Ok(())
}

// ===========================================================================
// 9. Multiple extensions aggregated into same category
// ===========================================================================
#[test]
fn multiple_extensions_same_category() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.png", &[0u8; 10])?,
        write_file(tmp.path(), "b.jpg", &[0u8; 20])?,
        write_file(tmp.path(), "c.gif", &[0u8; 30])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.categories.len(), 1);
    assert_eq!(report.categories[0].files, 3);
    assert_eq!(report.categories[0].bytes, 60);
    Ok(())
}

// ===========================================================================
// 10. Dependency report with invalid JSON in package-lock
// ===========================================================================
#[test]
fn dependency_npm_invalid_json() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let rel = write_file(tmp.path(), "package-lock.json", b"NOT JSON")?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    assert_eq!(first_lockfile(&report)?.dependencies, 0);
    Ok(())
}

// ===========================================================================
// 11. Dependency report path normalized
// ===========================================================================
#[test]
fn dependency_lockfile_path_normalized() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = "[[package]]\nname = \"x\"\n";
    let rel = write_file(tmp.path(), "sub/Cargo.lock", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    let lockfile = first_lockfile(&report)?;
    assert_eq!(lockfile.path, "sub/Cargo.lock");
    assert!(!lockfile.path.contains('\\'));
    Ok(())
}

// ===========================================================================
// 12. Cargo.lock with many packages
// ===========================================================================
#[test]
fn dependency_cargo_lock_many_packages() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let mut content = String::new();
    for i in 0..50 {
        content.push_str(&format!("[[package]]\nname = \"pkg-{i}\"\n\n"));
    }
    let rel = write_file(tmp.path(), "Cargo.lock", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    assert_eq!(first_lockfile(&report)?.dependencies, 50);
    assert_eq!(report.total, 50);
    Ok(())
}

// ===========================================================================
// 13. go.sum deduplicates by module@version
// ===========================================================================
#[test]
fn dependency_go_sum_deduplicates() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = "\
github.com/a/b v1.0.0 h1:aaa=\n\
github.com/a/b v1.0.0 h1:bbb=\n\
github.com/c/d v2.0.0 h1:ccc=\n";
    let rel = write_file(tmp.path(), "go.sum", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    // a/b@v1.0.0 appears twice but counted once; c/d@v2.0.0 once
    assert_eq!(first_lockfile(&report)?.dependencies, 2);
    Ok(())
}

// ===========================================================================
// 14. Gemfile.lock with nested dependencies
// ===========================================================================
#[test]
fn dependency_gemfile_lock_nested() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    // The parser counts lines that start with 4 spaces and contain '('.
    // Sub-dependencies have 6+ spaces so they're also counted.
    let content = "GEM\n  remote: https://rubygems.org/\n  specs:\n    rails (7.0.0)\n      actionpack (= 7.0.0)\n    rack (2.2.0)\n\nPLATFORMS\n  ruby\n";
    let rel = write_file(tmp.path(), "Gemfile.lock", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    // rails + actionpack (sub-dep with 6 spaces still starts_with 4 spaces) + rack = 3
    assert_eq!(first_lockfile(&report)?.dependencies, 3);
    Ok(())
}

// ===========================================================================
// 15. Assets report deterministic across repeated calls
// ===========================================================================
#[test]
fn assets_deterministic_ordering() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "c.zip", &[0u8; 30])?,
        write_file(tmp.path(), "a.png", &[0u8; 20])?,
        write_file(tmp.path(), "b.mp3", &[0u8; 10])?,
    ];
    let r1 = build_assets_report(tmp.path(), &files)?;
    let r2 = build_assets_report(tmp.path(), &files)?;
    assert_eq!(r1.categories.len(), r2.categories.len());
    for (a, b) in r1.categories.iter().zip(r2.categories.iter()) {
        assert_eq!(a.category, b.category);
        assert_eq!(a.bytes, b.bytes);
    }
    Ok(())
}

// ===========================================================================
// 16. Dependency report deterministic
// ===========================================================================
#[test]
fn dependency_deterministic_ordering() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let cargo = "[[package]]\nname = \"z\"\n\n[[package]]\nname = \"a\"\n";
    let rel = write_file(tmp.path(), "Cargo.lock", cargo.as_bytes())?;
    let r1 = build_dependency_report(tmp.path(), std::slice::from_ref(&rel))?;
    let r2 = build_dependency_report(tmp.path(), std::slice::from_ref(&rel))?;
    assert_eq!(r1.total, r2.total);
    assert_eq!(
        first_lockfile(&r1)?.dependencies,
        first_lockfile(&r2)?.dependencies
    );
    Ok(())
}

// ===========================================================================
// 17. Yarn.lock with comment-only content
// ===========================================================================
#[test]
fn dependency_yarn_lock_comments_only() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = "# THIS IS AN AUTOGENERATED FILE.\n# yarn lockfile v1\n\n";
    let rel = write_file(tmp.path(), "yarn.lock", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    assert_eq!(first_lockfile(&report)?.dependencies, 0);
    Ok(())
}

// ===========================================================================
// 18. pnpm-lock with no package lines
// ===========================================================================
#[test]
fn dependency_pnpm_lock_empty_packages() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = "lockfileVersion: 5.4\n\npackages:\n";
    let rel = write_file(tmp.path(), "pnpm-lock.yaml", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    assert_eq!(first_lockfile(&report)?.dependencies, 0);
    Ok(())
}

// ===========================================================================
// 19. Assets with zero-byte file (extension recognized)
// ===========================================================================
#[test]
fn assets_zero_byte_file() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![write_file(tmp.path(), "empty.png", &[])?];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.total_files, 1);
    assert_eq!(report.total_bytes, 0);
    Ok(())
}

// ===========================================================================
// 20. package-lock.json with only root key
// ===========================================================================
#[test]
fn dependency_npm_only_root_key() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = r#"{"packages": {"": {"name": "myapp"}}}"#;
    let rel = write_file(tmp.path(), "package-lock.json", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    assert_eq!(first_lockfile(&report)?.dependencies, 0);
    Ok(())
}

// ===========================================================================
// 21. Exactly 10 top files returned when there are 10 assets
// ===========================================================================
#[test]
fn top_files_exactly_ten() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files: Vec<PathBuf> = (0..10)
        .map(|i| write_file(tmp.path(), &format!("f{i}.png"), &vec![0u8; (i + 1) * 5]))
        .collect::<std::io::Result<Vec<_>>>()?;
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.top_files.len(), 10);
    Ok(())
}

// ===========================================================================
// 22. Fewer than 10 assets returns all
// ===========================================================================
#[test]
fn top_files_fewer_than_ten() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.png", &[0u8; 10])?,
        write_file(tmp.path(), "b.mp4", &[0u8; 20])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.top_files.len(), 2);
    Ok(())
}
