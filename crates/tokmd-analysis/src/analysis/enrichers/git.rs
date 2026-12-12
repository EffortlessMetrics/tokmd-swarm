#![cfg_attr(not(feature = "git"), allow(unused_imports))]
use std::path::Path;

use tokmd_types::ExportData;

use crate::grid::PresetPlan;

#[cfg(feature = "git")]
use super::super::files::{ROOTLESS_GIT_ANALYSIS_WARNING, push_warning_once};
use super::super::outputs::AnalysisOutputs;

#[cfg_attr(not(feature = "git"), allow(dead_code))]
pub(in crate::analysis) struct GitInput<'a> {
    pub(in crate::analysis) root: &'a Path,
    pub(in crate::analysis) scopes: Option<&'a [std::path::PathBuf]>,
    pub(in crate::analysis) export: &'a ExportData,
    pub(in crate::analysis) plan: &'a PresetPlan,
    pub(in crate::analysis) include_git: bool,
    pub(in crate::analysis) max_commits: Option<usize>,
    pub(in crate::analysis) max_commit_files: Option<usize>,
    pub(in crate::analysis) has_host_root: bool,
}

pub(in crate::analysis) fn run(
    input: GitInput<'_>,
    outputs: &mut AnalysisOutputs,
    warnings: &mut Vec<String>,
) -> anyhow::Result<()> {
    if !input.include_git {
        return Ok(());
    }
    #[cfg(feature = "git")]
    {
        if !input.has_host_root {
            push_warning_once(warnings, ROOTLESS_GIT_ANALYSIS_WARNING);
            return Ok(());
        }
        let Some(root) = selected_worktree(input.root, input.scopes.unwrap_or_default()) else {
            warnings.push("git scan failed: not a git repo".to_owned());
            return Ok(());
        };
        match tokmd_git::collect_history(&root, input.max_commits, input.max_commit_files) {
            Ok(mut commits) => {
                let row_root = if input.scopes.is_some() && (input.plan.git || input.plan.churn) {
                    if let Err(err) = rebase_history(&mut commits, &root, input.root) {
                        warnings.push(format!("git scan failed: {err}"));
                        return Ok(());
                    }
                    input.root
                } else {
                    &root
                };
                populate_reports(&input, row_root, &commits, outputs, warnings)?;
            }
            Err(err) => warnings.push(format!("git scan failed: {err}")),
        }
    }
    #[cfg(not(feature = "git"))]
    {
        let _ = outputs;
        warnings.push(
            crate::grid::DisabledFeature::GitMetrics
                .warning()
                .to_owned(),
        );
    }
    Ok(())
}

#[cfg(feature = "git")]
fn populate_reports(
    input: &GitInput<'_>,
    root: &Path,
    commits: &[tokmd_git::GitCommit],
    outputs: &mut AnalysisOutputs,
    warnings: &mut Vec<String>,
) -> anyhow::Result<()> {
    #[cfg(unix)]
    if input.plan.git || input.plan.churn {
        super::super::files::check_enricher_paths(input.export, None)?;
    }
    if input.plan.git {
        match crate::git::build_git_report(root, input.export, commits) {
            Ok(report) => outputs.git = Some(report),
            Err(err) => warnings.push(format!("git scan failed: {err}")),
        }
    }
    if input.plan.churn {
        outputs.churn = Some(crate::git::build_predictive_churn_report(
            input.export,
            commits,
            root,
        ));
    }
    if input.plan.fingerprint {
        outputs.fingerprint = Some(crate::fingerprint::build_corporate_fingerprint(commits));
    }
    Ok(())
}

#[cfg(feature = "git")]
fn selected_worktree(root: &Path, scopes: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    let mut selected = None;
    let mut visited = std::collections::BTreeSet::new();
    for scope in scopes {
        let path = root.join(scope);
        let dir = if path.is_file() {
            path.parent()?
        } else {
            &path
        };
        if !visited.insert(dir.to_owned()) {
            continue;
        }
        let repo = tokmd_git::repo_root(dir)?;
        if selected.as_ref().is_some_and(|first| *first != repo) {
            return None;
        }
        selected = Some(repo);
    }
    selected.or_else(|| tokmd_git::repo_root(root))
}

/// Git lists names relative to the worktree. Preserve commit metadata while
/// translating only filenames into the inventory's coordinate system.
#[cfg(feature = "git")]
fn rebase_history(
    commits: &mut [tokmd_git::GitCommit],
    repo: &Path,
    root: &Path,
) -> anyhow::Result<()> {
    let repo = repo.canonicalize()?;
    let root = root.canonicalize()?;
    if root == repo {
        return Ok(());
    }
    if let Ok(sub) = root.strip_prefix(&repo) {
        let prefix = format!("{}/", tokmd_io_port::source_path_label(sub)?);
        for commit in commits {
            commit.files.retain_mut(|path| {
                if !path.starts_with(&prefix) {
                    return false;
                }
                path.drain(..prefix.len());
                true
            });
        }
    } else {
        let prefix = format!(
            "{}/",
            tokmd_io_port::source_path_label(repo.strip_prefix(root)?)?
        );
        for path in commits.iter_mut().flat_map(|commit| &mut commit.files) {
            path.insert_str(0, &prefix);
        }
    }
    Ok(())
}
