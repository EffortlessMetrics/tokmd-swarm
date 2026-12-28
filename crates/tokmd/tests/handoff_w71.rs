#![cfg(feature = "git")]
//! W71 deep handoff CLI integration tests.
//!
//! Tests cover: rank-by variants, preset deep, max-file-pct/max-file-tokens,
//! no-smart-exclude, module-depth, manifest field completeness, and
//! intelligence preset recording.

mod common;

use anyhow::{Context, Result, ensure};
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

/// Helper: run handoff and return parsed manifest JSON.
fn run_handoff(extra: &[&str]) -> Result<Value> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho");
    let mut cmd = tokmd_cmd();
    cmd.arg("handoff").arg("--out-dir").arg(&out_dir);
    for arg in extra {
        cmd.arg(arg);
    }
    cmd.assert()
        .try_success()
        .map_err(|error| anyhow::anyhow!("handoff failed: {error}"))?;
    let manifest = fs::read_to_string(out_dir.join("manifest.json"))?;
    Ok(serde_json::from_str(&manifest)?)
}

// ===========================================================================
// 1. Rank-by variants
// ===========================================================================

#[test]
fn handoff_rank_by_code() -> Result<()> {
    let parsed = run_handoff(&["--rank-by", "code", "--budget", "10k"])?;
    ensure!(parsed.get("rank_by").and_then(Value::as_str) == Some("code"));
    ensure!(parsed.get("rank_by_effective").is_none_or(Value::is_null));
    ensure!(parsed.get("fallback_reason").is_none_or(Value::is_null));
    Ok(())
}

#[test]
fn handoff_rank_by_tokens() -> Result<()> {
    let parsed = run_handoff(&["--rank-by", "tokens", "--budget", "10k"])?;
    assert_eq!(
        parsed.get("rank_by").and_then(Value::as_str),
        Some("tokens")
    );
    Ok(())
}

#[test]
fn handoff_rank_by_hotspot_no_git_fallback() -> Result<()> {
    // With --no-git, hotspot ranking should gracefully fallback
    let parsed = run_handoff(&["--rank-by", "hotspot", "--no-git", "--budget", "10k"])?;
    ensure!(parsed.get("budget_tokens").is_some_and(Value::is_number));
    ensure!(parsed.get("rank_by").and_then(Value::as_str) == Some("hotspot"));
    ensure!(parsed.get("rank_by_effective").and_then(Value::as_str) == Some("code"));
    ensure!(
        parsed.get("fallback_reason").and_then(Value::as_str)
            == Some("hotspot requires git scores; falling back to code lines")
    );
    Ok(())
}

#[test]
fn handoff_rank_by_churn_no_git_fallback() -> Result<()> {
    let parsed = run_handoff(&["--rank-by", "churn", "--no-git", "--budget", "10k"])?;
    ensure!(parsed.get("budget_tokens").is_some_and(Value::is_number));
    ensure!(parsed.get("rank_by").and_then(Value::as_str) == Some("churn"));
    ensure!(parsed.get("rank_by_effective").and_then(Value::as_str) == Some("code"));
    ensure!(
        parsed.get("fallback_reason").and_then(Value::as_str)
            == Some("churn requires git scores; falling back to code lines")
    );
    Ok(())
}

// ===========================================================================
// 2. Preset deep
// ===========================================================================

#[test]
fn handoff_preset_deep_succeeds() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_deep");

    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "deep",
            "--budget",
            "20k",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    assert!(out_dir.join("intelligence.json").exists());
    Ok(())
}

#[test]
fn handoff_preset_deep_intelligence_has_derived() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_deep_i");

    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "deep",
            "--budget",
            "20k",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    let intel = fs::read_to_string(out_dir.join("intelligence.json"))?;
    let parsed: Value = serde_json::from_str(&intel)?;

    // Deep preset should include tree and derived metrics
    assert!(parsed.get("tree").is_some_and(Value::is_string));
    assert!(parsed.get("derived").is_some_and(Value::is_object));
    Ok(())
}

