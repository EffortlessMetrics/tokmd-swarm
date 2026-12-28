//! Diff-coverage gate.
//!
//! Orchestrates the single-responsibility submodules:
//!
//! * [`artifact`] — locate the coverage report on disk.
//! * [`lcov`]     — parse its contents into a line-level lookup.
//! * [`git_paths`] — attribute differently spelled records to Git files.
//! * [`intersect`] — combine the lookup with the diff's added lines and
//!   roll up totals + uncovered hunks.
//!
//! The orchestrator is the only place that talks to git, the filesystem, and
//! the rolled-up [`DiffCoverageGate`] result type.

use std::path::Path;

use anyhow::Result;
use tokmd_types::cockpit::*;

mod artifact;
#[cfg(feature = "git")]
mod git_paths;
mod intersect;
mod lcov;

#[cfg(feature = "git")]
const MAX_UNCOVERED_HUNKS: usize = 20;
#[cfg(feature = "git")]
const COVERAGE_PASS_THRESHOLD: f64 = 0.80;
#[cfg(feature = "git")]
const COVERAGE_WARN_THRESHOLD: f64 = 0.50;

/// Compute diff coverage gate.
///
/// Looks for coverage artifacts (lcov.info, coverage.json, cobertura.xml) and
/// parses them. Only LCOV is currently parsed; other formats short-circuit
/// to `Ok(None)`.
#[cfg(feature = "git")]
pub(in crate::gates) fn compute_diff_coverage_gate(
    repo_root: &Path,
    base: &str,
    head: &str,
    range_mode: tokmd_git::GitRangeMode,
    regular_files: &std::collections::BTreeSet<String>,
) -> Result<Option<DiffCoverageGate>> {
    let added_lines = match tokmd_git::get_added_lines(repo_root, base, head, range_mode) {
        Ok(lines) if !lines.is_empty() => lines,
        Ok(_) => return Ok(None),
        Err(_) => return Ok(None),
    };

    let Some(lcov_path) = artifact::find_lcov_artifact(repo_root) else {
        return Ok(None);
    };

    let content = match std::fs::read_to_string(&lcov_path) {
        Ok(c) => c,
        Err(_) => return Ok(None),
    };

    let lcov_data = git_paths::attribute_records(
        repo_root,
        lcov::parse_lcov(repo_root, &content),
        &added_lines,
        regular_files,
        || tracked_paths(repo_root, head),
    );

    let mut summary = intersect::intersect(&added_lines, &lcov_data);

    if summary.total_added == 0 {
        return Ok(None);
    }

    // Keep the actual fraction in the receipt. Rounding before comparison
    // can promote 159/200 to Pass or 99/200 to Warn.
    let coverage_pct = summary.total_covered as f64 / summary.total_added as f64;
    let status = coverage_status(coverage_pct);

    // Cap the report size to keep the gate output manageable.
    summary.uncovered_hunks.truncate(MAX_UNCOVERED_HUNKS);

    Ok(Some(DiffCoverageGate {
        meta: GateMeta {
            status,
            source: EvidenceSource::CiArtifact,
            commit_match: CommitMatch::Unknown,
            scope: ScopeCoverage {
                relevant: summary.relevant_files.into_iter().collect(),
                tested: summary.tested_files.into_iter().collect(),
                ratio: coverage_pct,
                lines_relevant: Some(summary.total_added),
                lines_tested: Some(summary.total_covered),
            },
            evidence_commit: None,
            evidence_generated_at_ms: None,
        },
        lines_added: summary.total_added,
        lines_covered: summary.total_covered,
        coverage_pct,
        uncovered_hunks: summary.uncovered_hunks,
    }))
}

/// List every path in the `head` tree, or `None` when Git cannot.
#[cfg(feature = "git")]
fn tracked_paths(repo_root: &Path, head: &str) -> Option<Vec<String>> {
    let output = tokmd_git::git_cmd()
        .arg("-C")
        .arg(repo_root)
        .args(["ls-tree", "-r", "-z", "--name-only", "--full-tree"])
        .args(["--end-of-options", head])
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(
        output
            .stdout
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .collect(),
    )
}

#[cfg(feature = "git")]
fn coverage_status(pct: f64) -> GateStatus {
    if pct >= COVERAGE_PASS_THRESHOLD {
        GateStatus::Pass
    } else if pct >= COVERAGE_WARN_THRESHOLD {
        GateStatus::Warn
    } else {
        GateStatus::Fail
    }
}

#[cfg(all(test, feature = "git"))]
mod tests {
    use super::*;

