//! The source named by a diff must supply the measured language rows.

use anyhow::{Context, Result};
use assert_cmd::Command;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::time::Duration;
use tempfile::tempdir;

fn tokmd() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command.args(["--no-progress", "--config", "none"]);
    command.timeout(Duration::from_secs(10));
    command
}

fn receipt(code: u64) -> String {
    json!({
        "schema_version": 2, "generated_at_ms": 0,
        "tool": {"name": "tokmd", "version": "test"},
        "mode": "lang", "status": "complete", "warnings": [],
        "scan": {
            "paths": ["fixture-source"], "excluded": [], "config": "none",
            "hidden": false, "no_ignore": false, "no_ignore_parent": false,
            "no_ignore_dot": false, "no_ignore_vcs": false,
            "treat_doc_strings_as_comments": false
        },
        "args": {"format": "json", "top": 0, "with_files": false, "children": "collapse"},
        "rows": [{"lang": "Rust", "code": code, "lines": code, "files": 1,
                  "bytes": code * 10, "tokens": code * 2, "avg_lines": code}],
        "total": {"code": code, "lines": code, "files": 1, "bytes": code * 10,
                  "tokens": code * 2, "avg_lines": code},
        "with_files": false, "children": "collapse", "top": 0
    })
    .to_string()
}

fn assert_delta(from: &Path, to: &Path) -> Result<()> {
    let output = tokmd()
        .args(["diff", "--format", "json", "--from"])
        .arg(from)
        .arg("--to")
        .arg(to)
        .assert()
        .success()
        .get_output()
        .clone();
    let diff: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(diff["from_source"], from.to_string_lossy().as_ref());
    assert_eq!(diff["to_source"], to.to_string_lossy().as_ref());
    assert_eq!(diff["totals"]["delta_code"], 15);
    let rust = diff
        .get("diff_rows")
        .and_then(Value::as_array)
        .context("diff rows")?
        .iter()
        .find(|row| row.get("lang").and_then(Value::as_str) == Some("Rust"))
        .context("Rust diff")?;
    assert_eq!(rust["old_code"], 10);
    assert_eq!(rust["new_code"], 25);
    assert_eq!(rust["delta_code"], 15);
    Ok(())
}

#[test]
fn direct_receipt_json_without_sibling_uses_selected_file() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(&from, receipt(10))?;
    fs::write(&to, receipt(25))?;
    assert_delta(&from, &to)?;
    Ok(())
}

#[test]
fn direct_receipt_json_ignores_conflicting_or_malformed_sibling() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    let sibling = root.path().join("lang.json");
    let selected = receipt(10);
    fs::write(&from, &selected)?;
    fs::write(&to, receipt(25))?;
    for unrelated in [receipt(900), "not JSON".to_owned()] {
        fs::write(&sibling, &unrelated)?;
        assert_delta(&from, &to)?;
        assert_eq!(fs::read_to_string(&from)?, selected);
        assert_eq!(fs::read_to_string(&sibling)?, unrelated);
    }
    Ok(())
}

#[test]
fn moved_direct_receipt_json_preserves_metrics_and_selected_identity() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("lang.json");
    let to = root.path().join("new.json");
    fs::write(&from, receipt(10))?;
    fs::write(&to, receipt(25))?;
    assert_delta(&from, &to)?;
    let moved = root.path().join("moved");
    fs::create_dir(&moved)?;
    let moved_from = moved.join("receipt.json");
    fs::rename(from, &moved_from)?;
    assert_delta(&moved_from, &to)?;
    Ok(())
}

#[test]
fn missing_selected_receipt_does_not_use_existing_sibling() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(root.path().join("lang.json"), receipt(10))?;
    fs::write(&to, receipt(25))?;
    let output = tokmd()
        .args(["diff", "--format", "json", "--from"])
        .arg(&from)
        .arg("--to")
        .arg(&to)
        .assert()
        .code(1)
        .get_output()
        .clone();
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("receipt.json"));
    assert!(error.contains("path does not exist"));
    // Identical argv recovers once the selected baseline actually exists.
    fs::write(&from, receipt(10))?;
    assert_delta(&from, &to)?;
    Ok(())
}

#[test]
fn moved_run_manifest_still_uses_sibling_and_missing_sibling_fails() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    fs::write(run.join("lang.json"), receipt(10))?;
    let manifest = br#"{"schema_version":2,"generated_at_ms":0,"lang_file":"lang.json","module_file":"module.json","export_file":"export.jsonl"}"#;
    fs::write(run.join("receipt.json"), manifest)?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    assert_delta(&run.join("receipt.json"), &to)?;
    assert_delta(&run, &to)?;
    let moved = root.path().join("moved-run");
    fs::rename(run, &moved)?;
    assert_delta(&moved.join("receipt.json"), &to)?;
    fs::remove_file(moved.join("lang.json"))?;
    let output = tokmd()
        .args(["diff", "--format", "json", "--from"])
        .arg(moved.join("receipt.json"))
        .arg("--to")
        .arg(&to)
        .assert()
        .code(1)
        .get_output()
        .clone();
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("lang.json"));
    fs::write(moved.join("lang.json"), receipt(10))?;
    assert_delta(&moved.join("receipt.json"), &to)?;
    assert_eq!(fs::read(moved.join("receipt.json"))?, manifest);
    Ok(())
}

