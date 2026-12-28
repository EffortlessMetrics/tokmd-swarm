//! Deep xtask tests (Wave 74).
//!
//! Focuses on logic not covered by earlier waves: error classification,
//! publish command reconstruction, gate step structure, boundaries on
//! non-analysis crates, task registration completeness, and edge-case
//! argument handling.

#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use anyhow::{Context, Result, ensure};
#[path = "support/analysis.rs"]
mod analysis;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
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
    result
}

fn read_source(relative: &str) -> Result<String> {
    std::fs::read_to_string(workspace_root().join(relative))
        .with_context(|| format!("read {relative}"))
}

// ===========================================================================
// 1. Boundaries-check: tier violation detection
// ===========================================================================

#[test]
fn boundaries_check_forbidden_list_covers_higher_tiers() -> anyhow::Result<()> {
    // The proof policy must prevent analysis crates (tier 3) from depending
    // on retired compatibility crates.
    let src = read_source("xtask/src/tasks/boundaries_check.rs")?;
    let policy = read_source("ci/proof.toml")?;
    assert!(
        src.contains("load_checked_policy") && policy.contains("tokmd-config"),
        "proof policy must block retired tokmd-config"
    );
    Ok(())
}

#[test]
fn boundaries_no_analysis_crate_depends_on_core() -> anyhow::Result<()> {
    // tokmd-core is tier 4 — analysis crates (tier 3) must not depend on it.
    let root = workspace_root();
    let crates_dir = root.join("crates");
    let mut checked = 0u32;

    for entry in analysis::directories(&crates_dir)? {
        let name = entry.file_name().to_string_lossy().to_string();
        let cargo_toml = entry.path().join("Cargo.toml");
        let content = std::fs::read_to_string(&cargo_toml)?;
        let table: toml::Table = toml::from_str(&content)?;

        if let Some(toml::Value::Table(deps)) = table.get("dependencies") {
            assert!(
                !deps.contains_key("tokmd-core"),
                "{name} must not depend on tokmd-core (tier 4)"
            );
        }
        checked += 1;
    }
    assert!(
        checked > 0,
        "should have checked at least one analysis crate"
    );
    Ok(())
}

#[test]
fn boundaries_check_scans_sorted_manifests() -> anyhow::Result<()> {
    // The source collects and sorts manifests for deterministic ordering.
    let src = read_source("xtask/src/tasks/boundaries_check.rs")?;
    assert!(
        src.contains("manifests.sort()"),
        "boundaries_check should sort manifests for determinism"
    );
    Ok(())
}

// ===========================================================================
// 2. Publish: error classification patterns
// ===========================================================================

#[test]
fn publish_classifies_already_published() -> anyhow::Result<()> {
    let src = read_source("xtask/src/tasks/publish.rs")?;
    assert!(
        src.contains("is already uploaded"),
        "should detect 'is already uploaded' pattern"
    );
    assert!(
        src.contains("already exists"),
        "should detect 'already exists' pattern"
    );
    Ok(())
}

#[test]
fn publish_classifies_auth_errors() -> anyhow::Result<()> {
    let src = read_source("xtask/src/tasks/publish.rs")?;
    assert!(
        src.contains("not logged in"),
        "should detect 'not logged in' auth error"
    );
    assert!(
        src.contains("unauthorized"),
        "should detect 'unauthorized' auth error"
    );
    Ok(())
}

#[test]
fn publish_classifies_propagation_delay() -> anyhow::Result<()> {
    let src = read_source("xtask/src/tasks/publish.rs")?;
    assert!(
        src.contains("no matching package named"),
        "should detect propagation delay via 'no matching package named'"
    );
    assert!(
        src.contains("failed to select a version"),
        "should detect propagation delay via version selection failure"
    );
    Ok(())
}

#[test]
fn publish_classifies_network_errors() -> anyhow::Result<()> {
    let src = read_source("xtask/src/tasks/publish.rs")?;
    for pattern in &["network", "connection", "timeout", "timed out"] {
        assert!(
            src.contains(pattern),
            "should detect network error pattern: {pattern}"
        );
    }
    Ok(())
}

