mod common;

use anyhow::{Context, Result};
use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;
use std::fs;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// ---------------------------------------------------------------------------
// Mode: list (default)
// ---------------------------------------------------------------------------

#[test]
fn test_context_list_mode() {
    let mut cmd = tokmd_cmd();
    cmd.arg("context")
        .arg("--mode")
        .arg("list")
        .assert()
        .success()
        .stdout(predicate::str::contains("src/main.rs"));
}

#[test]
fn test_context_default_mode_is_list() {
    // Without --mode, default should behave like list
    let mut cmd = tokmd_cmd();
    cmd.arg("context")
        .assert()
        .success()
        .stdout(predicate::str::contains("src/main.rs"));
}

#[test]
fn test_context_default_list_reconciles_head_tail_charged_tokens() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join(".git"))?;

    let large_file = (1..=300)
        .map(|i| format!("pub fn f{i}() -> i32 {{ {i} }}"))
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(root.join("big.rs"), large_file)?;

    let json_output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args(["context", "--mode", "json", "--budget", "1000"])
        .args(["--max-file-tokens", "50"])
        .output()?;
    assert!(json_output.status.success());

    let parsed: Value = serde_json::from_slice(&json_output.stdout)?;
    let files = parsed
        .get("files")
        .and_then(Value::as_array)
        .context("missing or invalid files")?;
    assert_eq!(files.len(), 1, "fixture should select exactly one file");
    let file = files.first().context("no selected file")?;
    let full_tokens = file
        .get("tokens")
        .and_then(Value::as_u64)
        .context("missing or invalid tokens")?;
    let effective_tokens = file
        .get("effective_tokens")
        .and_then(Value::as_u64)
        .context("missing or invalid effective_tokens")?;
    let reason = file
        .get("policy_reason")
        .and_then(Value::as_str)
        .context("missing or invalid policy_reason")?;

    assert!(
        full_tokens > effective_tokens,
        "fixture should trigger head+tail truncation"
    );
    assert_eq!(
        parsed.get("used_tokens").and_then(Value::as_u64),
        Some(effective_tokens)
    );
    assert_eq!(
        file.get("policy").and_then(Value::as_str),
        Some("head_tail")
    );

    let list_output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args(["context", "--budget", "1000"])
        .args(["--max-file-tokens", "50"])
        .output()?;
    assert!(list_output.status.success());

    let list = String::from_utf8_lossy(&list_output.stdout);
    assert!(list.contains("|Path|Module|Lang|Used|Tokens|Policy|Code|"));
    assert!(list.contains(&format!("Used: {effective_tokens} tokens")));
    assert!(list.contains(&format!("|{effective_tokens}|{full_tokens}|")));
    assert!(list.contains(reason));
    Ok(())
}