#[test]
fn handoff_risk_no_git_records_hotspot_warning() -> Result<()> {
    let dir = tempdir().context("create temporary handoff directory")?;
    let out_dir = dir.path().join("ho_risk_no_git");

    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "risk",
            "--no-git",
            "--budget",
            "20k",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .try_success()
        .map_err(|error| anyhow::anyhow!("handoff risk no-git failed: {error}"))?;

    let intel = fs::read_to_string(out_dir.join("intelligence.json"))
        .context("read handoff intelligence artifact")?;
    let parsed: Value = serde_json::from_str(&intel).context("parse handoff intelligence JSON")?;
    let warnings = parsed
        .get("warnings")
        .and_then(Value::as_array)
        .context("handoff intelligence warnings should be an array")?;

    ensure!(
        parsed.get("hotspots").is_some_and(Value::is_null),
        "risk no-git intelligence should have null hotspots"
    );
    ensure!(
        warnings.iter().any(|warning| {
            warning.as_str().is_some_and(|warning| {
                warning.starts_with("hotspots unavailable: git history skipped")
            })
        }),
        "risk no-git intelligence should record the skipped git warning"
    );
    Ok(())
}

#[test]
fn handoff_manifest_records_intelligence_preset() -> Result<()> {
    let parsed = run_handoff(&["--preset", "minimal", "--budget", "5k"])?;
    assert_eq!(
        parsed.get("intelligence_preset").and_then(Value::as_str),
        Some("minimal"),
        "manifest should record the intelligence preset"
    );
    Ok(())
}

#[test]
fn handoff_manifest_records_deep_preset() -> Result<()> {
    let parsed = run_handoff(&["--preset", "deep", "--budget", "20k"])?;
    assert_eq!(
        parsed.get("intelligence_preset").and_then(Value::as_str),
        Some("deep")
    );
    Ok(())
}

// ===========================================================================
// 3. Budget fields in manifest
// ===========================================================================

#[test]
fn handoff_manifest_has_total_and_bundled_files() -> Result<()> {
    let parsed = run_handoff(&["--budget", "10k"])?;

    assert!(
        parsed.get("total_files").is_some_and(Value::is_number),
        "manifest should have total_files"
    );
    assert!(
        parsed.get("bundled_files").is_some_and(Value::is_number),
        "manifest should have bundled_files"
    );

    let total = parsed
        .get("total_files")
        .and_then(Value::as_u64)
        .context("missing or invalid total_files")?;
    let bundled = parsed
        .get("bundled_files")
        .and_then(Value::as_u64)
        .context("missing or invalid bundled_files")?;
    assert!(
        bundled <= total,
        "bundled_files ({bundled}) should be <= total_files ({total})"
    );
    Ok(())
}

#[test]
fn handoff_manifest_utilization_pct_consistent() -> Result<()> {
    let parsed = run_handoff(&["--budget", "10k"])?;

    let budget = parsed
        .get("budget_tokens")
        .and_then(Value::as_f64)
        .context("missing or invalid budget_tokens")?;
    let used = parsed
        .get("used_tokens")
        .and_then(Value::as_f64)
        .context("missing or invalid used_tokens")?;
    let pct = parsed
        .get("utilization_pct")
        .and_then(Value::as_f64)
        .context("missing or invalid utilization_pct")?;

    if budget > 0.0 {
        let expected_pct = (used / budget) * 100.0;
        assert!(
            (pct - expected_pct).abs() < 0.1,
            "utilization_pct ({pct}) should be ~{expected_pct}"
        );
    }
    Ok(())
}

// ===========================================================================
// 4. Max-file-pct / max-file-tokens
// ===========================================================================

