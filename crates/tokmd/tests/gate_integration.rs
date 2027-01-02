#![cfg(feature = "analysis")]

//! Integration tests for the `tokmd gate` command.

use anyhow::Context;
use assert_cmd::Command;
use assert_cmd::cargo::cargo_bin_cmd;
use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

fn tokmd() -> Command {
    let mut cmd: Command = cargo_bin_cmd!("tokmd");
    // Let each test select a file or exercise discovery within its fixture.
    cmd.env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR");
    cmd
}

/// Create a test receipt JSON file.
fn create_test_receipt(dir: &TempDir) -> anyhow::Result<std::path::PathBuf> {
    let receipt = serde_json::json!({
        "schema_version": 2,
        "derived": {
            "totals": {
                "tokens": 100000,
                "code": 5000,
                "files": 50
            },
            "doc_density": {
                "total": {
                    "ratio": 0.15
                }
            }
        },
        "license": {
            "effective": "MIT"
        }
    });

    let path = dir.path().join("receipt.json");
    fs::write(&path, serde_json::to_string_pretty(&receipt)?)?;
    Ok(path)
}

/// Create a passing policy file.
fn create_passing_policy(dir: &TempDir) -> anyhow::Result<std::path::PathBuf> {
    let policy = r#"
fail_fast = false

[[rules]]
name = "max_tokens"
pointer = "/derived/totals/tokens"
op = "lte"
value = 500000
level = "error"
message = "Codebase exceeds token budget"

[[rules]]
name = "min_code"
pointer = "/derived/totals/code"
op = "gte"
value = 100
level = "error"
"#;

    let path = dir.path().join("policy.toml");
    fs::write(&path, policy)?;
    Ok(path)
}

/// Create a failing policy file.
fn create_failing_policy(dir: &TempDir) -> anyhow::Result<std::path::PathBuf> {
    let policy = r#"
fail_fast = false

[[rules]]
name = "max_tokens"
pointer = "/derived/totals/tokens"
op = "lte"
value = 1000
level = "error"
message = "Token budget exceeded"
"#;

    let path = dir.path().join("policy.toml");
    fs::write(&path, policy)?;
    Ok(path)
}

#[test]
fn test_gate_requires_policy() {
    // Given: No policy or ratchet rules specified
    // When: User runs `tokmd gate` without --policy or --ratchet-config
    // Then: Command should fail with error message about missing policy
    tokmd()
        .args(["gate"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "No policy or ratchet rules specified",
        ));
}

