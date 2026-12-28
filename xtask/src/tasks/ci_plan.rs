//! LEM-aware advisory PR Plan.
//!
//! Inputs:
//! - `policy/ci-lane-whitelist.toml` — lane catalogue + LEM budget.
//! - `policy/ci-risk-packs.toml` — path → lane routing.
//! - the PR diff `base..head` — selects risk packs.
//!
//! Output: `ci-plan.json` describing which risk packs were hit, which
//! lanes will run on this PR, the estimated LEM, and the LEM band.
//! It can also write `proof-pack-route.json`, a smaller changed-file to
//! proof-pack receipt for CI routing/debugging.
//!
//! `ci-plan.json` is advisory evidence. Workflow-compatible output flags from
//! the same planner drive risk-pack routing, and `--enforce` applies the hard
//! LEM budget ceiling in PR Plan.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};
use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

mod eligibility;

use crate::cli::CiPlanArgs;
use crate::tasks::affected::parse_diff_paths;

#[derive(Debug, Deserialize)]
struct WhitelistFile {
    #[serde(default)]
    budget: Option<Budget>,
    #[serde(default)]
    runner_multipliers: BTreeMap<String, f64>,
    #[serde(default)]
    lane: Vec<Lane>,
}

#[derive(Debug, Deserialize, Clone, Copy)]
struct Budget {
    preferred_default_lem: u64,
    default_limit_lem: u64,
    elevated_limit_lem: u64,
    hard_limit_lem: u64,
}

#[derive(Debug, Deserialize, Clone)]
struct Lane {
    id: String,
    #[serde(default)]
    workflow: String,
    #[serde(default)]
    job: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    tier: String,
    #[serde(default)]
    default_pr: bool,
    #[serde(default)]
    blocking: bool,
    #[serde(default)]
    runner: String,
    #[serde(default)]
    base_lem: u64,
    #[serde(default)]
    expensive: bool,
    #[serde(default)]
    allowed_triggers: Vec<String>,
    #[serde(default)]
    labels: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RiskPacksFile {
    #[serde(default)]
    risk_pack: BTreeMap<String, RiskPack>,
}

#[derive(Debug, Deserialize)]
struct RiskPack {
    #[serde(default)]
    description: String,
    #[serde(default)]
    paths: Vec<String>,
    #[serde(default)]
    supersedes: Vec<String>,
    #[serde(default)]
    lanes: Vec<String>,
    #[serde(default)]
    deep_lanes: Vec<String>,
}

#[derive(Debug, Serialize)]
struct PlanOutput {
    schema_version: u32,
    base: String,
    head: String,
    labels: Vec<String>,
    changed_files: Vec<String>,
    risk_packs_hit: Vec<RiskPackHit>,
    lanes_selected: Vec<LaneSelection>,
    estimated_lem: u64,
    band: String,
    budget: BudgetView,
}

#[derive(Debug, Serialize)]
struct RiskPackHit {
    name: String,
    description: String,
    matched_files: Vec<String>,
}

#[derive(Debug, Serialize)]
struct LaneSelection {
    id: String,
    workflow: String,
    job: String,
    kind: String,
    tier: String,
    runner: String,
    blocking: bool,
    estimated_lem: u64,
    /// `static`, `learned-p50`, or `learned-p90` once a calibration window exists.
    estimate_source: String,
    /// Optional learned percentiles in LEM, when `--actuals-dir` is provided.
    #[serde(skip_serializing_if = "Option::is_none")]
    learned_p50_lem: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    learned_p90_lem: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    learned_p95_lem: Option<f64>,
    reason: String,
}

#[derive(Debug, Serialize, Clone)]
struct ChangedFileRoute {
    changed_file: String,
    path: String,
    surface: String,
    required_packs: Vec<String>,
    proof_packs: Vec<String>,
    reason: String,
    policy: String,
    lanes: Vec<String>,
    deep_lanes: Vec<String>,
}

#[derive(Debug, Serialize)]
struct SkippedByPolicy {
    lane: String,
    status: String,
    reason: String,
    matched_files: Vec<String>,
    lane_kind: String,
    tier: String,
    blocking: bool,
    expensive: bool,
    required_labels: Vec<String>,
    estimated_lem: u64,
    estimate_source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    learned_p50_lem: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    learned_p90_lem: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    learned_p95_lem: Option<f64>,
}

#[derive(Debug, Serialize)]
struct RouteSummary {
    changed_file_count: usize,
    routed_file_count: usize,
    unmatched_file_count: usize,
    skipped_lane_count: usize,
    skipped_reason_counts: BTreeMap<String, usize>,
}

#[derive(Debug, Serialize)]
struct ProofPackRouteReceipt {
    schema: &'static str,
    schema_version: u32,
    base: String,
    head: String,
    labels: Vec<String>,
    changed_files: Vec<ChangedFileRoute>,
    unmatched_files: Vec<String>,
    skipped_by_policy: Vec<SkippedByPolicy>,
    summary: RouteSummary,
}

#[derive(Debug)]
struct RouteAnalysis {
    changed_files: Vec<ChangedFileRoute>,
    unmatched_files: Vec<String>,
    matched_by_pack: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Serialize, Clone, Copy)]
struct BudgetView {
    preferred_default_lem: u64,
    default_limit_lem: u64,
    elevated_limit_lem: u64,
    hard_limit_lem: u64,
}

pub fn run(args: CiPlanArgs) -> Result<()> {
    let root = workspace_root()?;
    let whitelist: WhitelistFile = parse_toml(&root.join(&args.lanes), "ci-lane-whitelist")?;
    let risk_packs: RiskPacksFile = parse_toml(&root.join(&args.risk_packs), "ci-risk-packs")?;

    let actuals = match &args.actuals_dir {
        Some(dir) => load_actuals(&root.join(dir))?,
        None => BTreeMap::new(),
    };

    let budget = whitelist.budget.unwrap_or(Budget {
        preferred_default_lem: 25,
        default_limit_lem: 35,
        elevated_limit_lem: 75,
        hard_limit_lem: 125,
    });

    let labels = parse_labels(args.labels_json.as_deref());
    let changed = git_diff_names(&root, &args.base, &args.head)?;

    let lane_index: BTreeMap<&str, &Lane> =
        whitelist.lane.iter().map(|l| (l.id.as_str(), l)).collect();
    validate_risk_pack_lanes(&risk_packs, &lane_index)?;
    let route_analysis = route_changed_files(&changed, &risk_packs, &lane_index)?;

    let mut hits: Vec<RiskPackHit> = Vec::new();
    let mut selected: BTreeMap<String, LaneSelection> = BTreeMap::new();

    let want_full_ci = job_requested(&labels, "full-ci");

    // Always-on default-PR lanes from the whitelist (frontdoor + cheap
    // policy lanes). Risk packs add to this rather than replacing it.
    for lane in whitelist
        .lane
        .iter()
        .filter(|l| l.default_pr && !l.expensive)
    {
        selected.entry(lane.id.clone()).or_insert_with(|| {
            lane_to_selection(lane, &whitelist.runner_multipliers, &actuals, "default_pr")
        });
    }

    for (name, pack) in &risk_packs.risk_pack {
        let matched = route_analysis
            .matched_by_pack
            .get(name)
            .cloned()
            .unwrap_or_default();
        if matched.is_empty() {
            continue;
        }
        hits.push(RiskPackHit {
            name: name.clone(),
            description: pack.description.clone(),
            matched_files: matched.clone(),
        });
        for lane_id in &pack.lanes {
            if let Some(lane) = lane_index.get(lane_id.as_str()) {
                selected.entry(lane.id.clone()).or_insert_with(|| {
                    lane_to_selection(
                        lane,
                        &whitelist.runner_multipliers,
                        &actuals,
                        &format!("risk_pack:{name}"),
                    )
                });
            }
        }
        if want_full_ci || job_requested(&labels, name) {
            for lane_id in &pack.deep_lanes {
                if let Some(lane) = lane_index.get(lane_id.as_str()) {
                    selected.entry(lane.id.clone()).or_insert_with(|| {
                        lane_to_selection(
                            lane,
                            &whitelist.runner_multipliers,
                            &actuals,
                            &format!("risk_pack:{name}:deep"),
                        )
                    });
                }
            }
        }
    }

    for (lane, label) in label_selected_lanes(&whitelist, &labels) {
        selected.entry(lane.id.clone()).or_insert_with(|| {
            lane_to_selection(
                lane,
                &whitelist.runner_multipliers,
                &actuals,
                &format!("label:{label}"),
            )
        });
    }

    if want_full_ci {
        for lane in &whitelist.lane {
            selected.entry(lane.id.clone()).or_insert_with(|| {
                lane_to_selection(
                    lane,
                    &whitelist.runner_multipliers,
                    &actuals,
                    "label:full-ci",
                )
            });
        }
    }

    // Reconcile every selection path once. Keep the route and output flags
    // independent of the budget so a cost estimate cannot disable a job.
    let excluded = eligibility::reconcile_pr(
        &whitelist,
        &mut selected,
        &actuals,
        &labels,
        &changed,
        &hits,
    );
    let selected_ids: BTreeSet<String> = selected.keys().cloned().collect();
    let skipped_by_policy = skipped_by_policy(
        &whitelist,
        &excluded,
        &selected_ids,
        &route_analysis,
        &actuals,
    );
    let route_receipt = ProofPackRouteReceipt {
        schema: "tokmd.proof_pack_route.v1",
        schema_version: 5,
        base: args.base.clone(),
        head: args.head.clone(),
        labels: labels.clone(),
        changed_files: route_analysis.changed_files.clone(),
        unmatched_files: route_analysis.unmatched_files.clone(),
        summary: RouteSummary {
            changed_file_count: changed.len(),
            routed_file_count: route_analysis.changed_files.len(),
            unmatched_file_count: route_analysis.unmatched_files.len(),
            skipped_lane_count: skipped_by_policy.len(),
            skipped_reason_counts: skipped_reason_counts(&skipped_by_policy),
        },
        skipped_by_policy,
    };
    validate_route_receipt(&route_receipt)?;

    let lanes_selected: Vec<LaneSelection> = selected.into_values().collect();
    let estimated_lem = total_estimated_lem(&lanes_selected);
    let band = classify_band(estimated_lem, budget);

    let plan = PlanOutput {
        schema_version: 1,
        base: args.base.clone(),
        head: args.head.clone(),
        labels,
        changed_files: changed,
        risk_packs_hit: hits,
        lanes_selected,
        estimated_lem,
        band: band.to_string(),
        budget: BudgetView {
            preferred_default_lem: budget.preferred_default_lem,
            default_limit_lem: budget.default_limit_lem,
            elevated_limit_lem: budget.elevated_limit_lem,
            hard_limit_lem: budget.hard_limit_lem,
        },
    };

    let json = serde_json::to_string_pretty(&plan).context("serialize ci-plan")?;
    if let Some(out) = &args.json_out {
        let path = root.join(out);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        fs::write(&path, &json).with_context(|| format!("write {}", path.display()))?;
        println!("ci-plan written to {}", path.display());
    } else {
        println!("{json}");
    }

    if let Some(out) = &args.route_json_out {
        let route_json =
            serde_json::to_string_pretty(&route_receipt).context("serialize proof-pack route")?;
        let path = root.join(out);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        }
        fs::write(&path, route_json).with_context(|| format!("write {}", path.display()))?;
        println!("proof-pack route written to {}", path.display());
    }

    if let Some(summary_path) = &args.github_summary {
        let body = render_step_summary(&plan);
        let mut existing = fs::read_to_string(summary_path).unwrap_or_default();
        existing.push_str(&body);
        fs::write(summary_path, existing)
            .with_context(|| format!("append {}", summary_path.display()))?;
    }

    if let Some(output_path) = &args.github_output {
        let body = render_github_outputs(&plan);
        fs::write(output_path, body).with_context(|| format!("write {}", output_path.display()))?;
    }

    println!(
        "ci-plan: {} risk-packs hit, {} lane(s) selected, estimated {} LEM ({})",
        plan.risk_packs_hit.len(),
        plan.lanes_selected.len(),
        plan.estimated_lem,
        plan.band,
    );

    for message in maybe_budget_annotation_messages(&plan, !args.no_budget_annotations) {
        println!("{message}");
    }

    if args.enforce && budget_requires_override(&plan) {
        bail!(
            "ci-plan: estimated {} LEM exceeds hard ceiling {}",
            plan.estimated_lem,
            plan.budget.hard_limit_lem
        );
    }

    Ok(())
}

