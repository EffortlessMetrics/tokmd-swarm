//! W66 deep tests for `analysis assets module`.
//!
//! Exercises asset detection, lockfile parsing, edge cases, sorting
//! guarantees, and structural invariants.

use super::{first_lockfile, write_file};
use anyhow::Context as _;
use std::path::PathBuf;

use crate::assets::{build_assets_report, build_dependency_report};
use tempfile::TempDir;

// ── Asset detection ─────────────────────────────────────────────

mod asset_detection_w66 {
    use super::*;

    #[test]
    fn all_image_extensions_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let exts = [
            "png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "tiff", "ico",
        ];
        let files: Vec<PathBuf> = exts
            .iter()
            .map(|e| write_file(tmp.path(), &format!("img.{e}"), &[0u8; 16]))
            .collect::<std::io::Result<Vec<_>>>()?;
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.total_files, exts.len());
        assert_eq!(r.categories.len(), 1);
        assert_eq!(r.categories[0].category, "image");
        assert_eq!(r.categories[0].extensions.len(), exts.len());
        Ok(())
    }

    #[test]
    fn all_video_extensions_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let exts = ["mp4", "mov", "avi", "mkv", "webm", "mpeg", "mpg"];
        let files: Vec<PathBuf> = exts
            .iter()
            .map(|e| write_file(tmp.path(), &format!("vid.{e}"), &[0u8; 16]))
            .collect::<std::io::Result<Vec<_>>>()?;
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.total_files, exts.len());
        assert_eq!(
            r.categories
                .first()
                .context("expected first category")?
                .category,
            "video"
        );
        Ok(())
    }

    #[test]
    fn all_audio_extensions_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let exts = ["mp3", "wav", "flac", "ogg", "aac", "m4a"];
        let files: Vec<PathBuf> = exts
            .iter()
            .map(|e| write_file(tmp.path(), &format!("snd.{e}"), &[0u8; 16]))
            .collect::<std::io::Result<Vec<_>>>()?;
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.total_files, exts.len());
        assert_eq!(
            r.categories
                .first()
                .context("expected first category")?
                .category,
            "audio"
        );
        Ok(())
    }

    #[test]
    fn all_archive_extensions_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let exts = ["zip", "tar", "gz", "bz2", "xz", "7z", "rar"];
        let files: Vec<PathBuf> = exts
            .iter()
            .map(|e| write_file(tmp.path(), &format!("arc.{e}"), &[0u8; 16]))
            .collect::<std::io::Result<Vec<_>>>()?;
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.total_files, exts.len());
        assert_eq!(
            r.categories
                .first()
                .context("expected first category")?
                .category,
            "archive"
        );
        Ok(())
    }

    #[test]
    fn all_binary_extensions_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let exts = ["exe", "dll", "so", "dylib", "bin", "class", "jar"];
        let files: Vec<PathBuf> = exts
            .iter()
            .map(|e| write_file(tmp.path(), &format!("b.{e}"), &[0u8; 16]))
            .collect::<std::io::Result<Vec<_>>>()?;
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.total_files, exts.len());
        assert_eq!(
            r.categories
                .first()
                .context("expected first category")?
                .category,
            "binary"
        );
        Ok(())
    }

    #[test]
    fn all_font_extensions_detected() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let exts = ["ttf", "otf", "woff", "woff2"];
        let files: Vec<PathBuf> = exts
            .iter()
            .map(|e| write_file(tmp.path(), &format!("f.{e}"), &[0u8; 16]))
            .collect::<std::io::Result<Vec<_>>>()?;
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.total_files, exts.len());
        assert_eq!(
            r.categories
                .first()
                .context("expected first category")?
                .category,
            "font"
        );
        Ok(())
    }

    #[test]
    fn files_without_extension_skipped() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "Makefile", b"all:")?;
        let r = build_assets_report(tmp.path(), &[f])?;
        assert_eq!(r.total_files, 0);
        Ok(())
    }
}

// ── Lockfile patterns ───────────────────────────────────────────

mod lockfile_patterns_w66 {
    use super::*;

    #[test]
    fn npm_lock_with_only_root_entry() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = r#"{"packages": {"": {"name": "root"}}}"#;
        let f = write_file(tmp.path(), "package-lock.json", content.as_bytes())?;
        let r = build_dependency_report(tmp.path(), &[f])?;
        assert_eq!(first_lockfile(&r)?.dependencies, 0);
        Ok(())
    }

    #[test]
    fn npm_lock_with_dependencies_key_fallback() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = r#"{"dependencies": {"a": {"version": "1.0"}, "b": {"version": "2.0"}}}"#;
        let f = write_file(tmp.path(), "package-lock.json", content.as_bytes())?;
        let r = build_dependency_report(tmp.path(), &[f])?;
        assert_eq!(first_lockfile(&r)?.dependencies, 2);
        Ok(())
    }

    #[test]
    fn go_sum_filters_go_mod_entries() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "mod/a v1.0.0 h1:abc=\nmod/a v1.0.0/go.mod h1:def=\n";
        let f = write_file(tmp.path(), "go.sum", content.as_bytes())?;
        let r = build_dependency_report(tmp.path(), &[f])?;
        assert_eq!(first_lockfile(&r)?.dependencies, 1);
        Ok(())
    }

    #[test]
    fn yarn_lock_ignores_comments_and_indented_lines() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "# comment\n\npkg@^1.0:\n  version \"1.0\"\n  resolved \"...\"\n";
        let f = write_file(tmp.path(), "yarn.lock", content.as_bytes())?;
        let r = build_dependency_report(tmp.path(), &[f])?;
        assert_eq!(first_lockfile(&r)?.dependencies, 1);
        Ok(())
    }

    #[test]
    fn unrecognized_lockfile_name_skipped() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "poetry.lock", b"[metadata]")?;
        let r = build_dependency_report(tmp.path(), &[f])?;
        assert_eq!(r.total, 0);
        assert!(r.lockfiles.is_empty());
        Ok(())
    }

    #[test]
    fn gemfile_lock_counts_only_indented_specs() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "GEM\n  specs:\n    rails (7.0)\n      actionpack (7.0)\n    puma (5.6)\n\nPLATFORMS\n  ruby\n";
        let f = write_file(tmp.path(), "Gemfile.lock", content.as_bytes())?;
        let r = build_dependency_report(tmp.path(), &[f])?;
        let lockfile = first_lockfile(&r)?;
        assert_eq!(lockfile.kind, "bundler");
        assert_eq!(lockfile.dependencies, 3);
        Ok(())
    }
}

