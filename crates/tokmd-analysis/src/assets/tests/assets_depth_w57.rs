//! W57 depth tests for `analysis assets module`.
//!
//! Covers asset detection across all six categories, lockfile parsing for
//! every supported format, classification edge cases, report generation
//! with mixed types, deterministic ordering, and serde roundtrips.

use super::{first_lockfile, write_file};
use anyhow::Context as _;
use std::path::PathBuf;

use crate::assets::{build_assets_report, build_dependency_report};
use tempfile::TempDir;
use tokmd_analysis_types::{
    AssetCategoryRow, AssetFileRow, AssetReport, DependencyReport, LockfileReport,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

// ===========================================================================
// 1. Image category covers all 9 extensions
// ===========================================================================
#[test]
fn image_all_extensions() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let exts = [
        "png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "tiff", "ico",
    ];
    let files: Vec<PathBuf> = exts
        .iter()
        .map(|e| write_file(tmp.path(), &format!("img.{e}"), &[0u8; 16]))
        .collect::<std::io::Result<Vec<_>>>()?;
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.categories.len(), 1);
    assert_eq!(report.categories[0].category, "image");
    assert_eq!(report.categories[0].files, 9);
    assert_eq!(report.categories[0].extensions.len(), 9);
    Ok(())
}

// ===========================================================================
// 2. Video extensions: mpeg and mpg
// ===========================================================================
#[test]
fn video_mpeg_and_mpg() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.mpeg", &[0u8; 10])?,
        write_file(tmp.path(), "b.mpg", &[0u8; 10])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    let first_category = report
        .categories
        .first()
        .context("expected first category")?;
    assert_eq!(first_category.category, "video");
    assert_eq!(first_category.files, 2);
    Ok(())
}

// ===========================================================================
// 3. Audio category covers m4a
// ===========================================================================
#[test]
fn audio_m4a_extension() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![write_file(tmp.path(), "track.m4a", &[0u8; 10])?];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(
        report
            .categories
            .first()
            .context("expected first category")?
            .category,
        "audio"
    );
    Ok(())
}

// ===========================================================================
// 4. Archive: xz and 7z
// ===========================================================================
#[test]
fn archive_xz_and_7z() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.xz", &[0u8; 10])?,
        write_file(tmp.path(), "b.7z", &[0u8; 10])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    let first_category = report
        .categories
        .first()
        .context("expected first category")?;
    assert_eq!(first_category.category, "archive");
    assert_eq!(first_category.files, 2);
    Ok(())
}

// ===========================================================================
// 5. Binary: jar and class
// ===========================================================================
#[test]
fn binary_jar_and_class() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "app.jar", &[0u8; 10])?,
        write_file(tmp.path(), "Main.class", &[0u8; 10])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    let first_category = report
        .categories
        .first()
        .context("expected first category")?;
    assert_eq!(first_category.category, "binary");
    assert_eq!(first_category.files, 2);
    Ok(())
}

// ===========================================================================
// 6. Font: woff and woff2
// ===========================================================================
#[test]
fn font_woff_woff2() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.woff", &[0u8; 10])?,
        write_file(tmp.path(), "b.woff2", &[0u8; 10])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    let first_category = report
        .categories
        .first()
        .context("expected first category")?;
    assert_eq!(first_category.category, "font");
    assert_eq!(first_category.files, 2);
    Ok(())
}

// ===========================================================================
// 7. Unrecognised extensions are skipped
// ===========================================================================
#[test]
fn unrecognised_extensions_skipped() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.rs", b"fn main() {}")?,
        write_file(tmp.path(), "b.py", b"print()")?,
        write_file(tmp.path(), "c.toml", b"[package]")?,
        write_file(tmp.path(), "d.xml", b"<root/>")?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.total_files, 0);
    assert_eq!(report.total_bytes, 0);
    Ok(())
}

// ===========================================================================
// 8. Files without extension are skipped
// ===========================================================================
#[test]
fn no_extension_files_skipped() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "Makefile", b"all:")?,
        write_file(tmp.path(), "LICENSE", b"MIT")?,
        write_file(tmp.path(), "Dockerfile", b"FROM rust")?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.total_files, 0);
    Ok(())
}

