#![cfg(feature = "analysis")]

//! Deep CLI integration tests for `tokmd run`, `tokmd cockpit`, and
//! `tokmd badge` commands.

mod common;

#[path = "support/export_jsonl.rs"]
mod export_jsonl;
#[path = "support/fixture_export.rs"]
mod fixture_export;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use anyhow::Context as _;
use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::tempdir;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(std::path::Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))))
}

fn tokmd_on_fixtures() -> Command {
    let mut cmd = tokmd_cmd();
    cmd.current_dir(common::fixture_root());
    cmd
}

/// Run `tokmd run` on the fixture tree into `output_dir` and return the path.
fn run_to_dir(output_dir: &std::path::Path) {
    tokmd_on_fixtures()
        .args(["run", "--output-dir"])
        .arg(output_dir)
        .arg(".")
        .assert()
        .success();
}

// =========================================================================
// 1. `tokmd run` tests
// =========================================================================

#[test]
fn run_produces_output_directory_with_artifacts() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_out");
    run_to_dir(&out);

    assert!(out.join("receipt.json").exists(), "receipt.json missing");
    assert!(out.join("lang.json").exists(), "lang.json missing");
    assert!(out.join("module.json").exists(), "module.json missing");
    assert!(out.join("export.jsonl").exists(), "export.jsonl missing");

    Ok(())
}

#[test]
fn run_receipt_is_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_json");
    run_to_dir(&out);

    let raw = fs::read_to_string(out.join("receipt.json"))?;
    let v: serde_json::Value = serde_json::from_str(&raw).context("receipt must be valid JSON")?;
    assert!(v.is_object(), "receipt should be a JSON object");

    Ok(())
}

#[test]
fn run_includes_lang_module_export_references() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_refs");
    run_to_dir(&out);

    let raw = fs::read_to_string(out.join("receipt.json"))?;
    let v: serde_json::Value = serde_json::from_str(&raw)?;
    assert_eq!(v["schema_version"], 2);
    for (key, path, mode) in [
        ("lang_file", "lang.json", "lang"),
        ("module_file", "module.json", "module"),
        ("export_file", "export.jsonl", "export"),
    ] {
        let reference = v
            .get(key)
            .and_then(serde_json::Value::as_str)
            .with_context(|| format!("missing {key}"))?;
        assert_eq!(reference, path);
        let text = fs::read_to_string(out.join(reference))?;
        if mode == "export" {
            fixture_export::check(&export_jsonl::rows(&text)?, None)?;
        } else {
            let receipt: serde_json::Value = serde_json::from_str(&text)?;
            assert_eq!(receipt["mode"], mode);
            assert_eq!(receipt["total"]["files"], 7);
            assert_eq!(receipt["total"]["code"], 26);
            assert!(
                receipt
                    .get("rows")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|rows| !rows.is_empty())
            );
        }
    }
    Ok(())
}

#[test]
fn run_output_dir_creates_specified_directory() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let custom = dir.path().join("custom").join("nested");
    assert!(!custom.exists(), "should not pre-exist");

    run_to_dir(&custom);
    assert!(custom.exists(), "output dir should be created");
    assert!(custom.join("receipt.json").exists());

    Ok(())
}

#[test]
fn run_receipt_has_schema_version() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_sv");
    run_to_dir(&out);

    let v: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("receipt.json"))?)?;
    assert_eq!(v["schema_version"], 2, "schema_version should be 2");

    Ok(())
}

#[test]
fn run_lang_json_has_languages() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_lang");
    run_to_dir(&out);

    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(out.join("lang.json"))?)?;
    assert!(
        v.get("languages").is_some() || v.get("rows").is_some(),
        "lang.json should contain language data"
    );

    Ok(())
}

#[test]
fn run_module_json_is_valid_json() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_mod");
    run_to_dir(&out);

    let raw = fs::read_to_string(out.join("module.json"))?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).context("module.json must be valid JSON")?;
    assert_eq!(v["mode"], "module");
    assert_eq!(v["total"]["files"], 7);
    let rows = v
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("missing module rows")?;
    assert_eq!(rows.len(), 2);
    for (name, files) in [("(root)", 6), ("src", 1)] {
        assert!(
            rows.iter()
                .any(
                    |row| row.get("module").and_then(serde_json::Value::as_str) == Some(name)
                        && row.get("files").and_then(serde_json::Value::as_u64) == Some(files)
                ),
            "missing module {name}"
        );
    }
    Ok(())
}

