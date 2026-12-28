#![cfg_attr(not(feature = "git"), allow(unused_imports))]
use crate::analysis::Inventory;

use crate::grid::PresetPlan;

#[cfg(feature = "git")]
use super::super::files::{ROOTLESS_GIT_ANALYSIS_WARNING, push_warning_once};
use super::super::outputs::AnalysisOutputs;

#[cfg_attr(not(feature = "git"), allow(dead_code))]
pub(in crate::analysis) struct GitInput<'a, 'files> {
    pub(in crate::analysis) inventory: &'a Inventory<'files>,
    pub(in crate::analysis) plan: &'a PresetPlan,
    pub(in crate::analysis) include_git: bool,
    pub(in crate::analysis) max_commits: Option<usize>,
    pub(in crate::analysis) max_commit_files: Option<usize>,
    pub(in crate::analysis) has_host_root: bool,
}

pub(in crate::analysis) fn run(
    input: GitInput<'_, '_>,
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
        // Resolve every selected file before reading any history. An outer
        // checkout cannot supply even author metrics for a selection that
        // lies entirely in nested worktrees.
        let repo = match input.inventory.repository() {
            Ok(repo) => repo,
            Err(err) => {
                warnings.push(format!("git scan failed: {err}"));
                return Ok(());
            }
        };
        #[cfg(unix)]
        if input.plan.git || input.plan.churn {
            super::super::files::check_enricher_paths(input.inventory.export, None)?;
        }
        let commits =
            match tokmd_git::collect_history(&repo.root, input.max_commits, input.max_commit_files)
            {
                Ok(commits) => commits,
                Err(err) => {
                    warnings.push(format!("git scan failed: {err}"));
                    return Ok(());
                }
            };
        if input.plan.git {
            outputs.git = Some(crate::git::git_report(&repo.rows, &commits));
        }
        if input.plan.churn {
            outputs.churn = Some(crate::git::churn_report(&repo.rows, &commits));
        }
        if input.plan.fingerprint {
            outputs.fingerprint = Some(crate::fingerprint::build_corporate_fingerprint(&commits));
        }
    }
    #[cfg(not(feature = "git"))]
    {
        let _ = (input, outputs);
        warnings.push(
            crate::grid::DisabledFeature::GitMetrics
                .warning()
                .to_string(),
        );
    }
    Ok(())
}
