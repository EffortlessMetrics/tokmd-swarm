//! Publish-specific deep tests (Wave 71).
//!
//! Covers: crate ordering in publish plans,
//! dry run behavior, crate dependency resolution, and exclusion validation.

#[path = "support/git.rs"]
mod git;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, ensure};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn workspace_root() -> std::io::Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("xtask manifest has no parent directory"))
}

fn run_xtask(args: &[&str]) -> std::io::Result<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .current_dir(workspace_root()?)
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    if !output.status.success() {
        return Err(std::io::Error::other(format!(
            "xtask {args:?} failed ({})\nstderr: {}\nstdout: {stdout}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(stdout)
}

#[cfg(unix)]
#[test]
fn registry_inventory_checks_the_entire_response_body() -> anyhow::Result<()> {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let curl = dir.path().join("curl");
    fs::write(
        &curl,
        r#"#!/bin/sh
set -eu
while [ "$1" != "--dump-header" ]; do shift; done
headers() { printf 'HTTP/2 200\r\n\r\n'; }
if [ "$2" = "-" ]; then headers; else headers > "$2"; fi
printf '%s\n200' "$CATALOG"
"#,
    )?;
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o700))?;
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(dir.path().to_owned()).chain(std::env::split_paths(&path)),
    )?;
    let name = "tokmd-io-port";
    let catalog = |version: &str, yanked: bool| {
        serde_json::json!({
            "crate": {"id": name, "name": name},
            "versions": [{"crate": name, "num": version, "yanked": yanked}]
        })
    };
    let visible = catalog(env!("CARGO_PKG_VERSION"), false);
    let yanked = catalog(env!("CARGO_PKG_VERSION"), true);
    let old = catalog("0.0.1", false);
    for (label, body, expected) in [
        (
            "conflict",
            format!("{yanked}\r\n\r\n{visible}"),
            "unavailable",
        ),
        (
            "false-absence",
            format!("{visible}\r\n\r\n{old}"),
            "unavailable",
        ),
        ("whitespace", format!("{visible}\r\n\r\n"), "present"),
    ] {
        let receipt = dir.path().join(format!("{label}.json"));
        let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(workspace_root()?)
            .env("PATH", &path)
            .env("CATALOG", body)
            .args(["publish", "--crates", name, "--registry-inventory"])
            .arg(&receipt)
            .output()?;
        let inventory: Value = serde_json::from_slice(&fs::read(receipt)?)?;
        let state = inventory.pointer("/crates/0/state").and_then(Value::as_str);
        assert_eq!(state, Some(expected), "{label}");
        assert_eq!(result.status.success(), expected == "present", "{label}");
    }
    Ok(())
}

fn parse_publish_order(stdout: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut in_order = false;
    for line in stdout.lines() {
        if line.contains("Publish order") {
            in_order = true;
            continue;
        }
        if in_order {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with("Excluded") || trimmed.starts_with("Flags")
            {
                break;
            }
            if let Some((_, name_part)) = trimmed.split_once(". ") {
                let name = name_part.split_whitespace().next().unwrap_or("");
                if !name.is_empty() {
                    result.push(name.to_string());
                }
            }
        }
    }
    assert!(
        !result.is_empty(),
        "the publisher must report a nonempty plan"
    );
    result
}

fn names<'a>(record: &'a Value, field: &str) -> anyhow::Result<Vec<&'a str>> {
    record
        .get(field)
        .and_then(Value::as_array)
        .with_context(|| format!("{field} should be an array"))?
        .iter()
        .map(|v| {
            v.as_str()
                .filter(|s| !s.is_empty())
                .with_context(|| format!("{field} should contain crate names"))
        })
        .collect()
}