#[test]
fn publish_reconstruct_command_includes_scope_filters() -> anyhow::Result<()> {
    // The reconstruct function should preserve --crates, --exclude, --from flags.
    let src = read_source("xtask/src/tasks/publish.rs")?;
    assert!(
        src.contains("reconstruct_publish_command"),
        "should have reconstruct_publish_command helper"
    );
    // Verify it handles all scope filters
    for flag in &["--crates", "--exclude", "--from"] {
        assert!(
            src.contains(flag),
            "reconstruct_publish_command should handle {flag}"
        );
    }
    Ok(())
}

#[test]
fn publish_plan_with_crates_filter() -> std::io::Result<()> {
    // --crates with a known crate should succeed and include transitive deps.
    let (stdout, stderr, success) = run_xtask(&["publish", "--plan", "--crates", "tokmd-types"])?;
    assert!(
        success,
        "publish --plan --crates tokmd-types should succeed. stderr: {stderr}"
    );
    let order = parse_publish_order(&stdout);
    assert!(
        order.iter().any(|n| n == "tokmd-types"),
        "filtered plan should include tokmd-types"
    );
    // Should NOT include unrelated crates
    assert!(
        !order.iter().any(|n| n == "tokmd"),
        "filtered plan should not include the CLI binary"
    );
    Ok(())
}

#[test]
fn publish_plan_with_nonexistent_crate_fails() -> std::io::Result<()> {
    let (_, stderr, success) =
        run_xtask(&["publish", "--plan", "--crates", "nonexistent-crate-xyz"])?;
    assert!(!success, "plan with nonexistent crate should fail");
    assert!(
        stderr.contains("nonexistent-crate-xyz"),
        "error should mention the bad crate name: {stderr}"
    );
    Ok(())
}

// ===========================================================================
// 3. Docs: marker and task structure
// ===========================================================================

#[test]
fn docs_task_markers_list_covers_all_subcommands() -> anyhow::Result<()> {
    // The docs task has a `markers` array that should include every major
    // CLI subcommand to keep reference-cli.md in sync.
    let src = read_source("xtask/src/tasks/docs.rs")?;
    let required = [
        "lang",
        "module",
        "export",
        "run",
        "analyze",
        "badge",
        "diff",
        "context",
        "cockpit",
        "gate",
        "completions",
    ];
    for cmd in &required {
        assert!(
            src.contains(&format!("\"{cmd}\"")),
            "docs task markers should include \"{cmd}\""
        );
    }
    Ok(())
}

#[test]
fn docs_check_and_update_cannot_repair_the_workspace_lock() -> Result<()> {
    use std::fs;

    // Invoke the built xtask directly so the development alias cannot
    // mask an unlocked Cargo subprocess. No dependency or network needed.
    for stale in [false, true] {
        for flag in ["--check", "--update"] {
            let tmp = tempfile::tempdir()?;
            let root = tmp.path();
            fs::create_dir(root.join("src"))?;
            fs::create_dir(root.join("docs"))?;
            fs::write(
                root.join("Cargo.toml"),
                r#"[workspace]
[package]
name = "tokmd"
version = "1.0.0"
edition = "2021"
"#,
            )?;
            fs::write(root.join("src/main.rs"), "fn main() {}")?;
            let reference = root.join("docs/reference-cli.md");
            let bytes = fs::read(workspace_root().join("docs/reference-cli.md"))?;
            fs::write(&reference, &bytes)?;
            let lock = root.join("Cargo.lock");
            let old = b"version = 3\n\n[[package]]\nname = \"tokmd\"\nversion = \"0.9.0\"\n";
            if stale {
                fs::write(&lock, old)?;
            }
            let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
                .args(["docs", flag])
                .current_dir(root)
                .env("CARGO_NET_OFFLINE", "true")
                .env("CARGO_TARGET_DIR", root.join("target"))
                .output()?;
            let err = String::from_utf8_lossy(&result.stderr);
            ensure!(
                !result.status.success(),
                "{flag} succeeded with stale={stale}"
            );
            if stale {
                ensure!(fs::read(lock)? == old, "{flag} changed the lock");
            } else {
                ensure!(!lock.try_exists()?, "{flag} created a lock");
            }
            ensure!(fs::read(reference)? == bytes, "{flag} changed the docs");
            ensure!(
                err.contains("tokmd --help failed") && err.contains("--locked"),
                "expected lock failure for {flag}, stale={stale}: {err}"
            );
        }
    }
    Ok(())
}