// Actions contains() ignores case. Keep the original spelling in receipts
// and leave explicit budget overrides to budget_label_flags.
fn job_requested(labels: &[String], name: &str) -> bool {
    labels.iter().any(|label| label.eq_ignore_ascii_case(name))
}

fn label_selected_lanes<'a>(
    whitelist: &'a WhitelistFile,
    labels: &[String],
) -> Vec<(&'a Lane, &'a str)> {
    whitelist
        .lane
        .iter()
        .filter_map(|lane| {
            lane.labels
                .iter()
                .find(|label| job_requested(labels, label))
                .map(|label| (lane, label.as_str()))
        })
        .collect()
}

fn budget_label_flags(labels: &[String]) -> (bool, bool) {
    let labels_set: BTreeSet<&str> = labels.iter().map(|s| s.as_str()).collect();
    let override_present =
        labels_set.contains("full-ci") || labels_set.contains("ci-budget-override");
    let ack_present = labels_set.contains("ci-budget-ack");
    (override_present, ack_present)
}

fn budget_requires_override(plan: &PlanOutput) -> bool {
    let (override_present, _) = budget_label_flags(&plan.labels);
    plan.band == "override-required" && !override_present
}

fn budget_annotation_messages(plan: &PlanOutput) -> Vec<String> {
    let (override_present, ack_present) = budget_label_flags(&plan.labels);

    match plan.band.as_str() {
        "elevated" if !ack_present => vec![format!(
            "::warning::PR plan estimated {} LEM (elevated band; expected ≤ {}). \
            Apply `ci-budget-ack` to acknowledge.",
            plan.estimated_lem, plan.budget.default_limit_lem
        )],
        "high-cost" if !ack_present => vec![format!(
            "::warning::PR plan estimated {} LEM (high-cost band; expected ≤ {}). \
            Review the PR scope and apply `ci-budget-ack` if the spend is intentional; \
            hard override is required only above {} LEM.",
            plan.estimated_lem, plan.budget.elevated_limit_lem, plan.budget.hard_limit_lem
        )],
        "override-required" if override_present => vec![format!(
            "::warning::PR plan estimated {} LEM (>{} hard ceiling) — \
            proceeding because override label is present.",
            plan.estimated_lem, plan.budget.hard_limit_lem
        )],
        "override-required" => vec![format!(
            "::error::PR plan estimated {} LEM (>{} hard ceiling) — \
            apply `ci-budget-override` or `full-ci` to bypass, or split the PR.",
            plan.estimated_lem, plan.budget.hard_limit_lem
        )],
        _ => Vec::new(),
    }
}

fn maybe_budget_annotation_messages(plan: &PlanOutput, emit_annotations: bool) -> Vec<String> {
    if emit_annotations {
        budget_annotation_messages(plan)
    } else {
        Vec::new()
    }
}

fn parse_toml<T: for<'de> Deserialize<'de>>(path: &Path, kind: &str) -> Result<T> {
    let body =
        fs::read_to_string(path).with_context(|| format!("read {} ({kind})", path.display()))?;
    toml::from_str(&body).with_context(|| format!("parse {} ({kind})", path.display()))
}

