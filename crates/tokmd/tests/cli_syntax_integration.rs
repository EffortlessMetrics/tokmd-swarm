#![cfg(feature = "ast")]

use assert_cmd::Command;
use serde_json::Value;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
}

fn syntax_fixture() -> &'static str {
    include_str!("../../../fixtures/syntax/typescript/native_boundary.ts")
}

#[test]
fn syntax_command_emits_scoped_review_signals() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("src").join("runtime");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("native_boundary.ts"), syntax_fixture()).unwrap();

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args(["syntax", "src/runtime"])
        .output()
        .expect("tokmd syntax should run");

    assert!(
        output.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["schema"], "tokmd.syntax_receipts.v1");
    assert_eq!(json["status"], "complete");
    assert_eq!(json["paths"][0], "src/runtime");
    assert_eq!(
        json["receipts"][0]["path"],
        "src/runtime/native_boundary.ts"
    );
    assert_eq!(json["receipts"][0]["schema"], "tokmd.syntax_receipt.v1");
    assert!(
        json["receipts"][0]["review_signals"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| { entry["category"] == "native_boundary" && entry["severity"] == "high" })
    );
}

#[test]
fn syntax_command_honors_global_exclude_pattern() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("keep.rs"), "pub fn keep() {}\n").unwrap();
    std::fs::write(src.join("skip.rs"), "pub fn skip() {}\n").unwrap();

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args(["syntax", "--exclude", "**/skip.rs", "src"])
        .output()
        .expect("tokmd syntax should run");

    assert!(
        output.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    let paths: Vec<&str> = json["receipts"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|receipt| receipt["path"].as_str())
        .collect();
    assert!(
        paths.contains(&"src/keep.rs"),
        "kept file should be present: {paths:?}"
    );
    assert!(
        !paths.iter().any(|path| path.ends_with("skip.rs")),
        "excluded file must not appear in receipts: {paths:?}"
    );
}

#[test]
fn syntax_command_records_advisory_receipts_as_partial() {
    let dir = tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("lib.rs"), "pub fn large_enough() {}\n").unwrap();
    std::fs::write(dir.path().join("README.md"), "# docs\n").unwrap();

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args(["syntax", "--max-bytes", "4", "."])
        .output()
        .expect("tokmd syntax should run");

    assert!(
        output.status.success(),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "partial");
    let warnings = json["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|entry| entry.as_str().unwrap().contains("unsupported_language"))
    );
    assert!(
        warnings
            .iter()
            .any(|entry| entry.as_str().unwrap().contains("skipped_too_large"))
    );
}

#[test]
fn syntax_command_fails_after_printing_packet_for_missing_input() {
    let dir = tempdir().unwrap();

    let output = tokmd_cmd()
        .current_dir(dir.path())
        .args(["syntax", "missing.rs"])
        .output()
        .expect("tokmd syntax should run");

    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("syntax receipts failed"),
        "stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["status"], "failed");
    assert!(json["errors"][0].as_str().unwrap().contains("missing.rs"));
}

#[test]
fn syntax_skips_by_policy_and_size_before_decoding_inputs() -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    let dir = tempdir()?;
    let root = dir.path();
    std::fs::create_dir(root.join("generated"))?;
    std::fs::create_dir(root.join("vendor"))?;
    for name in ["archive.bin", "vendor/a.rs", "generated/b.ts", "huge.py"] {
        std::fs::write(root.join(name), [0xff; 9])?;
    }
    std::fs::write(root.join("tiny.py"), "x = 'é'")?;
    let output = tokmd_cmd()
        .current_dir(root)
        .args(["--config", "none", "syntax", "--max-bytes", "8", "."])
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let packet: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        packet.get("status").and_then(Value::as_str),
        Some("partial")
    );
    let rows = packet
        .get("receipts")
        .and_then(Value::as_array)
        .context("receipts")?;
    assert_eq!(rows.len(), 5);
    for (name, reason) in [
        ("archive.bin", "unsupported_language"),
        ("generated/b.ts", "skipped_generated_or_vendor"),
        ("vendor/a.rs", "skipped_generated_or_vendor"),
        ("huge.py", "skipped_too_large"),
        ("tiny.py", "complete"),
    ] {
        let row = rows
            .iter()
            .find(|r| r.get("path").and_then(Value::as_str) == Some(name))
            .context("receipt")?;
        assert_eq!(
            row.get("status").and_then(Value::as_str),
            Some(reason),
            "{name}"
        );
        assert_eq!(
            row.get("source_bytes").and_then(Value::as_u64),
            Some(std::fs::metadata(root.join(name))?.len())
        );
    }
    Ok(())
}

#[test]
fn syntax_still_rejects_unreadable_text_admitted_for_parsing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    std::fs::create_dir(dir.path().join("generated"))?;
    std::fs::write(dir.path().join("generated/raw.rs"), [0xff])?;
    std::fs::write(dir.path().join("empty.rs"), "")?;
    for (limit, success) in [("0", true), ("1", false)] {
        let output = tokmd_cmd()
            .current_dir(dir.path())
            .args([
                "--config",
                "none",
                "syntax",
                "--include-generated-vendor",
                "--max-bytes",
                limit,
                ".",
            ])
            .output()?;
        let packet: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(output.status.success(), success);
        assert_eq!(
            packet.pointer("/receipts/0/status").and_then(Value::as_str),
            Some("complete")
        );
        let expected = if success { "partial" } else { "failed" };
        assert_eq!(packet.get("status").and_then(Value::as_str), Some(expected));
        if success {
            assert_eq!(
                packet.pointer("/receipts/1/status").and_then(Value::as_str),
                Some("skipped_too_large")
            );
        } else {
            assert!(
                packet
                    .pointer("/errors/0")
                    .and_then(Value::as_str)
                    .is_some_and(|err| err.contains("generated/raw.rs"))
            );
        }
    }
    Ok(())
}
