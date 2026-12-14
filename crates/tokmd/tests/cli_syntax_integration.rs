#![cfg(feature = "ast")]

mod common;
#[path = "support/scoped.rs"]
mod scoped;

#[path = "cli_syntax_integration/selection.rs"]
mod selection;

use anyhow::Context;
use serde_json::Value;
use tempfile::tempdir;

fn syntax_fixture() -> &'static str {
    include_str!("../../../fixtures/syntax/typescript/native_boundary.ts")
}

#[test]
fn syntax_command_emits_scoped_review_signals() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("src/runtime");
    std::fs::create_dir_all(&src)?;
    std::fs::write(src.join("native_boundary.ts"), syntax_fixture())?;
    let packet = syntax(dir.path(), &["src/runtime"])?;
    assert_eq!(
        packet.get("schema").and_then(Value::as_str),
        Some("tokmd.syntax_receipts.v1")
    );
    assert_eq!(
        packet.get("status").and_then(Value::as_str),
        Some("complete")
    );
    assert_eq!(
        packet.pointer("/paths/0").and_then(Value::as_str),
        Some("src/runtime")
    );
    assert_eq!(receipt_paths(&packet)?, ["src/runtime/native_boundary.ts"]);
    assert_eq!(
        packet.pointer("/receipts/0/schema").and_then(Value::as_str),
        Some("tokmd.syntax_receipt.v1")
    );
    let signals = packet
        .pointer("/receipts/0/review_signals")
        .and_then(Value::as_array)
        .context("review signals")?;
    assert!(signals.iter().any(|entry| {
        entry.get("category").and_then(Value::as_str) == Some("native_boundary")
            && entry.get("severity").and_then(Value::as_str) == Some("high")
    }));
    Ok(())
}

#[test]
fn syntax_command_honors_global_exclude_pattern() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src)?;
    std::fs::write(src.join("keep.rs"), "pub fn keep() {}\n")?;
    std::fs::write(src.join("skip.rs"), "pub fn skip() {}\n")?;
    let packet = syntax(dir.path(), &["--exclude", "**/skip.rs", "src"])?;
    assert_eq!(receipt_paths(&packet)?, ["src/keep.rs"]);
    Ok(())
}

#[test]
fn syntax_command_records_advisory_receipts_as_partial() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src)?;
    std::fs::write(src.join("lib.rs"), "pub fn large_enough() {}\n")?;
    std::fs::write(dir.path().join("README.md"), "# docs\n")?;

    let packet = syntax(dir.path(), &["--max-bytes", "4", "."])?;
    assert_eq!(
        packet.get("status").and_then(Value::as_str),
        Some("partial")
    );
    let warnings = packet
        .get("warnings")
        .and_then(Value::as_array)
        .context("warnings")?;
    assert_eq!(warnings.len(), 2);
    for expected in [
        "README.md: unsupported_language",
        "src/lib.rs: skipped_too_large",
    ] {
        assert!(
            warnings.iter().any(|entry| entry
                .as_str()
                .is_some_and(|message| message.starts_with(expected))),
            "{warnings:?}"
        );
    }
    Ok(())
}

#[test]
fn syntax_command_fails_after_printing_packet_for_missing_input() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let output = scoped::command(dir.path())
        .args(["syntax", "missing.rs"])
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("syntax receipts failed"),
        "{output:?}"
    );
    let packet: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(packet.get("status").and_then(Value::as_str), Some("failed"));
    assert_eq!(
        packet.pointer("/errors/0").and_then(Value::as_str),
        Some("syntax input missing: missing.rs")
    );
    Ok(())
}

#[test]
fn syntax_skips_by_policy_and_size_before_decoding_inputs() -> anyhow::Result<()> {
    use anyhow::ensure;
    let dir = tempdir()?;
    let root = dir.path();
    std::fs::create_dir(root.join("generated"))?;
    std::fs::create_dir(root.join("vendor"))?;
    for name in ["archive.bin", "vendor/a.rs", "generated/b.ts", "huge.py"] {
        std::fs::write(root.join(name), [0xff; 9])?;
    }
    std::fs::write(root.join("tiny.py"), "x = 'é'")?;
    let output = scoped::command(root)
        .args(["syntax", "--max-bytes", "8", "."])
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
        let output = scoped::command(dir.path())
            .args([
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

fn syntax(root: &std::path::Path, args: &[&str]) -> anyhow::Result<Value> {
    let result = scoped::command(root).arg("syntax").args(args).output()?;
    anyhow::ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(serde_json::from_slice(&result.stdout)?)
}

fn receipt_paths(packet: &Value) -> anyhow::Result<Vec<&str>> {
    packet
        .get("receipts")
        .and_then(Value::as_array)
        .context("syntax receipts")?
        .iter()
        .map(|r| {
            r.get("path")
                .and_then(Value::as_str)
                .context("receipt path")
        })
        .collect()
}

#[cfg(windows)]
#[test]
fn syntax_rebases_case_variants_only_for_a_shared_directory() -> anyhow::Result<()> {
    let tmp = tempdir()?;
    let root = tmp.path().canonicalize()?;
    let cwd = root.join("vendor").join("project");
    std::fs::create_dir_all(&cwd)?;
    let parent = root.join("VENDOR").join("project");
    let shared = parent.is_dir();
    std::fs::create_dir_all(&parent)?;
    let input = parent.join("Source.rs");
    std::fs::write(&input, "fn example() {}\n")?;
    let packet = syntax(&cwd, &[input.to_str().context("temporary path")?])?;
    let (path, status) = if shared {
        ("Source.rs", "complete")
    } else {
        (
            "../../VENDOR/project/Source.rs",
            "skipped_generated_or_vendor",
        )
    };
    assert_eq!(receipt_paths(&packet)?, [path], "{cwd:?} {input:?}");
    assert_eq!(
        packet.pointer("/receipts/0/status").and_then(Value::as_str),
        Some(status),
        "{cwd:?} {input:?}"
    );

    if shared {
        // The launcher may spell the temporary root with a short name.
        let raw = tmp.path().join("vendor/project");
        let raw_input = tmp.path().join("VENDOR/project").join("Source.rs");
        let mut cases = vec![
            (&raw, raw_input.as_path()),
            (&raw, std::path::Path::new("Source.rs")),
        ];
        // A junction can put the two paths on different volumes. Such
        // aliases deliberately retain separate labels in caller paths.
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        let crosses_link = tmp.path().ancestors().any(|dir| {
            dir.symlink_metadata()
                .is_ok_and(|meta| meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
        });
        if !crosses_link {
            cases.extend([(&raw, input.as_path()), (&cwd, raw_input.as_path())]);
        }
        for (base, requested) in cases {
            let arg = requested.to_str().context("temporary path")?;
            let alternate = syntax(base, &[arg])?;
            assert_eq!(alternate, packet, "cwd {base:?}, input {requested:?}");
        }
    }
    Ok(())
}