fn parse_labels(raw: Option<&str>) -> Vec<String> {
    let Some(raw) = raw else {
        return Vec::new();
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    // GITHUB_PR_LABELS_JSON shape is `[{"name":"X"},{"name":"Y"}]` or
    // `["X","Y"]` depending on how it was extracted. Accept both.
    if let Ok(values) = serde_json::from_str::<Vec<LabelEntry>>(trimmed) {
        return values.into_iter().map(|v| v.into_name()).collect();
    }
    if let Ok(values) = serde_json::from_str::<Vec<String>>(trimmed) {
        return values;
    }
    // Fall back to a comma-separated list.
    trimmed
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum LabelEntry {
    Object { name: String },
    Bare(String),
}

impl LabelEntry {
    fn into_name(self) -> String {
        match self {
            LabelEntry::Object { name } => name,
            LabelEntry::Bare(s) => s,
        }
    }
}

fn plan_git(root: &Path) -> Command {
    let mut git = Command::new("git");
    git.current_dir(root);
    // Production respects the selected checkout. Tests use disposable repositories.
    #[cfg(test)]
    super::fixture_git::scrub_git_repository_env(&mut git);
    git
}

fn git_diff_names(root: &Path, base: &str, head: &str) -> Result<Vec<String>> {
    let output = plan_git(root)
        .arg("diff")
        .arg("--no-renames")
        .arg("--name-only")
        .arg("-z")
        .arg(format!("{base}...{head}"))
        .arg("--")
        .output()
        .context("git diff")?;
    if !output.status.success() {
        bail!(
            "git diff exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    parse_diff_paths(output.stdout)
}

fn match_paths(globs: &[String], files: &[String]) -> Result<Vec<String>> {
    let mut builder = GlobSetBuilder::new();
    for g in globs {
        builder.add(Glob::new(g).with_context(|| format!("compile glob {g:?}"))?);
    }
    let set: GlobSet = builder.build()?;
    let mut matched: Vec<String> = files.iter().filter(|f| set.is_match(f)).cloned().collect();
    matched.sort();
    matched.dedup();
    Ok(matched)
}

fn route_changed_files(
    changed: &[String],
    risk_packs: &RiskPacksFile,
    lane_index: &BTreeMap<&str, &Lane>,
) -> Result<RouteAnalysis> {
    let mut file_to_packs: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for (name, pack) in &risk_packs.risk_pack {
        let matched = match_paths(&pack.paths, changed)?;
        if matched.is_empty() {
            continue;
        }
        for file in &matched {
            file_to_packs
                .entry(file.clone())
                .or_default()
                .push(name.clone());
        }
    }

    let mut changed_files = Vec::new();
    let mut unmatched_files = Vec::new();
    let mut matched_by_pack: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for file in changed {
        let Some(raw_pack_names) = file_to_packs.get(file) else {
            unmatched_files.push(file.clone());
            continue;
        };
        let pack_names = effective_pack_names(raw_pack_names, risk_packs);
        for pack_name in &pack_names {
            matched_by_pack
                .entry(pack_name.clone())
                .or_default()
                .push(file.clone());
        }

        let mut lanes: BTreeSet<String> = BTreeSet::new();
        let mut deep_lanes: BTreeSet<String> = BTreeSet::new();
        for pack_name in &pack_names {
            if let Some(pack) = risk_packs.risk_pack.get(pack_name) {
                lanes.extend(pack.lanes.iter().cloned());
                deep_lanes.extend(pack.deep_lanes.iter().cloned());
            }
        }

        changed_files.push(ChangedFileRoute {
            changed_file: file.clone(),
            path: file.clone(),
            surface: if pack_names.len() == 1 {
                pack_names
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "unknown".to_string())
            } else {
                "multiple".to_string()
            },
            required_packs: pack_names.clone(),
            proof_packs: pack_names.clone(),
            reason: "manifest_match".to_string(),
            policy: route_policy(&lanes, &deep_lanes, lane_index).to_string(),
            lanes: lanes.into_iter().collect(),
            deep_lanes: deep_lanes.into_iter().collect(),
        });
    }

    Ok(RouteAnalysis {
        changed_files,
        unmatched_files,
        matched_by_pack,
    })
}

fn effective_pack_names(pack_names: &[String], risk_packs: &RiskPacksFile) -> Vec<String> {
    let superseded: BTreeSet<String> = pack_names
        .iter()
        .filter_map(|name| risk_packs.risk_pack.get(name))
        .flat_map(|pack| pack.supersedes.iter().cloned())
        .collect();
    let mut effective: Vec<String> = pack_names
        .iter()
        .filter(|name| !superseded.contains(name.as_str()))
        .cloned()
        .collect();
    if effective.is_empty() {
        effective = pack_names.to_vec();
    }
    effective.sort();
    effective.dedup();
    effective
}

fn validate_risk_pack_lanes(
    risk_packs: &RiskPacksFile,
    lane_index: &BTreeMap<&str, &Lane>,
) -> Result<()> {
    let mut missing = Vec::new();
    for (pack_name, pack) in &risk_packs.risk_pack {
        for lane_id in &pack.lanes {
            if !lane_index.contains_key(lane_id.as_str()) {
                missing.push(format!(
                    "risk_pack.{pack_name}.lanes references {lane_id:?}"
                ));
            }
        }
        for lane_id in &pack.deep_lanes {
            if !lane_index.contains_key(lane_id.as_str()) {
                missing.push(format!(
                    "risk_pack.{pack_name}.deep_lanes references {lane_id:?}"
                ));
            }
        }
    }

    if !missing.is_empty() {
        bail!(
            "ci-plan risk-pack policy references unknown lane id(s): {}",
            missing.join(", ")
        );
    }

    Ok(())
}

fn route_policy(
    lanes: &BTreeSet<String>,
    deep_lanes: &BTreeSet<String>,
    lane_index: &BTreeMap<&str, &Lane>,
) -> &'static str {
    for lane_id in lanes.iter().chain(deep_lanes.iter()) {
        if lane_index
            .get(lane_id.as_str())
            .is_some_and(|lane| lane.blocking)
        {
            return "blocking";
        }
    }
    "advisory"
}

fn skipped_by_policy(
    whitelist: &WhitelistFile,
    excluded: &BTreeMap<String, &'static str>,
    selected_ids: &BTreeSet<String>,
    route: &RouteAnalysis,
    actuals: &BTreeMap<String, Vec<f64>>,
) -> Vec<SkippedByPolicy> {
    let docs_only = is_docs_only_route(route);

    whitelist
        .lane
        .iter()
        .filter_map(|lane| {
            if selected_ids.contains(&lane.id) {
                return None;
            }

            let direct_matched_files = matched_files_for_lane(route, &lane.id, false);
            let deep_matched_files = matched_files_for_lane(route, &lane.id, true);

            let exclusion = excluded.get(&lane.id);
            if exclusion.is_none()
                && !lane.expensive
                && direct_matched_files.is_empty()
                && deep_matched_files.is_empty()
            {
                return None;
            }

            let (reason, matched_files) = if let Some(&reason) = exclusion {
                let mut files = deep_matched_files;
                files.extend(direct_matched_files);
                files.sort();
                files.dedup();
                (reason, files)
            } else if !deep_matched_files.is_empty() {
                ("deep_lane_requires_label", deep_matched_files)
            } else if !direct_matched_files.is_empty() {
                ("not_selected_by_policy", direct_matched_files)
            } else if docs_only {
                (
                    "docs_only_change",
                    route
                        .changed_files
                        .iter()
                        .map(|file| file.path.clone())
                        .collect(),
                )
            } else if route.changed_files.is_empty() && route.unmatched_files.is_empty() {
                ("no_changed_files", Vec::new())
            } else {
                ("not_selected_for_changed_surface", Vec::new())
            };

            let estimate = lane_to_selection(
                lane,
                &whitelist.runner_multipliers,
                actuals,
                "skipped_by_policy",
            );

            Some(SkippedByPolicy {
                lane: lane.id.clone(),
                status: "skipped_by_policy".to_string(),
                reason: reason.to_string(),
                matched_files,
                lane_kind: lane.kind.clone(),
                tier: lane.tier.clone(),
                blocking: lane.blocking,
                expensive: lane.expensive,
                required_labels: lane.labels.clone(),
                estimated_lem: estimate.estimated_lem,
                estimate_source: estimate.estimate_source,
                learned_p50_lem: estimate.learned_p50_lem,
                learned_p90_lem: estimate.learned_p90_lem,
                learned_p95_lem: estimate.learned_p95_lem,
            })
        })
        .collect()
}

fn validate_route_receipt(receipt: &ProofPackRouteReceipt) -> Result<()> {
    if receipt.summary.skipped_lane_count != receipt.skipped_by_policy.len() {
        bail!(
            "proof-pack route receipt skipped count drift: summary {} != rows {}",
            receipt.summary.skipped_lane_count,
            receipt.skipped_by_policy.len()
        );
    }

    let expected_reason_counts = skipped_reason_counts(&receipt.skipped_by_policy);
    if receipt.summary.skipped_reason_counts != expected_reason_counts {
        bail!("proof-pack route receipt skipped reason count drift");
    }

    for skip in &receipt.skipped_by_policy {
        if skip.lane.trim().is_empty() {
            bail!("proof-pack route receipt skipped row is missing lane id");
        }
        if skip.status != "skipped_by_policy" {
            bail!(
                "proof-pack route receipt skipped row for lane {} has invalid status {:?}",
                skip.lane,
                skip.status
            );
        }
        if skip.reason.trim().is_empty() {
            bail!(
                "proof-pack route receipt skipped row for lane {} is missing reason",
                skip.lane
            );
        }
        if matches!(
            skip.reason.as_str(),
            "deep_lane_requires_label" | "not_selected_by_policy" | "docs_only_change"
        ) && skip.matched_files.is_empty()
        {
            bail!(
                "proof-pack route receipt skipped row for lane {} with reason {} is missing matched_files",
                skip.lane,
                skip.reason
            );
        }
        if skip.reason == "deep_lane_requires_label" && skip.required_labels.is_empty() {
            bail!(
                "proof-pack route receipt skipped row for lane {} is missing required_labels",
                skip.lane
            );
        }
    }

    Ok(())
}

fn skipped_reason_counts(skipped: &[SkippedByPolicy]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for skip in skipped {
        *counts.entry(skip.reason.clone()).or_insert(0) += 1;
    }
    counts
}

fn matched_files_for_lane(route: &RouteAnalysis, lane_id: &str, deep: bool) -> Vec<String> {
    route
        .changed_files
        .iter()
        .filter(|file| {
            if deep {
                file.deep_lanes.iter().any(|candidate| candidate == lane_id)
            } else {
                file.lanes.iter().any(|candidate| candidate == lane_id)
            }
        })
        .map(|file| file.path.clone())
        .collect()
}

fn is_docs_only_route(route: &RouteAnalysis) -> bool {
    !route.changed_files.is_empty()
        && route.unmatched_files.is_empty()
        && route.changed_files.iter().all(|file| {
            !file.proof_packs.is_empty()
                && file.proof_packs.iter().all(|pack| is_docs_only_pack(pack))
        })
}

fn is_docs_only_pack(pack: &str) -> bool {
    matches!(pack, "docs" | "handoff_review_packet" | "spec_index")
}

fn lane_to_selection(
    lane: &Lane,
    runner_multipliers: &BTreeMap<String, f64>,
    actuals: &BTreeMap<String, Vec<f64>>,
    reason: &str,
) -> LaneSelection {
    let multiplier = runner_multipliers
        .get(lane.runner.as_str())
        .copied()
        .unwrap_or(1.0);
    let static_lem = ((lane.base_lem as f64) * multiplier).round() as u64;

    let quantiles = actuals.get(&lane.id).and_then(|samples| {
        Some((
            percentile(samples, 0.50)?,
            percentile(samples, 0.90)?,
            percentile(samples, 0.95)?,
        ))
    });
    let (estimate_source, estimated, p50, p90, p95) = match quantiles {
        Some((p50_secs, p90_secs, p95_secs)) => {
            let to_lem = |secs: f64| (secs / 60.0) * multiplier;
            let p50_lem = to_lem(p50_secs);
            let p90_lem = to_lem(p90_secs);
            let p95_lem = to_lem(p95_secs);
            // estimate = max(static_floor, p50 * 1.15)
            let learned = (p50_lem * 1.15).round() as u64;
            let estimate = static_lem.max(learned);
            (
                "learned-p50".to_string(),
                estimate,
                Some(p50_lem),
                Some(p90_lem),
                Some(p95_lem),
            )
        }
        None => ("static".to_string(), static_lem, None, None, None),
    };

    LaneSelection {
        id: lane.id.clone(),
        workflow: lane.workflow.clone(),
        job: lane.job.clone(),
        kind: lane.kind.clone(),
        tier: lane.tier.clone(),
        runner: lane.runner.clone(),
        blocking: lane.blocking,
        estimated_lem: estimated,
        estimate_source,
        learned_p50_lem: p50,
        learned_p90_lem: p90,
        learned_p95_lem: p95,
        reason: reason.to_string(),
    }
}

/// Nearest-rank percentile, or `None` when there are no samples.
fn percentile(samples: &[f64], p: f64) -> Option<f64> {
    let last = samples.len().checked_sub(1)?;
    let mut sorted: Vec<f64> = samples.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let rank = (p * last as f64).round() as usize;
    sorted.get(rank.min(last)).copied()
}

/// A copied cache file is still the same job observation. Run IDs are
/// repository-scoped. Reruns and jobs in a different lane remain distinct.
#[derive(Clone, Eq, Ord, PartialEq, PartialOrd)]
struct Attempt {
    repo: String,
    run: u64,
    attempt: u64,
}

struct ActualsInput {
    current: bool,
    attempt: Option<Attempt>,
}

impl ActualsInput {
    fn from_receipt(value: &serde_json::Value) -> Option<Self> {
        use crate::tasks::ci_actuals::CI_ACTUALS_SCHEMA;

        // Earlier receipts may lack a version number, status or run context.
        // A malformed current receipt must not fall through to legacy defaults.
        let schema = match value.get("schema") {
            Some(field) => field.as_str()?,
            None => "",
        };
        let version = match schema {
            CI_ACTUALS_SCHEMA => 3,
            "tokmd.ci_actuals.v2" => 2,
            "tokmd.ci_actuals.v1" => 1,
            other if other.starts_with("tokmd.ci_actuals.") => return None,
            _ => 0,
        };
        let current = schema == CI_ACTUALS_SCHEMA;
        if let Some(field) = value.get("schema_version") {
            if version != 0 && field.as_u64() != Some(version) {
                return None;
            }
            if version == 0 && field.as_u64() == Some(3) {
                return None;
            }
        } else if current {
            return None;
        }
        if (current || value.get("status").is_some()) && !value.pointer("/status/ok")?.as_bool()? {
            return None;
        }
        let local = Self {
            current,
            attempt: None,
        };
        if current {
            validate_timing_counts(value)?;
        }
        if version == 0 || value.get("github").is_none() {
            return Some(local);
        }
        let context = value.get("github")?.as_object()?;
        let run = context.get("run_id")?;
        let attempt = context.get("run_attempt")?;
        if run.is_null() && attempt.is_null() {
            // Standalone ci-actuals has no stable attempt to deduplicate.
            return Some(local);
        }
        let repo = value.get("repo")?.as_str()?.trim();
        let run = run.as_str()?.parse::<u64>().ok()?;
        let attempt = attempt.as_str()?.parse::<u64>().ok()?;
        if repo.is_empty() || run == 0 || attempt == 0 {
            return None;
        }
        Some(Self {
            current,
            attempt: Some(Attempt {
                repo: repo.to_ascii_lowercase(),
                run,
                attempt,
            }),
        })
    }

    fn seconds(&self, keys: &[String], job: &serde_json::Value) -> Option<f64> {
        // Earlier unversioned and v2 telemetry can omit the result.
        // An explicitly malformed value is never a successful result.
        let legacy = !self.current;
        match job.get("result") {
            None if legacy => {}
            Some(v) if v.as_str() == Some("success") => {}
            _ => return None,
        }
        if (self.current || job.get("selected").is_some()) && !job.get("selected")?.as_bool()? {
            return None;
        }
        if (self.current || job.get("timing_status").is_some())
            && job.get("timing_status")?.as_str()? != "measured"
        {
            return None;
        }
        if self.current {
            // Earlier v3 receipts used a different macOS lane ID.
            let lane = job.get("lane_id")?.as_str()?;
            if !keys.iter().any(|key| key == lane) {
                return None;
            }
        }
        let seconds = match job.get("duration_seconds") {
            None if legacy => job.get("actual_seconds")?,
            field => field?,
        }
        .as_f64()?;
        if self.current
            && let Some(minutes) = job.get("duration_minutes")
        {
            // The producer derives minutes from seconds. Allow only rounding
            // from reading the two serialized numbers independently.
            let expected = seconds / 60.0;
            if (minutes.as_f64()? - expected).abs() > 4.0 * f64::EPSILON * expected.abs() {
                return None;
            }
        }
        (seconds.is_finite() && seconds > 0.0).then_some(seconds)
    }
}

/// Cross-check the v3 collector's accounting before a copy can displace a
/// good sample. A skipped or failed job can have timing without being eligible
/// for the planner, so count the recorded durations independently of results.
fn validate_timing_counts(receipt: &serde_json::Value) -> Option<()> {
    use serde_json::Value;
    let status = receipt.get("status")?;
    let jobs = receipt.get("jobs")?.as_array()?;
    let mut measured = BTreeSet::new();
    let mut missing = BTreeSet::new();
    for job in jobs {
        let name = job.get("name")?.as_str()?;
        if job.get("duration_seconds").is_some_and(Value::is_number) {
            measured.insert(name);
        } else {
            missing.insert(name);
        }
    }
    if status.get("job_count")?.as_u64()? != jobs.len() as u64
        || status.get("timed_job_count")?.as_u64()? != measured.len() as u64
        || jobs.len() != measured.len() + missing.len()
        || !measured.is_disjoint(&missing)
    {
        return None;
    }
    if let Some(rows) = status.get("missing_timing") {
        let rows = rows.as_array()?;
        if missing.len() != rows.len()
            || rows
                .iter()
                .map(Value::as_str)
                .collect::<Option<BTreeSet<_>>>()?
                != missing
        {
            return None;
        }
    }
    if let Some(rows) = status.get("unused_timing") {
        for name in rows.as_array()? {
            if measured.contains(name.as_str()?) {
                return None;
            }
        }
    }
    Some(())
}

#[derive(Default)]
struct TimingSamples {
    by_job: BTreeMap<String, Vec<f64>>,
    // A conflict invalidates that sample regardless of traversal order.
    by_attempt: BTreeMap<(Attempt, String), Option<f64>>,
}

impl TimingSamples {
    fn add_receipt(&mut self, value: &serde_json::Value) {
        let Some(source) = ActualsInput::from_receipt(value) else {
            return;
        };
        let Some(jobs) = value.get("jobs").and_then(|j| j.as_array()) else {
            return;
        };
        for job in jobs {
            let Some(name) = job.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let keys = actual_lane_keys(name);
            let Some(seconds) = source.seconds(&keys, job) else {
                continue;
            };
            for key in keys {
                if let Some(attempt) = &source.attempt {
                    self.by_attempt
                        .entry((attempt.clone(), key))
                        .and_modify(|prior| {
                            if *prior != Some(seconds) {
                                *prior = None;
                            }
                        })
                        .or_insert(Some(seconds));
                } else {
                    self.by_job.entry(key).or_default().push(seconds);
                }
            }
        }
    }

    fn finish(mut self) -> BTreeMap<String, Vec<f64>> {
        for ((_, key), sample) in self.by_attempt {
            if let Some(seconds) = sample {
                self.by_job.entry(key).or_default().push(seconds);
            }
        }
        self.by_job
    }
}

/// Walk a directory of past `ci-actuals.json` artifacts and collect per-job
/// `duration_seconds` samples keyed by lane id. Files that fail to parse are
/// skipped — actuals are advisory.
fn load_actuals(dir: &Path) -> Result<BTreeMap<String, Vec<f64>>> {
    let mut samples = TimingSamples::default();
    if !dir.is_dir() {
        return Ok(BTreeMap::new());
    }
    for entry in walkdir::WalkDir::new(dir).max_depth(3) {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let name = entry
            .path()
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if !name.ends_with(".json") {
            continue;
        }
        let body = match fs::read_to_string(entry.path()) {
            Ok(b) => b,
            Err(_) => continue,
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) else {
            continue;
        };
        samples.add_receipt(&value);
    }
    Ok(samples.finish())
}

pub(crate) fn actual_lane_keys(name: &str) -> Vec<String> {
    let mut keys = BTreeSet::new();
    // Keep the raw key so ad-hoc actuals caches that already use lane ids or
    // custom telemetry names remain compatible. CI aggregate `needs` keys are
    // also normalized or aliased below before lane lookup.
    keys.insert(name.to_string());

    let normalized = name.replace('-', "_");
    keys.insert(normalized);

    // Earlier v3 receipts advertised this macOS alias. Keep it alongside
    // the current whitelist id without creating another timing sample.
    if name == "build-macos" {
        keys.insert("build_test_macos".to_string());
    }
    if let Some(alias) = ci_needs_key_lane_alias(name) {
        keys.insert(alias.to_string());
    }

    keys.into_iter().collect()
}

pub(crate) fn ci_needs_key_lane_alias(name: &str) -> Option<&'static str> {
    match name {
        "detect" => Some("ci_detect_risk_packs"),
        "route" => Some("route_ci_runner"),
        "tokmd-rust-result" => Some("tokmd_rust_result"),
        "ci-actuals" => Some("ci_actuals_advisory"),
        "msrv" => Some("msrv_check"),
        "build" => Some("build_test_linux"),
        "build-windows" => Some("build_test_windows"),
        "build-macos" | "build_test_macos" => Some("build_macos_push"),
        "affected-plan" => Some("affected_proof_plan"),
        "fast-proof-run" => Some("fast_proof_run_advisory"),
        "gate" => Some("quality_gate"),
        "deny" => Some("cargo_deny"),
        "wasm-compile" => Some("wasm_compile_test"),
        "publish-plan" => Some("publish_surface"),
        "nix-pr" => Some("nix_pr_package_gate"),
        "mutation" => Some("mutation_required"),
        _ => None,
    }
}

fn total_estimated_lem(lanes: &[LaneSelection]) -> u64 {
    // An extreme estimate must stay above the hard ceiling, even in a
    // release build where an overflowing sum would otherwise wrap.
    lanes
        .iter()
        .map(|l| l.estimated_lem)
        .fold(0, u64::saturating_add)
}

fn classify_band(lem: u64, budget: Budget) -> &'static str {
    if lem <= budget.default_limit_lem {
        "normal"
    } else if lem <= budget.elevated_limit_lem {
        "elevated"
    } else if lem <= budget.hard_limit_lem {
        "high-cost"
    } else {
        "override-required"
    }
}

