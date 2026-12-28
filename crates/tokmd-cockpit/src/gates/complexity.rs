use std::path::Path;

use anyhow::Result;
use tokmd_analysis::source_complexity::analyze_rust_function_complexity;
use tokmd_types::cockpit::*;

use super::rust_source::is_relevant_rust_source;
use crate::{COMPLEXITY_THRESHOLD, FileStat, round_pct};

/// Compute complexity gate.
/// Analyzes cyclomatic complexity of changed Rust source files.
#[cfg(feature = "git")]
pub(super) fn compute_complexity_gate(
    repo_root: &Path,
    changed_files: &[FileStat],
    regular_at_head: impl Fn(&str) -> bool,
) -> Result<Option<ComplexityGate>> {
    // Filter to relevant Rust source files
    let relevant_files: Vec<String> = changed_files
        .iter()
        .filter(|f| is_relevant_rust_source(&f.path))
        .map(|f| f.path.clone())
        .collect();

    // If no relevant files, skip
    if relevant_files.is_empty() {
        return Ok(None);
    }

    let mut high_complexity_files = Vec::new();
    let mut total_complexity: u64 = 0;
    let mut total_functions: usize = 0;
    let mut max_cyclomatic: u32 = 0;
    let mut tested_files = Vec::new();

    for file_path in &relevant_files {
        if !regular_at_head(file_path) {
            continue;
        }
        let full_path = repo_root.join(file_path);
        if !full_path
            .symlink_metadata()
            .is_ok_and(|entry| entry.is_file())
        {
            continue;
        }

        // Match the analysis text boundary. A binary .rs blob can contain
        // NULs even if the rest of its bytes are valid UTF-8.
        if let Ok(content) = std::fs::read_to_string(&full_path)
            && !content.as_bytes().contains(&0)
        {
            let analysis = analyze_rust_function_complexity(&content);
            tested_files.push(file_path.clone());
            total_complexity += analysis.total_complexity as u64;
            total_functions += analysis.function_count;
            max_cyclomatic = max_cyclomatic.max(analysis.max_complexity);

            if analysis.max_complexity > COMPLEXITY_THRESHOLD {
                high_complexity_files.push(HighComplexityFile {
                    path: file_path.clone(),
                    cyclomatic: analysis.max_complexity,
                    function_count: analysis.function_count,
                    max_function_length: analysis.max_function_length,
                });
            }
        }
    }

    // Sort high complexity files by cyclomatic complexity (descending), then path for determinism
    high_complexity_files.sort_by(|a, b| {
        b.cyclomatic
            .cmp(&a.cyclomatic)
            .then_with(|| a.path.cmp(&b.path))
    });

    let avg_cyclomatic = if total_functions > 0 {
        round_pct(total_complexity as f64 / total_functions as f64)
    } else {
        0.0
    };

    // A missing or unreadable source can hide further findings. Four
    // observed breaches already establish failure even on a partial scan.
    let files_analyzed = tested_files.len();
    let ratio = files_analyzed as f64 / relevant_files.len() as f64;
    let high_count = high_complexity_files.len();
    let status = match high_count {
        4.. => GateStatus::Fail,
        _ if files_analyzed < relevant_files.len() => GateStatus::Pending,
        0 => GateStatus::Pass,
        _ => GateStatus::Warn,
    };

    Ok(Some(ComplexityGate {
        meta: GateMeta {
            status,
            source: EvidenceSource::RanLocal,
            commit_match: CommitMatch::Exact,
            scope: ScopeCoverage {
                relevant: relevant_files,
                tested: tested_files,
                ratio,
                lines_relevant: None,
                lines_tested: None,
            },
            evidence_commit: None,
            evidence_generated_at_ms: Some(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
            ),
        },
        files_analyzed,
        high_complexity_files,
        avg_cyclomatic,
        max_cyclomatic,
        threshold_exceeded: high_count > 0,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    fn stat(path: &str) -> FileStat {
        FileStat {
            path: path.to_string(),
            insertions: 1,
            deletions: 0,
        }
    }

    #[test]
    fn skips_when_no_relevant_rust_sources_changed() -> Result<()> {
        let changed_files = vec![stat("README.md"), stat("tests/cockpit.rs")];

        let gate = compute_complexity_gate(Path::new("."), &changed_files, |_| true)?;

        assert!(gate.is_none());
        Ok(())
    }

    #[test]
    fn analyzes_changed_rust_sources() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir_all(dir.path().join("src"))?;
        std::fs::write(
            dir.path().join("src/lib.rs"),
            r#"
fn maybe(flag: bool) {
    if flag {
        println!("yes");
    }
}
"#,
        )?;

        let changed_files = vec![stat("src/lib.rs")];

        let gate = measured_gate(dir.path(), &changed_files)?;

        assert_eq!(gate.files_analyzed, 1);
        assert_eq!(gate.meta.status, GateStatus::Pass);
        assert_eq!(gate.meta.scope.relevant, vec!["src/lib.rs"]);
        assert_eq!(gate.meta.scope.tested, vec!["src/lib.rs"]);
        assert!(!gate.threshold_exceeded);
        Ok(())
    }

    fn measured_gate(root: &Path, files: &[FileStat]) -> Result<ComplexityGate> {
        compute_complexity_gate(root, files, |_| true)?.context("expected Rust complexity gate")
    }

    #[test]
    fn changed_sources_only_count_after_successful_reads() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let changes = [
            stat("ok.rs"),
            stat("lost.rs"),
            stat("invalid.rs"),
            stat("dir.rs"),
            stat("binary.rs"),
        ];
        std::fs::write(root.join("ok.rs"), "fn ok() {}\n")?;
        std::fs::write(root.join("invalid.rs"), [0xff])?;
        std::fs::create_dir(root.join("dir.rs"))?;
        std::fs::write(root.join("binary.rs"), b"fn nope() {}\0")?;

        let scope = || measured_gate(root, &changes);
        let gate = scope()?;
        assert_eq!(
            gate.meta.scope.relevant,
            ["ok.rs", "lost.rs", "invalid.rs", "dir.rs", "binary.rs"]
        );
        assert_eq!(gate.meta.scope.tested, ["ok.rs"]);
        assert_eq!(gate.files_analyzed, gate.meta.scope.tested.len());
        assert_eq!(gate.meta.scope.ratio, 0.2);
        assert_eq!(gate.meta.status, GateStatus::Pending);
        assert!(!gate.threshold_exceeded);

        std::fs::remove_dir(root.join("dir.rs"))?;
        for file in changes.iter().skip(1) {
            std::fs::write(root.join(&file.path), "fn restored() {}\n")?;
        }
        let repaired = scope()?;
        assert_eq!(repaired.meta.scope.tested, gate.meta.scope.relevant);
        assert_eq!(repaired.meta.scope.ratio, 1.0);
        assert_eq!(repaired.meta.status, GateStatus::Pass);
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn symlink_does_not_measure_the_target_as_the_changed_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        std::fs::write(root.join("outside.rs"), "fn f() {}\n")?;
        std::os::unix::fs::symlink("outside.rs", root.join("link.rs"))?;
        let gate = measured_gate(root, &[stat("link.rs")])?;
        assert_eq!(gate.meta.status, GateStatus::Pending);
        assert_eq!(gate.files_analyzed, 0);
        assert!(gate.meta.scope.tested.is_empty());
        Ok(())
    }

    #[test]
    fn partial_scope_retains_observed_threshold_breaches() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let files = [
            stat("lost.rs"),
            stat("a.rs"),
            stat("b.rs"),
            stat("c.rs"),
            stat("d.rs"),
        ];
        let code = format!(
            "fn f(b: bool) {{\n{}}}\n",
            "    if b { return; }\n".repeat(16)
        );
        for file in files.iter().skip(1) {
            std::fs::write(root.join(&file.path), &code)?;
        }
        let partial = measured_gate(root, &[stat("lost.rs"), stat("a.rs")])?;
        assert!(partial.threshold_exceeded);
        assert_eq!(partial.meta.status, GateStatus::Pending);
        assert_eq!(
            partial
                .high_complexity_files
                .first()
                .context("finding")?
                .path,
            "a.rs"
        );
        let warn = measured_gate(root, &[stat("a.rs"), stat("b.rs"), stat("c.rs")])?;
        assert_eq!(warn.meta.status, GateStatus::Warn);
        let fail = measured_gate(root, &files)?;
        assert_eq!(fail.meta.scope.ratio, 0.8);
        assert_eq!(fail.meta.status, GateStatus::Fail);
        assert_eq!(fail.high_complexity_files.len(), 4);
        Ok(())
    }

    #[test]
    fn avg_cyclomatic_uses_function_count_not_file_count() -> Result<()> {
        let dir = tempfile::tempdir()?;
        std::fs::create_dir_all(dir.path().join("src"))?;
        let code = r#"
fn small() {
    println!("small");
}

fn branchy(a: bool, b: bool, n: i32) {
    if a {
        println!("a");
    }
    if b {
        println!("b");
    }
    match n {
        0 => println!("zero"),
        _ => println!("other"),
    }
}
"#;
        std::fs::write(dir.path().join("src/lib.rs"), code)?;

        let analysis = analyze_rust_function_complexity(code);
        assert!(analysis.function_count > 1);
        assert!(analysis.total_complexity > analysis.max_complexity);

        let changed_files = vec![stat("src/lib.rs")];
        let gate = measured_gate(dir.path(), &changed_files)?;

        let expected_avg =
            round_pct(analysis.total_complexity as f64 / analysis.function_count as f64);
        assert_eq!(gate.avg_cyclomatic, expected_avg);
        assert!(gate.avg_cyclomatic <= f64::from(gate.max_cyclomatic));
        Ok(())
    }
}