// The human and machine plans share a producer. Check the unfiltered plan
// against the public and support lists from the separate surface report.
fn check_plan_members(summary: &Value, order: &[&str]) -> anyhow::Result<()> {
    let public = names(summary, "current_public_surface")?;
    let support = names(summary, "current_support_surface")?;
    let excluded = names(summary, "current_non_crates_io_surface")?;
    for (alias, current) in [
        ("public_surface", &public),
        ("support_surface", &support),
        ("non_crates_io_packages", &excluded),
    ] {
        ensure!(names(summary, alias)? == *current, "{alias} changed");
    }
    let expected: BTreeSet<_> = public.iter().chain(&support).copied().collect();
    ensure!(
        expected.len() == public.len() + support.len(),
        "duplicate public or support crate"
    );
    let planned: BTreeSet<_> = order.iter().copied().collect();
    ensure!(
        order.len() == planned.len(),
        "duplicate crate in publish order"
    );
    for name in excluded {
        ensure!(
            !planned.contains(name),
            "excluded crate {name} in publish plan"
        );
    }
    ensure!(
        planned == expected,
        "publish plan differs from surface. Missing {:?}, unexpected {:?}",
        expected.difference(&planned).copied().collect::<Vec<_>>(),
        planned.difference(&expected).copied().collect::<Vec<_>>()
    );
    Ok(())
}

#[test]
fn publish_surface_json_distinguishes_current_and_target_surfaces() -> anyhow::Result<()> {
    let report: Value = serde_json::from_str(&run_xtask(&["publish-surface", "--json"])?)?;
    let summary = report
        .get("summary")
        .context("missing publish-surface summary")?;
    for (field, count) in [
        ("current_public_surface", 11),
        ("current_support_surface", 5),
        ("target_support_surface", 5),
        ("target_gap", 0),
        ("new_unapproved_support_crates", 0),
        ("public_product_crates", 3),
        ("public_contract_crates", 5),
        ("public_workflow_crates", 3),
        ("public_capability_crates", 5),
        ("conditional_public_crates", 0),
        ("internal_module_families", 0),
        ("dev_only_packages", 0),
        ("new_unclassified_packages", 0),
    ] {
        assert_eq!(names(summary, field)?.len(), count, "{field}");
    }
    let plan: Value = serde_json::from_str(&run_xtask(&["publish", "--plan", "--json"])?)?;
    check_plan_members(summary, &names(&plan, "publish_order")?)
}

#[test]
fn publish_inventory_rejects_substitution_and_missing_aliases() -> anyhow::Result<()> {
    let mut summary = serde_json::json!({
        "current_public_surface": ["product"], "public_surface": ["product"],
        "current_support_surface": ["support"], "support_surface": ["support"],
        "current_non_crates_io_surface": ["binding"], "non_crates_io_packages": ["binding"]
    });
    let valid = ["support", "product"];
    check_plan_members(&summary, &valid)?;
    for order in [
        &["support"] as &[&str],
        &["support", "binding"],
        &["support", "other"],
        &["support", "product", "product"],
    ] {
        assert!(check_plan_members(&summary, order).is_err(), "{order:?}");
    }
    let fields = summary
        .as_object_mut()
        .context("expected a summary object")?;
    fields.remove("non_crates_io_packages");
    assert!(check_plan_members(&summary, &valid).is_err());
    summary
        .as_object_mut()
        .context("expected a summary object")?
        .remove("current_non_crates_io_surface");
    assert!(check_plan_members(&summary, &valid).is_err());
    Ok(())
}

// ===========================================================================
// 1. Crate ordering in publish plan (dependency order)
// ===========================================================================