// ===========================================================================
// 9. Empty file list ΓåÆ zero everything
// ===========================================================================
#[test]
fn empty_file_list_assets() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let report = build_assets_report(tmp.path(), &[])?;
    assert_eq!(report.total_files, 0);
    assert_eq!(report.total_bytes, 0);
    assert!(report.categories.is_empty());
    assert!(report.top_files.is_empty());
    Ok(())
}

// ===========================================================================
// 10. Mixed categories: bytes totals are correct
// ===========================================================================
#[test]
fn mixed_categories_bytes_sum() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.png", &[0u8; 100])?,
        write_file(tmp.path(), "b.mp4", &[0u8; 200])?,
        write_file(tmp.path(), "c.mp3", &[0u8; 50])?,
        write_file(tmp.path(), "d.zip", &[0u8; 150])?,
        write_file(tmp.path(), "e.exe", &[0u8; 75])?,
        write_file(tmp.path(), "f.ttf", &[0u8; 25])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.total_files, 6);
    assert_eq!(report.total_bytes, 600);
    let sum: u64 = report.categories.iter().map(|c| c.bytes).sum();
    assert_eq!(report.total_bytes, sum);
    Ok(())
}

// ===========================================================================
// 11. Categories sorted by bytes desc, then name asc
// ===========================================================================
#[test]
fn categories_sort_order() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.ttf", &[0u8; 100])?, // font
        write_file(tmp.path(), "b.exe", &[0u8; 100])?, // binary
        write_file(tmp.path(), "c.mp3", &[0u8; 200])?, // audio
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(
        report
            .categories
            .first()
            .context("expected first category")?
            .category,
        "audio"
    ); // 200
    assert_eq!(
        report
            .categories
            .get(1)
            .context("expected second category")?
            .category,
        "binary"
    ); // 100
    assert_eq!(
        report
            .categories
            .get(2)
            .context("expected third category")?
            .category,
        "font"
    ); // 100
    Ok(())
}

// ===========================================================================
// 12. Top files capped at 10
// ===========================================================================
#[test]
fn top_files_cap_at_10() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files: Vec<PathBuf> = (0..20)
        .map(|i| write_file(tmp.path(), &format!("f{i}.png"), &vec![0u8; (i + 1) * 10]))
        .collect::<std::io::Result<Vec<_>>>()?;
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.top_files.len(), 10);
    // First file has the most bytes
    assert!(report.top_files[0].bytes >= report.top_files[9].bytes);
    Ok(())
}

// ===========================================================================
// 13. Top files tiebreak by path ascending
// ===========================================================================
#[test]
fn top_files_tiebreak_path_asc() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "z.png", &[0u8; 50])?,
        write_file(tmp.path(), "a.png", &[0u8; 50])?,
        write_file(tmp.path(), "m.png", &[0u8; 50])?,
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
        "m.png"
    );
    assert_eq!(
        report
            .top_files
            .get(2)
            .context("expected third top file")?
            .path,
        "z.png"
    );
    Ok(())
}

// ===========================================================================
// 14. Paths normalized to forward slashes
// ===========================================================================
#[test]
fn paths_forward_slashes() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let rel = write_file(tmp.path(), "deep/nested/dir/logo.svg", &[0u8; 32])?;
    let report = build_assets_report(tmp.path(), &[rel])?;
    let first_top_file = report
        .top_files
        .first()
        .context("expected first top file")?;
    assert_eq!(first_top_file.path, "deep/nested/dir/logo.svg");
    assert!(!first_top_file.path.contains('\\'));
    Ok(())
}

// ===========================================================================
// 15. Extension stored lowercase
// ===========================================================================
#[test]
fn extension_lowercase() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![write_file(tmp.path(), "IMG.PNG", &[0u8; 10])?];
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
// 16. AssetReport serde roundtrip
// ===========================================================================
#[test]
fn asset_report_serde_roundtrip() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "a.png", &[0u8; 100])?,
        write_file(tmp.path(), "b.mp4", &[0u8; 200])?,
        write_file(tmp.path(), "c.zip", &[0u8; 50])?,
    ];
    let report = build_assets_report(tmp.path(), &files)?;
    let json = serde_json::to_string(&report)?;
    let rt: AssetReport = serde_json::from_str(&json)?;
    assert_eq!(rt.total_files, report.total_files);
    assert_eq!(rt.total_bytes, report.total_bytes);
    assert_eq!(rt.categories.len(), report.categories.len());
    assert_eq!(rt.top_files.len(), report.top_files.len());
    Ok(())
}