#[test]
fn docs_task_uses_cargo_run_for_help() -> anyhow::Result<()> {
    // Verify docs task invokes `cargo run -p tokmd` (not the binary directly)
    // so it works without a pre-built binary.
    let src = read_source("xtask/src/tasks/docs.rs")?;
    assert!(
        src.contains(r#""cargo""#) && src.contains(r#""-p""#) && src.contains(r#""tokmd""#),
        "docs task should invoke cargo run -p tokmd for --help output"
    );
    Ok(())
}

#[test]
fn docs_no_flags_does_not_fail() -> std::io::Result<()> {
    // Running `cargo xtask docs` (no --check, no --update) should succeed.
    let (stdout, stderr, success) = run_xtask(&["docs"])?;
    assert!(
        success,
        "docs without flags should not error. stderr: {stderr}"
    );
    assert!(
        stdout.contains("up to date") || stdout.contains("Updated"),
        "should report status: {stdout}"
    );
    Ok(())
}

// ===========================================================================
// 4. Gate: step structure and check-mode semantics
// ===========================================================================

#[test]
fn gate_steps_include_fmt_check_clippy_test() -> anyhow::Result<()> {
    // Verify the STEPS constant covers the four critical pipeline stages.
    let src = read_source("xtask/src/tasks/gate.rs")?;
    for label in &["fmt", "check", "clippy", "test"] {
        assert!(
            src.contains(label),
            "gate STEPS should include a '{label}' step"
        );
    }
    Ok(())
}

#[test]
fn gate_fmt_step_has_check_mode_variant() -> anyhow::Result<()> {
    // The fmt step should have a check_args variant that adds `--check`.
    let src = read_source("xtask/src/tasks/gate.rs")?;
    assert!(
        src.contains("check_args: Some"),
        "at least one step should have a check_args variant"
    );
    assert!(
        src.contains("\"--check\""),
        "check_args should include --check flag"
    );
    Ok(())
}

#[test]
fn gate_excludes_tokmd_python() -> anyhow::Result<()> {
    // tokmd-python requires PyO3/maturin and should be excluded from gate checks.
    let src = read_source("xtask/src/tasks/gate.rs")?;
    assert!(
        src.contains("tokmd-python"),
        "gate steps should exclude tokmd-python"
    );
    Ok(())
}

#[test]
fn gate_excludes_xtask_from_compile_only_step() -> anyhow::Result<()> {
    let src = read_source("xtask/src/tasks/gate.rs")?;
    assert!(
        src.contains("\"xtask\""),
        "gate compile-only step should exclude xtask to avoid self-rebuild conflicts"
    );
    Ok(())
}

#[test]
fn gate_reports_pass_fail_count() -> anyhow::Result<()> {
    // The gate runner should print a summary like "gate result: N/M steps passed".
    let src = read_source("xtask/src/tasks/gate.rs")?;
    assert!(
        src.contains("gate result:"),
        "gate should print 'gate result:' summary"
    );
    Ok(())
}

#[test]
fn gate_check_flag_exists_in_cli() -> anyhow::Result<()> {
    let src = read_source("xtask/src/cli.rs")?;
    // GateArgs should have a --check flag
    assert!(
        src.contains("pub check: bool") || src.contains("check:"),
        "GateArgs should have a check flag"
    );
    Ok(())
}

#[test]
fn gate_runtime_guard_allows_curated_jules_provenance() -> anyhow::Result<()> {
    let src = read_source("xtask/src/tasks/gate.rs")?;
    assert!(
        !src.contains("\".jules/runs\""),
        "gate should not blanket-block intentional .jules/runs provenance"
    );
    assert!(
        src.contains("Curated `.jules/deps/**` history is allowed"),
        "gate should document the curated .jules/deps allowance"
    );
    Ok(())
}

// ===========================================================================
// 5. Bump: version logic edge cases
// ===========================================================================

#[test]
fn bump_same_version_is_noop() -> std::io::Result<()> {
    // The xtask package inherits workspace.package.version.
    let current_version = env!("CARGO_PKG_VERSION");
    let (stdout, _, success) = run_xtask(&["bump", current_version, "--dry-run"])?;
    assert!(success, "bumping to same version should succeed");
    assert!(
        stdout.contains("Nothing to do") || stdout.contains("already"),
        "same-version bump should be a no-op: {stdout}"
    );
    Ok(())
}

#[test]
fn bump_same_version_checks_explicit_schema_requests() -> Result<()> {
    let current = tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION;
    let request = |schema: &str| {
        run_xtask(&[
            "bump",
            env!("CARGO_PKG_VERSION"),
            "--dry-run",
            "--schema",
            schema,
        ])
    };
    let matching = format!("ANALYSIS_SCHEMA_VERSION={current}");
    let (output, _, ok) = request(&matching)?;
    ensure!(
        ok && output.contains("Nothing to do"),
        "matching retry must be a no-op"
    );
    let mismatch = format!("ANALYSIS_SCHEMA_VERSION={}", current ^ 1);
    for (input, reason) in [
        (mismatch, "schema change is pending"),
        (
            "UNKNOWN_SCHEMA_VERSION=1".to_owned(),
            "Unknown schema constant",
        ),
        (format!("{matching},{matching}"), "Duplicate schema request"),
    ] {
        let (stdout, stderr, success) = request(&input)?;
        ensure!(
            !success && stderr.contains(reason) && !stdout.contains("Nothing to do"),
            "unexpected retry result for {input}: {stdout} {stderr}"
        );
    }
    Ok(())
}

#[test]
fn bump_schema_invalid_format_rejected() -> std::io::Result<()> {
    // Schema bump without '=' separator should fail.
    let (_, stderr, success) =
        run_xtask(&["bump", "1.0.0", "--dry-run", "--schema", "SCHEMA_VERSION"])?;
    assert!(!success, "schema without = should fail");
    assert!(
        stderr.contains("NAME=VERSION") || stderr.contains("format"),
        "should explain required format: {stderr}"
    );
    Ok(())
}

#[test]
fn bump_schema_non_numeric_version_rejected() -> std::io::Result<()> {
    let (_, stderr, success) = run_xtask(&[
        "bump",
        "1.0.0",
        "--dry-run",
        "--schema",
        "SCHEMA_VERSION=abc",
    ])?;
    assert!(!success, "non-numeric schema version should fail");
    assert!(
        stderr.contains("Invalid") || stderr.contains("abc"),
        "should report parsing failure: {stderr}"
    );
    Ok(())
}

#[test]
fn bump_workspace_dep_update_targets_tokmd_prefix() -> Result<()> {
    let source = read_source("Cargo.toml")?;
    let root: toml::Table = toml::from_str(&source)?;
    let dependencies = root
        .get("workspace")
        .and_then(|v| v.get("dependencies"))
        .and_then(toml::Value::as_table)
        .context("missing workspace.dependencies")?;
    let mut expected = dependencies
        .iter()
        .filter(|(name, dep)| {
            let package = dep
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(name);
            (package == "tokmd" || package.starts_with("tokmd-")) && dep.get("version").is_some()
        })
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    let (stdout, stderr, success) = run_xtask(&["bump", "99.99.99", "--dry-run"])?;
    ensure!(success, "could not preview the workspace update: {stderr}");
    let mut actual = stdout
        .lines()
        .filter_map(|s| s.trim_start().strip_prefix("- Cargo.toml: "))
        .filter_map(|s| s.split_once(" version = ").map(|(name, _)| name))
        .collect::<Vec<_>>();
    expected.sort_unstable();
    actual.sort_unstable();
    assert!(expected.contains(&"tokmd-core"));
    assert_eq!(actual, expected);
    assert_eq!(read_source("Cargo.toml")?, source);
    Ok(())
}

// ===========================================================================
// 6. Task registration: all Commands variants are wired up
// ===========================================================================

#[test]
fn all_commands_dispatched_in_main() -> anyhow::Result<()> {
    // Every Commands variant from cli.rs should be matched in main.rs.
    let cli_src = read_source("xtask/src/cli.rs")?;
    let main_src = read_source("xtask/src/main.rs")?;

    // Extract variant names from the Commands enum
    let mut variants = Vec::new();
    let mut in_enum = false;
    for line in cli_src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("pub enum Commands") {
            in_enum = true;
            continue;
        }
        if in_enum && trimmed == "}" {
            break;
        }
        if in_enum {
            // Lines like "    Bump(BumpArgs)," or "    /// doc comment"
            if let Some(name) = trimmed.strip_suffix(')').or(Some(trimmed)) {
                let name = name.split('(').next().unwrap_or("").trim();
                if !name.is_empty() && !name.starts_with("//") && !name.starts_with('#') {
                    variants.push(name.trim_end_matches(',').to_string());
                }
            }
        }
    }

    assert!(
        variants.len() >= 5,
        "should find at least 5 command variants, found: {variants:?}"
    );

    for variant in &variants {
        assert!(
            main_src.contains(variant),
            "Command variant {variant} should be dispatched in main.rs"
        );
    }
    Ok(())
}