#[test]
fn publish_order_respects_tier_hierarchy() -> std::io::Result<()> {
    let stdout = run_xtask(&["publish", "--plan"])?;
    let order = parse_publish_order(&stdout);

    // Build a position map for quick lookup
    let pos: BTreeMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();

    // Tier 0 must come before tier 1
    if let (Some(&types_p), Some(&scan_p)) = (pos.get("tokmd-types"), pos.get("tokmd-scan")) {
        assert!(types_p < scan_p, "tier 0 (types) before tier 1 (scan)");
    }

    // Tier 1 must come before tier 2
    if let (Some(&scan_p), Some(&format_p)) = (pos.get("tokmd-scan"), pos.get("tokmd-format")) {
        assert!(scan_p < format_p, "tier 1 (scan) before tier 2 (format)");
    }

    // Tier 2 must come before tier 3
    if let (Some(&format_p), Some(&analysis_p)) =
        (pos.get("tokmd-format"), pos.get("tokmd-analysis"))
    {
        assert!(
            format_p < analysis_p,
            "tier 2 (format) before tier 3 (analysis)"
        );
    }

    // Tier 3 before tier 4
    if let (Some(&analysis_p), Some(&core_p)) = (pos.get("tokmd-analysis"), pos.get("tokmd-core")) {
        assert!(
            analysis_p < core_p,
            "tier 3 (analysis) before tier 4 (core)"
        );
    }

    // Tier 4 before tier 5
    if let (Some(&core_p), Some(&cli_p)) = (pos.get("tokmd-core"), pos.get("tokmd")) {
        assert!(core_p < cli_p, "tier 4 (core) before tier 5 (cli)");
    }
    Ok(())
}

#[test]
fn publish_order_settings_before_dependents() -> std::io::Result<()> {
    let stdout = run_xtask(&["publish", "--plan"])?;
    let order = parse_publish_order(&stdout);
    let pos: BTreeMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();

    if let (Some(&settings_p), Some(&scan_p)) = (pos.get("tokmd-settings"), pos.get("tokmd-scan")) {
        assert!(
            settings_p < scan_p,
            "tokmd-settings must come before tokmd-scan"
        );
    }
    Ok(())
}

#[test]
fn publish_order_every_crate_after_its_deps() -> anyhow::Result<()> {
    // Load actual workspace metadata to verify
    let root = workspace_root()?;
    let crates_dir = root.join("crates");

    let stdout = run_xtask(&["publish", "--plan"])?;
    let order = parse_publish_order(&stdout);
    let pos: BTreeMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();

    // For each crate in the plan, check its Cargo.toml deps
    for (name, &idx) in &pos {
        let path = crates_dir.join(name).join("Cargo.toml");
        let table = read_manifest(&path)?;

        if let Some(toml::Value::Table(deps)) = table.get("dependencies") {
            for dep_name in deps.keys() {
                if let Some(&dep_idx) = pos.get(dep_name.as_str()) {
                    assert!(
                        dep_idx < idx,
                        "{name} (pos {idx}) depends on {dep_name} (pos {dep_idx}), \
                         but {dep_name} is later in publish order"
                    );
                }
            }
        }
    }
    Ok(())
}

fn read_manifest(path: &Path) -> anyhow::Result<toml::Table> {
    let src =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&src).with_context(|| format!("parsing {}", path.display()))
}