// ===========================================================================
// 17. AssetCategoryRow serde roundtrip
// ===========================================================================
#[test]
fn asset_category_row_serde_roundtrip() -> anyhow::Result<()> {
    let row = AssetCategoryRow {
        category: "image".to_string(),
        files: 5,
        bytes: 1024,
        extensions: vec!["png".to_string(), "jpg".to_string()],
    };
    let json = serde_json::to_string(&row)?;
    let rt: AssetCategoryRow = serde_json::from_str(&json)?;
    assert_eq!(rt.category, "image");
    assert_eq!(rt.files, 5);
    assert_eq!(rt.bytes, 1024);
    assert_eq!(rt.extensions, vec!["png", "jpg"]);
    Ok(())
}

// ===========================================================================
// 18. AssetFileRow serde roundtrip
// ===========================================================================
#[test]
fn asset_file_row_serde_roundtrip() -> anyhow::Result<()> {
    let row = AssetFileRow {
        path: "icons/logo.svg".to_string(),
        bytes: 2048,
        category: "image".to_string(),
        extension: "svg".to_string(),
    };
    let json = serde_json::to_string(&row)?;
    let rt: AssetFileRow = serde_json::from_str(&json)?;
    assert_eq!(rt.path, "icons/logo.svg");
    assert_eq!(rt.bytes, 2048);
    assert_eq!(rt.category, "image");
    assert_eq!(rt.extension, "svg");
    Ok(())
}

// ===========================================================================
// 19. DependencyReport serde roundtrip
// ===========================================================================
#[test]
fn dependency_report_serde_roundtrip() -> anyhow::Result<()> {
    let report = DependencyReport {
        total: 5,
        lockfiles: vec![
            LockfileReport {
                path: "Cargo.lock".to_string(),
                kind: "cargo".to_string(),
                dependencies: 3,
            },
            LockfileReport {
                path: "yarn.lock".to_string(),
                kind: "yarn".to_string(),
                dependencies: 2,
            },
        ],
    };
    let json = serde_json::to_string(&report)?;
    let rt: DependencyReport = serde_json::from_str(&json)?;
    assert_eq!(rt.total, 5);
    assert_eq!(rt.lockfiles.len(), 2);
    assert_eq!(rt.lockfiles[0].kind, "cargo");
    assert_eq!(rt.lockfiles[1].kind, "yarn");
    Ok(())
}

// ===========================================================================
// 20. LockfileReport serde roundtrip
// ===========================================================================
#[test]
fn lockfile_report_serde_roundtrip() -> anyhow::Result<()> {
    let lf = LockfileReport {
        path: "sub/Cargo.lock".to_string(),
        kind: "cargo".to_string(),
        dependencies: 42,
    };
    let json = serde_json::to_string(&lf)?;
    let rt: LockfileReport = serde_json::from_str(&json)?;
    assert_eq!(rt.path, "sub/Cargo.lock");
    assert_eq!(rt.kind, "cargo");
    assert_eq!(rt.dependencies, 42);
    Ok(())
}

// ===========================================================================
// 21. Cargo.lock counting: text containing "[[package]]" inside values
// ===========================================================================
#[test]
fn cargo_lock_counts_only_package_markers() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = "[[package]]\nname = \"serde\"\nversion = \"1.0\"\n\n\
                   [[package]]\nname = \"tokei\"\nversion = \"12.0\"\n\n\
                   [[package]]\nname = \"clap\"\nversion = \"4.0\"\n";
    let rel = write_file(tmp.path(), "Cargo.lock", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    assert_eq!(first_lockfile(&report)?.dependencies, 3);
    assert_eq!(report.total, 3);
    Ok(())
}

