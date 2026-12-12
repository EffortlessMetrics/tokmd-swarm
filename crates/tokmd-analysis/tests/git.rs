#[cfg(feature = "git")]
#[path = "support/git.rs"]
mod fixture_git;

#[cfg(feature = "git")]
mod git_tests {

    use tempfile::tempdir;
    use tokmd_analysis::{
        AnalysisContext, AnalysisLimits, AnalysisPreset, AnalysisRequest, ImportGranularity,
        NearDupScope, analyze,
    };
    use tokmd_analysis_types::{AnalysisArgsMeta, AnalysisSource};
    use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

    use super::fixture_git::{git_in, run};
    use anyhow::{Context, Result, ensure};

    fn commit(
        root: &std::path::Path,
        name: &str,
        email: &str,
        date: &str,
        message: &str,
    ) -> Result<()> {
        let output = git_in(root)
            .args(["commit", "-m", message])
            .env("GIT_AUTHOR_NAME", name)
            .env("GIT_AUTHOR_EMAIL", email)
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_NAME", name)
            .env("GIT_COMMITTER_EMAIL", email)
            .env("GIT_COMMITTER_DATE", date)
            .output()?;
        ensure!(
            output.status.success(),
            "git commit failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }

    #[test]
    fn git_metrics_basic() -> Result<()> {
        if !tokmd_git::git_available() {
            return Ok(());
        }

        let dir = tempdir()?;
        let root = dir.path();
        run(root, &["init"])?;
        std::fs::create_dir_all(root.join("src"))?;
        std::fs::write(root.join("src/lib.rs"), "fn a() {}\n")?;
        run(root, &["add", "."])?;
        commit(
            root,
            "Alice",
            "alice@example.com",
            "2020-01-01T00:00:00Z",
            "first",
        )?;

        std::fs::write(root.join("src/lib.rs"), "fn a() {}\nfn b() {}\n")?;
        std::fs::write(root.join("README.md"), "# test\n")?;
        run(root, &["add", "."])?;
        commit(
            root,
            "Bob",
            "bob@example.com",
            "2020-01-02T00:00:00Z",
            "second",
        )?;

        let export = ExportData {
            rows: vec![
                FileRow {
                    path: "src/lib.rs".to_string(),
                    module: "src".to_string(),
                    lang: "Rust".to_string(),
                    kind: FileKind::Parent,
                    code: 2,
                    comments: 0,
                    blanks: 0,
                    lines: 2,
                    bytes: 20,
                    tokens: 5,
                },
                FileRow {
                    path: "README.md".to_string(),
                    module: "(root)".to_string(),
                    lang: "Markdown".to_string(),
                    kind: FileKind::Parent,
                    code: 1,
                    comments: 0,
                    blanks: 0,
                    lines: 1,
                    bytes: 8,
                    tokens: 2,
                },
            ],
            module_roots: vec!["crates".to_string(), "packages".to_string()],
            module_depth: 2,
            children: ChildIncludeMode::Separate,
        };

        let ctx = AnalysisContext {
            export,
            root: root.to_path_buf(),
            source: AnalysisSource {
                inputs: vec![root.display().to_string()],
                export_path: None,
                base_receipt_path: None,
                export_schema_version: None,
                export_generated_at_ms: None,
                base_signature: None,
                module_roots: vec!["crates".to_string(), "packages".to_string()],
                module_depth: 2,
                children: "separate".to_string(),
            },
        };

        let request = AnalysisRequest {
            preset: AnalysisPreset::Risk,
            args: AnalysisArgsMeta {
                preset: "risk".to_string(),
                format: "md".to_string(),
                window_tokens: None,
                git: Some(true),
                max_files: None,
                max_bytes: None,
                max_file_bytes: None,
                max_commits: None,
                max_commit_files: None,
                import_granularity: "module".to_string(),
            },
            limits: AnalysisLimits::default(),
            window_tokens: None,
            git: Some(true),
            import_granularity: ImportGranularity::Module,
            detail_functions: false,
            near_dup: false,
            near_dup_threshold: 0.80,
            near_dup_max_files: 2000,
            near_dup_scope: NearDupScope::Module,
            near_dup_max_pairs: None,
            near_dup_exclude: Vec::new(),
            #[cfg(feature = "effort")]
            effort: None,
        };

        let receipt = analyze(ctx, request)?;
        let git = receipt.git.context("git report")?;
        assert_eq!(git.commits_scanned, 2);
        assert!(!git.hotspots.is_empty());
        assert!(!git.bus_factor.is_empty());
        let age = git.age_distribution.context("age distribution")?;
        assert_eq!(age.recent_refreshes, 2);
        assert_eq!(age.prior_refreshes, 0);
        assert_eq!(age.refresh_trend, tokmd_analysis_types::TrendClass::Rising);
        assert!(!age.buckets.is_empty());
        Ok(())
    }
}
