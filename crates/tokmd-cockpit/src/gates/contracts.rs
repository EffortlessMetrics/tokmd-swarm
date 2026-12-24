use std::path::Path;
use std::process::Command;

use anyhow::Result;
use tokmd_types::cockpit::*;

use crate::change_surface::GitChanges;

/// Compute contract diff gate (semver, CLI, schema).
#[cfg(feature = "git")]
pub(super) fn compute_contract_gate(
    repo_root: &Path,
    base: &str,
    head: &str,
    changes: &GitChanges,
    contracts_info: &Contracts,
    range_mode: tokmd_git::GitRangeMode,
) -> Result<Option<ContractDiffGate>> {
    // Only compute if any contract-relevant files changed
    if !contracts_info.api_changed && !contracts_info.cli_changed && !contracts_info.schema_changed
    {
        return Ok(None);
    }

    let semver = contracts_info
        .api_changed
        .then(|| run_semver_check(repo_root));
    let cli = contracts_info.cli_changed.then(|| inspect_cli(changes));
    let mut schema = contracts_info.schema_changed.then(|| {
        if changes.touched().contains(&"docs/schema.json") {
            run_schema_diff(repo_root, &range_mode.format(base, head))
        } else {
            SchemaSubGate {
                status: GateStatus::Pending,
                diff_summary: None,
            }
        }
    });
    let json_status = schema.as_ref().map(|g| g.status);
    if let Some(result) = &mut schema
        && changes.touched().contains(&"docs/SCHEMA.md")
    {
        let summary = result.diff_summary.get_or_insert_default();
        if !summary.is_empty() {
            summary.push_str(". ");
        }
        summary.push_str("docs/SCHEMA.md requires manual review");
        if result.status != GateStatus::Fail {
            result.status = GateStatus::Pending;
        }
    }
    let statuses = [
        semver.as_ref().map(|g| g.status),
        cli.as_ref().map(|g| g.status),
        schema.as_ref().map(|g| g.status),
    ];
    let [api_status, cli_status, _] = statuses;
    let failures = statuses
        .iter()
        .filter(|s| **s == Some(GateStatus::Fail))
        .count();
    let status = if failures > 0 {
        GateStatus::Fail
    } else if statuses.contains(&Some(GateStatus::Pending)) {
        GateStatus::Pending
    } else {
        GateStatus::Pass
    };

    Ok(Some(ContractDiffGate {
        meta: GateMeta {
            status,
            source: EvidenceSource::RanLocal,
            commit_match: CommitMatch::Unknown,
            scope: contract_scope(changes, api_status, cli_status, json_status),
            evidence_commit: None,
            evidence_generated_at_ms: None,
        },
        semver,
        cli,
        schema,
        failures,
    }))
}

fn inspect_cli(changes: &GitChanges) -> CliSubGate {
    // Count a rename inside the same CLI area once.
    let count = |matches: fn(&str) -> bool| {
        changes
            .pairs()
            .filter(|(old, path)| matches(path) || old.is_some_and(matches))
            .count()
    };
    let command_files = count(|path| path.contains("crates/tokmd/src/commands/"));
    let config_files = count(|path| {
        path.contains("crates/tokmd/src/cli/") || path == "crates/tokmd/src/config.rs"
    });
    let diff_summary = if command_files == 0 && config_files == 0 {
        None
    } else {
        let mut parts = Vec::new();
        if command_files > 0 {
            parts.push(format!(
                "{} command file{}",
                command_files,
                if command_files == 1 { "" } else { "s" }
            ));
        }
        if config_files > 0 {
            parts.push(format!(
                "{} config file{}",
                config_files,
                if config_files == 1 { "" } else { "s" }
            ));
        }
        Some(parts.join(", "))
    };

    CliSubGate {
        status: GateStatus::Pass,
        diff_summary,
    }
}

/// A rename has one diff but both paths belong to its scope. Only credit
/// that diff when every applicable check completed. A failure counts as an
/// observation, while an unavailable tool or manual check does not.
fn contract_scope(
    changes: &GitChanges,
    api: Option<GateStatus>,
    cli: Option<GateStatus>,
    schema: Option<GateStatus>,
) -> ScopeCoverage {
    let mut relevant = Vec::new();
    let mut tested = Vec::new();
    let complete = |status| matches!(status, Some(GateStatus::Pass | GateStatus::Fail));
    for (old, path) in changes.pairs() {
        let pair = [old.unwrap_or_default(), path];
        let contract = crate::detect_contracts(&pair);
        if !(contract.api_changed || contract.cli_changed || contract.schema_changed) {
            continue;
        }
        let inspected = (!contract.api_changed || complete(api))
            && (!contract.cli_changed || complete(cli))
            && (!contract.schema_changed
                || (complete(schema) && !pair.contains(&"docs/SCHEMA.md")));
        for name in old.into_iter().chain([path]) {
            relevant.push(name.to_owned());
            if inspected {
                tested.push(name.to_owned());
            }
        }
    }
    ScopeCoverage {
        ratio: tested.len() as f64 / relevant.len().max(1) as f64,
        relevant,
        tested,
        lines_relevant: None,
        lines_tested: None,
    }
}