#[test]
fn run_export_jsonl_has_lines() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_export");
    run_to_dir(&out);

    let raw = fs::read_to_string(out.join("export.jsonl"))?;
    fixture_export::check(&export_jsonl::rows(&raw)?, None)?;
    Ok(())
}

#[test]
fn run_redact_paths_hides_raw_paths() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_redact");

    tokmd_on_fixtures()
        .args(["run", "--output-dir"])
        .arg(&out)
        .args(["--redact", "paths", "."])
        .assert()
        .success();

    let export_raw = fs::read_to_string(out.join("export.jsonl"))?;
    let rows = export_jsonl::rows(&export_raw)?;
    let mut identities = Vec::new();
    for row in &rows {
        let path = row
            .get("path")
            .and_then(serde_json::Value::as_str)
            .context("missing masked path")?;
        let stem = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .context("missing masked stem")?;
        assert_eq!(stem.len(), 16);
        assert!(stem.bytes().all(|c| c.is_ascii_hexdigit()));
        identities.push((
            row.get("lang")
                .and_then(serde_json::Value::as_str)
                .context("missing language")?,
            row.get("kind")
                .and_then(serde_json::Value::as_str)
                .context("missing row kind")?,
        ));
    }
    identities.sort_unstable();
    assert_eq!(
        identities,
        [
            ("JavaScript", "child"),
            ("JavaScript", "parent"),
            ("Markdown", "parent"),
            ("Markdown", "parent"),
            ("Rust", "child"),
            ("Rust", "parent"),
            ("Rust", "parent"),
            ("Rust", "parent"),
            ("TOML", "parent")
        ]
    );
    for name in [
        "Cargo.toml",
        "README.md",
        "large.rs",
        "mixed.md",
        "script.js",
        "space file.rs",
        "src/main.rs",
    ] {
        assert!(
            !export_raw.contains(name),
            "raw path {name} survived redaction"
        );
    }
    Ok(())
}

#[test]
fn run_on_empty_dir_produces_valid_receipt() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let empty = dir.path().join("empty_src");
    fs::create_dir_all(&empty)?;
    // Create a .git marker so ignore crate works
    fs::create_dir_all(empty.join(".git"))?;
    let out = dir.path().join("run_empty");

    tokmd_cmd()
        .current_dir(&empty)
        .args(["run", "--output-dir"])
        .arg(&out)
        .arg(".")
        .assert()
        .success();

    let v: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("receipt.json"))?)?;
    assert_eq!(v["schema_version"], 2);

    Ok(())
}

#[test]
fn run_determinism_two_runs_identical() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out1 = dir.path().join("det1");
    let out2 = dir.path().join("det2");
    run_to_dir(&out1);
    run_to_dir(&out2);

    // Only the envelope timestamp may vary. Keep every export row and its order.
    for file in ["lang.json", "module.json", "export.jsonl"] {
        let read = |dir: &std::path::Path| -> anyhow::Result<Vec<serde_json::Value>> {
            let text = fs::read_to_string(dir.join(file))?;
            let (mut header, rows) = if file == "export.jsonl" {
                let rows = export_jsonl::rows(&text)?;
                fixture_export::check(&rows, None)?;
                (
                    serde_json::from_str::<serde_json::Value>(
                        text.lines().next().context("missing export header")?,
                    )?,
                    rows,
                )
            } else {
                let receipt: serde_json::Value = serde_json::from_str(&text)?;
                assert_eq!(
                    receipt
                        .pointer("/total/files")
                        .and_then(serde_json::Value::as_u64),
                    Some(7)
                );
                (receipt, Vec::new())
            };
            let timestamp = header
                .as_object_mut()
                .context("expected a receipt")?
                .remove("generated_at_ms")
                .context("missing generation time")?;
            assert!(
                timestamp.as_u64().is_some(),
                "invalid timestamp {timestamp}"
            );
            Ok(std::iter::once(header).chain(rows).collect())
        };
        assert_eq!(
            read(&out1)?,
            read(&out2)?,
            "{file} changed across identical runs"
        );
    }
    Ok(())
}

