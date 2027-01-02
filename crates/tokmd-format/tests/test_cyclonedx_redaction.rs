use anyhow::Context as _;
use serde_json::Value;
use tokmd_format::write_export_cyclonedx_to;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow, RedactMode};

#[test]
fn test_write_export_cyclonedx_honors_redact_mode() -> anyhow::Result<()> {
    let export = ExportData {
        rows: vec![FileRow {
            path: "src/secret_path/module.rs".to_string(),
            module: "secret_module".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Child,
            code: 100,
            comments: 10,
            blanks: 5,
            lines: 115,
            bytes: 2000,
            tokens: 500,
        }],
        module_roots: vec![],
        module_depth: 2,
        children: ChildIncludeMode::Separate,
    };

    let mut buf = Vec::new();
    write_export_cyclonedx_to(&mut buf, &export, RedactMode::Paths)?;
    let json: Value = serde_json::from_slice(&buf)?;
    let component = json
        .get("components")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .context("missing first CycloneDX component")?;
    let name = component
        .get("name")
        .and_then(serde_json::Value::as_str)
        .context("expected a string in the redacted component")?;
    assert_ne!(name, "src/secret_path/module.rs");

    let mut buf = Vec::new();
    write_export_cyclonedx_to(&mut buf, &export, RedactMode::All)?;
    let json: Value = serde_json::from_slice(&buf)?;
    let component = json
        .get("components")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .context("missing first CycloneDX component")?;
    let name = component
        .get("name")
        .and_then(serde_json::Value::as_str)
        .context("expected a string in the redacted component")?;
    let group = component
        .get("group")
        .and_then(serde_json::Value::as_str)
        .context("expected a string in the redacted component")?;
    assert_ne!(name, "src/secret_path/module.rs");
    assert_ne!(group, "secret_module");
    Ok(())
}