#[test]
fn test_gate_passing_policy() -> anyhow::Result<()> {
    // Given: A receipt with 100000 tokens and a policy allowing up to 500000 tokens
    // When: User runs `tokmd gate receipt.json --policy policy.toml`
    // Then: Gate should pass and output should contain "PASSED"
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;
    let policy = create_passing_policy(&dir)?;

    tokmd()
        .args([
            "gate",
            receipt.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy.to_str().context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("PASSED"));

    Ok(())
}

#[test]
fn test_gate_failing_policy() -> anyhow::Result<()> {
    // Given: A receipt with 100000 tokens and a policy allowing only 1000 tokens
    // When: User runs `tokmd gate receipt.json --policy policy.toml`
    // Then: Gate should fail with exit code 1 and output should contain "FAILED"
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;
    let policy = create_failing_policy(&dir)?;

    tokmd()
        .args([
            "gate",
            receipt.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy.to_str().context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("FAILED"));

    Ok(())
}

#[test]
fn test_gate_json_output() -> anyhow::Result<()> {
    // Given: A receipt and a passing policy
    // When: User runs `tokmd gate receipt.json --policy policy.toml --format json`
    // Then: Output should be valid JSON with passed, policy.rule_results, total_errors, total_warnings
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;
    let policy = create_passing_policy(&dir)?;

    let output = tokmd()
        .args([
            "gate",
            receipt.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy.to_str().context("expected a UTF-8 fixture path")?,
            "--format",
            "json",
        ])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value =
        serde_json::from_str(&stdout).context("Should be valid JSON")?;

    assert!(parsed.get("passed").is_some());
    // New structure has policy.rule_results instead of flat rule_results
    assert!(parsed.get("policy").is_some());
    assert!(parsed["policy"].get("rule_results").is_some());
    assert!(parsed.get("total_errors").is_some());
    assert!(parsed.get("total_warnings").is_some());

    Ok(())
}

#[test]
fn test_gate_invalid_policy_file() -> anyhow::Result<()> {
    // Given: A receipt and a non-existent policy file path
    // When: User runs `tokmd gate receipt.json --policy nonexistent.toml`
    // Then: Command should fail
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;
    let policy_path = dir.path().join("nonexistent.toml");

    tokmd()
        .args([
            "gate",
            receipt.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy_path
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .failure();

    Ok(())
}

#[test]
fn test_gate_operators() -> anyhow::Result<()> {
    // Given: A receipt and a policy testing various operators (gt, lt, eq, exists, in)
    // When: User runs `tokmd gate receipt.json --policy operators.toml`
    // Then: Gate should pass and output should contain "PASSED"
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;

    // Test various operators
    let policy = r#"
fail_fast = false

[[rules]]
name = "gt_test"
pointer = "/derived/totals/tokens"
op = "gt"
value = 50000
level = "error"

[[rules]]
name = "lt_test"
pointer = "/derived/totals/tokens"
op = "lt"
value = 500000
level = "error"

[[rules]]
name = "eq_test"
pointer = "/derived/totals/files"
op = "eq"
value = 50
level = "error"

[[rules]]
name = "exists_test"
pointer = "/license/effective"
op = "exists"
level = "error"

[[rules]]
name = "in_test"
pointer = "/license/effective"
op = "in"
values = ["MIT", "Apache-2.0", "BSD-3-Clause"]
level = "error"
"#;

    let policy_path = dir.path().join("operators.toml");
    fs::write(&policy_path, policy)?;

    tokmd()
        .args([
            "gate",
            receipt.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy_path
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("PASSED"));

    Ok(())
}

#[test]
fn test_gate_warn_level() -> anyhow::Result<()> {
    // Given: A receipt and a policy with only warn-level rules that fail
    // When: User runs `tokmd gate receipt.json --policy warn.toml --format json`
    // Then: Gate should pass (exit 0) because warnings don't fail the gate
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;

    // Policy with only warn-level rules that fail
    let policy = r#"
[[rules]]
name = "warn_test"
pointer = "/derived/totals/tokens"
op = "lte"
value = 1000
level = "warn"
message = "Token count high"
"#;

    let policy_path = dir.path().join("warn.toml");
    fs::write(&policy_path, policy)?;

    // Should pass (exit 0) because warnings don't fail the gate
    let output = tokmd()
        .args([
            "gate",
            receipt.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy_path
                .to_str()
                .context("expected a UTF-8 fixture path")?,
            "--format",
            "json",
        ])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success(), "Warnings should not cause failure");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;

    assert_eq!(parsed["passed"], true);
    // New structure uses total_warnings and total_errors
    assert_eq!(parsed["total_warnings"], 1);
    assert_eq!(parsed["total_errors"], 0);

    Ok(())
}

#[test]
fn test_gate_negate() -> anyhow::Result<()> {
    // Given: A receipt without a "/secrets" field and a policy checking it should not exist
    // When: User runs `tokmd gate receipt.json --policy negate.toml`
    // Then: Gate should pass because negate=true inverts the exists check
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;

    // Test negate - "secrets" should NOT exist
    let policy = r#"
[[rules]]
name = "no_secrets"
pointer = "/secrets"
op = "exists"
negate = true
level = "error"
"#;

    let policy_path = dir.path().join("negate.toml");
    fs::write(&policy_path, policy)?;

    tokmd()
        .args([
            "gate",
            receipt.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy_path
                .to_str()
                .context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .success();

    Ok(())
}

// =============================================================================
// Ratchet Tests
// =============================================================================

/// Create a baseline JSON file for ratchet tests.
fn create_test_baseline(dir: &TempDir) -> anyhow::Result<std::path::PathBuf> {
    let baseline = serde_json::json!({
        "baseline_version": 1,
        "generated_at": "1700000000:000000000",
        "metrics": {
            "total_code_lines": 5000,
            "total_files": 50,
            "avg_cyclomatic": 5.0,
            "max_cyclomatic": 20,
            "avg_cognitive": 3.0,
            "max_cognitive": 15,
            "avg_nesting_depth": 2.5,
            "max_nesting_depth": 6,
            "function_count": 100,
            "avg_function_length": 25.0
        },
        "files": [],
        "complexity": {
            "total_functions": 100,
            "avg_function_length": 25.0,
            "max_function_length": 150,
            "avg_cyclomatic": 5.0,
            "max_cyclomatic": 20,
            "avg_cognitive": 3.0,
            "max_cognitive": 15,
            "avg_nesting_depth": 2.5,
            "max_nesting_depth": 6,
            "high_risk_files": 5
        }
    });

    let path = dir.path().join("baseline.json");
    fs::write(&path, serde_json::to_string_pretty(&baseline)?)?;
    Ok(path)
}

/// Create a current receipt for ratchet tests (slight increase from baseline).
fn create_current_receipt_slight_increase(dir: &TempDir) -> anyhow::Result<std::path::PathBuf> {
    let receipt = serde_json::json!({
        "schema_version": 4,
        "complexity": {
            "total_functions": 105,
            "avg_function_length": 26.0,
            "max_function_length": 155,
            "avg_cyclomatic": 5.2,  // 4% increase (under 10% threshold)
            "max_cyclomatic": 21,
            "avg_cognitive": 3.1,
            "max_cognitive": 16,
            "avg_nesting_depth": 2.6,
            "max_nesting_depth": 6,
            "high_risk_files": 5
        },
        "derived": {
            "totals": {
                "tokens": 100000,
                "code": 5200,
                "files": 52
            }
        }
    });

    let path = dir.path().join("current.json");
    fs::write(&path, serde_json::to_string_pretty(&receipt)?)?;
    Ok(path)
}

/// Create a current receipt for ratchet tests (significant increase from baseline).
fn create_current_receipt_large_increase(dir: &TempDir) -> anyhow::Result<std::path::PathBuf> {
    let receipt = serde_json::json!({
        "schema_version": 4,
        "complexity": {
            "total_functions": 150,
            "avg_function_length": 35.0,
            "max_function_length": 200,
            "avg_cyclomatic": 7.5,  // 50% increase (over 10% threshold)
            "max_cyclomatic": 35,
            "avg_cognitive": 5.0,
            "max_cognitive": 25,
            "avg_nesting_depth": 4.0,
            "max_nesting_depth": 10,
            "high_risk_files": 12
        },
        "derived": {
            "totals": {
                "tokens": 150000,
                "code": 7500,
                "files": 75
            }
        }
    });

    let path = dir.path().join("current.json");
    fs::write(&path, serde_json::to_string_pretty(&receipt)?)?;
    Ok(path)
}

/// Create a ratchet config file.
fn create_ratchet_config(dir: &TempDir) -> anyhow::Result<std::path::PathBuf> {
    let config = r#"
fail_fast = false
allow_missing_baseline = false
allow_missing_current = false

[[rules]]
pointer = "/complexity/avg_cyclomatic"
max_increase_pct = 10.0
description = "Average cyclomatic complexity"
level = "error"

[[rules]]
pointer = "/complexity/max_cyclomatic"
max_value = 30.0
description = "Max cyclomatic complexity ceiling"
level = "error"
"#;

    let path = dir.path().join("ratchet.toml");
    fs::write(&path, config)?;
    Ok(path)
}

#[test]
fn test_gate_ratchet_passing() -> anyhow::Result<()> {
    // Given: A baseline and current receipt with slight complexity increase (under 10% threshold)
    // When: User runs `tokmd gate current.json --baseline baseline.json --ratchet-config ratchet.toml`
    // Then: Gate should pass and output should contain "PASSED" and "Ratchet Rules"
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_slight_increase(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    tokmd()
        .args([
            "gate",
            current.to_str().context("expected a UTF-8 fixture path")?,
            "--baseline",
            baseline.to_str().context("expected a UTF-8 fixture path")?,
            "--ratchet-config",
            ratchet.to_str().context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("PASSED"))
        .stdout(predicate::str::contains("Ratchet Rules"));

    Ok(())
}

#[test]
fn documented_ratchet_file_is_enforced() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let baseline = dir.path().join("baseline.json");
    let current = dir.path().join("current.json");
    let ratchet = dir.path().join("ratchet.toml");
    fs::write(&baseline, r#"{"complexity":{"avg_cyclomatic":2.0}}"#)?;
    fs::write(&current, r#"{"complexity":{"avg_cyclomatic":9.0}}"#)?;
    // The form documented for ratchet.toml in docs/reference-cli.md.
    fs::write(
        &ratchet,
        "[[gate.ratchet]]\npointer = \"/complexity/avg_cyclomatic\"\nmax_increase_pct = 0.0\n",
    )?;

    tokmd()
        .arg("gate")
        .arg(&current)
        .arg("--baseline")
        .arg(&baseline)
        .arg("--ratchet-config")
        .arg(&ratchet)
        .assert()
        .failure()
        .stdout(predicate::str::contains(
            "[FAIL] /complexity/avg_cyclomatic",
        ));
    Ok(())
}

#[test]
fn test_gate_ratchet_only_passes_without_policy() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_slight_increase(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    let output = tokmd()
        .args([
            "gate",
            current.to_string_lossy().as_ref(),
            "--baseline",
            baseline.to_string_lossy().as_ref(),
            "--ratchet-config",
            ratchet.to_string_lossy().as_ref(),
            "--format",
            "json",
        ])
        .output()?;

    assert!(
        output.status.success(),
        "passing ratchet-only gate failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let result: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(result["passed"], true);
    assert_eq!(result["total_errors"], 0);
    assert!(result["policy"].is_null());
    assert!(result["ratchet"].is_object());
    assert_eq!(result["ratchet"]["passed"], true);
    assert_eq!(result["ratchet"]["errors"], 0);

    Ok(())
}

#[test]
fn test_gate_ratchet_failing_percentage() -> anyhow::Result<()> {
    // Given: A baseline and current receipt with large complexity increase (over 10% threshold)
    // When: User runs `tokmd gate current.json --baseline baseline.json --ratchet-config ratchet.toml`
    // Then: Gate should fail with exit code 1 and output should contain "FAILED" and "exceeds"
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_large_increase(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    tokmd()
        .args([
            "gate",
            current.to_str().context("expected a UTF-8 fixture path")?,
            "--baseline",
            baseline.to_str().context("expected a UTF-8 fixture path")?,
            "--ratchet-config",
            ratchet.to_str().context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("FAILED"))
        .stdout(predicate::str::contains("exceeds"));

    Ok(())
}

#[test]
fn test_gate_ratchet_failing_max_value() -> anyhow::Result<()> {
    // Given: A baseline and current receipt where max_cyclomatic exceeds the max_value ceiling
    // When: User runs `tokmd gate current.json --baseline baseline.json --ratchet-config ratchet.toml`
    // Then: Gate should fail with exit code 1 and output should contain "exceeds maximum"
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_large_increase(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    // Current has max_cyclomatic = 35, which exceeds the max_value = 30 ceiling
    tokmd()
        .args([
            "gate",
            current.to_str().context("expected a UTF-8 fixture path")?,
            "--baseline",
            baseline.to_str().context("expected a UTF-8 fixture path")?,
            "--ratchet-config",
            ratchet.to_str().context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .code(1)
        .stdout(predicate::str::contains("exceeds maximum"));

    Ok(())
}

#[test]
fn test_gate_ratchet_json_output() -> anyhow::Result<()> {
    // Given: A baseline and current receipt with slight complexity increase
    // When: User runs `tokmd gate current.json --baseline baseline.json --ratchet-config ratchet.toml --format json`
    // Then: Output should be valid JSON with passed, ratchet.ratchet_results, total_errors, total_warnings
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_slight_increase(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    let output = tokmd()
        .args([
            "gate",
            current.to_str().context("expected a UTF-8 fixture path")?,
            "--baseline",
            baseline.to_str().context("expected a UTF-8 fixture path")?,
            "--ratchet-config",
            ratchet.to_str().context("expected a UTF-8 fixture path")?,
            "--format",
            "json",
        ])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value =
        serde_json::from_str(&stdout).context("Should be valid JSON")?;

    assert!(parsed.get("passed").is_some());
    assert!(parsed.get("ratchet").is_some());
    assert!(parsed["ratchet"].get("ratchet_results").is_some());
    assert!(parsed.get("total_errors").is_some());
    assert!(parsed.get("total_warnings").is_some());

    Ok(())
}

#[test]
fn test_gate_ratchet_warn_level() -> anyhow::Result<()> {
    // Given: A baseline and current receipt with large complexity increase and a warn-level ratchet rule
    // When: User runs `tokmd gate current.json --baseline baseline.json --ratchet-config ratchet_warn.toml --format json`
    // Then: Gate should pass (exit 0) because warnings don't fail the gate
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_large_increase(&dir)?;

    // Ratchet config with warn level
    let config = r#"
[[rules]]
pointer = "/complexity/avg_cyclomatic"
max_increase_pct = 10.0
description = "Average cyclomatic complexity"
level = "warn"
"#;

    let ratchet_path = dir.path().join("ratchet_warn.toml");
    fs::write(&ratchet_path, config)?;

    // Should pass (exit 0) because warnings don't fail the gate
    let output = tokmd()
        .args([
            "gate",
            current.to_str().context("expected a UTF-8 fixture path")?,
            "--baseline",
            baseline.to_str().context("expected a UTF-8 fixture path")?,
            "--ratchet-config",
            ratchet_path
                .to_str()
                .context("expected a UTF-8 fixture path")?,
            "--format",
            "json",
        ])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success(), "Warnings should not cause failure");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;

    assert_eq!(parsed["passed"], true);
    assert_eq!(parsed["total_warnings"], 1);
    assert_eq!(parsed["total_errors"], 0);

    Ok(())
}

#[test]
fn test_gate_combined_policy_and_ratchet() -> anyhow::Result<()> {
    // Given: A baseline, current receipt, passing policy, and passing ratchet config
    // When: User runs `tokmd gate current.json --policy policy.toml --baseline baseline.json --ratchet-config ratchet.toml`
    // Then: Gate should pass and output should contain both "Policy Rules" and "Ratchet Rules"
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_slight_increase(&dir)?;
    let policy = create_passing_policy(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    // Both policy and ratchet should pass
    tokmd()
        .args([
            "gate",
            current.to_str().context("expected a UTF-8 fixture path")?,
            "--policy",
            policy.to_str().context("expected a UTF-8 fixture path")?,
            "--baseline",
            baseline.to_str().context("expected a UTF-8 fixture path")?,
            "--ratchet-config",
            ratchet.to_str().context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("PASSED"))
        .stdout(predicate::str::contains("Policy Rules"))
        .stdout(predicate::str::contains("Ratchet Rules"));

    Ok(())
}

fn assert_selected_policy_error_with_passing_ratchet(
    policy: &std::path::Path,
    expected_detail: &str,
) -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let baseline = create_test_baseline(&dir)?;
    let current = create_current_receipt_slight_increase(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    tokmd()
        .args([
            "gate",
            current.to_string_lossy().as_ref(),
            "--policy",
            policy.to_string_lossy().as_ref(),
            "--baseline",
            baseline.to_string_lossy().as_ref(),
            "--ratchet-config",
            ratchet.to_string_lossy().as_ref(),
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("Failed to load policy from"))
        .stderr(predicate::str::contains(
            policy.to_string_lossy().into_owned(),
        ))
        .stderr(predicate::str::contains(expected_detail));

    Ok(())
}

#[test]
fn test_gate_missing_selected_policy_is_not_masked_by_passing_ratchet() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let policy = dir.path().join("missing-policy.toml");

    assert_selected_policy_error_with_passing_ratchet(&policy, "missing-policy.toml")
}

#[test]
fn test_gate_malformed_selected_policy_is_not_masked_by_passing_ratchet() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let policy = dir.path().join("malformed-policy.toml");
    fs::write(&policy, "[[rules]\nname =")?;

    assert_selected_policy_error_with_passing_ratchet(&policy, "TOML parse error")
}

#[test]
fn test_gate_invalid_operator_is_not_masked_by_passing_ratchet() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let policy = dir.path().join("invalid-operator-policy.toml");
    fs::write(
        &policy,
        r#"
[[rules]]
name = "invalid_operator"
pointer = "/derived/totals/tokens"
op = "explode"
value = 500000
"#,
    )?;

    assert_selected_policy_error_with_passing_ratchet(&policy, "unknown variant `explode`")
}

#[test]
fn test_gate_configured_policy_is_relative_to_discovered_config() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let receipt = create_test_receipt(&dir)?;
    create_passing_policy(&dir)?;
    fs::write(
        dir.path().join("tokmd.toml"),
        "[gate]\npolicy = \"policy.toml\"\n",
    )?;
    let subdir = dir.path().join("nested");
    fs::create_dir(&subdir)?;

    tokmd()
        .current_dir(subdir)
        .args(["gate", receipt.to_string_lossy().as_ref()])
        .assert()
        .success()
        .stdout(predicate::str::contains("PASSED"));

    Ok(())
}

#[test]
fn test_gate_selected_ratchet_is_not_masked_without_baseline() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    let current = create_current_receipt_slight_increase(&dir)?;
    let policy = create_passing_policy(&dir)?;
    let ratchet = dir.path().join("missing-ratchet.toml");

    tokmd()
        .args([
            "gate",
            current.to_string_lossy().as_ref(),
            "--policy",
            policy.to_string_lossy().as_ref(),
            "--ratchet-config",
            ratchet.to_string_lossy().as_ref(),
        ])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("Failed to load ratchet config"))
        .stderr(predicate::str::contains(
            ratchet.to_string_lossy().into_owned(),
        ));

    Ok(())
}

#[test]
fn test_gate_ratchet_no_baseline() -> anyhow::Result<()> {
    // Given: A current receipt and a ratchet config but no baseline
    // When: User runs `tokmd gate current.json --ratchet-config ratchet.toml`
    // Then: Command should fail with error about missing policy or ratchet rules
    let dir = TempDir::new()?;
    let current = create_current_receipt_slight_increase(&dir)?;
    let ratchet = create_ratchet_config(&dir)?;

    // Ratchet without baseline should error
    tokmd()
        .args([
            "gate",
            current.to_str().context("expected a UTF-8 fixture path")?,
            "--ratchet-config",
            ratchet.to_str().context("expected a UTF-8 fixture path")?,
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Ratchet rules require a baseline receipt",
        ));

    Ok(())
}

// Configured baselines must use the same path provenance as configured policies.
// Keep these executable regressions in the existing governed gate test target.
fn configured_baseline_fixture() -> anyhow::Result<TempDir> {
    // Discovery starts from the child's physical cwd. On macOS the temp
    // directory can be a symlink, even when the intended file is missing.
    #[cfg(unix)]
    let dir = TempDir::new_in(std::env::temp_dir().canonicalize()?)?;
    #[cfg(not(unix))]
    let dir = TempDir::new()?;
    fs::create_dir(dir.path().join("nested"))?;
    fs::write(dir.path().join("current.json"), r#"{"metric":105}"#)?;
    write_configured_baseline(dir.path(), "baseline.json")?;
    Ok(dir)
}

fn write_configured_baseline(root: &std::path::Path, baseline: &str) -> anyhow::Result<()> {
    let quoted = serde_json::to_string(baseline)?;
    fs::write(
        root.join("tokmd.toml"),
        format!(
            "[gate]\nbaseline = {quoted}\n\n[[gate.ratchet]]\npointer = \"/metric\"\nmax_increase_pct = 10.0\nlevel = \"error\"\n"
        ),
    )?;
    Ok(())
}

fn configured_baseline_command(root: &std::path::Path, cwd: &std::path::Path) -> Command {
    let mut command = tokmd();
    command
        .current_dir(cwd)
        .env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .args(["--no-progress", "gate"])
        .arg(root.join("current.json"))
        .args(["--format", "json"]);
    command
}

fn check_baseline_verdict(
    command: &mut Command,
    expected_code: i32,
    expected_baseline: f64,
) -> anyhow::Result<()> {
    let output = command.output()?;
    anyhow::ensure!(
        output.status.code() == Some(expected_code),
        "unexpected gate exit {:?}; stdout: {}; stderr: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    anyhow::ensure!(
        report.get("passed").and_then(serde_json::Value::as_bool) == Some(expected_code == 0),
        "gate verdict disagrees with exit code: {report}"
    );
    anyhow::ensure!(
        report.pointer("/ratchet/ratchet_results/0/baseline_value")
            == Some(&serde_json::json!(expected_baseline)),
        "gate used the wrong baseline: {report}"
    );
    Ok(())
}

fn check_baseline_load_error(
    command: &mut Command,
    intended_path: &std::path::Path,
    expected_detail: &str,
) -> anyhow::Result<()> {
    let output = command.output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    anyhow::ensure!(
        output.status.code() == Some(1) && output.stdout.is_empty(),
        "selected baseline error was masked: exit {:?}, stdout {}, stderr {stderr}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout)
    );
    anyhow::ensure!(
        stderr.contains(&format!(
            "{expected_detail} from {}",
            intended_path.display()
        )),
        "baseline diagnostic lost its intended path or cause: {stderr}"
    );
    Ok(())
}

#[test]
fn test_gate_configured_baseline_root_and_nested_reject_shadow_false_pass() -> anyhow::Result<()> {
    let dir = configured_baseline_fixture()?;
    let root = dir.path();
    let nested = root.join("nested");
    fs::write(root.join("baseline.json"), r#"{"metric":1}"#)?;
    fs::write(nested.join("baseline.json"), r#"{"metric":100}"#)?;

    check_baseline_verdict(&mut configured_baseline_command(root, root), 1, 1.0)?;
    check_baseline_verdict(&mut configured_baseline_command(root, &nested), 1, 1.0)
}

#[test]
fn test_gate_configured_baseline_nested_without_shadow_uses_root() -> anyhow::Result<()> {
    let dir = configured_baseline_fixture()?;
    let root = dir.path();
    fs::write(root.join("baseline.json"), r#"{"metric":100}"#)?;

    check_baseline_verdict(
        &mut configured_baseline_command(root, &root.join("nested")),
        0,
        100.0,
    )
}

#[test]
fn test_gate_configured_baseline_missing_intended_file_rejects_shadow() -> anyhow::Result<()> {
    let dir = configured_baseline_fixture()?;
    let root = dir.path();
    let nested = root.join("nested");
    fs::write(nested.join("baseline.json"), r#"{"metric":100}"#)?;

    check_baseline_load_error(
        &mut configured_baseline_command(root, &nested),
        &root.join("baseline.json"),
        "Failed to read baseline",
    )
}

#[test]
fn test_gate_configured_baseline_malformed_intended_file_rejects_shadow() -> anyhow::Result<()> {
    let dir = configured_baseline_fixture()?;
    let root = dir.path();
    let nested = root.join("nested");
    fs::write(root.join("baseline.json"), "{broken")?;
    fs::write(nested.join("baseline.json"), r#"{"metric":100}"#)?;

    check_baseline_load_error(
        &mut configured_baseline_command(root, &nested),
        &root.join("baseline.json"),
        "Failed to parse baseline JSON",
    )
}

#[test]
fn test_gate_configured_baseline_absolute_path_is_preserved() -> anyhow::Result<()> {
    let dir = configured_baseline_fixture()?;
    let root = dir.path();
    let nested = root.join("nested");
    let baseline = root.join("absolute baseline.json");
    fs::write(&baseline, r#"{"metric":1}"#)?;
    fs::write(nested.join("baseline.json"), r#"{"metric":100}"#)?;
    write_configured_baseline(root, baseline.to_string_lossy().as_ref())?;

    check_baseline_verdict(&mut configured_baseline_command(root, &nested), 1, 1.0)
}

#[test]
fn test_gate_configured_baseline_cli_relative_override_remains_cwd_relative() -> anyhow::Result<()>
{
    let dir = configured_baseline_fixture()?;
    let root = dir.path();
    let nested = root.join("nested");
    fs::write(root.join("baseline.json"), "{broken")?;
    fs::write(nested.join("baseline.json"), r#"{"metric":100}"#)?;
    let mut command = configured_baseline_command(root, &nested);
    command.args(["--baseline", "baseline.json"]);
    check_baseline_verdict(&mut command, 0, 100.0)?;

    // A missing explicit CLI selection must not fall back to the valid TOML baseline.
    fs::write(root.join("baseline.json"), r#"{"metric":100}"#)?;
    fs::remove_file(nested.join("baseline.json"))?;
    check_baseline_load_error(
        &mut command,
        std::path::Path::new("baseline.json"),
        "Failed to read baseline",
    )
}

#[test]
fn test_gate_configured_baseline_env_selected_config_uses_its_own_directory() -> anyhow::Result<()>
{
    let dir = configured_baseline_fixture()?;
    let root = dir.path();
    let nested = root.join("nested");
    let selected = root.join("selected");
    fs::create_dir(&selected)?;
    write_configured_baseline(&selected, "baseline.json")?;
    fs::write(selected.join("baseline.json"), r#"{"metric":1}"#)?;
    fs::write(root.join("baseline.json"), r#"{"metric":100}"#)?;
    fs::write(nested.join("baseline.json"), r#"{"metric":100}"#)?;
    let mut command = configured_baseline_command(root, &nested);
    command.env("TOKMD_CONFIG", selected.join("tokmd.toml"));

    check_baseline_verdict(&mut command, 1, 1.0)
}

#[test]
fn gate_preserves_large_integer_thresholds_and_rejects_nonfinite_ordering()
-> Result<(), Box<dyn std::error::Error>> {
    use serde_json::{Value, json};
    let dir = TempDir::new()?;
    for (tokens, op, limit, negate, pass) in [
        (
            json!(9007199254740993_u64),
            "lte",
            "9007199254740992",
            false,
            false,
        ),
        (
            json!("9007199254740993"),
            "gt",
            "9007199254740992",
            false,
            true,
        ),
        (
            json!(9007199254740992_u64),
            "lte",
            "9007199254740992",
            false,
            true,
        ),
        (json!("NaN"), "lte", "9007199254740992", true, false),
        (json!("inf"), "gt", "9007199254740992", false, false),
        (
            json!("170141183460469231731687303715884105728"),
            "eq",
            "1.7014118346046923e38",
            false,
            true,
        ),
        (
            json!("170141183460469231731687303715884105729"),
            "ne",
            "1.7014118346046923e38",
            false,
            true,
        ),
    ] {
        fs::write(
            dir.path().join("receipt.json"),
            serde_json::to_vec(&json!({"derived":{"totals":{"tokens":tokens}}}))?,
        )?;
        let policy = format!(
            r#"[[rules]]
name = "bound"
pointer = "/derived/totals/tokens"
op = "{op}"
value = {limit}
negate = {negate}
level = "error"
"#
        );
        fs::write(dir.path().join("rules.toml"), policy)?;
        let result = tokmd()
            .current_dir(dir.path())
            .args([
                "gate",
                "receipt.json",
                "--config",
                "none",
                "--policy",
                "rules.toml",
                "--format",
                "json",
            ])
            .assert()
            .code(i32::from(!pass));
        let receipt: Value = serde_json::from_slice(&result.get_output().stdout)?;
        assert_eq!(receipt.get("passed"), Some(&json!(pass)));
        assert_eq!(receipt.get("total_errors"), Some(&json!(u8::from(!pass))));
        assert_eq!(
            receipt.pointer("/policy/rule_results/0/actual"),
            Some(&tokens)
        );
        assert_eq!(
            receipt.pointer("/policy/rule_results/0/passed"),
            Some(&json!(pass))
        );
    }
    Ok(())
}

#[test]
fn gate_fail_fast_stops_each_set_only_after_its_first_failed_error() -> anyhow::Result<()> {
    use serde_json::{Value, json};
    let dir = TempDir::new()?;
    fs::write(dir.path().join("receipt.json"), r#"{"count":42}"#)?;
    let config = dir.path().join("tokmd.toml");
    fs::write(&config, "")?;
    let mut policy = String::new();
    let mut ratchet = String::new();
    for (name, level) in [("warning", "warn"), ("first", "error"), ("second", "error")] {
        policy.push_str(&format!(
            r#"
[[rules]]
name = "{name}"
pointer = "/count"
op = "lte"
value = 0
level = "{level}"
"#
        ));
        ratchet.push_str(&format!(
            r#"
[[rules]]
pointer = "/count"
description = "{name}"
max_value = 0.0
level = "{level}"
"#
        ));
    }
    for (policy_flag, ratchet_flag, switch, errors) in [
        (false, false, false, [2, 2]),
        (true, false, false, [1, 2]),
        (false, true, false, [2, 1]),
        (false, false, true, [1, 1]),
    ] {
        fs::write(
            dir.path().join("policy.toml"),
            format!("fail_fast = {policy_flag}\n{policy}"),
        )?;
        fs::write(
            dir.path().join("ratchet.toml"),
            format!("fail_fast = {ratchet_flag}\n{ratchet}"),
        )?;
        let mut command = tokmd();
        command
            .env("TOKMD_CONFIG", &config)
            .env_remove("TOKMD_PROFILE");
        command.current_dir(dir.path()).args([
            "--config",
            "none",
            "gate",
            "receipt.json",
            "--policy",
            "policy.toml",
            "--baseline",
            "receipt.json",
            "--ratchet-config",
            "ratchet.toml",
            "--format",
            "json",
        ]);
        if switch {
            command.arg("--fail-fast");
        }
        let result = command.assert().code(1);
        let report: Value = serde_json::from_slice(&result.get_output().stdout)?;
        assert_eq!(report.get("passed"), Some(&json!(false)));
        assert_eq!(report.get("total_warnings"), Some(&json!(2)));
        for (set, count) in ["policy", "ratchet"].into_iter().zip(errors) {
            assert_eq!(
                report.pointer(&format!("/{set}/errors")),
                Some(&json!(count)),
                "{set} switch={switch}"
            );
        }
    }
    Ok(())
}

#[test]
fn gate_scan_uses_cli_then_config_then_baseline_default() -> anyhow::Result<()> {
    use serde_json::{Value, json};

    let dir = TempDir::new()?;
    let nested = dir.path().join("subdir");
    fs::create_dir(&nested)?;
    fs::write(nested.join("sample.rs"), "pub fn sample() {}\n")?;
    fs::write(nested.join("saved.json"), r#"{"args":{"preset":"saved"}}"#)?;

    fs::write(dir.path().join("tokmd.toml"), "")?;
    // One run gives us both the saved analysis and its recomputable export.
    tokmd()
        .current_dir(&nested)
        .env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .args(["--config", "none"])
        .args([
            "run",
            "sample.rs",
            "--analysis",
            "receipt",
            "--output-dir",
            "saved-run",
        ])
        .assert()
        .success();

    for (configured, cli, baseline, input, expected) in [
        (None, None, false, "sample.rs", "receipt"),
        (None, None, true, "sample.rs", "health"),
        (Some("health"), None, false, "sample.rs", "health"),
        (Some("estimate"), None, false, "sample.rs", "estimate"),
        #[cfg(unix)]
        (Some("invalid"), None, false, "/dev/stdin", "saved"),
        (Some("receipt"), None, true, "sample.rs", "receipt"),
        (
            Some("health"),
            Some("receipt"),
            false,
            "sample.rs",
            "receipt",
        ),
        (
            Some("invalid"),
            Some("health"),
            false,
            "sample.rs",
            "health",
        ),
        (Some("invalid"), None, false, "saved.json", "saved"),
        (Some("health"), None, false, "saved-run", "health"),
        (
            Some("health"),
            None,
            false,
            "saved-run/export.jsonl",
            "health",
        ),
        (
            Some("invalid"),
            None,
            false,
            "saved-run/analysis.json",
            "receipt",
        ),
    ] {
        let preset = configured.map_or_else(String::new, |name| format!("preset = \"{name}\""));
        let effort_rule = if expected == "estimate" {
            r#"
[[gate.rules]]
name = "authored"
pointer = "/effort/size_basis/authored_lines"
op = "eq"
value = 1
level = "error"
"#
        } else {
            ""
        };
        fs::write(
            dir.path().join("tokmd.toml"),
            format!(
                r#"[gate]
{preset}
[[gate.rules]]
name = "preset"
pointer = "/args/preset"
op = "eq"
value = "{expected}"
level = "error"
{effort_rule}"#
            ),
        )?;
        let mut command = tokmd();
        command
            .current_dir(&nested)
            .env_remove("TOKMD_CONFIG")
            .env_remove("TOKMD_PROFILE")
            .args(["--config", "none"])
            .args(["gate", input, "--format", "json"]);
        #[cfg(unix)]
        if input == "/dev/stdin" {
            command.write_stdin(fs::read(nested.join("saved.json"))?);
        }
        if let Some(flag) = cli {
            command.args(["--preset", flag]);
        }
        if baseline {
            command.args(["--baseline", "saved.json"]);
        }
        let result = command.assert().success();
        let output: Value = serde_json::from_slice(&result.get_output().stdout)?;
        assert_eq!(
            output.pointer("/policy/rule_results/0/actual"),
            Some(&json!(expected))
        );
    }
    Ok(())
}

#[test]
fn gate_scan_rejects_an_invalid_configured_preset_before_reporting_success() -> anyhow::Result<()> {
    let dir = TempDir::new()?;
    fs::write(dir.path().join("sample.rs"), "pub fn sample() {}\n")?;
    for name in ["invalid", ""] {
        fs::write(
            dir.path().join("tokmd.toml"),
            format!(
                r#"[gate]
preset = "{name}"
[[gate.rules]]
name = "would pass"
pointer = "/args/preset"
op = "eq"
value = "receipt"
level = "error"
"#
            ),
        )?;
        tokmd()
            .current_dir(dir.path())
            .env_remove("TOKMD_CONFIG")
            .env_remove("TOKMD_PROFILE")
            .args(["--config", "none"])
            .args(["gate", "sample.rs", "--format", "json"])
            .assert()
            .code(2)
            .stdout(predicate::str::is_empty())
            .stderr(predicate::str::contains("[gate].preset"));
    }
    Ok(())
}