#[test]
fn test_context_bun_ub_handoff_recipe_scopes_paths_and_reports_policy() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::create_dir_all(root.join(".git"))?;

    let runtime_api = root.join("src").join("runtime").join("api");
    let bindings = root.join("src").join("bun.js").join("bindings");
    let bun_api = root.join("src").join("bun.js").join("api");
    let unrelated = root
        .join("test")
        .join("cli")
        .join("install")
        .join("fixtures");
    fs::create_dir_all(&runtime_api)?;
    fs::create_dir_all(&bindings)?;
    fs::create_dir_all(&bun_api)?;
    fs::create_dir_all(&unrelated)?;

    let runtime_source = (1..=200)
        .map(|i| {
            format!(
                "pub unsafe extern \"C\" fn markdown_object_{i}(ptr: *mut std::ffi::c_void) -> bool {{ !ptr.is_null() }}"
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(runtime_api.join("MarkdownObject.rs"), runtime_source)?;
    fs::write(
        bindings.join("native.rs"),
        "use std::ffi::c_void;\npub unsafe extern \"C\" fn bun_binding(ptr: *mut c_void) { let _ = ptr; }\n",
    )?;
    fs::write(
        bun_api.join("api.rs"),
        "pub fn native_boundary_name() -> &'static str { \"bun-api\" }\n",
    )?;
    let generated_nodes = format!(
        "{{\"nodes\":[{}]}}",
        (1..=300)
            .map(|i| format!("{{\"type\":\"GeneratedNode{i}\",\"fields\":[\"a\",\"b\",\"c\"]}}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    fs::write(bun_api.join("node-types.json"), generated_nodes)?;
    fs::write(
        unrelated.join("outside.rs"),
        "pub fn outside_requested_scope() {}\n",
    )?;

    let scope_args = ["src/runtime/api", "src/bun.js/bindings", "src/bun.js/api"];

    let list_output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args(["context", "--budget", "64000"])
        .args(scope_args)
        .output()?;
    assert!(
        list_output.status.success(),
        "bun-ub context list should succeed: {:?}\nstderr: {}",
        list_output.status,
        String::from_utf8_lossy(&list_output.stderr)
    );

    let list = String::from_utf8_lossy(&list_output.stdout);
    assert!(list.contains("|Path|Module|Lang|Used|Tokens|Policy|Code|"));
    assert!(list.contains("src/runtime/api/MarkdownObject.rs"));
    assert!(list.contains("src/bun.js/bindings/native.rs"));
    assert!(list.contains("src/bun.js/api/api.rs"));
    assert!(
        !list.contains("test/cli/install"),
        "context list should stay inside requested Bun UB handoff paths:\n{list}"
    );

    let capped_json_output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args(["context", "--mode", "json", "--budget", "64000"])
        .args(["--max-file-tokens", "80"])
        .args(scope_args)
        .output()?;
    assert!(
        capped_json_output.status.success(),
        "bun-ub capped context JSON should succeed: {:?}\nstderr: {}",
        capped_json_output.status,
        String::from_utf8_lossy(&capped_json_output.stderr)
    );

    let parsed: Value = serde_json::from_slice(&capped_json_output.stdout)?;
    assert_eq!(
        parsed.get("budget_tokens").and_then(Value::as_u64),
        Some(64_000)
    );
    assert!(
        parsed
            .get("used_tokens")
            .and_then(Value::as_u64)
            .context("missing used_tokens")?
            <= 64_000,
        "used tokens should fit budget: {parsed}"
    );

    let files = parsed
        .get("files")
        .and_then(Value::as_array)
        .context("missing or invalid files")?;
    let runtime_row = files
        .iter()
        .find(|file| {
            file.get("path").and_then(Value::as_str) == Some("src/runtime/api/MarkdownObject.rs")
        })
        .context("runtime API row should be selected")?;
    let effective_tokens = runtime_row
        .get("effective_tokens")
        .and_then(Value::as_u64)
        .context("missing or invalid effective_tokens")?;
    let full_tokens = runtime_row
        .get("tokens")
        .and_then(Value::as_u64)
        .context("missing or invalid tokens")?;
    let policy_reason = runtime_row
        .get("policy_reason")
        .and_then(Value::as_str)
        .context("missing or invalid policy_reason")?;
    assert!(
        full_tokens > effective_tokens,
        "runtime row should be head+tail truncated: {runtime_row}"
    );
    assert!(policy_reason.contains("head+tail"));

    let excluded = parsed
        .get("excluded_by_policy")
        .and_then(Value::as_array)
        .context("missing or invalid excluded_by_policy")?;
    let generated_skip = excluded
        .iter()
        .find(|file| {
            file.get("path").and_then(Value::as_str) == Some("src/bun.js/api/node-types.json")
        })
        .context("generated node types should be visible as policy-skipped")?;
    assert_eq!(
        generated_skip.get("policy").and_then(Value::as_str),
        Some("skip")
    );
    assert!(
        generated_skip
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .contains("generated"),
        "skip reason should explain generated policy: {generated_skip}"
    );

    let capped_list_output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .args(["context", "--budget", "64000"])
        .args(["--max-file-tokens", "80"])
        .args(scope_args)
        .output()?;
    assert!(
        capped_list_output.status.success(),
        "bun-ub capped context list should succeed: {:?}\nstderr: {}",
        capped_list_output.status,
        String::from_utf8_lossy(&capped_list_output.stderr)
    );

    let capped_list = String::from_utf8_lossy(&capped_list_output.stdout);
    assert!(capped_list.contains(&format!("|{effective_tokens}|{full_tokens}|")));
    assert!(capped_list.contains("head+tail"));
    assert!(
        !capped_list.contains("node-types.json"),
        "policy-skipped generated files belong in JSON excluded_by_policy, not selected rows:\n{capped_list}"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Mode: json
// ---------------------------------------------------------------------------

#[test]
fn test_context_json_mode() -> Result<()> {
    let mut cmd = tokmd_cmd();
    let output = cmd
        .arg("context")
        .arg("--mode")
        .arg("json")
        .output()
        .context("failed to run tokmd context --mode json")?;

    assert!(output.status.success());

    let parsed: Value = serde_json::from_slice(&output.stdout)
        .context("context JSON output should be valid JSON")?;

    assert_eq!(
        parsed.get("schema_version").and_then(Value::as_u64),
        Some(4)
    );
    assert_eq!(parsed.get("mode").and_then(Value::as_str), Some("context"));
    assert!(parsed.get("budget_tokens").is_some_and(Value::is_number));
    assert!(parsed.get("used_tokens").is_some_and(Value::is_number));
    assert!(parsed.get("utilization_pct").is_some_and(Value::is_number));
    assert!(parsed.get("file_count").is_some_and(Value::is_number));
    assert!(parsed.get("files").is_some_and(Value::is_array));
    assert!(parsed.pointer("/tool/name").and_then(Value::as_str) == Some("tokmd"));
    assert!(parsed.get("generated_at_ms").is_some_and(Value::is_number));

    let files = parsed
        .get("files")
        .and_then(Value::as_array)
        .context("missing or invalid files")?;
    assert!(!files.is_empty(), "should include at least one file");
    Ok(())
}

// ---------------------------------------------------------------------------
// Budget limiting
// ---------------------------------------------------------------------------

#[test]
fn context_and_handoff_describe_the_same_per_file_limits() -> Result<()> {
    for command in ["context", "handoff"] {
        let output = tokmd_cmd().args([command, "--help"]).output()?;
        assert!(output.status.success());
        let help = std::str::from_utf8(&output.stdout)?
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            help.contains("The smaller of this limit and the --max-file-pct share applies"),
            "{command} help"
        );
        assert!(help.contains("greater than 0 and at most 1"));
        assert!(help.contains("--budget unlimited ignores both limits"));
        assert!(!help.contains("overrides percentage-based cap"));
    }
    Ok(())
}

#[test]
fn context_and_handoff_recover_the_middle_only_when_both_caps_allow_it() -> Result<()> {
    let root = tempdir()?;
    let source = root.path().join("src");
    fs::create_dir(&source)?;
    let contents = (0..48)
        .map(|i| format!("pub fn pick_{i}() -> i32 {{ {i} }}\n"))
        .collect::<String>();
    fs::write(source.join("single.rs"), &contents)?;

    for command in ["context", "handoff"] {
        for (budget, hard, share, cap) in [
            ("1000", "600", None, Some(150)),
            ("1000", "80", Some("0.75"), Some(80)),
            ("1000", "600", Some("0.75"), None),
            ("unlimited", "80", None, None),
        ] {
            let dir = tempdir()?;
            let dest = dir.path().join("out");
            let mut cmd = tokmd_cmd();
            cmd.timeout(std::time::Duration::from_secs(30))
                .current_dir(&source)
                .args([
                    command,
                    "--config",
                    "none",
                    "--no-git",
                    "--no-smart-exclude",
                    "--budget",
                    budget,
                    "--max-file-tokens",
                    hard,
                ]);
            if let Some(share) = share {
                cmd.args(["--max-file-pct", share]);
            }
            let body = if command == "context" {
                cmd.args(["--mode", "bundle", "--bundle-dir"]);
                "bundle.txt"
            } else {
                cmd.args(["--preset", "minimal", "--output-dir"]);
                "code.txt"
            };
            let run = cmd.arg(&dest).arg(".").output()?;
            assert!(run.status.success(), "{command} {run:?}");
            let manifest = fs::read(dest.join("manifest.json"))?;
            let rows = if command == "context" {
                serde_json::from_slice::<tokmd_types::ContextBundleManifest>(&manifest)?
                    .included_files
            } else {
                serde_json::from_slice::<tokmd_types::HandoffManifest>(&manifest)?.included_files
            };
            let [row] = rows.as_slice() else {
                anyhow::bail!("{command} should include exactly one file")
            };
            assert_eq!(row.path, "single.rs");
            assert_eq!(
                row.effective_tokens, cap,
                "{command} {budget} {hard} {share:?}"
            );
            let rendered = fs::read_to_string(dest.join(body))?;
            if let Some(limit) = cap {
                assert_eq!(row.policy, tokmd_types::InclusionPolicy::HeadTail);
                assert!(row.tokens > limit);
                assert!(rendered.contains("bytes omitted]"));
                assert!(!rendered.contains("pick_24"));
            } else {
                assert_eq!(row.policy, tokmd_types::InclusionPolicy::Full);
                assert!(
                    rendered.contains(&contents),
                    "{command} did not recover the source"
                );
            }
            if command == "handoff" {
                let order = fs::read_to_string(dest.join("work-order.md"))?;
                for detail in [order.as_str(), std::str::from_utf8(&run.stderr)?] {
                    assert_eq!(detail.contains("--max-file-pct"), cap.is_some());
                    assert_eq!(detail.contains("--max-file-tokens"), cap.is_some());
                }
            }
        }
    }
    Ok(())
}
#[test]
fn test_context_budget_limiting() -> Result<()> {
    let mut cmd = tokmd_cmd();
    let output = cmd
        .arg("context")
        .arg("--mode")
        .arg("json")
        .arg("--budget")
        .arg("1000")
        .output()
        .context("failed to run tokmd context --budget 1000")?;

    assert!(output.status.success());

    let parsed: Value = serde_json::from_slice(&output.stdout)?;

    let budget = parsed
        .get("budget_tokens")
        .and_then(Value::as_u64)
        .context("missing or invalid budget_tokens")?;
    let used = parsed
        .get("used_tokens")
        .and_then(Value::as_u64)
        .context("missing or invalid used_tokens")?;

    assert_eq!(budget, 1000);
    assert!(
        used <= budget,
        "used_tokens ({}) should not exceed budget_tokens ({})",
        used,
        budget
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Mode: bundle (directory output)
// ---------------------------------------------------------------------------

#[test]
fn test_context_bundle_mode() {
    let mut cmd = tokmd_cmd();
    cmd.arg("context")
        .arg("--mode")
        .arg("bundle")
        .assert()
        .success()
        // Bundle mode writes concatenated file contents to stdout
        .stdout(predicate::str::is_empty().not());
}

// ---------------------------------------------------------------------------
// --output flag (write to file)
// ---------------------------------------------------------------------------

#[test]
fn test_context_output_to_file_json() -> Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("context_output.json");

    let mut cmd = tokmd_cmd();
    cmd.arg("context")
        .arg("--mode")
        .arg("json")
        .arg("--output")
        .arg(&out_file)
        .assert()
        .success();

    assert!(out_file.exists(), "output file should be created");

    let content = fs::read_to_string(&out_file)?;
    let parsed: Value =
        serde_json::from_str(&content).context("output file should contain valid JSON")?;

    assert_eq!(
        parsed.get("schema_version").and_then(Value::as_u64),
        Some(4)
    );
    assert_eq!(parsed.get("mode").and_then(Value::as_str), Some("context"));
    assert!(parsed.get("files").is_some_and(Value::is_array));
    Ok(())
}

#[cfg(unix)]
#[test]
fn context_excludes_its_literal_output_and_keeps_distinct_native_sources() -> Result<()> {
    let dir = tempdir()?;
    let output = r"literal\name[1].rs";
    let nested = "literal/name[1].rs";
    let glob_lookalike = r"literal\name1.rs";
    let deeper_namesake = r"sub/literal\name[1].rs";
    fs::create_dir(dir.path().join("literal"))?;
    fs::create_dir(dir.path().join("sub"))?;
    for path in [output, nested, glob_lookalike, deeper_namesake] {
        fs::write(dir.path().join(path), "fn marker() {}\n")?;
    }

    tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "context",
            ".",
            "--mode",
            "json",
            "--budget",
            "100k",
            "--no-smart-exclude",
            "--force",
            "--output",
            output,
        ])
        .assert()
        .success();
    let receipt: tokmd_types::ContextReceipt =
        serde_json::from_slice(&fs::read(dir.path().join(output))?)?;
    let paths: Vec<_> = receipt.files.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(paths, [nested, glob_lookalike, deeper_namesake]);

    // The log destination is relative to cwd. A narrower scan root must
    // retain its own file with the same name and record only logical labels.
    tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "context",
            "sub",
            "--mode",
            "bundle",
            "--budget",
            "100k",
            "--no-smart-exclude",
            "--output-dir",
            "bundle",
            "--log",
            output,
        ])
        .assert()
        .success();
    let manifest_bytes = fs::read(dir.path().join("bundle/manifest.json"))?;
    let manifest: tokmd_types::ContextBundleManifest = serde_json::from_slice(&manifest_bytes)?;
    assert_eq!(manifest.included_files.len(), 1);
    assert!(
        manifest
            .included_files
            .iter()
            .any(|row| row.path == deeper_namesake)
    );
    // The label is relative to the scan root, while the destination is
    // resolved from the working directory just above it.
    let relative_log = format!("../{output}");
    assert!(
        manifest
            .excluded_paths
            .iter()
            .any(|row| row.path == relative_log && row.reason == "log_file")
    );
    let cwd = dir.path().to_string_lossy();
    assert!(
        manifest
            .excluded_paths
            .iter()
            .all(|row| !row.path.contains(cwd.as_ref()))
    );
    assert!(
        manifest
            .excluded_patterns
            .iter()
            .all(|pattern| !pattern.contains(cwd.as_ref()))
    );
    Ok(())
}

#[test]
fn test_context_output_to_file_list() -> Result<()> {
    let dir = tempdir()?;
    let out_file = dir.path().join("context_list.md");

    let mut cmd = tokmd_cmd();
    cmd.arg("context")
        .arg("--mode")
        .arg("list")
        .arg("--output")
        .arg(&out_file)
        .assert()
        .success();

    assert!(out_file.exists(), "output file should be created");

    let content = fs::read_to_string(&out_file)?;
    assert!(
        content.contains("src/main.rs"),
        "list output should contain fixture file"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Strategy flag
// ---------------------------------------------------------------------------

#[test]
fn test_context_strategy_greedy() -> Result<()> {
    let mut cmd = tokmd_cmd();
    let output = cmd
        .arg("context")
        .arg("--mode")
        .arg("json")
        .arg("--strategy")
        .arg("greedy")
        .output()?;

    assert!(output.status.success());
    let parsed: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        parsed.get("strategy").and_then(Value::as_str),
        Some("greedy")
    );
    Ok(())
}

#[test]
fn test_context_strategy_spread() -> Result<()> {
    let mut cmd = tokmd_cmd();
    let output = cmd
        .arg("context")
        .arg("--mode")
        .arg("json")
        .arg("--strategy")
        .arg("spread")
        .output()?;

    assert!(output.status.success());
    let parsed: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        parsed.get("strategy").and_then(Value::as_str),
        Some("spread")
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// JSON receipt file rows have expected fields
// ---------------------------------------------------------------------------

#[test]
fn test_context_json_file_rows_have_required_fields() -> Result<()> {
    let mut cmd = tokmd_cmd();
    let output = cmd.arg("context").arg("--mode").arg("json").output()?;

    assert!(output.status.success());
    let parsed: Value = serde_json::from_slice(&output.stdout)?;

    let files = parsed
        .get("files")
        .and_then(Value::as_array)
        .context("missing or invalid files")?;
    assert!(!files.is_empty());

    let first = files.first().context("no selected file")?;
    assert!(
        first.get("path").is_some_and(Value::is_string),
        "file row should have path"
    );
    assert!(
        first.get("tokens").is_some_and(Value::is_number),
        "file row should have token count"
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// Bundle directory output (--bundle-dir)
// ---------------------------------------------------------------------------

#[test]
fn test_context_bundle_dir_creates_artifacts() -> Result<()> {
    let dir = tempdir()?;
    let bundle_dir = dir.path().join("context_bundle");

    let mut cmd = tokmd_cmd();
    cmd.arg("context")
        .arg("--bundle-dir")
        .arg(&bundle_dir)
        .assert()
        .success();

    // Bundle dir should contain manifest.json and bundle.txt
    assert!(
        bundle_dir.join("manifest.json").exists(),
        "bundle dir should contain manifest.json"
    );
    assert!(
        bundle_dir.join("bundle.txt").exists(),
        "bundle dir should contain bundle.txt"
    );

    // manifest.json should be valid JSON
    let manifest_content = fs::read_to_string(bundle_dir.join("manifest.json"))?;
    let parsed: Value =
        serde_json::from_str(&manifest_content).context("manifest.json should be valid JSON")?;

    assert_eq!(
        parsed.get("schema_version").and_then(Value::as_u64),
        Some(2)
    );
    assert!(parsed.get("budget_tokens").is_some_and(Value::is_number));
    assert!(parsed.get("used_tokens").is_some_and(Value::is_number));
    assert!(parsed.get("included_files").is_some_and(Value::is_array));
    Ok(())
}