    #[test]
    fn coverage_status_thresholds() {
        assert_eq!(coverage_status(1.0), GateStatus::Pass);
        assert_eq!(coverage_status(0.80), GateStatus::Pass);
        assert_eq!(coverage_status(0.79), GateStatus::Warn);
        assert_eq!(coverage_status(0.50), GateStatus::Warn);
        assert_eq!(coverage_status(0.49), GateStatus::Fail);
        assert_eq!(coverage_status(0.0), GateStatus::Fail);
    }

    #[test]
    fn diff_coverage_gate_flushes_unterminated_final_lcov_record() -> anyhow::Result<()> {
        let repo = fixture_repo(&["src/lib.rs"])?;
        let root = repo.path();
        let file = root.join("src/lib.rs");
        let mut content = std::fs::read_to_string(&file)?;
        content.push_str("fn b() {}\n");
        std::fs::write(file, content)?;
        fixture_git(root, &["add", "src/lib.rs"])?;
        fixture_git(root, &["commit", "-q", "-m", "add second line"])?;

        let gate = gate_for(root, "SF:src/lib.rs\nDA:2,1\n")?
            .ok_or_else(|| anyhow::anyhow!("missing gate for unterminated record"))?;
        assert_eq!(gate.coverage_pct, 1.0);
        assert_eq!(gate.meta.scope.lines_relevant, Some(1));
        assert_eq!(gate.meta.scope.lines_tested, Some(1));
        Ok(())
    }

