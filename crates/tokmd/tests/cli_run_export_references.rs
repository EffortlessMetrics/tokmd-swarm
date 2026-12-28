#![cfg(feature = "analysis")]
//! Run receipts can chain to other manifests but must terminate in export data.

use std::fs;
use std::path::Path;
use std::process::Output;
use std::time::Duration;

use anyhow::{Context, Result};
use assert_cmd::Command;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

fn tokmd(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command
        .current_dir(root)
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .env("TOKMD_CONFIG", root.join("tokmd.toml"))
        .env("RAYON_NUM_THREADS", "1")
        .timeout(Duration::from_secs(10))
        .args(["--no-progress", "--config", "none"]);
    command
}

fn run() -> Result<TempDir> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("tokmd.toml"), "")?;
    fs::write(root.join("lib.rs"), "pub fn answer() -> i32 { 42 }\n")?;
    tokmd(root)
        .args(["run", "lib.rs", "--output-dir", "run"])
        .assert()
        .success();
    Ok(dir)
}

fn link(path: &Path, target: &str) -> Result<()> {
    let receipt = json!({"schema_version": 2, "generated_at_ms": 0,
        "lang_file": "lang.json", "module_file": "module.json", "export_file": target});
    fs::write(path, receipt.to_string())?;
    Ok(())
}

fn analyze(root: &Path, source: &Path, format: &str) -> Result<Output> {
    Ok(tokmd(root)
        .arg("analyze")
        .arg(source)
        .args(["--no-git", "--preset", "receipt", "--format", format])
        .output()?)
}

fn assert_failure(output: Output, expected: &[&str]) -> Result<()> {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr)?;
    for text in expected {
        assert!(error.contains(text), "missing {text}: {error}");
    }
    assert!(!error.contains("stack overflow"), "{error}");
    Ok(())
}

fn assert_receipt(output: Output, payload: &Path) -> Result<Value> {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    let analysis: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(analysis["derived"]["totals"]["files"], 1);
    assert_eq!(analysis["derived"]["totals"]["code"], 1);
    let source = analysis.get("source").context("analysis source")?;
    assert_eq!(source["export_path"], payload.to_string_lossy().as_ref());
    assert_eq!(source["export_schema_version"], 2);
    assert_eq!(source["module_roots"], json!(["crates", "packages"]));
    assert_eq!(source["module_depth"], 2);
    assert_eq!(source["children"], "separate");
    source
        .get("export_generated_at_ms")
        .cloned()
        .context("export timestamp")
}

