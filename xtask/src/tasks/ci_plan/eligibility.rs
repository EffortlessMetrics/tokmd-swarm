//! Spend estimates for supported pull request contexts. The catalog and
//! risk-pack routes also describe jobs that run only outside the PR.
use super::{
    BTreeMap, LaneSelection, RiskPackHit, WhitelistFile, job_requested, lane_to_selection,
};

const NIX: &str = "nix_pr_package_gate";

// Mirror the pull_request paths in coverage.yml. The planner already
// supplies both sides of a rename and includes removed files.
fn coverage_path(path: &str) -> bool {
    path.starts_with("crates/")
        || path.starts_with("xtask/")
        || matches!(
            path,
            "Cargo.toml" | "Cargo.lock" | ".github/workflows/coverage.yml" | "codecov.yml"
        )
}

pub(super) fn windows_path(hits: &[RiskPackHit]) -> bool {
    hits.iter().any(|pack| pack.name == "git_io")
}

pub(super) fn nix_release_flags(changed: &[String], hits: &[RiskPackHit]) -> (bool, bool) {
    let nix = changed
        .iter()
        .any(|path| matches!(path.as_str(), "flake.nix" | "flake.lock" | "Dockerfile"));
    let release = hits.iter().any(|pack| pack.name == "release")
        || changed
            .iter()
            .any(|path| path.starts_with("crates/") && path.ends_with("/Cargo.toml"));
    (nix, release)
}

pub(super) fn reconcile_pr(
    whitelist: &WhitelistFile,
    selected: &mut BTreeMap<String, LaneSelection>,
    actuals: &BTreeMap<String, Vec<f64>>,
    labels: &[String],
    changed: &[String],
    hits: &[RiskPackHit],
) -> BTreeMap<String, &'static str> {
    let mut excluded = BTreeMap::new();
    // Outside a known PR (including release calls and offline plans), keep
    // the conservative catalog estimate. Never infer the repo from a branch.
    if std::env::var("GITHUB_EVENT_NAME").as_deref() != Ok("pull_request") {
        return excluded;
    }
    let repo = std::env::var("GITHUB_REPOSITORY").unwrap_or_default();
    let publication = repo.eq_ignore_ascii_case("EffortlessMetrics/tokmd");
    if !publication && !repo.eq_ignore_ascii_case("EffortlessMetrics/tokmd-swarm") {
        return excluded;
    }

    // Mirror the nix-pr job in ci.yml, including label-free path triggers.
    let (nix, release) = nix_release_flags(changed, hits);
    let request_nix = nix
        || release
        || ["nix", "release-check", "full-ci"]
            .iter()
            .any(|label| job_requested(labels, label));
    // A deep risk pack can recommend Windows without triggering the job.
    let request_windows =
        windows_path(hits) || job_requested(labels, "windows") || job_requested(labels, "full-ci");
    for lane in &whitelist.lane {
        let reason = if lane.id == "build_test_windows" && !request_windows {
            "windows_trigger_not_selected"
        } else if lane.id == "rust_coverage" && !changed.iter().any(|path| coverage_path(path)) {
            "coverage_path_not_selected"
        } else if lane.id == NIX {
            if !publication {
                "publication_repository_only"
            } else if !request_nix {
                "nix_trigger_not_selected"
            } else {
                selected.entry(lane.id.clone()).or_insert_with(|| {
                    lane_to_selection(
                        lane,
                        &whitelist.runner_multipliers,
                        actuals,
                        "publication:nix-pr",
                    )
                });
                continue;
            }
        } else if !lane.allowed_triggers.is_empty()
            && lane.allowed_triggers.iter().all(|event| {
                matches!(
                    event.as_str(),
                    "workflow_call" | "workflow_dispatch" | "push" | "schedule"
                )
            })
        {
            // Missing or unknown trigger metadata is not proof of ineligibility.
            "trigger_excludes_pull_request"
        } else {
            continue;
        };
        if selected.remove(&lane.id).is_some() {
            excluded.insert(lane.id.clone(), reason);
        }
    }
    excluded
}