#[test]
fn handoff_max_file_pct_accepted() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_mfp");

    tokmd_cmd()
        .args([
            "handoff",
            "--budget",
            "10k",
            "--max-file-pct",
            "0.05",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    Ok(())
}

#[test]
fn handoff_max_file_tokens_accepted() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_mft");

    tokmd_cmd()
        .args([
            "handoff",
            "--budget",
            "10k",
            "--max-file-tokens",
            "100",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    Ok(())
}

// ===========================================================================
// 5. No-smart-exclude
// ===========================================================================

#[test]
fn handoff_no_smart_exclude_accepted() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_nse");

    tokmd_cmd()
        .args([
            "handoff",
            "--no-smart-exclude",
            "--budget",
            "10k",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    Ok(())
}

#[test]
fn handoff_smart_excluded_files_field_present() -> Result<()> {
    let parsed = run_handoff(&["--budget", "10k"])?;
    // smart_excluded_files should be an array (possibly empty for fixture)
    assert!(
        parsed
            .get("smart_excluded_files")
            .is_some_and(Value::is_array),
        "manifest should have smart_excluded_files array"
    );
    Ok(())
}

// ===========================================================================
// 6. Module depth
// ===========================================================================

#[test]
fn handoff_module_depth_accepted() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_md");

    tokmd_cmd()
        .args([
            "handoff",
            "--module-depth",
            "1",
            "--budget",
            "10k",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    assert!(out_dir.join("manifest.json").exists());
    Ok(())
}

// ===========================================================================
// 7. Included-files row completeness
// ===========================================================================

#[test]
fn handoff_included_files_rows_have_expected_fields() -> Result<()> {
    let parsed = run_handoff(&["--budget", "50k"])?;

    let included = parsed
        .get("included_files")
        .and_then(Value::as_array)
        .context("missing or invalid included_files")?;
    let first = included.first().context("fixture should select files")?;
    assert!(
        first.get("path").is_some_and(Value::is_string),
        "should have path"
    );
    assert!(
        first.get("tokens").is_some_and(Value::is_number),
        "should have tokens"
    );
    Ok(())
}

// ===========================================================================
// 8. Determinism: rank-by does not break determinism
// ===========================================================================

#[test]
fn handoff_rank_by_code_deterministic() -> Result<()> {
    let get_files = || -> Result<Vec<String>> {
        let parsed = run_handoff(&["--rank-by", "code", "--budget", "10k"])?;
        let selected = parsed
            .get("included_files")
            .and_then(Value::as_array)
            .context("missing included_files")?;
        ensure!(!selected.is_empty(), "fixture should select files");
        selected
            .iter()
            .map(|f| {
                f.get("path")
                    .and_then(Value::as_str)
                    .context("missing path")
                    .map(str::to_owned)
            })
            .collect()
    };

    let run1 = get_files()?;
    let run2 = get_files()?;
    assert_eq!(run1, run2, "rank-by code should be deterministic");
    Ok(())
}

// ===========================================================================
// 9. Invalid preset rejected
// ===========================================================================

#[test]
fn handoff_invalid_preset_rejected() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_bad");

    tokmd_cmd()
        .args(["handoff", "--preset", "nonexistent", "--out-dir"])
        .arg(&out_dir)
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
    Ok(())
}

// ===========================================================================
// 10. Compress with preset
// ===========================================================================

#[test]
fn handoff_compress_with_deep_preset() -> Result<()> {
    let dir = tempdir()?;
    let out_dir = dir.path().join("ho_c_d");

    tokmd_cmd()
        .args([
            "handoff",
            "--preset",
            "deep",
            "--compress",
            "--budget",
            "20k",
            "--out-dir",
        ])
        .arg(&out_dir)
        .assert()
        .success();

    let code = fs::read_to_string(out_dir.join("code.txt"))?;
    // Compressed code should still have file markers
    assert!(code.contains("// ==="));
    Ok(())
}

// ===========================================================================
// 11. Tool metadata in manifest
// ===========================================================================

#[test]
fn handoff_manifest_tool_has_version() -> Result<()> {
    let parsed = run_handoff(&["--budget", "5k"])?;
    assert_eq!(
        parsed.pointer("/tool/name").and_then(Value::as_str),
        Some("tokmd")
    );
    assert!(
        parsed
            .pointer("/tool/version")
            .is_some_and(Value::is_string),
        "tool should have version"
    );
    Ok(())
}

#[test]
fn handoff_work_order_tracks_effective_ranking_and_excerpted_content() -> Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("example");
    fs::create_dir(&source)?;
    fs::write(source.join("short.rs"), "pub fn short() {}\n")?;
    fs::write(source.join("long.rs"), "pub fn long() {}\n".repeat(2_000))?;
    for metric in ["code", "churn", "hotspot"] {
        let out = dir.path().join(metric);
        tokmd_cmd()
            .current_dir(&source)
            .args([
                "handoff",
                "--rank-by",
                metric,
                "--no-git",
                "--no-smart-exclude",
                "--budget",
                "10000",
                "--max-file-tokens",
                "500",
                "--out-dir",
            ])
            .arg(&out)
            .assert()
            .success();
        let manifest: Value = serde_json::from_slice(&fs::read(out.join("manifest.json"))?)?;
        let order = fs::read_to_string(out.join("work-order.md"))?;
        let included = manifest
            .get("included_files")
            .and_then(Value::as_array)
            .context("missing selection")?;
        ensure!(included.len() == 2);
        ensure!(
            included
                .iter()
                .filter(|f| f.get("policy").and_then(Value::as_str) == Some("head_tail"))
                .count()
                == 1
        );
        ensure!(order.contains("- Rank metric: `code`"));
        if metric == "code" {
            ensure!(!order.contains("Requested rank metric"));
        } else {
            ensure!(order.contains(&format!("Requested rank metric: `{metric}`")));
            ensure!(
                order.contains(
                    manifest
                        .get("fallback_reason")
                        .and_then(Value::as_str)
                        .context("no reason")?
                )
            );
        }
        ensure!(order.contains("Selection policies: 1 `full`, 1 `head_tail`"));
        let code = fs::read_to_string(out.join("code.txt"))?;
        let marker = code
            .split_once(" bytes omitted]")
            .context("missing omission marker")?
            .0;
        let bytes: usize = marker
            .rsplit_once('[')
            .context("missing byte count")?
            .1
            .parse()?;
        ensure!(bytes > 0);
        ensure!(order.contains(&format!(
            "Head/tail limits omitted {bytes} source bytes across 1 file."
        )));
        ensure!(order.contains("git diff") && order.contains("code.txt"));
    }
    Ok(())
}

#[test]
fn handoff_head_tail_policy_need_not_omit_any_source() -> Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("files");
    fs::create_dir(&source)?;
    // Line-count estimates exceed the cap, but the entire file fits in the
    // byte allowance. A marker-like string in source must not affect totals.
    let text = format!("# [42 bytes omitted]\n{}", "x=0\n".repeat(200));
    fs::write(source.join("small.py"), &text)?;
    let out = dir.path().join("bundle");
    tokmd_cmd()
        .current_dir(&source)
        .args([
            "handoff",
            "--preset",
            "minimal",
            "--config",
            "none",
            "--no-git",
            "--max-file-tokens",
            "500",
            "--budget",
            "10000",
            "--out-dir",
        ])
        .arg(&out)
        .arg(".")
        .assert()
        .success();
    let manifest: Value = serde_json::from_slice(&fs::read(out.join("manifest.json"))?)?;
    ensure!(
        manifest
            .pointer("/included_files/0/policy")
            .and_then(Value::as_str)
            == Some("head_tail")
    );
    let order = fs::read_to_string(out.join("work-order.md"))?;
    let code = fs::read_to_string(out.join("code.txt"))?;
    ensure!(code.contains(&text));
    ensure!(order.contains(&format!(
        "The renderer read {} bytes from 1 file before excerpting or compression.",
        text.len()
    )));
    ensure!(order.contains("Selection policies: 0 `full`, 1 `head_tail`"));
    ensure!(!order.contains("limits omitted") && !order.contains("omitted middle"));
    Ok(())
}

#[test]
fn handoff_reports_measured_reads_and_output_separately_from_estimates() -> Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("src");
    fs::create_dir(&source)?;
    // Blank lines, multibyte text, CRLF and a final bare CR exercise both
    // Full render paths. HeadTail still reads the omitted middle.
    let short = "x = 'λ'\r\n \r\n\r\ny = 2\r";
    let long = "n = '界'\r\n\r\n".repeat(2_000);
    fs::write(source.join("short.py"), short)?;
    fs::write(source.join("long.py"), &long)?;
    let source_bytes = short.len() + long.len();
    for strategy in ["greedy", "spread"] {
        for compress in [false, true] {
            let out = dir.path().join(format!("{strategy}-{compress}"));
            let mut cmd = tokmd_cmd();
            cmd.current_dir(&source).args([
                "handoff",
                "--config",
                "none",
                "--preset",
                "minimal",
                "--no-git",
                "--no-smart-exclude",
                "--strategy",
                strategy,
                "--budget",
                "10000",
                "--max-file-tokens",
                "500",
            ]);
            if compress {
                cmd.arg("--compress");
            }
            cmd.arg("--out-dir").arg(&out).arg(".").assert().success();
            let manifest: Value = serde_json::from_slice(&fs::read(out.join("manifest.json"))?)?;
            let order = fs::read_to_string(out.join("work-order.md"))?;
            let code = fs::read_to_string(out.join("code.txt"))?;
            ensure!(order.contains("Selection policies: 1 `full`, 1 `head_tail`"));
            ensure!(order.contains("Head/tail limits omitted"));
            let estimate = manifest
                .pointer("/token_estimation/source_bytes")
                .and_then(Value::as_u64)
                .context("missing byte estimate")?;
            ensure!(estimate > source_bytes as u64);
            ensure!(
                manifest
                    .pointer("/code_audit/output_bytes")
                    .and_then(Value::as_u64)
                    == Some(code.len() as u64)
            );
            ensure!(code.contains(if compress {
                "x = 'λ'\ny = 2\r\n"
            } else {
                short
            }));
            ensure!(order.contains(&format!(
                "The renderer read {source_bytes} bytes from 2 files before excerpting or compression."
            )));
            ensure!(order.contains(&format!(
                "`code.txt` contains {} bytes including headings and separators.",
                code.len()
            )));
            ensure!(
                order.contains("`map.jsonl`") && order.contains("`token_estimation.source_bytes`")
            );
        }
    }
    Ok(())
}