// ===========================================================================
// 22. package-lock.json: packages field preferred over dependencies
// ===========================================================================
#[test]
fn npm_packages_field_preferred() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = r#"{
        "packages": {"": {}, "node_modules/a": {}, "node_modules/b": {}, "node_modules/c": {}},
        "dependencies": {"x": {}, "y": {}}
    }"#;
    let rel = write_file(tmp.path(), "package-lock.json", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    // packages: 4 keys - 1 root = 3 (not 2 from dependencies)
    assert_eq!(first_lockfile(&report)?.dependencies, 3);
    Ok(())
}

// ===========================================================================
// 23. yarn.lock: multiple versions of same package
// ===========================================================================
#[test]
fn yarn_lock_multiple_versions() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = "# yarn lockfile v1\n\n\
                   lodash@^4.0.0:\n  version \"4.17.21\"\n\n\
                   lodash@^3.0.0:\n  version \"3.10.1\"\n\n\
                   react@^18.0.0:\n  version \"18.2.0\"\n";
    let rel = write_file(tmp.path(), "yarn.lock", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    let lockfile = first_lockfile(&report)?;
    assert_eq!(lockfile.kind, "yarn");
    assert_eq!(lockfile.dependencies, 3);
    Ok(())
}

// ===========================================================================
// 24. go.sum: empty file
// ===========================================================================
#[test]
fn go_sum_empty() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let rel = write_file(tmp.path(), "go.sum", b"")?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    let lockfile = first_lockfile(&report)?;
    assert_eq!(lockfile.kind, "go");
    assert_eq!(lockfile.dependencies, 0);
    Ok(())
}

// ===========================================================================
// 25. Gemfile.lock: multiple specs sections
// ===========================================================================
#[test]
fn gemfile_lock_multiple_specs() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let content = "GEM\n  remote: https://rubygems.org/\n  specs:\n    rails (7.0.0)\n    rack (2.2.0)\n\nPATH\n  remote: .\n  specs:\n    myapp (1.0.0)\n\nPLATFORMS\n  ruby\n";
    let rel = write_file(tmp.path(), "Gemfile.lock", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    let lockfile = first_lockfile(&report)?;
    assert_eq!(lockfile.kind, "bundler");
    // rails + rack in GEM specs, myapp in PATH specs
    assert!(lockfile.dependencies >= 2);
    Ok(())
}

// ===========================================================================
// 26. Multiple lockfiles: total equals sum
// ===========================================================================
#[test]
fn multiple_lockfiles_total_sum() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let cargo = "[[package]]\nname = \"a\"\n\n[[package]]\nname = \"b\"\n";
    let yarn = "# yarn\npkg@^1:\n  version \"1.0\"\n";
    let go = "example.com/x v1.0.0 h1:abc=\n";
    let f1 = write_file(tmp.path(), "Cargo.lock", cargo.as_bytes())?;
    let f2 = write_file(tmp.path(), "yarn.lock", yarn.as_bytes())?;
    let f3 = write_file(tmp.path(), "go.sum", go.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[f1, f2, f3])?;
    let sum: usize = report.lockfiles.iter().map(|l| l.dependencies).sum();
    assert_eq!(report.total, sum);
    assert_eq!(report.lockfiles.len(), 3);
    Ok(())
}

// ===========================================================================
// 27. Non-lockfile names ignored by dependency report
// ===========================================================================
#[test]
fn non_lockfile_names_ignored() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "README.md", b"# Hello")?,
        write_file(tmp.path(), "package.json", b"{}")?,
        write_file(tmp.path(), "Cargo.toml", b"[package]")?,
    ];
    let report = build_dependency_report(tmp.path(), &files)?;
    assert!(report.lockfiles.is_empty());
    assert_eq!(report.total, 0);
    Ok(())
}

// ===========================================================================
// 28. Empty dependency report
// ===========================================================================
#[test]
fn empty_dependency_report() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let report = build_dependency_report(tmp.path(), &[])?;
    assert_eq!(report.total, 0);
    assert!(report.lockfiles.is_empty());
    Ok(())
}