    #[test]
    fn diff_coverage_compares_unrounded_ratios_and_records_changed_scope() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let git = |args: &[&str]| -> anyhow::Result<()> {
            let status = tokmd_git::git_cmd()
                .current_dir(root)
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .status()?;
            anyhow::ensure!(status.success(), "git {args:?} exited with {status}");
            Ok(())
        };
        git(&["init", "-b", "main"])?;
        git(&["commit", "--allow-empty", "-m", "base"])?;
        std::fs::write(root.join("src.rs"), "fn x() {}\n".repeat(199))?;
        std::fs::write(root.join("missing.rs"), "fn missing() {}\n")?;
        git(&["add", "."])?;
        git(&["commit", "-m", "two paths"])?;
        for (covered, expected) in [
            (159, GateStatus::Warn),
            (99, GateStatus::Fail),
            (160, GateStatus::Pass),
            (100, GateStatus::Warn),
        ] {
            let records = (1..=covered)
                .map(|n| format!("DA:{n},1\n"))
                .collect::<String>();
            std::fs::write(
                root.join("lcov.info"),
                format!("SF:unrelated.rs\nDA:1,1\nend_of_record\nSF:src.rs\n{records}"),
            )?;
            let gate = gate_at_head(root)?
                .ok_or_else(|| anyhow::anyhow!("missing diff coverage for {covered} hits"))?;
            assert_eq!(gate.lines_added, 200);
            assert_eq!(gate.lines_covered, covered);
            assert_eq!(gate.meta.status, expected);
            assert_eq!(gate.coverage_pct, covered as f64 / 200.0);
            assert_eq!(gate.meta.scope.ratio, gate.coverage_pct);
            assert_eq!(gate.meta.scope.relevant, ["missing.rs", "src.rs"]);
            assert_eq!(gate.meta.scope.tested, ["src.rs"]);
            assert_eq!(gate.meta.commit_match, CommitMatch::Unknown);
        }
        Ok(())
    }

    fn fixture_git(root: &Path, args: &[&str]) -> anyhow::Result<()> {
        let output = tokmd_git::git_cmd()
            .current_dir(root)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()?;
        anyhow::ensure!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }

    /// Commit `files` on top of an empty base, one line each.
    fn fixture_repo(files: &[&str]) -> anyhow::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        fixture_git(dir.path(), &["init", "-q", "-b", "main"])?;
        fixture_git(dir.path(), &["commit", "-q", "--allow-empty", "-m", "base"])?;
        for file in files {
            let path = dir.path().join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(path, "one line\n")?;
        }
        fixture_git(dir.path(), &["add", "."])?;
        fixture_git(dir.path(), &["commit", "-q", "-m", "head"])?;
        Ok(dir)
    }

    fn gate_at_head(root: &Path) -> anyhow::Result<Option<DiffCoverageGate>> {
        let mode = tokmd_git::GitRangeMode::TwoDot;
        let changes = crate::change_surface::git_changes(root, "HEAD~1", "HEAD", mode)?;
        compute_diff_coverage_gate(root, "HEAD~1", "HEAD", mode, &changes.regular_files)
    }

    fn gate_for(root: &Path, lcov: &str) -> anyhow::Result<Option<DiffCoverageGate>> {
        std::fs::write(root.join("lcov.info"), lcov)?;
        gate_at_head(root)
    }

    fn tested_files(root: &Path, source: &str) -> anyhow::Result<Vec<String>> {
        let gate = gate_for(root, &format!("SF:{source}\nDA:1,1\nend_of_record\n"))?
            .ok_or_else(|| anyhow::anyhow!("no diff coverage for {source}"))?;
        assert_eq!(gate.lines_covered, gate.meta.scope.tested.len(), "{source}");
        Ok(gate.meta.scope.tested)
    }

    #[test]
    fn diff_coverage_scope_omits_files_that_no_report_can_cover() -> anyhow::Result<()> {
        let repo = fixture_repo(&[
            "CHANGELOG.md",
            "Cargo.lock",
            "config/app.YML",
            "package.json",
            "src/app.ts",
            "src/missing.vue",
        ])?;
        let gate = gate_for(repo.path(), "SF:src/app.ts\nDA:1,1\n")?
            .ok_or_else(|| anyhow::anyhow!("missing gate"))?;
        // An unknown source type still needs evidence.
        assert_eq!(gate.meta.scope.relevant, ["src/app.ts", "src/missing.vue"]);
        assert_eq!(gate.meta.scope.tested, ["src/app.ts"]);
        assert_eq!((gate.lines_added, gate.lines_covered), (2, 1));
        assert_eq!(gate.meta.scope.lines_relevant, Some(2));
        let hunks: Vec<_> = gate
            .uncovered_hunks
            .iter()
            .map(|h| h.file.as_str())
            .collect();
        assert_eq!(hunks, ["src/missing.vue"]);

        // A producer that does instrument such a file, like a doctest in a
        // README, keeps it in scope.
        let gate = gate_for(repo.path(), "SF:CHANGELOG.md\nDA:1,0\n")?
            .ok_or_else(|| anyhow::anyhow!("missing gate"))?;
        assert_eq!(gate.meta.scope.tested, ["CHANGELOG.md"]);
        assert_eq!((gate.lines_added, gate.lines_covered), (3, 0));

        // An empty scope would read as a repository-wide gate.
        let docs = fixture_repo(&["README.md", "package-lock.json"])?;
        assert!(gate_for(docs.path(), "SF:src/app.ts\nDA:1,1\n")?.is_none());
        Ok(())
    }

    #[test]
    fn diff_coverage_resolves_parents_through_real_directories() -> anyhow::Result<()> {
        let repo = fixture_repo(&["src/a.c", "src/b.c"])?;
        let root = repo.path().canonicalize()?;
        std::fs::create_dir_all(root.join("build/deep"))?;
        let name = root
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("unnamed root"))?
            .to_string_lossy()
            .into_owned();
        let shown = repo.path().display();
        for source in [
            "build/../src/a.c".to_owned(),
            "build/deep/../../src/a.c".to_owned(),
            format!("../{name}/src/a.c"),
            format!("{shown}/build/../src/a.c"),
            format!("{shown}/build/../../{name}/src/a.c"),
        ] {
            assert_eq!(tested_files(&root, &source)?, ["src/a.c"], "{source}");
        }
        for source in ["absent/../src/a.c", "src/b.c/../a.c", "build/../../src/a.c"] {
            assert!(tested_files(&root, source)?.is_empty(), "{source}");
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn diff_coverage_never_resolves_parents_through_a_symlink() -> anyhow::Result<()> {
        // `link/..` is `deep`, so this record describes deep/a.c, not a.c.
        let repo = fixture_repo(&["a.c", "deep/a.c", "deep/dir/keep.c"])?;
        std::os::unix::fs::symlink("deep/dir", repo.path().join("link"))?;
        assert!(tested_files(repo.path(), "link/../a.c")?.is_empty());
        Ok(())
    }

    #[test]
    fn diff_coverage_accepts_windows_separators_on_every_host() -> anyhow::Result<()> {
        let repo = fixture_repo(&["src/a.c", "src/b.c"])?;
        std::fs::create_dir(repo.path().join("build"))?;
        for source in [r"src\a.c", r".\src\a.c", r"src/.\a.c", r"build\..\src\a.c"] {
            assert_eq!(tested_files(repo.path(), source)?, ["src/a.c"], "{source}");
        }
        for source in [r"\src\a.c", r"C:\src\a.c", r"other\a.c"] {
            assert!(tested_files(repo.path(), source)?.is_empty(), "{source}");
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn diff_coverage_keeps_ambiguous_separators_unmatched() -> anyhow::Result<()> {
        // Both spellings are tracked: each record belongs to its own file.
        let twins = fixture_repo(&["a/b.c", r"a\b.c"])?;
        assert_eq!(tested_files(twins.path(), r"a\b.c")?, [r"a\b.c"]);
        assert_eq!(tested_files(twins.path(), "a/b.c")?, ["a/b.c"]);

        // An unchanged file with the literal name owns the record.
        let unchanged = fixture_repo(&[r"a\b.c"])?;
        std::fs::create_dir(unchanged.path().join("a"))?;
        std::fs::write(unchanged.path().join("a/b.c"), "one line\n")?;
        fixture_git(unchanged.path(), &["add", "."])?;
        fixture_git(unchanged.path(), &["commit", "-q", "-m", "second"])?;
        assert!(tested_files(unchanged.path(), r"a\b.c")?.is_empty());

        // Two tracked names fold to the same separators.
        let mixed = fixture_repo(&["a/b/c.c", r"a\b/c.c"])?;
        assert!(tested_files(mixed.path(), r"a\b\c.c")?.is_empty());

        // So does an untracked file, or a name Git never tracked at all.
        let untracked = fixture_repo(&["a/b.c"])?;
        std::fs::write(untracked.path().join(r"a\b.c"), "one line\n")?;
        assert!(tested_files(untracked.path(), r"a\b.c")?.is_empty());
        let literal = fixture_repo(&[r"a\b.c"])?;
        assert!(tested_files(literal.path(), "a/b.c")?.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn diff_coverage_does_not_transfer_hits_to_a_tracked_link() -> anyhow::Result<()> {
        let repo = fixture_repo(&["src/seed.rs"])?;
        let root = repo.path();
        let link = root.join("src/Foo.rs");
        std::os::unix::fs::symlink("foo.rs", &link)?;
        fixture_git(root, &["-c", "core.symlinks=true", "add", "src/Foo.rs"])?;
        fixture_git(root, &["commit", "-q", "-m", "link"])?;

        // On a case-sensitive host the link target can shadow the Git name.
        let target = root.join("src/foo.rs");
        if !target.is_symlink() {
            std::fs::write(&target, "one line\n")?;
            assert!(tested_files(root, "src/foo.rs")?.is_empty());
        }
        // Exact records stay with their Git path.
        assert_eq!(tested_files(root, "src/Foo.rs")?, ["src/Foo.rs"]);
        assert!(tested_files(root, r"src\Foo.rs")?.is_empty());

        // The checkout can differ from the requested revision.
        std::fs::remove_file(&link)?;
        std::fs::write(&link, "one line\n")?;
        assert!(tested_files(root, r"src\Foo.rs")?.is_empty());
        Ok(())
    }

    #[test]
    fn diff_coverage_counts_unrecognized_names_without_a_record() -> anyhow::Result<()> {
        let repo = fixture_repo(&["README", "README.md", "Cargo.lock"])?;
        let gate = gate_for(repo.path(), "SF:README.md\nDA:1,0\n")?
            .ok_or_else(|| anyhow::anyhow!("missing document scope"))?;
        assert_eq!(gate.meta.scope.relevant, ["README", "README.md"]);
        assert_eq!(gate.meta.scope.tested, ["README.md"]);
        assert_eq!((gate.lines_added, gate.lines_covered), (2, 0));
        Ok(())
    }

    #[test]
    fn diff_coverage_follows_letter_case_only_where_the_host_does() -> anyhow::Result<()> {
        let repo = fixture_repo(&["src/foo.ts"])?;
        let ignores_case = repo.path().join("SRC/FOO.ts").exists();
        let expected: &[&str] = if ignores_case { &["src/foo.ts"] } else { &[] };
        let absolute = repo.path().canonicalize()?.join("src").join("Foo.ts");
        for source in [
            "src/Foo.ts",
            r"SRC\foo.ts",
            absolute.to_string_lossy().as_ref(),
        ] {
            assert_eq!(tested_files(repo.path(), source)?, expected, "{source}");
        }
        if !ignores_case {
            // Neither a second file nor a link to the tracked one is that file.
            std::fs::write(repo.path().join("src/Foo.ts"), "one line\n")?;
            assert!(tested_files(repo.path(), "src/Foo.ts")?.is_empty());
            std::fs::remove_file(repo.path().join("src/Foo.ts"))?;
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink("foo.ts", repo.path().join("src/Foo.ts"))?;
                assert!(tested_files(repo.path(), "src/Foo.ts")?.is_empty());
            }
        }
        Ok(())
    }
}