/// Run cargo-semver-checks if available.
/// Returns a SemverSubGate with the result.
#[cfg(feature = "git")]
fn run_semver_check(repo_root: &Path) -> SemverSubGate {
    // Check if cargo-semver-checks is available
    let available = Command::new("cargo")
        .args(["semver-checks", "--version"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if !available {
        return SemverSubGate {
            status: GateStatus::Pending,
            breaking_changes: Vec::new(),
        };
    }

    // Run cargo semver-checks
    let output = match Command::new("cargo")
        .args(["semver-checks", "check-release"])
        .current_dir(repo_root)
        .output()
    {
        Ok(o) => o,
        Err(_) => {
            return SemverSubGate {
                status: GateStatus::Pending,
                breaking_changes: Vec::new(),
            };
        }
    };

    if output.status.success() {
        // Exit 0 = no breaking changes
        return SemverSubGate {
            status: GateStatus::Pass,
            breaking_changes: Vec::new(),
        };
    }

    // A non-zero exit may also be a tool or dependency error.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let combined = format!("{}{}", stdout, stderr);

    // Parse breaking changes from output lines
    // cargo-semver-checks output format: "--- failure[kind]: message ---" or similar
    let mut breaking_changes: Vec<BreakingChange> = Vec::new();
    for line in combined.lines() {
        let trimmed = line.trim();
        if trimmed.contains("BREAKING") || trimmed.starts_with("--- failure[") {
            breaking_changes.push(BreakingChange {
                kind: "semver".to_string(),
                path: String::new(),
                message: trimmed.to_string(),
            });
        }
    }

    if breaking_changes.is_empty() {
        return SemverSubGate {
            status: GateStatus::Pending,
            breaking_changes,
        };
    }

    // Limit output
    breaking_changes.truncate(20);

    SemverSubGate {
        status: GateStatus::Fail,
        breaking_changes,
    }
}

/// Run git diff on docs/schema.json to detect schema changes.
/// Returns a SchemaSubGate with the result.
#[cfg(feature = "git")]
fn run_schema_diff(repo_root: &Path, range: &str) -> SchemaSubGate {
    let output = match tokmd_git::git_cmd()
        .arg("-C")
        .arg(repo_root)
        .args([
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--end-of-options",
            range,
            "--",
            "docs/schema.json",
        ])
        .output()
    {
        Ok(o) => o,
        Err(_) => {
            return SchemaSubGate {
                status: GateStatus::Pending,
                diff_summary: None,
            };
        }
    };

    if !output.status.success() {
        return SchemaSubGate {
            status: GateStatus::Pending,
            diff_summary: None,
        };
    }

    let diff = String::from_utf8_lossy(&output.stdout);
    if diff.trim().is_empty() {
        // The name was reported as changed. An empty diff cannot verify it.
        return SchemaSubGate {
            status: GateStatus::Pending,
            diff_summary: None,
        };
    }

    // Analyze the diff for breaking vs additive changes
    let mut additions = 0usize;
    let mut removals = 0usize;
    let mut has_type_change = false;

    for line in diff.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            additions += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            removals += 1;
            // Check for type changes (field type modifications)
            let trimmed = line.trim_start_matches('-').trim();
            if trimmed.contains("\"type\"") {
                has_type_change = true;
            }
        }
    }

    let (status, summary) = if removals == 0 {
        // Only additions = safe additive change
        (
            GateStatus::Pass,
            Some(format!(
                "schema.json: {} line{} added (additive only)",
                additions,
                if additions == 1 { "" } else { "s" }
            )),
        )
    } else if has_type_change || removals > additions {
        // Type changes or net removals = likely breaking
        (
            GateStatus::Fail,
            Some(format!(
                "schema.json: {} addition{}, {} removal{} (potential breaking change)",
                additions,
                if additions == 1 { "" } else { "s" },
                removals,
                if removals == 1 { "" } else { "s" }
            )),
        )
    } else {
        // Removals but mostly additions = warn
        (
            GateStatus::Pass,
            Some(format!(
                "schema.json: {} addition{}, {} removal{}",
                additions,
                if additions == 1 { "" } else { "s" },
                removals,
                if removals == 1 { "" } else { "s" }
            )),
        )
    };

    SchemaSubGate {
        status,
        diff_summary: summary,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FileStat;

    #[test]
    fn a_pending_api_move_cannot_borrow_cli_coverage() {
        let changes = GitChanges {
            stats: ["internal/api.rs", "internal/new.rs"]
                .into_iter()
                .map(|name| FileStat {
                    path: name.into(),
                    insertions: 0,
                    deletions: 0,
                })
                .collect(),
            origins: [
                (
                    "internal/api.rs".to_owned(),
                    "crates/example/src/lib.rs".to_owned(),
                ),
                (
                    "internal/new.rs".to_owned(),
                    "crates/tokmd/src/commands/old.rs".to_owned(),
                ),
            ]
            .into_iter()
            .collect(),
        };
        let partial = contract_scope(
            &changes,
            Some(GateStatus::Pending),
            Some(GateStatus::Pass),
            None,
        );
        assert_eq!(partial.relevant.len(), 4);
        assert_eq!(
            partial.tested,
            ["crates/tokmd/src/commands/old.rs", "internal/new.rs"]
        );
        assert_eq!(partial.ratio, 0.5);
        let checked = contract_scope(
            &changes,
            Some(GateStatus::Fail),
            Some(GateStatus::Pass),
            None,
        );
        assert_eq!(checked.ratio, 1.0);
        assert_eq!(checked.tested, checked.relevant);
    }
}