#[test]
fn run_receipt_generated_at_ms_is_present() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("run_ts");
    run_to_dir(&out);

    let v: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out.join("receipt.json"))?)?;
    assert!(
        v["generated_at_ms"].is_number(),
        "receipt should have generated_at_ms"
    );

    Ok(())
}

// =========================================================================
// 2. `tokmd cockpit` tests
// =========================================================================

/// Helper: create a minimal git repo with two branches for cockpit tests.
/// Returns the tempdir (caller must keep it alive).
#[cfg(feature = "git")]
fn setup_cockpit_repo() -> anyhow::Result<Option<tempfile::TempDir>> {
    if !common::git_available() {
        return Ok(None);
    }
    let dir = tempdir()?;

    common::try_init_git_repo(dir.path())?;

    fs::write(dir.path().join("lib.rs"), "fn hello() {}\n")?;
    common::try_git_add_commit(dir.path(), "Initial commit")?;

    common::try_git_checkout_new_branch(dir.path(), "feature")?;
    fs::write(dir.path().join("new.rs"), "fn new_func() {}\n")?;
    common::try_git_add_commit(dir.path(), "Add new file")?;

    Ok(Some(dir))
}

#[test]
#[cfg(feature = "git")]
fn cockpit_json_has_schema_version() -> anyhow::Result<()> {
    let dir = match setup_cockpit_repo()? {
        Some(d) => d,
        None => {
            eprintln!("Skipping: git not available");
            return Ok(());
        }
    };

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "cockpit", "--base", "main", "--head", "HEAD", "--format", "json",
        ])
        .output()?;

    assert!(output.status.success(), "cockpit failed: {output:?}");

    let v: serde_json::Value = serde_json::from_str(&String::from_utf8(output.stdout)?)?;
    assert_eq!(v["schema_version"], 3, "cockpit schema_version should be 3");

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn cockpit_json_has_composition() -> anyhow::Result<()> {
    let dir = match setup_cockpit_repo()? {
        Some(d) => d,
        None => return Ok(()),
    };

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "cockpit", "--base", "main", "--head", "HEAD", "--format", "json",
        ])
        .output()?;

    assert!(output.status.success(), "cockpit failed: {output:?}");

    let v: serde_json::Value = serde_json::from_str(&String::from_utf8(output.stdout)?)?;
    assert!(
        v.get("composition").is_some(),
        "cockpit should include composition"
    );

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn cockpit_json_has_code_health() -> anyhow::Result<()> {
    let dir = match setup_cockpit_repo()? {
        Some(d) => d,
        None => return Ok(()),
    };

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "cockpit", "--base", "main", "--head", "HEAD", "--format", "json",
        ])
        .output()?;

    assert!(output.status.success(), "cockpit failed: {output:?}");

    let v: serde_json::Value = serde_json::from_str(&String::from_utf8(output.stdout)?)?;
    assert!(
        v.get("code_health").is_some(),
        "cockpit should include code_health"
    );

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn cockpit_json_has_change_surface() -> anyhow::Result<()> {
    let dir = match setup_cockpit_repo()? {
        Some(d) => d,
        None => return Ok(()),
    };

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "cockpit", "--base", "main", "--head", "HEAD", "--format", "json",
        ])
        .output()?;

    assert!(output.status.success(), "cockpit failed: {output:?}");

    let v: serde_json::Value = serde_json::from_str(&String::from_utf8(output.stdout)?)?;
    assert!(
        v.get("change_surface").is_some(),
        "cockpit should include change_surface"
    );

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn cockpit_json_has_evidence_and_risk() -> anyhow::Result<()> {
    let dir = match setup_cockpit_repo()? {
        Some(d) => d,
        None => return Ok(()),
    };

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "cockpit", "--base", "main", "--head", "HEAD", "--format", "json",
        ])
        .output()?;

    assert!(output.status.success(), "cockpit failed: {output:?}");

    let v: serde_json::Value = serde_json::from_str(&String::from_utf8(output.stdout)?)?;
    assert!(
        v.get("evidence").is_some(),
        "cockpit should include evidence"
    );
    assert!(v.get("risk").is_some(), "cockpit should include risk");

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn cockpit_md_has_expected_sections() -> anyhow::Result<()> {
    let dir = match setup_cockpit_repo()? {
        Some(d) => d,
        None => return Ok(()),
    };

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "md"])
        .output()?;

    assert!(output.status.success(), "cockpit failed: {output:?}");

    let stdout = String::from_utf8(output.stdout)?;
    assert!(
        stdout.contains("Glass Cockpit") || stdout.contains("Cockpit"),
        "md should contain Glass Cockpit header"
    );
    assert!(
        stdout.contains("Change Surface"),
        "md should contain Change Surface"
    );
    assert!(
        stdout.contains("Composition"),
        "md should contain Composition"
    );

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn cockpit_json_has_review_plan() -> anyhow::Result<()> {
    let dir = match setup_cockpit_repo()? {
        Some(d) => d,
        None => return Ok(()),
    };

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args([
            "cockpit", "--base", "main", "--head", "HEAD", "--format", "json",
        ])
        .output()?;

    assert!(output.status.success(), "cockpit failed: {output:?}");

    let v: serde_json::Value = serde_json::from_str(&String::from_utf8(output.stdout)?)?;
    assert!(
        v.get("review_plan").is_some(),
        "cockpit should include review_plan"
    );

    Ok(())
}