#[test]
fn all_task_modules_declared_in_mod_rs() -> anyhow::Result<()> {
    let mod_src = read_source("xtask/src/tasks/mod.rs")?;
    let expected_modules = [
        "boundaries_check",
        "bump",
        "cockpit",
        "docs",
        "gate",
        "lint_fix",
        "publish",
        "sccache",
        "trim_target",
        "workspace",
    ];
    for module in &expected_modules {
        assert!(
            mod_src.contains(&format!("pub mod {module}")),
            "tasks/mod.rs should declare pub mod {module}"
        );
    }
    Ok(())
}

// ===========================================================================
// 7. Crate ordering: fine-grained dependency constraints
// ===========================================================================

fn publish_positions(
    (stdout, stderr, success): (String, String, bool),
) -> Result<BTreeMap<String, usize>> {
    ensure!(success, "publish --plan failed: {stderr}");
    let mut pos = BTreeMap::new();
    for (index, name) in parse_publish_order(&stdout).into_iter().enumerate() {
        ensure!(
            pos.insert(name.clone(), index).is_none(),
            "duplicate crate {name}"
        );
    }
    ensure!(!pos.is_empty(), "missing publish order in {stdout}");
    Ok(pos)
}

fn require_predecessor(pos: &BTreeMap<String, usize>, dep: &str, name: &str) -> Result<()> {
    let before = pos
        .get(dep)
        .with_context(|| format!("missing dependency {dep}"))?;
    let after = pos
        .get(name)
        .with_context(|| format!("missing dependent {name}"))?;
    ensure!(
        before < after,
        "{dep} (pos {before}) must precede {name} (pos {after})"
    );
    Ok(())
}