// ── Edge cases ──────────────────────────────────────────────────

mod edge_cases_w66 {
    use super::*;

    #[test]
    fn empty_repo_produces_empty_reports() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let asset_r = build_assets_report(tmp.path(), &[])?;
        let dep_r = build_dependency_report(tmp.path(), &[])?;
        assert_eq!(asset_r.total_files, 0);
        assert_eq!(dep_r.total, 0);
        Ok(())
    }

    #[test]
    fn repo_with_only_assets_no_code() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let files = vec![
            write_file(tmp.path(), "a.png", &[0u8; 100])?,
            write_file(tmp.path(), "b.mp4", &[0u8; 200])?,
            write_file(tmp.path(), "c.woff2", &[0u8; 50])?,
        ];
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.total_files, 3);
        assert_eq!(r.total_bytes, 350);
        Ok(())
    }

    #[test]
    fn categories_sorted_by_bytes_desc_then_name() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let files = vec![
            write_file(tmp.path(), "a.mp4", &[0u8; 100])?,
            write_file(tmp.path(), "b.png", &[0u8; 100])?,
        ];
        let r = build_assets_report(tmp.path(), &files)?;
        assert_eq!(r.categories.len(), 2);
        assert_eq!(r.categories[0].category, "image");
        assert_eq!(r.categories[1].category, "video");
        Ok(())
    }

    #[test]
    fn top_files_path_uses_forward_slashes() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "assets\\deep\\img.png", &[0u8; 64])?;
        let r = build_assets_report(tmp.path(), &[f])?;
        let expected = if std::path::is_separator('\\') {
            "assets/deep/img.png"
        } else {
            r"assets\deep\img.png"
        };
        assert_eq!(
            r.top_files.first().context("expected first top file")?.path,
            expected
        );
        Ok(())
    }

    #[test]
    fn multiple_lockfiles_total_sums_correctly() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let cargo =
            "[[package]]\nname=\"a\"\n\n[[package]]\nname=\"b\"\n\n[[package]]\nname=\"c\"\n";
        let go = "mod/x v1.0 h1:a=\nmod/y v2.0 h1:b=\n";
        let f1 = write_file(tmp.path(), "Cargo.lock", cargo.as_bytes())?;
        let f2 = write_file(tmp.path(), "go.sum", go.as_bytes())?;
        let r = build_dependency_report(tmp.path(), &[f1, f2])?;
        assert_eq!(r.total, 5);
        assert_eq!(r.lockfiles.len(), 2);
        Ok(())
    }

    #[test]
    fn lockfile_path_normalized_to_forward_slashes() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let f = write_file(tmp.path(), "sub/Cargo.lock", b"[[package]]\nname=\"x\"\n")?;
        let r = build_dependency_report(tmp.path(), &[f])?;
        let lockfile = first_lockfile(&r)?;
        assert!(
            lockfile.path.contains('/'),
            "path should use forward slashes: {}",
            lockfile.path
        );
        assert!(
            !lockfile.path.contains('\\'),
            "path should not contain backslashes: {}",
            lockfile.path
        );
        Ok(())
    }
}

// ── Determinism ─────────────────────────────────────────────────

mod determinism_w66 {
    use super::*;

    #[test]
    fn asset_report_deterministic() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let files = vec![
            write_file(tmp.path(), "z.png", &[0u8; 200])?,
            write_file(tmp.path(), "a.jpg", &[0u8; 300])?,
            write_file(tmp.path(), "m.mp4", &[0u8; 100])?,
        ];
        let r1 = build_assets_report(tmp.path(), &files)?;
        let r2 = build_assets_report(tmp.path(), &files)?;
        assert_eq!(serde_json::to_string(&r1)?, serde_json::to_string(&r2)?,);
        Ok(())
    }

    #[test]
    fn dependency_report_deterministic() -> anyhow::Result<()> {
        let tmp = TempDir::new()?;
        let content = "[[package]]\nname=\"a\"\n\n[[package]]\nname=\"b\"\n";
        let f = write_file(tmp.path(), "Cargo.lock", content.as_bytes())?;
        let r1 = build_dependency_report(tmp.path(), std::slice::from_ref(&f))?;
        let r2 = build_dependency_report(tmp.path(), std::slice::from_ref(&f))?;
        assert_eq!(serde_json::to_string(&r1)?, serde_json::to_string(&r2)?,);
        Ok(())
    }
}