#[test]
fn handoff_distinguishes_empty_excerpts_from_partial_and_complete_output() -> Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("src");
    fs::create_dir(&source)?;
    let text = "def only_source():\n    return \"a very specific middle\"\n".repeat(40);
    fs::write(source.join("only.py"), &text)?;
    for (budget, all, some) in [
        ("1", true, true),
        ("50", false, true),
        ("10000", false, false),
    ] {
        let out = dir.path().join(budget);
        let run = tokmd_cmd()
            .current_dir(&source)
            .args([
                "handoff",
                "--config",
                "none",
                "--preset",
                "minimal",
                "--no-git",
                "--no-smart-exclude",
                "--budget",
                budget,
                "--max-file-tokens",
                budget,
                "--out-dir",
            ])
            .arg(&out)
            .arg(".")
            .assert()
            .success();
        let stderr = std::str::from_utf8(&run.get_output().stderr)?;
        let order = fs::read_to_string(out.join("work-order.md"))?;
        let code = fs::read_to_string(out.join("code.txt"))?;
        ensure!(code.contains("bytes omitted") == some);
        ensure!(code.contains("def only_source") != all);
        for message in [stderr, order.as_str()] {
            ensure!(
                message.contains("Head/tail limits omitted") == some,
                "{budget} {message}"
            );
            ensure!(
                message.contains("No source text remains") == all,
                "{budget} {message}"
            );
            if all {
                ensure!(message.contains(&format!("omitted {} source bytes", text.len())));
                ensure!(message.contains("--budget"));
            }
        }
        ensure!(order.contains("`code_audit.overhead_bytes`"));
    }
    Ok(())
}