fn render_step_summary(plan: &PlanOutput) -> String {
    let mut out = String::new();
    out.push_str("\n## PR Plan (advisory)\n\n");
    out.push_str(&format!("- estimated LEM: **{}**\n", plan.estimated_lem));
    out.push_str(&format!("- band: **{}**\n", plan.band));
    out.push_str(&format!(
        "- budget: preferred {}, default {}, elevated {}, hard {}\n",
        plan.budget.preferred_default_lem,
        plan.budget.default_limit_lem,
        plan.budget.elevated_limit_lem,
        plan.budget.hard_limit_lem,
    ));
    out.push_str(&format!("- changed files: {}\n", plan.changed_files.len()));
    out.push_str(&format!("- labels: {}\n\n", plan.labels.join(", ")));

    if plan.risk_packs_hit.is_empty() {
        out.push_str("No risk packs hit.\n\n");
    } else {
        out.push_str("### Risk packs hit\n\n");
        for hit in &plan.risk_packs_hit {
            out.push_str(&format!("- **{}** — {}\n", hit.name, hit.description));
        }
        out.push('\n');
    }

    out.push_str("### Lanes selected\n\n");
    out.push_str("| Lane | Tier | Runner | LEM | Estimate | Reason |\n");
    out.push_str("|------|------|--------|----:|----------|--------|\n");
    for lane in &plan.lanes_selected {
        out.push_str(&format!(
            "| `{}` | `{}` | `{}` | {} | `{}` | {} |\n",
            lane.id, lane.tier, lane.runner, lane.estimated_lem, lane.estimate_source, lane.reason
        ));
    }
    out
}

fn render_github_outputs(plan: &PlanOutput) -> String {
    let hit = |name: &str| {
        plan.risk_packs_hit
            .iter()
            .any(|pack| pack.name.as_str() == name)
    };
    let changed = |path: &str| plan.changed_files.iter().any(|file| file == path);
    let glob_changed = |prefix: &str, suffix: &str| {
        plan.changed_files
            .iter()
            .any(|file| file.starts_with(prefix) && file.ends_with(suffix))
    };

    // Keep these names compatible with `.github/workflows/ci.yml` job outputs
    // while moving the path classification into the Rust-owned planner.
    let mut outputs = BTreeMap::new();
    outputs.insert("analysis", hit("analysis"));
    outputs.insert("core_receipts", hit("core_receipts"));
    outputs.insert("git_io", hit("git_io"));
    let (nix, release) = eligibility::nix_release_flags(&plan.changed_files, &plan.risk_packs_hit);
    outputs.insert("nix", nix);
    outputs.insert("release", release);
    outputs.insert("wasm", hit("wasm"));
    // Refine an existing Windows job without selecting it for every release note.
    outputs.insert(
        "windows_changelog",
        changed(".githooks/pre-commit")
            || changed(".githooks/pre-push")
            || changed("xtask/src/tasks/changelog.rs")
            || glob_changed("xtask/src/tasks/changelog/", ".rs"),
    );
    outputs.insert(
        "windows_path",
        eligibility::windows_path(&plan.risk_packs_hit),
    );

    let mut out = String::new();
    for (key, value) in outputs {
        out.push_str(key);
        out.push('=');
        out.push_str(if value { "true" } else { "false" });
        out.push('\n');
    }
    out
}

