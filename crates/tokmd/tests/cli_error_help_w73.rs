#![cfg(feature = "analysis")]

//! W73 – CLI error handling and help output tests (~30 tests).
//!
//! Validates that:
//! - Invalid flags / formats / missing args produce clear errors
//! - Every subcommand exposes its expected flags in `--help`
//! - `--version` / `-V` emit the Cargo.toml version string

mod common;

use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// =========================================================================
// 1. Error cases
// =========================================================================

#[test]
fn error_lang_invalid_format() {
    tokmd_cmd()
        .args(["lang", "--format", "invalid_format"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn error_unknown_flag() {
    tokmd_cmd().arg("--unknown-flag").assert().failure().stderr(
        predicate::str::contains("unexpected argument").or(predicate::str::contains("error")),
    );
}

#[test]
fn error_export_nonexistent_path() {
    tokmd_cmd()
        .args(["export", "--format", "json", "--path", "/nonexistent_w73"])
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

#[test]
fn error_diff_no_args() {
    tokmd_cmd().arg("diff").assert().failure().stderr(
        predicate::str::contains("Provide either two positional refs")
            .or(predicate::str::contains("--from"))
            .or(predicate::str::contains("error")),
    );
}

#[test]
fn error_gate_nonexistent_policy() {
    tokmd_cmd()
        .args(["gate", "--policy", "nonexistent_w73.toml"])
        .assert()
        .failure()
        .stderr(predicate::str::is_empty().not());
}

#[test]
fn error_module_invalid_format() {
    tokmd_cmd()
        .args(["module", "--format", "nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn error_analyze_invalid_preset() {
    tokmd_cmd()
        .args(["analyze", "--preset", "bogus_preset"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn error_missing_gate_baseline_has_file_guidance_and_recovers() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("tokmd.toml");
    std::fs::write(&config, "")?;
    std::fs::write(dir.path().join("current.json"), r#"{"metric": 100}"#)?;
    std::fs::write(dir.path().join("policy.toml"), "rules = []\n")?;

    let mut command = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command
        .current_dir(dir.path())
        .env("TOKMD_CONFIG", &config)
        .args([
            "gate",
            "current.json",
            "--policy",
            "policy.toml",
            "--baseline",
            "missing-baseline",
            "--format",
            "json",
        ]);
    command
        .assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains(
            "Failed to read baseline from missing-baseline",
        ))
        .stderr(predicate::str::contains(
            "Verify the input path exists and is readable.",
        ))
        .stderr(predicate::str::contains("Use an absolute path"))
        .stderr(predicate::str::contains("Run `tokmd --help`").not())
        .stderr(predicate::str::contains("Unrecognized subcommand").not());

    std::fs::write(dir.path().join("missing-baseline"), r#"{"metric": 100}"#)?;
    command
        .assert()
        .success()
        .stdout(predicate::str::contains("\"passed\": true"));
    Ok(())
}

#[test]
fn error_missing_badge_output_directory_has_output_guidance_and_recovers() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("tokmd.toml");
    std::fs::write(&config, "")?;
    std::fs::write(dir.path().join("main.rs"), "fn main() {}\n")?;
    let output_dir = dir.path().join("missing-output");
    let output_path = output_dir.join("badge.svg");

    let mut command = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command
        .current_dir(dir.path())
        .env("TOKMD_CONFIG", &config)
        .args(["badge", ".", "--metric", "lines", "--no-git", "--output"])
        .arg(&output_path);
    command
        .assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("Failed to write badge to"))
        .stderr(predicate::str::contains(
            output_path.to_string_lossy().into_owned(),
        ))
        .stderr(predicate::str::contains(
            "Create the parent directory for the output path",
        ))
        .stderr(predicate::str::contains("input path exists").not())
        .stderr(predicate::str::contains("Use an absolute path").not())
        .stderr(predicate::str::contains("Run `tokmd --help`").not());

    std::fs::create_dir(&output_dir)?;
    command
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
    anyhow::ensure!(std::fs::read_to_string(output_path)?.contains("<svg"));
    Ok(())
}

// =========================================================================
// 2. Help output - root
// =========================================================================

#[test]
fn help_root_contains_subcommands() {
    let assert = tokmd_cmd().arg("--help").assert().success();

    let stdout = String::from_utf8_lossy(&assert.get_output().stdout);

    for subcmd in &[
        "lang",
        "module",
        "export",
        "analyze",
        "badge",
        "diff",
        "context",
        "gate",
        "handoff",
        "completions",
        "run",
        "init",
    ] {
        assert!(
            stdout.contains(subcmd),
            "root --help missing subcommand `{subcmd}`"
        );
    }
}

#[test]
fn help_root_mentions_version_flag() {
    tokmd_cmd()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("--version").or(predicate::str::contains("-V")));
}

#[test]
fn help_config_mode_points_to_tokmd_config_for_file_paths() {
    let assert = tokmd_cmd().arg("--help").assert().success();
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout);
    let config_help = stdout
        .split("--config <MODE>")
        .nth(1)
        .unwrap_or_default()
        .split("--hidden")
        .next()
        .unwrap_or_default();

    assert!(config_help.contains("tokei.toml"), "{config_help}");
    assert!(
        config_help.contains("Ignore scan config files"),
        "{config_help}"
    );
    assert!(
        config_help.contains("discovered separately"),
        "{config_help}"
    );
    assert!(config_help.contains("TOKMD_CONFIG"), "{config_help}");
    assert!(config_help.contains("tokmd.toml"), "{config_help}");
}

// =========================================================================
// 2. Help output – subcommands
// =========================================================================

#[test]
fn help_lang_mentions_format_and_children() {
    tokmd_cmd()
        .args(["lang", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--format").and(predicate::str::contains("--children")));
}

#[test]
fn help_lang_mentions_practical_examples() {
    tokmd_cmd()
        .args(["lang", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd lang --top 10 --files"))
                .and(predicate::str::contains("tokmd lang crates --format json")),
        );
}

#[test]
fn help_module_mentions_depth_and_format() {
    tokmd_cmd()
        .args(["module", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("--module-depth")
                .or(predicate::str::contains("--depth"))
                .and(predicate::str::contains("--format")),
        );
}

#[test]
fn help_export_mentions_format_variants() {
    let assert = tokmd_cmd().args(["export", "--help"]).assert().success();

    let stdout = String::from_utf8_lossy(&assert.get_output().stdout);

    assert!(
        stdout.contains("--format"),
        "export --help missing --format"
    );
    // At least two of the three well-known export formats should appear
    let hits = ["jsonl", "csv", "json"]
        .iter()
        .filter(|f| stdout.contains(**f))
        .count();
    assert!(
        hits >= 2,
        "export --help should mention at least 2 of jsonl/csv/json, found {hits}"
    );
}

#[test]
fn help_analyze_mentions_preset() {
    tokmd_cmd()
        .args(["analyze", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--preset"));
}

#[test]
fn help_analyze_mentions_practical_examples() {
    tokmd_cmd()
        .args(["analyze", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("tokmd analyze")
                .and(predicate::str::contains("--preset risk"))
                .and(predicate::str::contains("--output-dir")),
        );
}

#[test]
fn help_context_mentions_mode_and_budget() {
    tokmd_cmd()
        .args(["context", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--mode").and(predicate::str::contains("--budget")));
}

#[test]
fn help_context_mentions_practical_examples() {
    tokmd_cmd()
        .args(["context", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("tokmd context")
                .and(predicate::str::contains("--mode bundle"))
                .and(predicate::str::contains("--strategy spread")),
        );
}

#[test]
fn help_handoff_mentions_preset() {
    tokmd_cmd()
        .args(["handoff", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--preset"));
}

#[test]
fn help_handoff_mentions_practical_examples() {
    tokmd_cmd()
        .args(["handoff", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd handoff"))
                .and(predicate::str::contains("--review-packet-dir"))
                .and(predicate::str::contains("--proof-route")),
        );
}

#[test]
fn help_completions_mentions_shell_types() {
    let assert = tokmd_cmd()
        .args(["completions", "--help"])
        .assert()
        .success();

    let stdout = String::from_utf8_lossy(&assert.get_output().stdout);

    for shell in &["bash", "zsh", "fish", "powershell", "elvish"] {
        assert!(
            stdout.to_lowercase().contains(shell),
            "completions --help missing shell type `{shell}`"
        );
    }
}

#[test]
fn help_diff_mentions_from_and_to() {
    tokmd_cmd()
        .args(["diff", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--from").and(predicate::str::contains("--to")));
}

#[test]
fn help_diff_mentions_practical_examples() {
    tokmd_cmd()
        .args(["diff", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd diff --from main --to HEAD"))
                .and(predicate::str::contains(
                    "tokmd diff base.json current.json --format json",
                )),
        );
}

#[test]
fn help_gate_mentions_policy() {
    let assert = tokmd_cmd().args(["gate", "--help"]).assert().success();

    let stdout = String::from_utf8_lossy(&assert.get_output().stdout);
    assert!(
        stdout.contains("[INPUT]"),
        "gate help should show positional INPUT"
    );
    assert!(
        stdout.contains("--policy"),
        "gate help should mention --policy"
    );
    assert!(
        !stdout.contains("--receipt"),
        "gate help should not advertise retired --receipt flag"
    );
    assert!(
        !stdout.contains("--validate"),
        "gate help should not advertise nonexistent --validate flag"
    );
}

#[test]
fn help_gate_mentions_practical_examples() {
    tokmd_cmd()
        .args(["gate", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains(
                    "tokmd gate analysis.json --policy tokmd-gate.toml",
                ))
                .and(predicate::str::contains(
                    "tokmd gate . --preset health --policy tokmd-gate.toml --format json",
                )),
        );
}

#[test]
fn help_badge_exists() {
    tokmd_cmd()
        .args(["badge", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_badge_mentions_practical_examples() {
    tokmd_cmd()
        .args(["badge", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd badge --metric lines"))
                .and(predicate::str::contains(
                    "tokmd badge --metric hotspot --preset risk --output badge.svg",
                )),
        );
}

#[test]
fn help_run_exists() {
    tokmd_cmd()
        .args(["run", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_init_exists() {
    tokmd_cmd()
        .args(["init", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_check_ignore_exists() {
    tokmd_cmd()
        .args(["check-ignore", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_tools_exists() {
    tokmd_cmd()
        .args(["tools", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_tools_mentions_practical_examples() {
    tokmd_cmd()
        .args(["tools", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains(
                    "tokmd tools --format openai --pretty",
                ))
                .and(predicate::str::contains("tokmd tools --format anthropic")),
        );
}

#[test]
fn help_cockpit_exists() {
    tokmd_cmd()
        .args(["cockpit", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_cockpit_mentions_practical_examples() {
    tokmd_cmd()
        .args(["cockpit", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd cockpit"))
                .and(predicate::str::contains("--review-packet-dir")),
        );
}

#[test]
fn help_sensor_exists() {
    tokmd_cmd()
        .args(["sensor", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_sensor_mentions_practical_examples() {
    tokmd_cmd()
        .args(["sensor", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains(
                    "tokmd sensor --base main --head HEAD",
                ))
                .and(predicate::str::contains(
                    "tokmd sensor --format md --output report.md",
                )),
        );
}

#[test]
fn help_baseline_exists() {
    tokmd_cmd()
        .args(["baseline", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn help_baseline_mentions_practical_examples() {
    tokmd_cmd()
        .args(["baseline", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd baseline"))
                .and(predicate::str::contains(
                    "tokmd baseline crates --output .tokmd/baseline.json --force",
                )),
        );
}

// =========================================================================
// 3. Version output
// =========================================================================

#[test]
fn version_long_flag_matches_cargo() {
    let version = env!("CARGO_PKG_VERSION");
    tokmd_cmd()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains(version));
}

#[test]
fn version_short_flag_matches_cargo() {
    let version = env!("CARGO_PKG_VERSION");
    tokmd_cmd()
        .arg("-V")
        .assert()
        .success()
        .stdout(predicate::str::contains(version));
}

#[test]
fn version_long_and_short_agree() -> anyhow::Result<()> {
    let long = tokmd_cmd().arg("--version").output().context("--version")?;
    assert!(long.status.success(), "command failed: {long:?}");
    let short = tokmd_cmd().arg("-V").output().context("-V")?;
    assert!(short.status.success(), "command failed: {short:?}");
    assert!(!long.stdout.is_empty(), "missing --version output");
    assert_eq!(long.stdout, short.stdout, "--version and -V should agree");

    Ok(())
}

#[test]
fn error_completions_invalid_shell() {
    tokmd_cmd()
        .args(["completions", "invalid_shell"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}

#[test]
fn help_module_mentions_practical_examples() {
    tokmd_cmd()
        .args(["module", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd module --depth 3 --top 10"))
                .and(predicate::str::contains(
                    "tokmd module crates --format json",
                )),
        );
}

#[test]
fn help_run_mentions_practical_examples() {
    tokmd_cmd()
        .args(["run", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd run --name baseline"))
                .and(predicate::str::contains(
                    "tokmd run crates --analysis health --output-dir .runs/tokmd",
                )),
        );
}

#[test]
fn help_init_mentions_practical_examples() {
    tokmd_cmd()
        .args(["init", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains("tokmd init --template rust"))
                .and(predicate::str::contains(
                    "tokmd init --non-interactive --template node --force",
                )),
        );
}

#[test]
fn help_export_mentions_practical_examples() {
    tokmd_cmd()
        .args(["export", "--help"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("Examples:")
                .and(predicate::str::contains(
                    "tokmd export --format csv --output inventory.csv",
                ))
                .and(predicate::str::contains(
                    "tokmd export crates --min-code 10 --redact paths",
                )),
        );
}