#[test]
fn handoff_counts_retained_fragments_after_blank_line_compression() -> Result<()> {
    let dir = tempdir()?;
    let source = dir.path().join("src");
    fs::create_dir(&source)?;
    let pad = "\n".repeat(64);
    fs::write(source.join("padded.py"), format!("{pad}x=1\n{pad}"))?;
    for mixed in [false, true] {
        if mixed {
            fs::write(source.join("visible.py"), "y=2\n")?;
        }
        let out = dir.path().join(format!("out-{mixed}"));
        let run = tokmd_cmd()
            .current_dir(&source)
            .args([
                "handoff",
                "--config",
                "none",
                "--preset",
                "minimal",
                "--no-git",
                "--no-smart-exclude",
                "--budget",
                "1000",
                "--max-file-tokens",
                "10",
                "--compress",
                "--out-dir",
            ])
            .arg(&out)
            .arg(".")
            .assert()
            .success();
        let stderr = std::str::from_utf8(&run.get_output().stderr)?;
        let order = fs::read_to_string(out.join("work-order.md"))?;
        let code = fs::read_to_string(out.join("code.txt"))?;
        // The allowance keeps 40 newline bytes. Compression removes them.
        // Only the 92 bytes removed by the excerpt count toward the marker.
        ensure!(code.contains("[92 bytes omitted]") && !code.contains("x=1"));
        ensure!(code.contains("y=2") == mixed);
        for message in [stderr, order.as_str()] {
            ensure!(message.contains("omitted 92 source bytes"));
            ensure!(
                message.contains("No source text remains") != mixed,
                "{message}"
            );
        }
        if mixed {
            ensure!(order.contains("1 `full`, 1 `head_tail`"));
        }
    }
    Ok(())
}