#[test]
fn publishable_internal_dev_dependencies_use_loose_versions() -> anyhow::Result<()> {
    let current = semver::Version::parse(env!("CARGO_PKG_VERSION"))?;
    let mut expected = String::from(">=1.9, <2");
    if !current.pre.is_empty() {
        expected.push_str(&format!(", <={current}"));
    }
    let crates_dir = workspace_root()?.join("crates");
    let mut violations = Vec::new();

    for entry in std::fs::read_dir(&crates_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let manifest_path = entry.path().join("Cargo.toml");
        if !manifest_path.try_exists()? {
            continue;
        }
        let table = read_manifest(&manifest_path)?;

        let Some(package) = table.get("package").and_then(toml::Value::as_table) else {
            continue;
        };

        let publishable = match package.get("publish") {
            Some(toml::Value::Boolean(false)) => false,
            Some(toml::Value::Array(allow_list)) if allow_list.is_empty() => false,
            _ => true,
        };
        if !publishable {
            continue;
        }

        let crate_name = package
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or("<unknown>");
        let Some(dev_deps) = table
            .get("dev-dependencies")
            .and_then(toml::Value::as_table)
        else {
            continue;
        };

        for (dep_name, dep_value) in dev_deps {
            let package_name = dep_value
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(dep_name);
            if !package_name.starts_with("tokmd-") {
                continue;
            }

            let Some(dep_table) = dep_value.as_table() else {
                violations.push(format!(
                    "{crate_name} dev-dependency {dep_name} must use table form with path and loose version"
                ));
                continue;
            };

            if dep_table
                .get("workspace")
                .and_then(toml::Value::as_bool)
                .unwrap_or(false)
            {
                violations.push(format!(
                    "{crate_name} dev-dependency {dep_name} must not use workspace = true"
                ));
            }

            if !dep_table.contains_key("path") {
                violations.push(format!(
                    "{crate_name} dev-dependency {dep_name} must keep a local path"
                ));
            }

            match dep_table.get("version").and_then(toml::Value::as_str) {
                Some(version) if version == expected => {
                    let requirement = semver::VersionReq::parse(version)?;
                    assert!(requirement.matches(&current));
                    assert!(requirement.matches(&semver::Version::new(1, 9, 0)));
                    assert!(!requirement.matches(&semver::Version::new(2, 0, 0)));
                }
                actual => violations.push(format!(
                    "{crate_name} dev-dependency {dep_name} uses {actual:?}, expected {expected:?}"
                )),
            }
        }
    }

    assert!(
        violations.is_empty(),
        "publishable internal dev-dependencies must not require unpublished same-version crates:\n  - {}",
        violations.join("\n  - ")
    );
    Ok(())
}

// ===========================================================================
// 2. Dry run behavior
// ===========================================================================

fn offline_publish_workspace() -> std::io::Result<tempfile::TempDir> {
    // Packaging a real member would couple this test to uncommitted changes
    // in the developer's checkout and to the local registry cache.
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::create_dir(root.join("src"))?;
    std::fs::write(root.join("src/lib.rs"), "")?;
    std::fs::write(
        root.join("Cargo.toml"),
        "[workspace]\n[package]\nname = 'tokmd'\nversion = '0.0.1'\nedition = '2021'\n",
    )?;
    std::fs::write(
        root.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = 'tokmd'\nversion = '0.0.1'\n",
    )?;

    std::fs::write(root.join("CHANGELOG.md"), "## [0.0.1]\n")?;
    Ok(dir)
}

#[test]
fn dry_run_reports_validation_without_claiming_an_upload() -> std::io::Result<()> {
    let dir = offline_publish_workspace()?;
    let root = dir.path();
    for mode in ["--dry-run", "--verify"] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
        git::scrub_git_repository_env(&mut command);
        let output = command
            .args(["publish", mode, "--skip-checks"])
            .current_dir(root)
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_HOME", root.join("cargo-home"))
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{mode}: {stderr} {stdout}");
        assert!(stdout.contains("[DRY RUN] Validated tokmd"), "{stdout}");
        assert!(stdout.contains("Validated: 1"), "{stdout}");
        assert!(!stdout.contains("Publishing "), "{stdout}");
        assert!(!stdout.contains("Published "), "{stdout}");
    }
    Ok(())
}

#[test]
fn preflight_requires_successful_git_status_even_with_empty_output() -> std::io::Result<()> {
    let dir = offline_publish_workspace()?;
    let root = dir.path();
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    git::scrub_git_repository_env(&mut command);
    let output = command
        .args(["publish", "--dry-run", "--skip-tests"])
        .current_dir(root)
        .env("GIT_DIR", root.join("missing.git"))
        .env("CARGO_NET_OFFLINE", "true")
        .env("CARGO_HOME", root.join("cargo-home"))
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr} {stdout}");
    assert!(stderr.contains("git status failed"), "{stderr} {stdout}");
    assert!(!stdout.contains("Checking package contents"), "{stdout}");
    assert!(!stdout.contains("Validated:"), "{stdout}");
    Ok(())
}