#[test]
fn cycles_fail_locally_and_the_repaired_run_retries_identical_arguments() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let run = root.join("run");
    let manifest = run.join("receipt.json");
    let original = fs::read(&manifest)?;
    let second = run.join("second.json");
    link(&second, "./receipt.json")?;
    for (target, offender) in [("./receipt.json", &manifest), ("second.json", &second)] {
        for entry in [&manifest, &run] {
            for format in ["md", "json"] {
                link(&manifest, target)?;
                assert_failure(
                    analyze(root, entry, format)?,
                    &[
                        "run receipt cycle",
                        &offender.to_string_lossy(),
                        "Set export_file",
                    ],
                )?;
                fs::write(&manifest, &original)?;
                let output = analyze(root, entry, format)?;
                if format == "json" {
                    assert_receipt(output, &run.join("export.jsonl"))?;
                } else {
                    assert!(output.status.success(), "{output:?}");
                    assert!(output.stdout.starts_with(b"# tokmd analysis\n"));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn nested_run_uses_original_root_and_preserves_export_metadata() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let run = root.join("run");
    let payload = run.join("export.jsonl");
    let expected = assert_receipt(analyze(root, &payload, "json")?, &payload)?;
    assert!(expected.is_number());
    let nested = run.join("nested");
    fs::create_dir(&nested)?;
    let mut target = String::from("export.jsonl");
    for index in 0..256 {
        let name = format!("nested/{index}.json");
        link(&run.join(&name), &target)?;
        target = name;
    }
    link(&run.join("receipt.json"), &target)?;
    let actual = assert_receipt(analyze(root, &run, "json")?, &payload)?;
    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn invalid_manifest_or_payload_never_falls_back_to_other_data() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let run = root.join("run");
    let manifest = run.join("receipt.json");
    fs::write(&manifest, "{")?;
    assert_failure(
        analyze(root, &run, "json")?,
        &["receipt.json", "Failed to parse"],
    )?;
    link(&manifest, "broken.jsonl")?;
    assert_failure(
        analyze(root, &run, "json")?,
        &["broken.jsonl", "receipt.json"],
    )?;
    fs::write(run.join("broken.jsonl"), "\r\n{\r\n")?;
    assert_failure(
        analyze(root, &manifest, "json")?,
        &["broken.jsonl", "JSONL line 2"],
    )?;
    link(&manifest, ".")?;
    assert_failure(
        analyze(root, &run, "json")?,
        &["receipt.json", "directory", "Set export_file"],
    )?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn symlink_alias_cannot_bypass_cycle_detection() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let run = root.join("run");
    let manifest = run.join("receipt.json");
    std::os::unix::fs::symlink(&manifest, run.join("alias"))?;
    link(&manifest, "alias")?;
    assert_failure(
        analyze(root, &manifest, "json")?,
        &["receipt.json", "alias", "run receipt cycle"],
    )
}

#[test]
fn linked_source_or_csv_must_not_turn_into_a_fresh_scan() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let run = root.join("run");
    let manifest = run.join("receipt.json");
    for (name, content) in [
        ("lib.rs", "pub fn unrelated() {}\n"),
        ("export.csv", "lang,code\nRust,1\n"),
    ] {
        let target = run.join(name);
        fs::write(&target, content)?;
        link(&manifest, name)?;
        assert_failure(
            analyze(root, &run, "json")?,
            &["receipt.json", name, "Set export_file"],
        )?;
    }
    let direct = analyze(root, &run.join("lib.rs"), "json")?;
    assert!(direct.status.success(), "{direct:?}");
    let report: Value = serde_json::from_slice(&direct.stdout)?;
    assert_eq!(report["derived"]["totals"]["code"], 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn dangling_manifest_shadows_an_otherwise_valid_export() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let run = root.join("run");
    let manifest = run.join("receipt.json");
    fs::rename(&manifest, run.join("original.json"))?;
    std::os::unix::fs::symlink("missing.json", &manifest)?;
    assert_failure(analyze(root, &run, "json")?, &["receipt.json"])?;
    fs::rename(run.join("original.json"), run.join("missing.json"))?;
    assert_receipt(analyze(root, &run, "json")?, &run.join("export.jsonl"))?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn non_regular_run_artifacts_fail_before_opening() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let run = root.join("run");
    let manifest = run.join("receipt.json");
    let payload = run.join("pipe.jsonl");
    Command::new("mkfifo").arg(&payload).assert().success();
    link(&manifest, "pipe.jsonl")?;
    for entry in [&run, &manifest, &payload] {
        assert_failure(
            analyze(root, entry, "json")?,
            &["regular file", "pipe.jsonl"],
        )?;
    }
    fs::rename(&payload, &manifest)?;
    assert_failure(
        analyze(root, &run, "json")?,
        &["regular file", "receipt.json"],
    )
}

#[test]
fn withdrawn_exports_do_not_fall_back_to_a_live_scan() -> Result<()> {
    let dir = run()?;
    let root = dir.path();
    let reserved = root.join("run/.tokmd-bundle-stage");
    fs::create_dir(&reserved)?;
    for name in ["receipt.json", "export.jsonl"] {
        let input = Path::new("run").join(name);
        fs::rename(root.join(&input), reserved.join(name))?;
        assert_failure(
            analyze(root, &input, "json")?,
            &["in progress or requires recovery"],
        )?;
        fs::rename(reserved.join(name), root.join(&input))?;
    }
    fs::remove_dir(&reserved)?;
    let payload = Path::new("run").join("export.jsonl");
    assert_receipt(analyze(root, &payload, "json")?, &payload)?;
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_exports_honor_both_reservations_and_retry_with_the_alias() -> Result<()> {
    use std::os::unix::fs::symlink;
    let dir = run()?;
    let root = dir.path();
    let alias = Path::new("aliases/export.jsonl");
    fs::create_dir(root.join("aliases"))?;
    symlink("../run/export.jsonl", root.join("aliases/link.jsonl"))?;
    symlink("link.jsonl", root.join(alias))?;
    symlink("../run/lang.json", root.join("aliases/lang.json"))?;
    for parent in ["run", "aliases"] {
        let stage = root.join(parent).join(".tokmd-bundle-stage");
        fs::create_dir(&stage)?;
        assert_failure(
            analyze(root, alias, "json")?,
            &["in progress or requires recovery"],
        )?;
        assert_failure(
            tokmd(root)
                .args(["diff", "aliases/lang.json", "aliases/lang.json"])
                .output()?,
            &["in progress or requires recovery"],
        )?;
        fs::remove_dir(stage)?;
        assert_receipt(analyze(root, alias, "json")?, alias)?;
        tokmd(root)
            .args(["diff", "aliases/lang.json", "aliases/lang.json"])
            .assert()
            .success();
    }
    Ok(())
}

#[test]
fn gate_retries_json_reports_and_baselines_only_after_the_writer_finishes() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    fs::write(root.join("tokmd.toml"), "")?;
    fs::create_dir(root.join("out"))?;
    fs::write(root.join("policy.toml"), "rules = []\n")?;
    for path in ["out/report.json", "independent.json"] {
        fs::write(root.join(path), r#"{"schema_version":2}"#)?;
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink("out/report.json", root.join("alias.json"))?;
    let inputs = [
        "out/report.json",
        #[cfg(unix)]
        "alias.json",
    ];
    let gate = |input: &str, baseline: Option<&str>| {
        let mut cmd = tokmd(root);
        cmd.args(["gate", "--format", "json", input, "--policy", "policy.toml"]);
        if let Some(path) = baseline {
            cmd.args(["--baseline", path]);
        }
        cmd.output()
    };
    let stage = root.join("out/.tokmd-bundle-stage");
    for reserved in [false, true, false] {
        if reserved {
            fs::create_dir(&stage)?;
        } else if stage.try_exists()? {
            fs::remove_dir(&stage)?;
        }
        let control = gate("independent.json", None)?;
        assert!(control.status.success(), "{control:?}");
        for path in inputs {
            for result in [gate(path, None)?, gate("independent.json", Some(path))?] {
                if reserved {
                    assert_failure(result, &["in progress or requires recovery"])?;
                } else {
                    assert!(result.status.success(), "{result:?}");
                    let response: Value = serde_json::from_slice(&result.stdout)?;
                    assert_eq!(response.get("passed"), Some(&Value::Bool(true)));
                }
            }
        }
    }
    Ok(())
}