#[test]
fn publish_order_envelope_before_sensor() -> Result<()> {
    let pos = publish_positions(run_xtask(&["publish", "--plan"])?)?;
    require_predecessor(&pos, "tokmd-envelope", "tokmd-sensor")
}

#[test]
fn publish_order_analysis_deps_before_analysis() -> Result<()> {
    let cargo_toml = workspace_root().join("crates/tokmd-analysis/Cargo.toml");
    let content = std::fs::read_to_string(cargo_toml)?;
    let table: toml::Table = toml::from_str(&content)?;
    let deps = table
        .get("dependencies")
        .and_then(toml::Value::as_table)
        .context("tokmd-analysis dependencies")?;
    let pos = publish_positions(run_xtask(&["publish", "--plan"])?)?;
    let mut checked = 0;
    for dep in deps.keys().filter(|name| name.starts_with("tokmd-")) {
        require_predecessor(&pos, dep, "tokmd-analysis")?;
        checked += 1;
    }
    ensure!(
        checked > 0,
        "expected workspace dependencies for tokmd-analysis"
    );
    Ok(())
}

#[test]
fn publish_order_retired_config_before_core_if_present() -> Result<()> {
    let pos = publish_positions(run_xtask(&["publish", "--plan"])?)?;
    ensure!(pos.contains_key("tokmd-core"), "missing tokmd-core");
    if pos.contains_key("tokmd-config") {
        require_predecessor(&pos, "tokmd-config", "tokmd-core")?;
    }
    Ok(())
}