fn assert_formats(from: &Path, to: &Path, old: i64, delta: i64) -> Result<()> {
    let output = tokmd()
        .args(["diff", "--format", "json"])
        .arg(from)
        .arg(to)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let diff: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(diff["from_source"], from.to_string_lossy().as_ref());
    assert_eq!(diff["to_source"], to.to_string_lossy().as_ref());
    assert_eq!(diff["totals"]["delta_code"], delta);
    for compact in [false, true] {
        let mut command = tokmd();
        command.args(["diff", "--color", "never"]).arg(from).arg(to);
        if compact {
            command.arg("--compact");
        }
        let output = command.output()?;
        assert!(output.status.success(), "{output:?}");
        let md = String::from_utf8(output.stdout)?;
        assert!(
            md.starts_with(&format!("## Diff: {} → {}\n", from.display(), to.display())),
            "{md}"
        );
        let summary = if compact {
            format!("|From LOC|{old}|\n|To LOC|25|\n|Delta LOC|+{delta}|")
        } else {
            format!("|LOC|{old}|25|+{delta}|")
        };
        assert!(md.contains(&summary), "{md}");
    }
    Ok(())
}

#[test]
fn both_explicit_receipts_win_in_json_and_both_markdown_modes() -> Result<()> {
    let root = tempdir()?;
    for (name, code) in [("old", 10), ("new", 25)] {
        let dir = root.path().join(name);
        fs::create_dir(&dir)?;
        fs::write(dir.join("lang.json"), receipt(900))?;
        let selected = dir.join("receipt.json");
        fs::write(&selected, receipt(code))?;
    }
    assert_formats(
        &root.path().join("old/receipt.json"),
        &root.path().join("new/receipt.json"),
        10,
        15,
    )
}

#[test]
fn run_declaration_wins_over_default_for_directory_and_manifest() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    let manifest = run.join("receipt.json");
    fs::write(
        &manifest,
        r#"{"schema_version":2,"generated_at_ms":0,"lang_file":"declared.json","module_file":"module.json","export_file":"export.jsonl"}"#,
    )?;
    fs::write(run.join("lang.json"), receipt(10))?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    for source in [&manifest, &run] {
        let output = tokmd().arg("diff").arg(source).arg(&to).output()?;
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("declared.json"));
    }
    fs::write(run.join("declared.json"), receipt(5))?;
    assert_formats(&manifest, &to, 5, 20)?;
    assert_formats(&run, &to, 5, 20)?;
    fs::write(&manifest, r#"{"artifacts":["lang.json"]}"#)?;
    assert_delta(&manifest, &to)
}

#[test]
fn bad_selected_input_cannot_borrow_a_valid_sibling() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(root.path().join("lang.json"), receipt(900))?;
    fs::write(&to, receipt(25))?;
    let mut ambiguous: Value = serde_json::from_str(&receipt(10))?;
    let fields = ambiguous.as_object_mut().context("language receipt")?;
    fields.insert("lang_file".into(), json!("lang.json"));
    fields.insert("export_file".into(), json!("export.jsonl"));
    fields.insert("module_file".into(), json!("module.json"));
    for input in [
        "{".to_owned(),
        r#"{"lang_file":"lang.json"}"#.to_owned(),
        r#"{"artifacts":["module.json"]}"#.to_owned(),
        r#"{"artifacts":["lang.json"],"rows":[]}"#.to_owned(),
        receipt(10).replace(r#""mode":"lang""#, r#""mode":"module""#),
        ambiguous.to_string(),
    ] {
        fs::write(&from, input)?;
        let output = tokmd()
            .args(["diff", "--format", "json", "--from"])
            .arg(&from)
            .arg("--to")
            .arg(&to)
            .output()?;
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr)?;
        assert!(error.contains(from.to_string_lossy().as_ref()), "{error}");
        assert!(error.contains("regenerate the receipt"), "{error}");
    }
    fs::write(&from, receipt(10))?;
    assert_delta(&from, &to)
}

#[cfg(unix)]
#[test]
fn dangling_manifest_does_not_fall_back_to_language_data() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    fs::write(run.join("lang.json"), receipt(10))?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    std::os::unix::fs::symlink("missing.json", run.join("receipt.json"))?;
    let output = tokmd().arg("diff").arg(&run).arg(&to).output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("receipt.json"));
    fs::write(run.join("missing.json"), r#"{"artifacts":["lang.json"]}"#)?;
    assert_delta(&run, &to)
}
