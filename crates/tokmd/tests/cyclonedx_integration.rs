//! Integration tests for CycloneDX export format.

use anyhow::Context;
use assert_cmd::Command;
mod common;
#[path = "support/fixture_export.rs"]
mod fixture_export;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use serde_json::Value;
use std::fs;
use tempfile::TempDir;

type TestResult = anyhow::Result<()>;

fn tokmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

#[test]
fn test_cyclonedx_export_valid_json() -> TestResult {
    let output = tokmd()
        .args(["export", "--format", "cyclonedx", "."])
        .output()?;

    assert!(output.status.success(), "CycloneDX export should succeed");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout)?;

    // CycloneDX required fields
    assert_eq!(
        parsed["bomFormat"], "CycloneDX",
        "bomFormat should be CycloneDX"
    );
    assert!(
        parsed.get("specVersion").is_some(),
        "Should have specVersion"
    );

    Ok(())
}

#[test]
fn test_cyclonedx_spec_version() -> TestResult {
    let output = tokmd()
        .args(["export", "--format", "cyclonedx", "."])
        .output()?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout)?;

    // Check spec version is 1.6
    assert_eq!(parsed["specVersion"], "1.6", "specVersion should be 1.6");

    Ok(())
}

#[test]
fn test_cyclonedx_has_components() -> TestResult {
    let output = tokmd()
        .args(["export", "--format", "cyclonedx", "."])
        .output()?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout)?;

    // Should have components array
    assert!(
        parsed.get("components").is_some(),
        "Should have components array"
    );
    assert_eq!(
        parsed
            .get("components")
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(9)
    );

    Ok(())
}

#[test]
fn test_cyclonedx_component_structure() -> TestResult {
    // Keep a full crate scan here. The other tests use a fixed multilingual
    // fixture for exact comparisons of parent and embedded components.
    let crate_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = Command::from_std(receipt_cmd::command(crate_root))
        .args(["export", "--format", "cyclonedx", "."])
        .output()?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout)?;

    let components = parsed
        .get("components")
        .and_then(|v| v.as_array())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "components field should be a valid JSON array",
            )
        })?;

    assert!(
        !components.is_empty(),
        "expected file components from the crate"
    );
    for component in components {
        assert_eq!(component.get("type").and_then(Value::as_str), Some("file"));
        assert!(
            component
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty()),
            "missing name in {component}"
        );
    }
    Ok(())
}

#[test]
fn test_cyclonedx_metadata() -> TestResult {
    let output = tokmd()
        .args(["export", "--format", "cyclonedx", "."])
        .output()?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout)?;

    // Should have metadata
    assert!(
        parsed.get("metadata").is_some(),
        "Should have metadata object"
    );

    let metadata = parsed.get("metadata").context("missing metadata")?;

    let tools = metadata
        .get("tools")
        .and_then(Value::as_array)
        .context("missing generating tools")?;
    assert!(tools.iter().any(
        |tool| tool.get("name").and_then(Value::as_str) == Some("tokmd")
            && tool.get("version").and_then(Value::as_str) == Some(env!("CARGO_PKG_VERSION"))
    ));
    Ok(())
}

#[test]
fn test_cyclonedx_to_file() -> TestResult {
    let dir = TempDir::new()?;
    let output_path = dir.path().join("bom.json");
    tokmd()
        .args(["export", "--format", "cyclonedx", "--out"])
        .arg(&output_path)
        .arg(".")
        .assert()
        .success()
        .stdout(predicates::str::is_empty());

    let parsed: Value = serde_json::from_slice(&fs::read(output_path)?)?;
    assert_eq!(parsed["bomFormat"], "CycloneDX");
    assert_eq!(parsed["specVersion"], "1.6");
    let components = parsed
        .get("components")
        .and_then(Value::as_array)
        .context("missing components")?;

    // The same physical file can contribute several different components.
    // Compare each component with its export row, retaining the child's kind.
    let export = tokmd()
        .args(["export", "--format", "json", "."])
        .assert()
        .success();
    let data: Value = serde_json::from_slice(&export.get_output().stdout)?;
    let rows = data
        .get("rows")
        .and_then(Value::as_array)
        .context("missing export rows")?;
    assert_eq!(fixture_export::check(rows, None)?, 7);
    assert_eq!(components.len(), rows.len());
    for (component, row) in components.iter().zip(rows) {
        assert_eq!(component.get("type").and_then(Value::as_str), Some("file"));
        assert_eq!(component.get("name"), row.get("path"));
        let group = row
            .get("module")
            .and_then(Value::as_str)
            .context("missing module")?;
        assert_eq!(component.get("group").and_then(Value::as_str), Some(group));

        let properties = component
            .get("properties")
            .and_then(Value::as_array)
            .context("missing component properties")?;
        let mut values = std::collections::BTreeMap::new();
        for prop in properties {
            let name = prop
                .get("name")
                .and_then(Value::as_str)
                .context("property name")?;
            let value = prop
                .get("value")
                .and_then(Value::as_str)
                .context("property value")?;
            anyhow::ensure!(
                values.insert(name, value).is_none(),
                "duplicate property {name} in {component}"
            );
        }
        assert_eq!(
            values.get("tokmd:lang").copied(),
            row.get("lang").and_then(Value::as_str)
        );
        let kind = row
            .get("kind")
            .and_then(Value::as_str)
            .context("missing kind")?;
        assert_eq!(
            values.get("tokmd:kind").copied(),
            (kind == "child").then_some("child")
        );
        for key in ["code", "comments", "blanks", "lines", "bytes", "tokens"] {
            let name = format!("tokmd:{key}");
            let count = values
                .get(name.as_str())
                .with_context(|| format!("missing {name}"))?
                .parse::<u64>()?;
            assert_eq!(
                Some(count),
                row.get(key).and_then(Value::as_u64),
                "{name} in {component}"
            );
        }
    }
    Ok(())
}

#[test]
fn test_cyclonedx_serial_number() -> TestResult {
    let output = tokmd()
        .args(["export", "--format", "cyclonedx", "."])
        .output()?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout)?;

    let serial = parsed
        .get("serialNumber")
        .and_then(Value::as_str)
        .context("missing serial number")?;
    let uuid = regex::Regex::new(
        r"^urn:uuid:[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$",
    )?;
    assert!(
        uuid.is_match(serial),
        "expected a v4 UUID URN, got {serial}"
    );

    Ok(())
}