// Compile the recorder in its own process. This also gives Windows a real
// cargo.exe and keeps writable executable handles out of parallel tests.
fn record_cargo(root: &Path) -> anyhow::Result<std::ffi::OsString> {
    let shim = root.join("recorder.rs");
    std::fs::write(
        &shim,
        r#"
use std::{env,fs::OpenOptions,io::{self,Write},process::ExitCode};
fn main() -> io::Result<ExitCode> {
    let args: Vec<_> = env::args().skip(1).collect();
    let mut log = OpenOptions::new().create(true).append(true).open("invocations")?;
    writeln!(log, "{args:?}")?;
    if env::var_os("FAIL_PACKAGE_LIST").is_some() {
        eprintln!("package list rejected by fixture");
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}
"#,
    )?;
    let output = Command::new("rustc")
        .arg("--edition=2021")
        .arg(&shim)
        .arg("-o")
        .arg(root.join(format!("cargo{}", std::env::consts::EXE_SUFFIX)))
        .output()?;
    ensure!(
        output.status.success(),
        "compile Cargo recorder: {output:?}"
    );
    let path = std::env::var_os("PATH").context("missing PATH")?;
    Ok(std::env::join_paths(
        std::iter::once(root.to_owned()).chain(std::env::split_paths(&path)),
    )?)
}

#[test]
fn dry_run_checks_the_locked_package_and_propagates_a_failure() -> anyhow::Result<()> {
    let dir = offline_publish_workspace()?;
    let root = dir.path();
    let path = record_cargo(root)?;
    let package = format!("{:?}\n", ["package", "-p", "tokmd", "--list", "--locked"]);
    let mut tests = vec![
        "test",
        "--workspace",
        "--all-features",
        "--exclude",
        "tokmd-fuzz",
        "--locked",
    ];
    if cfg!(windows) {
        tests.extend(["--exclude", "xtask"]);
    }
    for mode in ["--dry-run", "--verify"] {
        for (option, fail) in [
            ("--skip-checks", false),
            ("--skip-checks", true),
            ("--skip-git-check", false),
        ] {
            let mut child = Command::new(env!("CARGO_BIN_EXE_xtask"));
            git::scrub_git_repository_env(&mut child);
            // cargo_metadata uses the absolute Cargo path. Only bare cargo
            // commands in this subprocess resolve to our offline recorder.
            child
                .current_dir(root)
                .args(["publish", mode, option])
                .env("CARGO", env!("CARGO"))
                .env("CARGO_HOME", root.join("cargo-home"))
                .env("CARGO_NET_OFFLINE", "true")
                .env("PATH", &path)
                .env_remove("FAIL_PACKAGE_LIST");
            if fail {
                child.env("FAIL_PACKAGE_LIST", "1");
            }
            let output = child.output()?;
            let log = root.join("invocations");
            let actual = std::fs::read_to_string(&log)
                .with_context(|| format!("missing {mode} command log: {output:?}"))?;
            std::fs::remove_file(log)?;
            let expected = if option == "--skip-checks" {
                package.clone()
            } else {
                // Preflight validates the package before the separate dry run.
                format!("{package}{tests:?}\n{package}")
            };
            assert_eq!(actual, expected, "{mode} {option}");
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.success(), !fail, "{mode}: {stdout} {stderr}");
            assert_eq!(stdout.contains("Validated: 1"), !fail, "{stdout}");
            if fail {
                assert!(format!("{stdout}{stderr}").contains("package list rejected by fixture"));
            }
        }
    }
    Ok(())
}