// ===========================================================================
// 29. Deterministic: same input ΓåÆ same JSON
// ===========================================================================
#[test]
fn asset_report_deterministic_json() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![
        write_file(tmp.path(), "z.png", &[0u8; 50])?,
        write_file(tmp.path(), "a.mp4", &[0u8; 100])?,
        write_file(tmp.path(), "m.zip", &[0u8; 75])?,
        write_file(tmp.path(), "x.ttf", &[0u8; 25])?,
    ];
    let j1 = serde_json::to_string(&build_assets_report(tmp.path(), &files)?)?;
    let j2 = serde_json::to_string(&build_assets_report(tmp.path(), &files)?)?;
    assert_eq!(j1, j2);
    Ok(())
}

// ===========================================================================
// 30. Deterministic dependency report
// ===========================================================================
#[test]
fn dependency_report_deterministic_json() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let cargo = "[[package]]\nname = \"z\"\n\n[[package]]\nname = \"a\"\n";
    let rel = write_file(tmp.path(), "Cargo.lock", cargo.as_bytes())?;
    let j1 = serde_json::to_string(&build_dependency_report(
        tmp.path(),
        std::slice::from_ref(&rel),
    )?)?;
    let j2 = serde_json::to_string(&build_dependency_report(tmp.path(), &[rel])?)?;
    assert_eq!(j1, j2);
    Ok(())
}

// ===========================================================================
// 31. Zero-byte asset file is still counted
// ===========================================================================
#[test]
fn zero_byte_asset_counted() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![write_file(tmp.path(), "empty.png", &[])?];
    let report = build_assets_report(tmp.path(), &files)?;
    assert_eq!(report.total_files, 1);
    assert_eq!(report.total_bytes, 0);
    assert_eq!(report.top_files.len(), 1);
    assert_eq!(report.top_files[0].bytes, 0);
    Ok(())
}

// ===========================================================================
// 32. Missing lockfile on disk gives zero dependencies
// ===========================================================================
#[test]
fn missing_lockfile_zero_deps() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    // Don't write the file on disk
    let rel = PathBuf::from("Cargo.lock");
    let report = build_dependency_report(tmp.path(), &[rel])?;
    assert_eq!(first_lockfile(&report)?.dependencies, 0);
    Ok(())
}

// ===========================================================================
// 33. JSON contains expected keys for asset report
// ===========================================================================
#[test]
fn asset_report_json_keys() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let files = vec![write_file(tmp.path(), "a.png", &[0u8; 10])?];
    let report = build_assets_report(tmp.path(), &files)?;
    let val: serde_json::Value = serde_json::to_value(&report)?;
    assert!(val.get("total_files").is_some());
    assert!(val.get("total_bytes").is_some());
    assert!(val.get("categories").is_some());
    assert!(val.get("top_files").is_some());
    Ok(())
}

// ===========================================================================
// 34. JSON contains expected keys for dependency report
// ===========================================================================
#[test]
fn dependency_report_json_keys() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let rel = write_file(tmp.path(), "Cargo.lock", b"[[package]]\nname = \"x\"\n")?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    let val: serde_json::Value = serde_json::to_value(&report)?;
    assert!(val.get("total").is_some());
    assert!(val.get("lockfiles").is_some());
    let lf = val
        .get("lockfiles")
        .and_then(|v| v.as_array())
        .and_then(|rows| rows.first())
        .context("expected a row in lockfiles")?;
    assert!(lf.get("path").is_some());
    assert!(lf.get("kind").is_some());
    assert!(lf.get("dependencies").is_some());
    Ok(())
}

// ===========================================================================
// 35. pnpm-lock.yaml with many packages
// ===========================================================================
#[test]
fn pnpm_lock_many_packages() -> anyhow::Result<()> {
    let tmp = TempDir::new()?;
    let mut content = String::from("lockfileVersion: 5.4\n\npackages:\n");
    for i in 0..20 {
        content.push_str(&format!(
            "  /pkg-{i}/1.0.{i}:\n    resolution: {{integrity: sha512-xxx}}\n"
        ));
    }
    let rel = write_file(tmp.path(), "pnpm-lock.yaml", content.as_bytes())?;
    let report = build_dependency_report(tmp.path(), &[rel])?;
    let lockfile = first_lockfile(&report)?;
    assert_eq!(lockfile.kind, "pnpm");
    // Lines starting with "/" and containing ":"
    assert_eq!(lockfile.dependencies, 20);
    Ok(())
}