#[test]
#[cfg(feature = "git")]
fn cockpit_handles_no_git_history_gracefully() -> anyhow::Result<()> {
    if !common::git_available() {
        eprintln!("Skipping: git not available");
        return Ok(());
    }
    let dir = tempdir()?;

    // Directory with a .git marker but no actual git history
    fs::create_dir_all(dir.path().join(".git"))?;
    fs::write(dir.path().join("main.rs"), "fn main() {}")?;

    // cockpit should either fail gracefully or succeed with empty data
    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args(["cockpit", "--base", "main", "--format", "json"])
        .output()?;

    // It's acceptable for the command to fail, but it should not panic
    // (i.e. exit code should be 0 or 1, not a crash signal)
    let code = output.status.code().unwrap_or(-1);
    assert!(
        code == 0 || code == 1 || code == 2,
        "cockpit should exit cleanly, got code {}",
        code
    );

    Ok(())
}

// =========================================================================
// 3. `tokmd badge` tests
// =========================================================================

#[test]
fn badge_lines_produces_svg() {
    tokmd_on_fixtures()
        .args(["badge", "--metric", "lines"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("</svg>"));
}

#[test]
fn badge_svg_is_valid_xml() -> anyhow::Result<()> {
    let output = tokmd_on_fixtures()
        .args(["badge", "--metric", "lines"])
        .output()?;

    assert!(output.status.success());
    let svg = String::from_utf8(output.stdout)?;
    assert!(svg.starts_with('<'), "SVG should start with <");
    assert!(svg.contains("</svg>"), "SVG should have closing tag");
    // Verify basic XML well-formedness: contains xmlns
    assert!(svg.contains("xmlns"), "SVG should contain xmlns attribute");

    Ok(())
}

#[test]
fn badge_contains_metric_label() -> anyhow::Result<()> {
    let output = tokmd_on_fixtures()
        .args(["badge", "--metric", "doc"])
        .output()?;

    assert!(output.status.success());
    let svg = String::from_utf8(output.stdout)?;
    assert!(
        svg.contains("doc") || svg.contains("Doc"),
        "badge should contain the metric label"
    );

    Ok(())
}

#[test]
fn badge_different_metrics_succeed() -> anyhow::Result<()> {
    // Test multiple metric variants
    for metric in &["lines", "tokens", "doc", "blank"] {
        let output = tokmd_on_fixtures()
            .args(["badge", "--metric", metric])
            .output()?;
        assert!(
            output.status.success(),
            "badge --metric {} should succeed",
            metric
        );
        let svg = String::from_utf8(output.stdout)?;
        assert!(
            svg.contains("<svg"),
            "badge --metric {} should produce SVG",
            metric
        );
    }

    Ok(())
}

#[test]
fn badge_output_to_file() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempdir()?;
    let out_file = dir.path().join("badge.svg");

    tokmd_on_fixtures()
        .args(["badge", "--metric", "lines", "--out"])
        .arg(&out_file)
        .assert()
        .success();

    let content = fs::read_to_string(&out_file)?;
    assert!(content.contains("<svg"), "file should contain SVG");
    assert!(content.contains("</svg>"), "file should have closing tag");
    Ok(())
}

#[test]
fn badge_invalid_metric_fails() {
    tokmd_on_fixtures()
        .args(["badge", "--metric", "nonexistent"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid value"));
}
