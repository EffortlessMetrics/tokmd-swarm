#![cfg(feature = "analysis")]

use super::{finish, tokmd};
use std::io;
use std::process::{Command, Output};
use tempfile::TempDir;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"240\" height=\"32\" role=\"img\"><rect width=\"80\" height=\"32\" fill=\"#555\"/><rect x=\"80\" width=\"160\" height=\"32\" fill=\"#4c9aff\"/><text x=\"40\" y=\"20\" fill=\"#fff\" font-family=\"Verdana\" font-size=\"12\" text-anchor=\"middle\">tokens</text><text x=\"160\" y=\"20\" fill=\"#fff\" font-family=\"Verdana\" font-size=\"12\" text-anchor=\"middle\">10</text></svg>";

fn formats() -> Vec<&'static str> {
    let formats = vec![
        "md", "json", "jsonld", "xml", "svg", "mermaid", "tree", "html",
    ];
    #[cfg(feature = "fun")]
    let formats = [formats, vec!["obj", "midi"]].concat();
    formats
}

fn fixture() -> io::Result<TempDir> {
    let root = TempDir::new()?;
    std::fs::create_dir(root.path().join("source"))?;
    std::fs::write(root.path().join("source/main.rs"), "fn main() {}\n")?;
    std::fs::write(root.path().join("tokmd.toml"), "")?;
    Ok(root)
}

fn command(root: &TempDir, format: &str) -> Command {
    tokmd(
        root.path(),
        &[
            "analyze", "source", "--preset", "receipt", "--no-git", "--format", format,
        ],
    )
}

fn assert_success(output: &Output, format: &str) -> TestResult {
    assert_eq!(output.status.code(), Some(0), "{format}: {output:?}");
    assert!(output.stderr.is_empty(), "{format}: {output:?}");
    assert!(!output.stdout.is_empty(), "{format}");
    match format {
        "svg" => assert_eq!(output.stdout, SVG.as_bytes()),
        "midi" => {
            // One note, key 62, velocity 40, 180 ticks, tempo 120, then EOT.
            // This literal SMF oracle shares no code with the renderer.
            assert_eq!(output.stdout, b"MThd\0\0\0\x06\0\0\0\x01\x01\xe0MTrk\0\0\0\x14\0\xffQ\x03\x07\xa1\x20\0\x90\x3e\x28\x81\x34\x80\x3e\0\0\xff\x2f\0");
        }
        "json" => {
            let value: serde_json::Value = serde_json::from_slice(&output.stdout)?;
            assert_eq!(value["derived"]["totals"]["code"], 1);
            assert_eq!(value["derived"]["totals"]["files"], 1);
        }
        _ => {}
    }
    Ok(())
}

fn assert_failure(output: &Output, format: &str) {
    assert_eq!(output.status.code(), Some(1), "{format}: {output:?}");
    assert!(output.stdout.is_empty(), "{format}: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("analysis output to stdout"),
        "{format}: {stderr}"
    );
    assert!(!stderr.contains("panicked"), "{format}: {stderr}");
}

#[test]
fn successful_analysis_stdout_preserves_formats_and_file_bytes() -> TestResult {
    let root = fixture()?;
    for format in formats() {
        let output = finish(&mut command(&root, format))?;
        assert_success(&output, format)?;
        if matches!(format, "svg" | "midi") {
            let directory = root.path().join(format!("out-{format}"));
            let mut to_file = command(&root, format);
            to_file.arg("--output-dir").arg(&directory);
            let file_output = finish(&mut to_file)?;
            assert!(file_output.status.success(), "{file_output:?}");
            assert!(file_output.stdout.is_empty(), "{file_output:?}");
            assert!(file_output.stderr.is_empty(), "{file_output:?}");
            let extension = if format == "midi" { "mid" } else { "svg" };
            assert_eq!(
                std::fs::read(directory.join(format!("analysis.{extension}")))?,
                output.stdout
            );
        }
    }
    Ok(())
}

#[test]
fn closed_analysis_stdout_returns_error_and_same_argv_recovers() -> TestResult {
    let root = fixture()?;
    for format in formats() {
        let (reader, writer) = io::pipe()?;
        drop(reader); // Closed before spawn: independent of pipe capacity or scheduling.
        let mut failed = command(&root, format);
        failed.stdout(writer);
        assert_failure(&finish(&mut failed)?, format);
        assert_success(&finish(&mut command(&root, format))?, format)?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn full_analysis_stdout_returns_error_and_same_argv_recovers() -> TestResult {
    let root = fixture()?;
    for format in formats() {
        let full = std::fs::OpenOptions::new().write(true).open("/dev/full")?;
        let mut failed = command(&root, format);
        failed.stdout(full);
        assert_failure(&finish(&mut failed)?, format);
        assert_success(&finish(&mut command(&root, format))?, format)?;
    }
    Ok(())
}