#[test]
fn publish_plan_mode_does_not_execute() -> std::io::Result<()> {
    // --plan should return quickly and not attempt actual publishing
    let start = std::time::Instant::now();
    let stdout = run_xtask(&["publish", "--plan"])?;
    let elapsed = start.elapsed();

    assert!(
        stdout.contains("Publish Plan"),
        "should print publish plan header"
    );
    // Plan mode should be fast (< 60s even on slow CI)
    assert!(
        elapsed.as_secs() < 60,
        "plan mode should be fast, took {}s",
        elapsed.as_secs()
    );
    Ok(())
}

#[test]
fn publish_plan_shows_execution_command() -> std::io::Result<()> {
    let stdout = run_xtask(&["publish", "--plan"])?;
    assert!(
        stdout.contains("To execute this plan"),
        "plan should show how to execute"
    );
    assert!(
        stdout
            .lines()
            .any(|line| line.trim() == "cargo --locked xtask publish --yes"),
        "execution command should preserve the locked Cargo launch"
    );
    Ok(())
}

// ===========================================================================
// 3. Crate dependency resolution
// ===========================================================================

#[test]
fn publish_excludes_non_publishable_crates() -> std::io::Result<()> {
    let stdout = run_xtask(&["publish", "--plan", "--verbose"])?;
    let order = parse_publish_order(&stdout);

    // Non-publishable crates should not be in the plan
    let non_publishable = ["xtask", "tokmd-fuzz", "fuzz", "tokmd-node", "tokmd-python"];
    for name in &non_publishable {
        assert!(
            !order.iter().any(|n| n == name),
            "{name} should not be in publish plan"
        );
    }
    Ok(())
}

#[test]
fn publish_all_planned_crates_are_workspace_members() -> std::io::Result<()> {
    let root = workspace_root()?;
    let root_cargo = std::fs::read_to_string(root.join("Cargo.toml"))?;

    let stdout = run_xtask(&["publish", "--plan"])?;
    let order = parse_publish_order(&stdout);

    for name in &order {
        let member_pattern = format!("crates/{name}");
        assert!(
            root_cargo.contains(&member_pattern),
            "planned crate {name} should be a workspace member"
        );
    }
    Ok(())
}

#[test]
fn publish_plan_consistent_crate_count() -> std::io::Result<()> {
    let stdout = run_xtask(&["publish", "--plan"])?;
    let order = parse_publish_order(&stdout);

    // Parse the declared count from "Publish order (N crates):"
    let declared: usize = stdout
        .lines()
        .find(|l| l.contains("crates):"))
        .and_then(|l| {
            l.split('(')
                .nth(1)
                .and_then(|s| s.split_whitespace().next())
                .and_then(|n| n.parse().ok())
        })
        .unwrap_or(0);

    assert_eq!(
        order.len(),
        declared,
        "parsed order length ({}) should match declared count ({declared})",
        order.len()
    );
    Ok(())
}

#[test]
fn publish_plan_dependencies_form_dag() -> std::io::Result<()> {
    // The publish plan should produce a valid topological ordering
    // (no crate appears before a crate it depends on)
    let stdout = run_xtask(&["publish", "--plan"])?;

    let order = parse_publish_order(&stdout);
    // A successful plan output already proves the DAG is valid
    // (petgraph::toposort would fail on cycles)
    assert!(!order.is_empty(), "plan should produce a non-empty order");
    Ok(())
}

#[test]
fn publish_plan_workspace_version_is_semver() -> std::io::Result<()> {
    let stdout = run_xtask(&["publish", "--plan"])?;

    let version_line = stdout
        .lines()
        .find(|l| l.contains("Workspace version:"))
        .ok_or_else(|| std::io::Error::other("missing workspace version"))?;

    let version = version_line
        .split(':')
        .nth(1)
        .map(|s| s.trim())
        .unwrap_or("");

    assert!(
        semver::Version::parse(version).is_ok(),
        "workspace version should be valid semver: {version}"
    );
    Ok(())
}