#[test]
fn publish_order_rejects_failed_incomplete_or_reversed_plans() -> Result<()> {
    let plan = "Publish order (2 crates):\n1. tokmd-types\n2. tokmd-analysis\n";
    assert!(publish_positions((plan.into(), "interrupted".into(), false)).is_err());
    assert!(publish_positions((String::new(), String::new(), true)).is_err());
    let duplicate = plan.replace("tokmd-analysis", "tokmd-types");
    assert!(publish_positions((duplicate, String::new(), true)).is_err());
    let pos = publish_positions((plan.into(), String::new(), true))?;
    require_predecessor(&pos, "tokmd-types", "tokmd-analysis")?;
    assert!(require_predecessor(&pos, "tokmd-scan", "tokmd-analysis").is_err());
    assert!(require_predecessor(&pos, "tokmd-types", "tokmd-core").is_err());
    assert!(require_predecessor(&pos, "tokmd-analysis", "tokmd-types").is_err());
    Ok(())
}

// ===========================================================================
// 8. Error handling: invalid arguments
// ===========================================================================

#[test]
fn publish_plan_invalid_exclude_dependency_fails() -> std::io::Result<()> {
    // Excluding tokmd-types should fail because many crates depend on it.
    let (_, stderr, success) = run_xtask(&["publish", "--plan", "--exclude", "tokmd-types"])?;
    assert!(
        !success,
        "excluding a critical dep (tokmd-types) should fail"
    );
    assert!(
        stderr.contains("Cannot exclude") || stderr.contains("depends on"),
        "should explain the dependency violation: {stderr}"
    );
    Ok(())
}

#[test]
fn publish_plan_invalid_from_crate_fails() -> std::io::Result<()> {
    // --from with a nonexistent crate should fail (tested on non-plan mode
    // which validates --from against the order).
    let (_, stderr, success) = run_xtask(&[
        "publish",
        "--dry-run",
        "--skip-checks",
        "--from",
        "nonexistent-crate",
    ])?;
    assert!(!success, "--from with nonexistent crate should fail");
    assert!(
        stderr.contains("nonexistent-crate") || stderr.contains("not found"),
        "should report the bad --from crate: {stderr}"
    );
    Ok(())
}

#[test]
fn lint_fix_help_shows_check_and_no_clippy() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["lint-fix", "--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success());
    assert!(
        stdout.contains("--check"),
        "lint-fix should have --check flag"
    );
    assert!(
        stdout.contains("--no-clippy"),
        "lint-fix should have --no-clippy flag"
    );
    Ok(())
}

#[test]
fn trim_target_help_shows_trim_flags() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["trim-target", "--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "trim-target --help should succeed");
    assert!(
        stdout.contains("--check"),
        "trim-target should have --check flag"
    );
    assert!(
        stdout.contains("--keep-pdb"),
        "trim-target should have --keep-pdb flag"
    );
    assert!(
        stdout.contains("--keep-incremental"),
        "trim-target should have --keep-incremental flag"
    );
    Ok(())
}

#[test]
fn sccache_help_shows_wrapper_flags() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["sccache", "--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "sccache --help should succeed");
    for flag in &[
        "--check",
        "--stats",
        "--stop",
        "--keep-incremental",
        "--basedir",
    ] {
        assert!(stdout.contains(flag), "sccache help should mention {flag}");
    }
    Ok(())
}

#[test]
fn sccache_task_sets_wrapper_and_incremental_policy() -> anyhow::Result<()> {
    let src = read_source("xtask/src/tasks/sccache.rs")?;
    assert!(
        src.contains("RUSTC_WRAPPER"),
        "sccache task should set RUSTC_WRAPPER"
    );
    assert!(
        src.contains("CARGO_INCREMENTAL"),
        "sccache task should manage incremental policy"
    );
    assert!(
        src.contains("SCCACHE_SERVER_PORT"),
        "sccache task should isolate the repo-native server port"
    );
    assert!(
        src.contains("SCCACHE_BASEDIRS"),
        "sccache task should propagate basedir normalization"
    );
    assert!(
        src.contains("cargo with-sccache test"),
        "sccache check output should document the repo-native opt-in path"
    );
    Ok(())
}

#[test]
fn cockpit_help_shows_base_head_format() -> std::io::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(["cockpit", "--help"])
        .current_dir(workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success());
    assert!(stdout.contains("--base"), "cockpit should have --base flag");
    assert!(stdout.contains("--head"), "cockpit should have --head flag");
    assert!(
        stdout.contains("--format"),
        "cockpit should have --format flag"
    );
    Ok(())
}
