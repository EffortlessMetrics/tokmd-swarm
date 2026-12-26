//! Exercise real catalog prices and PR routes with a disposable Git history.

#[path = "support/git.rs"]
mod fixture_git;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{fs, path::Path, process::Command};

const SWARM: &str = "EffortlessMetrics/tokmd-swarm";
const PUBLIC: &str = "EffortlessMetrics/tokmd";
const NIX: &str = "nix_pr_package_gate";
const BROWSER: &str = "release_consumer_wasm";

fn git(root: &Path, args: &[&str]) -> Result<()> {
    let mut command = Command::new("git");
    fixture_git::scrub_git_repository_env(&mut command);
    let output = command
        .current_dir(root)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()?;
    ensure!(output.status.success(), "git {args:?} failed: {output:?}");
    Ok(())
}

#[derive(Deserialize)]
struct Lane {
    id: String,
}

#[derive(Deserialize)]
struct Plan {
    lanes_selected: Vec<Lane>,
    estimated_lem: u64,
    band: String,
}

#[derive(Deserialize)]
struct Route {
    skipped_by_policy: Vec<Skipped>,
}

#[derive(Deserialize)]
struct Skipped {
    lane: String,
    reason: String,
    estimated_lem: u64,
}

struct Outcome {
    plan: Plan,
    route: Route,
    flags: String,
    success: bool,
}

impl Outcome {
    fn has(&self, id: &str) -> bool {
        self.plan.lanes_selected.iter().any(|lane| lane.id == id)
    }

    fn excluded(&self, id: &str, reason: &str) -> bool {
        !self.has(id)
            && self
                .route
                .skipped_by_policy
                .iter()
                .any(|lane| lane.lane == id && lane.reason == reason && lane.estimated_lem > 0)
    }
}

fn plan(root: &Path, repo: &str, event: &str, labels: &str) -> Result<Outcome> {
    let catalog = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("workspace")?
        .join("policy");
    let out = tempfile::tempdir()?;
    let plan = out.path().join("plan.json");
    let route = out.path().join("route.json");
    let flags = out.path().join("flags");
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    fixture_git::scrub_git_repository_env(&mut command);
    let output = command
        .current_dir(root)
        .env("GITHUB_REPOSITORY", repo)
        .env("GITHUB_EVENT_NAME", event)
        .args([
            "ci-plan",
            "--base",
            "HEAD^",
            "--head",
            "HEAD",
            "--enforce",
            "--labels-json",
            labels,
        ])
        .arg("--lanes")
        .arg(catalog.join("ci-lane-whitelist.toml"))
        .arg("--risk-packs")
        .arg(catalog.join("ci-risk-packs.toml"))
        .arg("--json-out")
        .arg(&plan)
        .arg("--route-json-out")
        .arg(&route)
        .arg("--github-output")
        .arg(&flags)
        .output()?;
    ensure!(
        plan.exists() && route.exists() && flags.exists(),
        "no receipt: {output:?}"
    );
    Ok(Outcome {
        plan: serde_json::from_slice(&fs::read(plan)?)?,
        route: serde_json::from_slice(&fs::read(route)?)?,
        flags: fs::read_to_string(flags)?,
        success: output.status.success(),
    })
}

#[test]
fn ci_plan_pr_eligibility_preserves_real_work_and_budget_enforcement() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::create_dir(root.join("src"))?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='plan_fixture'\nversion='0.0.0'\nedition='2024'\n[workspace]\n",
    )?;
    fs::write(root.join("src/lib.rs"), "")?;
    git(root, &["init", "-q"])?;
    git(root, &["add", "Cargo.toml", "src"])?;
    git(root, &["commit", "-qm", "base"])?;
    fs::create_dir_all(root.join("web/runner"))?;
    fs::create_dir_all(root.join(".changes/unreleased"))?;
    for name in [
        "web/runner/index.html",
        "web/runner/main.js",
        "web/runner/main.test.mjs",
        ".changes/unreleased/Browser-WASM-fixed-runner-input-state.yaml",
    ] {
        fs::write(root.join(name), "fixture\n")?;
    }
    git(root, &["add", "web", ".changes"])?;
    git(root, &["commit", "-qm", "runner"])?;

    let pr = "pull_request";
    let wasm = r#"[{"name":"wasm"},{"name":"ci:qualify"}]"#;
    let path = plan(root, SWARM, pr, r#"["ci:qualify"]"#)?;
    let label = plan(root, SWARM, pr, wasm)?;
    ensure!(path.success && label.success);
    ensure!(path.plan.estimated_lem == label.plan.estimated_lem);
    ensure!(path.flags == label.flags && path.flags.contains("wasm=true\n"));
    ensure!(path.has("wasm_compile_test") && label.has("wasm_compile_test"));
    ensure!(label.excluded(NIX, "publication_repository_only"));
    ensure!(label.excluded(BROWSER, "trigger_excludes_pull_request"));

    let public = plan(root, PUBLIC, pr, wasm)?;
    ensure!(public.excluded(NIX, "nix_trigger_not_selected") && !public.has(BROWSER));
    let nix = plan(root, PUBLIC, pr, r#"["wasm","nix"]"#)?;
    ensure!(nix.has(NIX) && !nix.has("release_consumer_nix") && !nix.has(BROWSER));
    let full = plan(root, SWARM, pr, r#"["full-ci"]"#)?;
    ensure!(full.has("wasm_compile_test") && !full.has(NIX) && !full.has(BROWSER));

    for (repo, event) in [
        (PUBLIC, "workflow_call"),
        (PUBLIC, "workflow_dispatch"),
        ("unknown", pr),
        (SWARM, ""),
    ] {
        let other = plan(root, repo, event, wasm)?;
        ensure!(other.has(BROWSER) && other.has(NIX), "{repo} {event}");
    }
    let costly = plan(
        root,
        SWARM,
        pr,
        r#"["wasm","windows","coverage","mutation"]"#,
    )?;
    ensure!(costly.has("build_test_windows") && costly.has("rust_coverage"));
    ensure!(costly.plan.band == "override-required" && !costly.success);

    fs::write(root.join("flake.nix"), "{}\n")?;
    git(root, &["add", "flake.nix"])?;
    git(root, &["commit", "-qm", "flake"])?;
    let flake = plan(root, PUBLIC, pr, "[]")?;
    ensure!(flake.flags.contains("nix=true\n") && flake.has(NIX));
    let swarm = plan(root, SWARM, pr, r#"["release-check"]"#)?;
    ensure!(!swarm.has(NIX) && !swarm.has("release_consumer_binary"));
    Ok(())
}