#[test]
fn workflow_plan_matches_the_human_plan_in_dependency_order() -> std::io::Result<()> {
    for filter in [vec![], vec!["--crates", "tokmd-model"]] {
        let mut args = vec!["publish", "--plan"];
        args.extend(filter);
        let human = run_xtask(&args)?;
        args.push("--json");
        let json: Value = serde_json::from_str(&run_xtask(&args)?)?;
        assert_eq!(
            json.get("schema").and_then(Value::as_str),
            Some("tokmd.publish_plan.v1")
        );
        let mut order = parse_publish_order(&human);
        assert_eq!(json.get("publish_order"), Some(&serde_json::json!(order)));
        if args.contains(&"--crates") {
            // The two independent dependencies may appear in either order.
            assert_eq!(order.pop().as_deref(), Some("tokmd-model"));
            order.sort_unstable();
            assert_eq!(order, ["tokmd-io-port", "tokmd-types"]);
        }
        assert_eq!(
            json.get("workspace_version").and_then(Value::as_str),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }
    Ok(())
}

mod prerelease_dev_dependencies {
    use std::{
        fs,
        path::Path,
        process::{Command, Output},
    };

    use anyhow::{Context, Result, ensure};

    const MEMBER: &str = r#"[package]
name = "tokmd-consumer"
version.workspace = true
edition = "2021"

[dev-dependencies]
alias = { package = "tokmd-helper", path = "../helper", version = ">=1.9, <2" } # keep
"#;
    const FILES: [&str; 6] = [
        "Cargo.toml",
        "consumer/Cargo.toml",
        "action.yml",
        "CITATION.cff",
        "crates/tokmd-node/package.json",
        "crates/tokmd-node/npm/package.json",
    ];

    fn fixture() -> Result<tempfile::TempDir> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        for dir in ["helper/src", "consumer/src", "crates/tokmd-node/npm"] {
            fs::create_dir_all(root.join(dir))?;
        }
        fs::write(
            root.join("Cargo.toml"),
            r#"[workspace]
members = ["helper", "consumer"]
resolver = "2"

[workspace.package]
version = "1.15.0"

[workspace.dependencies]
tokmd-helper = { path = "helper", version = "1.15.0" }
"#,
        )?;
        fs::write(
            root.join("helper/Cargo.toml"),
            "[package]\nname = 'tokmd-helper'\nversion.workspace = true\nedition = '2021'\n",
        )?;
        fs::write(root.join("helper/src/lib.rs"), "")?;
        fs::write(root.join("consumer/Cargo.toml"), MEMBER)?;
        fs::write(root.join("consumer/src/lib.rs"), "")?;
        for path in [
            "crates/tokmd-node/package.json",
            "crates/tokmd-node/npm/package.json",
        ] {
            fs::write(root.join(path), "{\n  \"version\": \"1.15.0\"\n}\n")?;
        }
        fs::write(
            root.join("action.yml"),
            "inputs:\n  version:\n    default: '1.15.0'\n    container_supported_tags=\"1.15.0\"\n",
        )?;
        fs::write(
            root.join("CITATION.cff"),
            "version: 1.15.0\ndate-released: 2026-01-01\n",
        )?;
        Ok(temp)
    }

    fn run(root: &Path, program: &str, args: &[&str], success: bool) -> Result<Output> {
        let output = Command::new(program)
            .current_dir(root)
            .env("CARGO_NET_OFFLINE", "true")
            .args(args)
            .output()?;
        ensure!(output.status.success() == success, "{args:?}: {output:?}");
        Ok(output)
    }

    fn snapshot(root: &Path) -> std::io::Result<Vec<Vec<u8>>> {
        FILES.iter().map(|path| fs::read(root.join(path))).collect()
    }

    #[test]
    fn cargo_resolves_each_bump_and_stable_restores_the_original_range() -> Result<()> {
        let temp = fixture()?;
        let root = temp.path();
        let xtask = env!("CARGO_BIN_EXE_xtask");
        let before = snapshot(root)?;
        let preview = run(root, xtask, &["bump", "1.16.0-rc.1", "--dry-run"], true)?;
        assert!(String::from_utf8(preview.stdout)?.contains("dev-dependency alias"));
        assert_eq!(before, snapshot(root)?);
        assert!(!root.join("Cargo.lock").exists());
        for version in ["1.16.0-rc.1", "1.16.0-rc.2", "1.16.0"] {
            run(root, xtask, &["bump", version], true)?;
            let action = fs::read_to_string(root.join("action.yml"))?;
            assert!(
                action.contains(&format!("container_supported_tags=\"1.15.0 {version}\"")),
                "{action}"
            );
            let member = fs::read_to_string(root.join("consumer/Cargo.toml"))?;
            if version == "1.16.0" {
                assert_eq!(member, MEMBER);
            } else {
                assert_eq!(
                    member,
                    MEMBER.replace(">=1.9, <2", &format!(">=1.9, <2, <={version}"))
                );
            }
            // Only the intentional fixture version change may refresh this isolated lock.
            run(
                root,
                "cargo",
                &["metadata", "--offline", "--format-version", "1"],
                true,
            )?;
            let resolved = run(
                root,
                "cargo",
                &["metadata", "--offline", "--locked", "--format-version", "1"],
                true,
            )?;
            let data: serde_json::Value = serde_json::from_slice(&resolved.stdout)?;
            let packages = data
                .get("packages")
                .and_then(serde_json::Value::as_array)
                .context("Cargo metadata omitted packages")?;
            assert_eq!(packages.len(), 2);
            assert!(packages.iter().all(|package| {
                package.get("version").and_then(serde_json::Value::as_str) == Some(version)
            }));
        }
        Ok(())
    }

    #[test]
    fn a_future_major_can_be_previewed_but_needs_a_range_review_to_apply() -> Result<()> {
        let temp = fixture()?;
        let root = temp.path();
        let xtask = env!("CARGO_BIN_EXE_xtask");
        for source in ["1.15.0", "1.16.0-rc.1"] {
            run(root, xtask, &["bump", source], true)?;
            let before = snapshot(root)?;
            let preview = run(root, xtask, &["bump", "2.0.0", "--dry-run"], true)?;
            let error = run(root, xtask, &["bump", "2.0.0"], false)?;
            for output in [preview, error] {
                assert!(
                    String::from_utf8(output.stderr)?
                        .contains("Review the development dependency range")
                );
            }
            assert_eq!(before, snapshot(root)?);
        }
        Ok(())
    }

    #[test]
    fn unexpected_range_fails_before_writes_and_stale_rc_is_detected() -> Result<()> {
        let temp = fixture()?;
        let root = temp.path();
        let xtask = env!("CARGO_BIN_EXE_xtask");
        let member = root.join("consumer/Cargo.toml");
        fs::write(&member, MEMBER.replace(">=1.9, <2", "^1.9"))?;
        let before = snapshot(root)?;
        let error = run(root, xtask, &["bump", "1.16.0-rc.1"], false)?;
        assert!(
            String::from_utf8(error.stderr)?
                .contains("Unexpected development requirement for alias")
        );
        assert_eq!(before, snapshot(root)?);
        fs::write(&member, MEMBER)?;
        run(root, xtask, &["bump", "1.16.0-rc.1"], true)?;
        fs::write(&member, MEMBER)?;
        let error = run(root, xtask, &["version-consistency"], false)?;
        assert!(
            String::from_utf8(error.stderr)?
                .contains("dev-dependency tokmd-helper (>=1.9, <2) excludes 1.16.0-rc.1")
        );
        run(
            root,
            "cargo",
            &["metadata", "--offline", "--format-version", "1"],
            false,
        )?;
        Ok(())
    }
}