fn workspace_root() -> Result<PathBuf> {
    let metadata = cargo_metadata::MetadataCommand::new()
        .no_deps()
        .exec()
        .context("locate workspace root")?;
    Ok(metadata.workspace_root.into_std_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_git(repo: &Path, args: &[&str]) -> Result<String> {
        let output = plan_git(repo).args(args).output()?;
        anyhow::ensure!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?)
    }

    fn diff_fixture() -> Result<tempfile::TempDir> {
        let fixture = tempfile::tempdir()?;
        let root = fixture.path();
        fixture_git(root, &["init", "-q"])?;
        fixture_git(root, &["config", "user.name", "CI plan fixture"])?;
        fixture_git(root, &["config", "user.email", "fixture@example.invalid"])?;
        fixture_git(root, &["config", "commit.gpgsign", "false"])?;
        fixture_git(root, &["config", "diff.renames", "true"])?;
        fs::create_dir_all(root.join("web/runner"))?;
        fs::write(root.join("web/runner/README.md"), "browser runner\n")?;
        fixture_git(root, &["add", "."])?;
        fixture_git(root, &["commit", "-qm", "base"])?;
        Ok(fixture)
    }

    #[test]
    fn ffi_size_parsers_select_native_and_wasm_checks() -> Result<()> {
        let workspace = workspace_root()?;
        let whitelist: WhitelistFile =
            parse_toml(&workspace.join("policy/ci-lane-whitelist.toml"), "lanes")?;
        let packs: RiskPacksFile =
            parse_toml(&workspace.join("policy/ci-risk-packs.toml"), "packs")?;
        let changed = vec![
            "crates/tokmd-core/src/ffi/parse.rs".to_owned(),
            "crates/tokmd-core/src/ffi/settings_parse.rs".to_owned(),
            "crates/tokmd-core/src/ffi/byte_mode.rs".to_owned(),
        ];
        let route = route_changed_files(&changed, &packs, &route_lane_index(&whitelist))?;
        assert_eq!(route.matched_by_pack.get("core_receipts"), Some(&changed));
        assert_eq!(route.matched_by_pack.get("wasm"), Some(&changed));
        for file in route.changed_files {
            for lane in ["tokmd_rust_result", "wasm_compile_test"] {
                assert!(
                    file.lanes.iter().any(|id| id == lane),
                    "{} needs {lane}",
                    file.path
                );
            }
        }
        Ok(())
    }

    #[test]
    fn windows_bundle_paths_select_windows_without_expanding_unrelated_cli_checks() -> Result<()> {
        let workspace = workspace_root()?;
        let whitelist: WhitelistFile =
            parse_toml(&workspace.join("policy/ci-lane-whitelist.toml"), "lanes")?;
        let packs: RiskPacksFile =
            parse_toml(&workspace.join("policy/ci-risk-packs.toml"), "packs")?;
        let lanes = route_lane_index(&whitelist);
        for (path, windows) in [
            ("crates/tokmd/src/bundle_generation.rs", true),
            ("crates/tokmd/src/bundle_generation/switch.rs", true),
            ("crates/tokmd/tests/windows_output_permissions.rs", true),
            ("crates/tokmd/src/commands/lang.rs", false),
            ("crates/tokmd-format/src/redact/mod.rs", false),
        ] {
            let files = vec![path.to_owned()];
            let route = route_changed_files(&files, &packs, &lanes)?;
            assert_eq!(route.matched_by_pack.get("core_receipts"), Some(&files));
            assert_eq!(
                route.matched_by_pack.contains_key("git_io"),
                windows,
                "{path}"
            );
            let [file] = route.changed_files.as_slice() else {
                bail!("expected one route for {path}");
            };
            assert!(
                file.lanes.iter().any(|id| id == "tokmd_rust_result"),
                "{path}"
            );
            assert_eq!(
                file.lanes.iter().any(|id| id == "build_test_windows"),
                windows,
                "{path}"
            );
        }
        Ok(())
    }

    #[test]
    fn ci_plan_detected_rename_preserves_both_routes_and_output_flags() -> Result<()> {
        let fixture = diff_fixture()?;
        let root = fixture.path();
        fs::rename(root.join("web/runner/README.md"), root.join("README.md"))?;
        fixture_git(root, &["add", "-A"])?;
        fixture_git(root, &["commit", "-qm", "move browser docs"])?;

        // Retain the discriminator: the former collector loses the old path
        // for a real R100 rename, rather than an add/delete-only fixture.
        assert_eq!(
            fixture_git(root, &["diff", "--name-status", "HEAD^", "HEAD", "--"])?,
            "R100\tweb/runner/README.md\tREADME.md\n"
        );
        assert_eq!(
            fixture_git(root, &["diff", "--name-only", "HEAD^...HEAD", "--"])?,
            "README.md\n"
        );
        let changed = git_diff_names(root, "HEAD^", "HEAD")?;
        assert_eq!(changed, vec!["README.md", "web/runner/README.md"]);
        let workspace = workspace_root()?;
        let whitelist: WhitelistFile =
            parse_toml(&workspace.join("policy/ci-lane-whitelist.toml"), "lanes")?;
        let packs: RiskPacksFile =
            parse_toml(&workspace.join("policy/ci-risk-packs.toml"), "packs")?;
        let route = route_changed_files(&changed, &packs, &route_lane_index(&whitelist))?;
        assert!(route.unmatched_files.is_empty());
        assert_eq!(route.matched_by_pack["wasm"], vec!["web/runner/README.md"]);
        assert!(route.matched_by_pack["docs"].contains(&"README.md".to_string()));
        let plan = PlanOutput {
            schema_version: 1,
            base: "HEAD^".into(),
            head: "HEAD".into(),
            labels: Vec::new(),
            changed_files: changed,
            risk_packs_hit: route
                .matched_by_pack
                .into_iter()
                .map(|(name, matched_files)| RiskPackHit {
                    name,
                    description: String::new(),
                    matched_files,
                })
                .collect(),
            lanes_selected: Vec::new(),
            estimated_lem: 0,
            band: "preferred".into(),
            budget: BudgetView {
                preferred_default_lem: 25,
                default_limit_lem: 35,
                elevated_limit_lem: 75,
                hard_limit_lem: 125,
            },
        };
        assert!(
            render_github_outputs(&plan)
                .lines()
                .any(|line| line == "wasm=true")
        );
        Ok(())
    }

    #[test]
    fn ci_plan_fixtures_ignore_the_callers_repository() -> Result<()> {
        // Give the child a separate, disposable work tree as if run from a Git hook.
        // The fixture must neither initialize it nor use it to compute the diff.
        let other = tempfile::tempdir()?;
        let git_dir = other.path().join(".git");
        let index = other.path().join("caller-index");
        let mut child = Command::new(std::env::current_exe()?);
        crate::tasks::fixture_git::scrub_git_repository_env(&mut child);
        let output = child
            .args([
                "--exact",
                "tasks::ci_plan::tests::ci_plan_git_diff_keeps_docs_controls_and_invalid_refs",
            ])
            .env("GIT_DIR", &git_dir)
            .env("GIT_WORK_TREE", other.path())
            .env("GIT_INDEX_FILE", &index)
            .output()?;
        anyhow::ensure!(
            !git_dir.try_exists()?,
            "fixture initialized the caller's repository"
        );
        anyhow::ensure!(!index.try_exists()?, "fixture wrote to the caller's index");
        anyhow::ensure!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "isolated diff test did not pass: {}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }

    #[test]
    fn ci_plan_git_diff_keeps_docs_controls_and_invalid_refs() -> Result<()> {
        let fixture = diff_fixture()?;
        let root = fixture.path();
        assert!(git_diff_names(root, "HEAD", "HEAD")?.is_empty());
        assert!(git_diff_names(root, "missing-ref", "HEAD").is_err());
        fs::write(root.join("web/runner/README.md"), "updated docs\n")?;
        fixture_git(root, &["add", "."])?;
        fixture_git(root, &["commit", "-qm", "update docs"])?;
        assert_eq!(
            git_diff_names(root, "HEAD^", "HEAD")?,
            vec!["web/runner/README.md"]
        );
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn ci_plan_git_diff_preserves_newlines_unicode_spaces_and_backslashes() -> Result<()> {
        let fixture = diff_fixture()?;
        let root = fixture.path();
        let mut paths = vec![
            "web/runner/café.mjs".to_string(),
            "web/runner/line\nbreak.mjs".to_string(),
            "web/runner/ space ".to_string(),
            "web/runner/back\\slash.mjs".to_string(),
        ];
        for path in &paths {
            fs::write(root.join(path), "fixture\n")?;
        }
        fixture_git(root, &["add", "."])?;
        fixture_git(root, &["commit", "-qm", "unusual paths"])?;
        paths.sort();
        assert_eq!(git_diff_names(root, "HEAD^", "HEAD")?, paths);
        Ok(())
    }

    fn budget() -> Budget {
        Budget {
            preferred_default_lem: 25,
            default_limit_lem: 35,
            elevated_limit_lem: 75,
            hard_limit_lem: 125,
        }
    }

    fn test_lane(id: &str, blocking: bool, expensive: bool) -> Lane {
        test_lane_with_default_pr(id, blocking, !expensive, expensive)
    }

    fn test_lane_with_default_pr(
        id: &str,
        blocking: bool,
        default_pr: bool,
        expensive: bool,
    ) -> Lane {
        Lane {
            id: id.into(),
            workflow: "ci.yml".into(),
            job: id.into(),
            kind: "test".into(),
            tier: "frontdoor".into(),
            default_pr,
            blocking,
            runner: "ubuntu_latest".into(),
            base_lem: 1,
            expensive,
            allowed_triggers: Vec::new(),
            labels: Vec::new(),
        }
    }

    fn route_test_whitelist() -> WhitelistFile {
        let mut rust_coverage = test_lane("rust_coverage", false, true);
        rust_coverage.labels = vec!["coverage".to_string()];
        let mut build_test_windows = test_lane("build_test_windows", true, true);
        build_test_windows.labels = vec!["windows".to_string()];
        let mut proptest_smoke = test_lane_with_default_pr("proptest_smoke", true, false, false);
        proptest_smoke.labels = vec!["property-tests".to_string()];

        WhitelistFile {
            budget: Some(budget()),
            runner_multipliers: BTreeMap::new(),
            lane: vec![
                test_lane("docs_check", true, false),
                test_lane("rust_fast_gate", true, false),
                rust_coverage,
                build_test_windows,
                proptest_smoke,
            ],
        }
    }

    fn route_test_risk_packs() -> RiskPacksFile {
        RiskPacksFile {
            risk_pack: BTreeMap::from([
                (
                    "core".to_string(),
                    RiskPack {
                        description: "Core".into(),
                        paths: vec!["crates/tokmd/**".into()],
                        supersedes: Vec::new(),
                        lanes: vec!["rust_fast_gate".into()],
                        deep_lanes: vec!["build_test_windows".into(), "proptest_smoke".into()],
                    },
                ),
                (
                    "docs".to_string(),
                    RiskPack {
                        description: "Docs".into(),
                        paths: vec!["docs/**".into(), "*.md".into()],
                        supersedes: Vec::new(),
                        lanes: vec!["docs_check".into()],
                        deep_lanes: Vec::new(),
                    },
                ),
            ]),
        }
    }

    fn route_lane_index(whitelist: &WhitelistFile) -> BTreeMap<&str, &Lane> {
        whitelist
            .lane
            .iter()
            .map(|lane| (lane.id.as_str(), lane))
            .collect()
    }

    #[test]
    fn band_classification() {
        let b = budget();
        assert_eq!(classify_band(0, b), "normal");
        assert_eq!(classify_band(35, b), "normal");
        assert_eq!(classify_band(36, b), "elevated");
        assert_eq!(classify_band(75, b), "elevated");
        assert_eq!(classify_band(76, b), "high-cost");
        assert_eq!(classify_band(125, b), "high-cost");
        assert_eq!(classify_band(126, b), "override-required");
    }

    #[test]
    fn parse_labels_object_form() {
        let labels = parse_labels(Some(r#"[{"name":"wasm"},{"name":"full-ci"}]"#));
        assert_eq!(labels, vec!["wasm".to_string(), "full-ci".to_string()]);
    }

    #[test]
    fn parse_labels_bare_array() {
        let labels = parse_labels(Some(r#"["mutation","release-check"]"#));
        assert_eq!(
            labels,
            vec!["mutation".to_string(), "release-check".to_string()]
        );
    }

    #[test]
    fn parse_labels_csv() {
        let labels = parse_labels(Some("ripr-waive, full-ci"));
        assert_eq!(
            labels,
            vec!["ripr-waive".to_string(), "full-ci".to_string()]
        );
    }

    #[test]
    fn match_paths_basic() -> Result<()> {
        let files = vec![
            "crates/tokmd/src/main.rs".to_string(),
            "docs/README.md".to_string(),
        ];
        let globs = vec!["crates/tokmd/**".to_string()];
        let matched = match_paths(&globs, &files).context("globs valid")?;
        assert_eq!(matched, vec!["crates/tokmd/src/main.rs".to_string()]);
        Ok(())
    }

    #[test]
    fn proof_pack_route_maps_files_and_unmatched_paths() -> Result<()> {
        let whitelist = route_test_whitelist();
        let lane_index = route_lane_index(&whitelist);
        let risk_packs = route_test_risk_packs();
        let changed = vec![
            "crates/tokmd/src/main.rs".to_string(),
            "unowned/input.txt".to_string(),
        ];

        let route = route_changed_files(&changed, &risk_packs, &lane_index).context("route")?;

        let [file] = route.changed_files.as_slice() else {
            bail!("expected a single routed file");
        };
        assert_eq!(file.changed_file, "crates/tokmd/src/main.rs");
        assert_eq!(file.path, "crates/tokmd/src/main.rs");
        assert_eq!(file.surface, "core");
        assert_eq!(file.required_packs, vec!["core".to_string()]);
        assert_eq!(file.proof_packs, vec!["core".to_string()]);
        assert_eq!(file.policy, "blocking");
        let serialized = serde_json::to_value(file).context("serialize route file")?;
        assert_eq!(serialized["changed_file"], "crates/tokmd/src/main.rs");
        assert_eq!(serialized["path"], "crates/tokmd/src/main.rs");
        assert_eq!(serialized["required_packs"], serde_json::json!(["core"]));
        assert_eq!(serialized["proof_packs"], serde_json::json!(["core"]));
        assert_eq!(route.unmatched_files, vec!["unowned/input.txt".to_string()]);
        assert_eq!(
            route.matched_by_pack["core"],
            vec!["crates/tokmd/src/main.rs".to_string()]
        );

        let selected_ids = BTreeSet::from(["rust_fast_gate".to_string()]);
        let skipped = skipped_by_policy(
            &whitelist,
            &BTreeMap::new(),
            &selected_ids,
            &route,
            &BTreeMap::new(),
        );
        let windows_skip = skipped
            .iter()
            .find(|skip| skip.lane == "build_test_windows")
            .context("windows deep lane should be skipped by policy")?;
        assert_eq!(windows_skip.reason, "deep_lane_requires_label");
        assert_eq!(
            windows_skip.matched_files,
            vec!["crates/tokmd/src/main.rs".to_string()]
        );
        assert_eq!(windows_skip.lane_kind, "test");
        assert_eq!(windows_skip.tier, "frontdoor");
        assert!(windows_skip.blocking);
        assert!(windows_skip.expensive);
        assert_eq!(windows_skip.required_labels, vec!["windows".to_string()]);
        assert!(skipped.iter().any(|skip| {
            skip.lane == "proptest_smoke"
                && skip.reason == "deep_lane_requires_label"
                && skip.matched_files == vec!["crates/tokmd/src/main.rs".to_string()]
        }));
        assert!(
            !skipped.iter().any(|skip| skip.lane == "docs_check"),
            "unrelated non-expensive lanes should stay out of skipped-by-policy"
        );
        let reason_counts = skipped_reason_counts(&skipped);
        assert_eq!(reason_counts["deep_lane_requires_label"], 2);
        assert_eq!(reason_counts["not_selected_for_changed_surface"], 1);
        Ok(())
    }

    #[test]
    fn specific_docs_pack_supersedes_generic_docs_pack() -> Result<()> {
        let whitelist = route_test_whitelist();
        let lane_index = route_lane_index(&whitelist);
        let mut risk_packs = route_test_risk_packs();
        risk_packs.risk_pack.insert(
            "handoff_review_packet".to_string(),
            RiskPack {
                description: "Handoff and review packet".into(),
                paths: vec!["docs/handoff.md".into()],
                supersedes: vec!["docs".into()],
                lanes: vec!["docs_check".into()],
                deep_lanes: Vec::new(),
            },
        );
        let changed = vec!["docs/handoff.md".to_string()];

        let route = route_changed_files(&changed, &risk_packs, &lane_index).context("route")?;

        let [file] = route.changed_files.as_slice() else {
            bail!("expected a single routed file");
        };
        assert_eq!(file.surface, "handoff_review_packet");
        assert_eq!(
            file.required_packs,
            vec!["handoff_review_packet".to_string()]
        );
        assert_eq!(file.proof_packs, vec!["handoff_review_packet".to_string()]);
        assert_eq!(
            route.matched_by_pack["handoff_review_packet"],
            vec!["docs/handoff.md".to_string()]
        );
        assert!(
            !route.matched_by_pack.contains_key("docs"),
            "specific authority docs should not also hit the generic docs pack"
        );

        let selected_ids = BTreeSet::from(["docs_check".to_string()]);
        let skipped = skipped_by_policy(
            &whitelist,
            &BTreeMap::new(),
            &selected_ids,
            &route,
            &BTreeMap::new(),
        );
        assert!(
            skipped
                .iter()
                .any(|skip| { skip.lane == "rust_coverage" && skip.reason == "docs_only_change" }),
            "authority docs remain docs-only for unrelated expensive proof skips"
        );
        Ok(())
    }

    #[test]
    fn workspace_policy_routes_handoff_review_paths_to_named_pack() -> Result<()> {
        let root = workspace_root().context("workspace root")?;
        let whitelist: WhitelistFile = parse_toml(
            &root.join("policy/ci-lane-whitelist.toml"),
            "ci-lane-whitelist",
        )
        .context("lane whitelist should parse")?;
        let risk_packs: RiskPacksFile =
            parse_toml(&root.join("policy/ci-risk-packs.toml"), "ci-risk-packs")
                .context("risk packs should parse")?;
        let lane_index = route_lane_index(&whitelist);
        let changed = vec![
            "docs/handoff.md".to_string(),
            "docs/review-packet.md".to_string(),
            "docs/user-paths.md".to_string(),
            "docs/specs/handoff-work-order.md".to_string(),
            "docs/specs/proof-workflow-status.md".to_string(),
        ];

        let route = route_changed_files(&changed, &risk_packs, &lane_index).context("route")?;

        assert!(route.unmatched_files.is_empty());
        assert_eq!(
            route.matched_by_pack["handoff_review_packet"].len(),
            changed.len()
        );
        assert!(
            !route.matched_by_pack.contains_key("docs"),
            "handoff/review authority paths should not be reported as generic docs"
        );
        for file in &route.changed_files {
            assert_eq!(file.surface, "handoff_review_packet", "{file:?}");
            assert_eq!(
                file.proof_packs,
                vec!["handoff_review_packet".to_string()],
                "{file:?}"
            );
            assert!(file.lanes.contains(&"docs_check".to_string()), "{file:?}");
            assert!(
                file.lanes.contains(&"affected_proof_plan".to_string()),
                "{file:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn risk_pack_lane_validation_rejects_unknown_lane_ids() {
        let whitelist = route_test_whitelist();
        let lane_index = route_lane_index(&whitelist);
        let risk_packs = RiskPacksFile {
            risk_pack: BTreeMap::from([(
                "broken".to_string(),
                RiskPack {
                    description: "Broken".into(),
                    paths: vec!["crates/tokmd/**".into()],
                    supersedes: Vec::new(),
                    lanes: vec!["missing_lane".into()],
                    deep_lanes: vec!["missing_deep_lane".into()],
                },
            )]),
        };

        let err = validate_risk_pack_lanes(&risk_packs, &lane_index).expect_err("invalid lanes");
        let message = err.to_string();

        assert!(message.contains("risk_pack.broken.lanes"));
        assert!(message.contains("missing_lane"));
        assert!(message.contains("risk_pack.broken.deep_lanes"));
        assert!(message.contains("missing_deep_lane"));
    }

    #[test]
    fn skipped_policy_reports_docs_only_reason() -> Result<()> {
        let whitelist = route_test_whitelist();
        let lane_index = route_lane_index(&whitelist);
        let risk_packs = route_test_risk_packs();
        let changed = vec!["docs/ci/pr-plan.md".to_string()];
        let route = route_changed_files(&changed, &risk_packs, &lane_index).context("route")?;
        let selected_ids = BTreeSet::from(["docs_check".to_string()]);

        let skipped = skipped_by_policy(
            &whitelist,
            &BTreeMap::new(),
            &selected_ids,
            &route,
            &BTreeMap::new(),
        );

        assert!(skipped.iter().any(|skip| {
            skip.lane == "rust_coverage"
                && skip.status == "skipped_by_policy"
                && skip.reason == "docs_only_change"
                && skip.matched_files == vec!["docs/ci/pr-plan.md".to_string()]
                && skip.lane_kind == "test"
                && skip.tier == "frontdoor"
                && !skip.blocking
                && skip.expensive
                && skip.required_labels == vec!["coverage".to_string()]
        }));
        let reason_counts = skipped_reason_counts(&skipped);
        assert_eq!(reason_counts["docs_only_change"], 2);
        Ok(())
    }

    #[test]
    fn ci_plan_unknown_removed_path_prevents_docs_only_claim() -> Result<()> {
        let fixture = diff_fixture()?;
        let root = fixture.path();
        fs::create_dir_all(root.join("legacy"))?;
        fs::create_dir_all(root.join("docs"))?;
        fs::write(root.join("legacy/readme.txt"), "retired documentation\n")?;
        fixture_git(root, &["add", "."])?;
        fixture_git(root, &["commit", "-qm", "unknown old path"])?;
        fs::rename(
            root.join("legacy/readme.txt"),
            root.join("docs/architecture.md"),
        )?;
        fixture_git(root, &["add", "-A"])?;
        fixture_git(root, &["commit", "-qm", "known docs destination"])?;
        assert_eq!(
            fixture_git(root, &["diff", "--name-status", "HEAD^", "HEAD", "--"])?,
            "R100\tlegacy/readme.txt\tdocs/architecture.md\n"
        );

        let whitelist = route_test_whitelist();
        let packs = route_test_risk_packs();
        let lane_index = route_lane_index(&whitelist);
        let selected = BTreeSet::from(["docs_check".to_string()]);
        // Keeping only the destination would incorrectly claim all changed
        // paths have documentation routes. An unmatched deletion stays visible.
        let former_route =
            route_changed_files(&["docs/architecture.md".to_string()], &packs, &lane_index)?;
        assert!(is_docs_only_route(&former_route));
        let changed = git_diff_names(root, "HEAD^", "HEAD")?;
        let route = route_changed_files(&changed, &packs, &lane_index)?;
        assert_eq!(changed, vec!["docs/architecture.md", "legacy/readme.txt"]);
        assert_eq!(route.unmatched_files, vec!["legacy/readme.txt"]);
        assert!(!is_docs_only_route(&route));
        assert_eq!(route.matched_by_pack, former_route.matched_by_pack);
        let skipped = skipped_by_policy(
            &whitelist,
            &BTreeMap::new(),
            &selected,
            &route,
            &BTreeMap::new(),
        );
        assert!(skipped.iter().any(|skip| {
            skip.lane == "rust_coverage" && skip.reason == "not_selected_for_changed_surface"
        }));
        assert!(!skipped.iter().any(|skip| skip.reason == "docs_only_change"));
        Ok(())
    }

    #[test]
    fn skipped_policy_rows_reuse_learned_estimates() -> Result<()> {
        let whitelist = route_test_whitelist();
        let lane_index = route_lane_index(&whitelist);
        let risk_packs = route_test_risk_packs();
        let changed = vec!["docs/ci/pr-plan.md".to_string()];
        let route = route_changed_files(&changed, &risk_packs, &lane_index).context("route")?;
        let selected_ids = BTreeSet::from(["docs_check".to_string()]);
        let mut actuals: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        actuals.insert(
            "rust_coverage".to_string(),
            vec![300.0, 400.0, 600.0, 700.0, 900.0],
        );

        let skipped = skipped_by_policy(
            &whitelist,
            &BTreeMap::new(),
            &selected_ids,
            &route,
            &actuals,
        );

        let coverage_skip = skipped
            .iter()
            .find(|skip| skip.lane == "rust_coverage")
            .context("coverage skip should be present")?;
        assert_eq!(coverage_skip.status, "skipped_by_policy");
        assert_eq!(coverage_skip.reason, "docs_only_change");
        assert_eq!(coverage_skip.estimate_source, "learned-p50");
        assert!(coverage_skip.estimated_lem >= 11);
        assert!(coverage_skip.learned_p50_lem.is_some());
        assert!(coverage_skip.learned_p90_lem.is_some());
        assert!(coverage_skip.learned_p95_lem.is_some());
        Ok(())
    }

    #[test]
    fn skipped_policy_reports_unselected_direct_match_reason() -> Result<()> {
        let whitelist = route_test_whitelist();
        let lane_index = route_lane_index(&whitelist);
        let risk_packs = route_test_risk_packs();
        let changed = vec!["crates/tokmd/src/main.rs".to_string()];
        let route = route_changed_files(&changed, &risk_packs, &lane_index).context("route")?;
        let selected_ids = BTreeSet::new();

        let skipped = skipped_by_policy(
            &whitelist,
            &BTreeMap::new(),
            &selected_ids,
            &route,
            &BTreeMap::new(),
        );

        assert!(skipped.iter().any(|skip| {
            skip.lane == "rust_fast_gate"
                && skip.status == "skipped_by_policy"
                && skip.reason == "not_selected_by_policy"
                && skip.matched_files == vec!["crates/tokmd/src/main.rs".to_string()]
        }));
        let reason_counts = skipped_reason_counts(&skipped);
        assert_eq!(reason_counts["not_selected_by_policy"], 1);
        Ok(())
    }

    #[test]
    fn skipped_policy_reports_no_changed_files_reason() {
        let whitelist = route_test_whitelist();
        let route = RouteAnalysis {
            changed_files: Vec::new(),
            unmatched_files: Vec::new(),
            matched_by_pack: BTreeMap::new(),
        };
        let selected_ids = BTreeSet::new();

        let skipped = skipped_by_policy(
            &whitelist,
            &BTreeMap::new(),
            &selected_ids,
            &route,
            &BTreeMap::new(),
        );

        assert!(skipped.iter().any(|skip| {
            skip.lane == "rust_coverage"
                && skip.status == "skipped_by_policy"
                && skip.reason == "no_changed_files"
                && skip.matched_files.is_empty()
        }));
        let reason_counts = skipped_reason_counts(&skipped);
        assert_eq!(reason_counts["no_changed_files"], 2);
    }

    #[test]
    fn route_receipt_validation_rejects_missing_skipped_reason() {
        let receipt = ProofPackRouteReceipt {
            schema: "tokmd.proof_pack_route.v1",
            schema_version: 5,
            base: "origin/main".to_string(),
            head: "HEAD".to_string(),
            labels: Vec::new(),
            changed_files: Vec::new(),
            unmatched_files: Vec::new(),
            skipped_by_policy: vec![SkippedByPolicy {
                lane: "rust_coverage".to_string(),
                status: "skipped_by_policy".to_string(),
                reason: String::new(),
                matched_files: Vec::new(),
                lane_kind: "coverage".to_string(),
                tier: "deep".to_string(),
                blocking: false,
                expensive: true,
                required_labels: vec!["coverage".to_string()],
                estimated_lem: 30,
                estimate_source: "static".to_string(),
                learned_p50_lem: None,
                learned_p90_lem: None,
                learned_p95_lem: None,
            }],
            summary: RouteSummary {
                changed_file_count: 0,
                routed_file_count: 0,
                unmatched_file_count: 0,
                skipped_lane_count: 1,
                skipped_reason_counts: BTreeMap::from([(String::new(), 1)]),
            },
        };

        let err = validate_route_receipt(&receipt).expect_err("missing reason should fail");

        assert!(err.to_string().contains("missing reason"));
    }

    #[test]
    fn label_selected_lanes_follow_whitelist_metadata() {
        let whitelist = route_test_whitelist();
        let labels = ["coverage".to_string(), "Windows".to_string()];

        let selected = label_selected_lanes(&whitelist, &labels)
            .into_iter()
            .map(|(lane, label)| (lane.id.clone(), label.to_string()))
            .collect::<Vec<_>>();

        assert_eq!(
            selected,
            vec![
                ("rust_coverage".to_string(), "coverage".to_string()),
                ("build_test_windows".to_string(), "windows".to_string())
            ]
        );
    }

    #[test]
    fn lane_to_selection_uses_runner_multiplier() {
        let lane = Lane {
            id: "x".into(),
            workflow: "w.yml".into(),
            job: "X".into(),
            kind: "rust".into(),
            tier: "frontdoor".into(),
            default_pr: true,
            blocking: true,
            runner: "windows_latest".into(),
            base_lem: 10,
            expensive: false,
            allowed_triggers: Vec::new(),
            labels: Vec::new(),
        };
        let mut multipliers = BTreeMap::new();
        multipliers.insert("windows_latest".into(), 2.0);
        let actuals = BTreeMap::new();
        let sel = lane_to_selection(&lane, &multipliers, &actuals, "test");
        assert_eq!(sel.estimated_lem, 20);
        assert_eq!(sel.estimate_source, "static");
    }

    #[test]
    fn percentile_basic_quantiles() {
        let samples = vec![10.0, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0, 80.0, 90.0, 100.0];
        assert_eq!(percentile(&samples, 0.50), Some(60.0));
        assert_eq!(percentile(&samples, 0.90), Some(90.0));
        assert_eq!(percentile(&samples, 0.0), Some(10.0));
        assert_eq!(percentile(&samples, 1.0), Some(100.0));
        assert_eq!(percentile(&[], 0.50), None);
    }

    #[test]
    fn lane_to_selection_uses_actuals_when_higher() {
        let lane = Lane {
            id: "x".into(),
            workflow: "w.yml".into(),
            job: "X".into(),
            kind: "rust".into(),
            tier: "frontdoor".into(),
            default_pr: true,
            blocking: true,
            runner: "ubuntu_latest".into(),
            base_lem: 5,
            expensive: false,
            allowed_triggers: Vec::new(),
            labels: Vec::new(),
        };
        let multipliers = BTreeMap::new();
        // p50 = 600s = 10 LEM × 1.15 = 11.5 → 12, beats static 5.
        let mut actuals: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        actuals.insert("x".into(), vec![300.0, 400.0, 600.0, 700.0, 900.0]);
        let sel = lane_to_selection(&lane, &multipliers, &actuals, "test");
        assert!(sel.estimated_lem >= 11);
        assert_eq!(sel.estimate_source, "learned-p50");
        assert!(sel.learned_p50_lem.is_some());
    }

    #[test]
    fn lane_to_selection_handles_empty_and_single_actuals() {
        let lane = Lane {
            id: "x".into(),
            workflow: "w.yml".into(),
            job: "X".into(),
            kind: "rust".into(),
            tier: "frontdoor".into(),
            default_pr: true,
            blocking: true,
            runner: "ubuntu_latest".into(),
            base_lem: 5,
            expensive: false,
            allowed_triggers: Vec::new(),
            labels: Vec::new(),
        };
        let multipliers = BTreeMap::new();

        let empty = BTreeMap::from([("x".to_string(), Vec::new())]);
        let sel = lane_to_selection(&lane, &multipliers, &empty, "test");
        assert_eq!(sel.estimate_source, "static");
        assert_eq!(sel.estimated_lem, 5);
        assert_eq!(sel.learned_p50_lem, None);
        assert_eq!(sel.learned_p90_lem, None);
        assert_eq!(sel.learned_p95_lem, None);

        let single = BTreeMap::from([("x".to_string(), vec![600.0])]);
        let sel = lane_to_selection(&lane, &multipliers, &single, "test");
        assert_eq!(sel.estimate_source, "learned-p50");
        assert_eq!(sel.learned_p50_lem, Some(10.0));
        assert_eq!(sel.learned_p90_lem, Some(10.0));
        assert_eq!(sel.learned_p95_lem, Some(10.0));
    }

    #[test]
    fn load_actuals_consumes_ci_actuals_duration_seconds() -> Result<()> {
        let temp = tempfile::tempdir().context("tempdir")?;
        let path = temp.path().join("ci-actuals.json");
        fs::write(
            &path,
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": "tokmd.ci_actuals.v2",
                "jobs": [
                    {"name": "build_test_linux", "result": "success", "duration_seconds": 600.0},
                    {"name": "legacy_lane", "actual_seconds": 120.0},
                    {"name": "zero_lane", "duration_seconds": 0.0},
                    {"name": "missing_lane"},
                    {"name": "failed_lane", "result": "failure", "duration_seconds": 900.0},
                    {"name": "skipped_lane", "result": "skipped", "duration_seconds": 300.0}
                ]
            }))
            .context("serialize fixture")?,
        )
        .context("write fixture")?;

        let actuals = load_actuals(temp.path()).context("load actuals")?;

        assert_eq!(actuals["build_test_linux"], vec![600.0]);
        assert_eq!(actuals["legacy_lane"], vec![120.0]);
        assert!(
            !actuals.contains_key("zero_lane"),
            "zero-duration samples should not seed learned estimates"
        );
        assert!(
            !actuals.contains_key("missing_lane"),
            "missing-duration jobs should not seed learned estimates"
        );
        assert!(
            !actuals.contains_key("failed_lane"),
            "failed jobs should not seed learned estimates"
        );
        assert!(
            !actuals.contains_key("skipped_lane"),
            "skipped jobs should not seed learned estimates"
        );
        Ok(())
    }

    #[test]
    fn load_actuals_aliases_ci_required_needs_keys_to_lane_ids() -> Result<()> {
        let temp = tempfile::tempdir().context("tempdir")?;
        let path = temp.path().join("ci-actuals.json");
        fs::write(
            &path,
            serde_json::to_string_pretty(&serde_json::json!({
                "schema": "tokmd.ci_actuals.v2",
                "jobs": [
                    {"name": "detect", "result": "success", "duration_seconds": 60.0},
                    {"name": "msrv", "result": "success", "duration_seconds": 300.0},
                    {"name": "build", "result": "success", "duration_seconds": 720.0},
                    {"name": "build-windows", "result": "success", "duration_seconds": 900.0},
                    {"name": "gate", "result": "success", "duration_seconds": 480.0},
                    {"name": "deny", "result": "success", "duration_seconds": 120.0},
                    {"name": "docs-check", "result": "success", "duration_seconds": 180.0},
                    {"name": "feature-boundaries", "result": "success", "duration_seconds": 240.0},
                    {"name": "mutation", "result": "success", "duration_seconds": 2700.0},
                    {"name": "nix-pr", "result": "success", "duration_seconds": 600.0},
                    {"name": "proof-policy", "result": "success", "duration_seconds": 150.0},
                    {"name": "proptest-smoke", "result": "success", "duration_seconds": 420.0},
                    {"name": "publish-plan", "result": "success", "duration_seconds": 240.0},
                    {"name": "typos", "result": "success", "duration_seconds": 30.0},
                    {"name": "version-consistency", "result": "success", "duration_seconds": 120.0},
                    {"name": "wasm-compile", "result": "success", "duration_seconds": 360.0}
                ]
            }))
            .context("serialize fixture")?,
        )
        .context("write fixture")?;

        let actuals = load_actuals(temp.path()).context("load actuals")?;

        assert_eq!(actuals["ci_detect_risk_packs"], vec![60.0]);
        assert_eq!(actuals["msrv_check"], vec![300.0]);
        assert_eq!(actuals["build_test_linux"], vec![720.0]);
        assert_eq!(actuals["build_test_windows"], vec![900.0]);
        assert_eq!(actuals["quality_gate"], vec![480.0]);
        assert_eq!(actuals["cargo_deny"], vec![120.0]);
        assert_eq!(actuals["docs_check"], vec![180.0]);
        assert_eq!(actuals["feature_boundaries"], vec![240.0]);
        assert_eq!(actuals["mutation_required"], vec![2700.0]);
        assert_eq!(actuals["nix_pr_package_gate"], vec![600.0]);
        assert_eq!(actuals["proof_policy"], vec![150.0]);
        assert_eq!(actuals["proptest_smoke"], vec![420.0]);
        assert_eq!(actuals["publish_surface"], vec![240.0]);
        assert_eq!(actuals["typos"], vec![30.0]);
        assert_eq!(actuals["version_consistency"], vec![120.0]);
        assert_eq!(actuals["wasm_compile_test"], vec![360.0]);
        Ok(())
    }

    #[test]
    fn changelog_proof_only_refines_an_already_selected_windows_job() {
        let mut plan = plan_for_budget("normal", 0, Vec::new());
        for (path, selected) in [
            (".githooks/pre-commit", true),
            (".githooks/pre-push", true),
            ("xtask/src/tasks/changelog.rs", true),
            ("xtask/src/tasks/changelog/check.rs", true),
            ("xtask/src/tasks/changelog/future.rs", true),
            ("xtask/src/tasks/changelog-extra.rs", false),
            ("xtask/src/tasks/changelog/notes.md", false),
            ("xtask/src/tasks/ci_plan.rs", false),
            (".changes/unreleased/CLI-fixed.yaml", false),
            ("crates/tokmd/src/main.rs", false),
        ] {
            plan.changed_files = vec!["README.md".into(), path.into()];
            let output = render_github_outputs(&plan);
            let expected = format!("windows_changelog={selected}");
            assert!(output.lines().any(|s| s == expected), "{path}: {output}");
            assert!(output.contains("windows_path=false\n"), "{path}: {output}");
        }
    }

    #[test]
    fn github_outputs_include_ci_compatibility_flags() {
        let plan = PlanOutput {
            schema_version: 1,
            base: "origin/main".into(),
            head: "HEAD".into(),
            labels: Vec::new(),
            changed_files: vec![
                "crates/tokmd-git/src/lib.rs".into(),
                "crates/tokmd-demo/Cargo.toml".into(),
                "flake.nix".into(),
            ],
            risk_packs_hit: vec![
                RiskPackHit {
                    name: "git_io".into(),
                    description: "Git and IO".into(),
                    matched_files: vec!["crates/tokmd-git/src/lib.rs".into()],
                },
                RiskPackHit {
                    name: "release".into(),
                    description: "Release".into(),
                    matched_files: vec!["flake.nix".into()],
                },
            ],
            lanes_selected: Vec::new(),
            estimated_lem: 0,
            band: "normal".into(),
            budget: BudgetView {
                preferred_default_lem: 25,
                default_limit_lem: 35,
                elevated_limit_lem: 75,
                hard_limit_lem: 125,
            },
        };

        let outputs = render_github_outputs(&plan);

        assert!(outputs.contains("analysis=false\n"), "{outputs}");
        assert!(outputs.contains("core_receipts=false\n"), "{outputs}");
        assert!(outputs.contains("git_io=true\n"), "{outputs}");
        assert!(outputs.contains("nix=true\n"), "{outputs}");
        assert!(outputs.contains("release=true\n"), "{outputs}");
        assert!(outputs.contains("wasm=false\n"), "{outputs}");
        assert!(outputs.contains("windows_path=true\n"), "{outputs}");
    }

    #[test]
    fn budget_annotation_messages_preserve_override_required_error() {
        let plan = plan_for_budget("override-required", 150, Vec::new());

        let messages = budget_annotation_messages(&plan);

        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("::error::PR plan estimated 150 LEM"));
        assert!(budget_requires_override(&plan));
    }

    #[test]
    fn budget_annotation_messages_high_cost_asks_for_ack_not_override() {
        let plan = plan_for_budget("high-cost", 114, Vec::new());

        let messages = budget_annotation_messages(&plan);

        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("::warning::PR plan estimated 114 LEM"));
        assert!(messages[0].contains("ci-budget-ack"));
        assert!(!messages[0].contains("ci-budget-override"));
        assert!(!budget_requires_override(&plan));
    }

    #[test]
    fn budget_annotation_messages_high_cost_ack_suppresses_warning() {
        let plan = plan_for_budget("high-cost", 114, vec!["ci-budget-ack".to_string()]);

        let messages = budget_annotation_messages(&plan);

        assert!(messages.is_empty(), "{messages:?}");
        assert!(!budget_requires_override(&plan));
    }

    #[test]
    fn budget_annotation_messages_ack_override_label() {
        let plan = plan_for_budget(
            "override-required",
            150,
            vec!["ci-budget-override".to_string()],
        );

        let messages = budget_annotation_messages(&plan);

        assert_eq!(messages.len(), 1);
        assert!(messages[0].contains("proceeding because override label is present"));
        assert!(!budget_requires_override(&plan));
    }

    #[test]
    fn budget_annotation_messages_allow_silent_detector_mode() {
        let plan = plan_for_budget("override-required", 150, Vec::new());

        let emitted = maybe_budget_annotation_messages(&plan, false);

        assert!(emitted.is_empty());
        assert!(budget_requires_override(&plan));
    }

    #[test]
    fn step_summary_shows_lane_estimate_source() {
        let mut plan = plan_for_budget("normal", 12, Vec::new());
        plan.lanes_selected = vec![LaneSelection {
            id: "build_test_linux".to_string(),
            workflow: ".github/workflows/ci.yml".to_string(),
            job: "Build & Test (Linux)".to_string(),
            kind: "rust".to_string(),
            tier: "frontdoor".to_string(),
            runner: "ubuntu_latest".to_string(),
            blocking: true,
            estimated_lem: 12,
            estimate_source: "learned-p50".to_string(),
            learned_p50_lem: Some(10.5),
            learned_p90_lem: Some(14.0),
            learned_p95_lem: Some(16.0),
            reason: "default_pr".to_string(),
        }];

        let summary = render_step_summary(&plan);

        assert!(
            summary.contains("| Lane | Tier | Runner | LEM | Estimate | Reason |"),
            "{summary}"
        );
        assert!(
            summary.contains("| `build_test_linux` | `frontdoor` | `ubuntu_latest` | 12 | `learned-p50` | default_pr |"),
            "{summary}"
        );
    }

    fn plan_for_budget(band: &str, estimated_lem: u64, labels: Vec<String>) -> PlanOutput {
        PlanOutput {
            schema_version: 1,
            base: "origin/main".into(),
            head: "HEAD".into(),
            labels,
            changed_files: Vec::new(),
            risk_packs_hit: Vec::new(),
            lanes_selected: Vec::new(),
            estimated_lem,
            band: band.into(),
            budget: BudgetView {
                preferred_default_lem: 25,
                default_limit_lem: 35,
                elevated_limit_lem: 75,
                hard_limit_lem: 125,
            },
        }
    }

    #[test]
    fn proof_and_macos_actuals_seed_each_lane_once_per_successful_sample() -> Result<()> {
        let temp = tempfile::tempdir()?;
        fs::write(
            temp.path().join("actuals.json"),
            r#"{"jobs":[
                {"name":"affected-plan","result":"success","duration_seconds":82},
                {"name":"fast-proof-run","result":"success","duration_seconds":88},
                {"name":"fast-proof-run","result":"skipped","duration_seconds":99},
                {"name":"build-macos","result":"success","duration_seconds":120},
                {"name":"build_test_macos","result":"success","duration_seconds":150}
            ]}"#,
        )?;
        let samples = load_actuals(temp.path())?;
        for (key, expected) in [
            ("affected_proof_plan", vec![82.0]),
            ("fast_proof_run_advisory", vec![88.0]),
            ("build_macos_push", vec![120.0, 150.0]),
            ("build_test_macos", vec![120.0, 150.0]),
        ] {
            assert_eq!(samples.get(key), Some(&expected), "{key}");
        }
        Ok(())
    }

    fn cached_actuals(id: &str, attempt: &str, seconds: u64) -> serde_json::Value {
        serde_json::json!({
            "schema":"tokmd.ci_actuals.v3",
            "schema_version":3,
            "repo":"tokmd",
            "workflow":"CI",
            "sha":"abc",
            "github":{"run_id":id, "run_attempt":attempt},
            "status":{"ok":true,"job_count":1,"timed_job_count":1},
            "jobs":[{
                "name":"build-macos", "lane_id":"build_macos_push",
                "selected":true,"result":"success","duration_seconds":seconds,
                "timing_status":"measured"
            }]
        })
    }

    fn cache_sample(dir: &Path, file: &str, sample: &serde_json::Value) -> Result<()> {
        fs::write(dir.join(file), serde_json::to_vec(sample)?)?;
        Ok(())
    }

    #[test]
    fn ci_actuals_count_each_identified_attempt_and_lane_once() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cache = dir.path();
        let first = cached_actuals("55", "1", 90);
        cache_sample(cache, "a.json", &first)?;
        cache_sample(cache, "copied.json", &first)?;
        let mut old = first.clone();
        *old.pointer_mut("/jobs/0/lane_id").context("macOS lane")? =
            serde_json::json!("build_test_macos");
        cache_sample(cache, "historical.json", &old)?;
        cache_sample(cache, "rerun.json", &cached_actuals("55", "2", 140))?;
        cache_sample(cache, "other.json", &cached_actuals("56", "1", 90))?;
        let mut fork = first.clone();
        *fork.get_mut("repo").context("repository")? = serde_json::json!("other");
        cache_sample(cache, "fork.json", &fork)?;
        let mut samples = load_actuals(cache)?;
        for key in ["build_test_macos", "build_macos_push", "build-macos"] {
            let values = samples.get_mut(key).context("expected macOS samples")?;
            values.sort_by(f64::total_cmp);
            assert_eq!(*values, [90.0, 90.0, 90.0, 140.0], "{key}");
        }
        Ok(())
    }

    #[test]
    fn conflicting_attempt_samples_do_not_depend_on_file_order() -> Result<()> {
        for values in [[120, 150, 120], [150, 120, 120], [120, 120, 150]] {
            let dir = tempfile::tempdir()?;
            for (n, seconds) in values.into_iter().enumerate() {
                cache_sample(
                    dir.path(),
                    &format!("{n}.json"),
                    &cached_actuals("55", "1", seconds),
                )?;
            }
            cache_sample(dir.path(), "other.json", &cached_actuals("56", "1", 300))?;
            let samples = load_actuals(dir.path())?;
            assert_eq!(samples.get("build_macos_push"), Some(&vec![300.0]));
        }
        Ok(())
    }

    #[test]
    fn ci_plan_skips_inconsistent_receipts_and_unsuccessful_samples() -> Result<()> {
        use serde_json::json;
        for (path, value) in [
            ("/schema", json!(null)),
            ("/schema", json!("tokmd.ci_actuals.v2")),
            ("/schema_version", json!(2)),
            ("/status/ok", json!(false)),
            ("/status/job_count", json!(0)),
            ("/status/timed_job_count", json!(0)),
            ("/schema", json!("unknown")),
            ("/github/run_attempt", json!(false)),
            ("/github/run_id", json!(" ")),
            ("/jobs/0/lane_id", json!("quality_gate")),
            ("/jobs/0/selected", json!(false)),
            ("/jobs/0/result", json!(null)),
            ("/jobs/0/result", json!(false)),
            ("/jobs/0/result", json!("cancelled")),
            ("/jobs/0/timing_status", json!("missing")),
            ("/jobs/0/duration_seconds", json!(-1)),
        ] {
            let dir = tempfile::tempdir()?;
            let mut sample = cached_actuals("77", "1", 120);
            *sample.pointer_mut(path).context("fixture field")? = value;
            cache_sample(dir.path(), "invalid.json", &sample)?;
            assert!(load_actuals(dir.path())?.is_empty(), "{path}");
        }
        Ok(())
    }

    #[test]
    fn missing_results_remain_compatible_only_with_older_inputs() -> Result<()> {
        use serde_json::json;
        let dir = tempfile::tempdir()?;
        let mut bad = cached_actuals("77", "1", 120);
        bad.pointer_mut("/jobs/0")
            .and_then(serde_json::Value::as_object_mut)
            .context("job")?
            .remove("result");
        cache_sample(dir.path(), "missing.json", &bad)?;
        cache_sample(
            dir.path(),
            "custom.json",
            &json!({"jobs":[
                {"name":"build-macos","actual_seconds":41},
                {"name":"build-macos","actual_seconds":78,"result":false}
            ]}),
        )?;
        cache_sample(
            dir.path(),
            "v2.json",
            &json!({
                "schema":"tokmd.ci_actuals.v2","jobs":[{"name":"build-macos","duration_seconds":49}]
            }),
        )?;
        let mut samples = load_actuals(dir.path())?;
        let values = samples
            .get_mut("build_macos_push")
            .context("legacy samples")?;
        values.sort_by(f64::total_cmp);
        assert_eq!(*values, [41.0, 49.0]);
        Ok(())
    }

    #[test]
    fn local_receipts_and_other_jobs_in_an_attempt_keep_their_samples() -> Result<()> {
        use serde_json::json;
        let dir = tempfile::tempdir()?;
        let mut local = cached_actuals("55", "1", 100);
        *local.get_mut("github").context("local metadata")? =
            json!({"run_id":null,"run_attempt":null});
        cache_sample(dir.path(), "local.json", &local)?;
        cache_sample(dir.path(), "hosted.json", &cached_actuals("55", "1", 100))?;
        let mut next = cached_actuals("55", "1", 90);
        *next.pointer_mut("/jobs/0/name").context("job")? = json!("detect");
        *next.pointer_mut("/jobs/0/lane_id").context("lane")? = json!("ci_detect_risk_packs");
        cache_sample(dir.path(), "other.json", &next)?;
        let rows = load_actuals(dir.path())?;
        assert_eq!(rows.get("build_macos_push"), Some(&vec![100.0, 100.0]));
        assert_eq!(rows.get("ci_detect_risk_packs"), Some(&vec![90.0]));
        Ok(())
    }

    #[test]
    fn learned_totals_do_not_wrap_below_the_hard_limit() {
        let actuals = BTreeMap::from([("slow".to_owned(), vec![1.0e30])]);
        let selected = ["slow", "fast"].map(|id| {
            let lane = test_lane_with_default_pr(id, true, true, false);
            lane_to_selection(&lane, &BTreeMap::new(), &actuals, "default_pr")
        });
        assert_eq!(total_estimated_lem(&selected), u64::MAX);
    }

    #[test]
    fn old_receipts_use_the_recorded_attempt_when_available() -> Result<()> {
        use serde_json::json;

        let dir = tempfile::tempdir()?;
        let cache = dir.path();
        // v1 carried a result and timing but no selected flag or lane ID.
        let v1 = json!({
            "schema":"tokmd.ci_actuals.v1","schema_version":1,
            "github":{"run_id":"55","run_attempt":"1"},"repo":"tokmd",
            "status":{"ok":true},
            "jobs":[{"name":"build-macos","result":"success","duration_seconds":60,
                      "timing_status":"measured"}]
        });
        let mut v2 = cached_actuals("55", "2", 120);
        *v2.get_mut("schema").context("schema")? = json!("tokmd.ci_actuals.v2");
        *v2.get_mut("schema_version").context("version")? = json!(2);
        *v2.pointer_mut("/jobs/0/lane_id").context("old alias")? = json!("build_test_macos");

        for name in ["v1.json", "copy-v1.json"] {
            cache_sample(cache, name, &v1)?;
        }
        for name in ["v2.json", "copy-v2.json"] {
            cache_sample(cache, name, &v2)?;
        }
        let mut rows = load_actuals(cache)?;
        let samples = rows
            .get_mut("build_macos_push")
            .context("expected both attempts")?;
        samples.sort_by(f64::total_cmp);
        assert_eq!(*samples, [60.0, 120.0]);
        Ok(())
    }

    #[test]
    fn local_v3_example_accepts_absent_github_and_cross_checks_the_summary() -> Result<()> {
        use serde_json::json;
        let dir = tempfile::tempdir()?;
        let mut sample = cached_actuals("55", "1", 75);
        sample.as_object_mut().context("receipt")?.remove("github");
        let job = sample.pointer_mut("/jobs/0").context("job")?;
        *job = json!({"name":"docs-check","lane_id":"docs_check","result":"success",
            "selected":true,"timing_status":"measured","duration_seconds":75,"duration_minutes":1.25});
        cache_sample(dir.path(), "local.json", &sample)?;
        assert_eq!(
            load_actuals(dir.path())?.get("docs_check"),
            Some(&vec![75.0])
        );
        for field in ["missing_timing", "unused_timing"] {
            let mut bad = sample.clone();
            bad.get_mut("status")
                .and_then(|s| s.as_object_mut())
                .context("status")?
                .insert(field.to_owned(), json!(["docs-check"]));
            cache_sample(dir.path(), "local.json", &bad)?;
            assert!(load_actuals(dir.path())?.is_empty(), "{field}");
        }
        Ok(())
    }

    #[test]
    fn contradictory_minutes_cannot_displace_a_measured_attempt() -> Result<()> {
        use serde_json::json;
        let dir = tempfile::tempdir()?;
        let mut sample = cached_actuals("55", "1", 874);
        sample
            .pointer_mut("/jobs/0")
            .and_then(|j| j.as_object_mut())
            .context("job")?
            .insert("duration_minutes".into(), json!(874.0 / 60.0));
        cache_sample(dir.path(), "ok.json", &sample)?;
        *sample
            .pointer_mut("/jobs/0/duration_seconds")
            .context("seconds")? = json!(3600);
        cache_sample(dir.path(), "conflicting.json", &sample)?;
        let rows = load_actuals(dir.path())?;
        assert_eq!(rows.get("build_macos_push"), Some(&vec![874.0]));
        Ok(())
    }
}
