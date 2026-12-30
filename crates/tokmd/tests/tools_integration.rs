//! Integration tests for the `tokmd tools` command.

#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use anyhow::Context as _;
use assert_cmd::Command;
use serde_json::Value;

fn tokmd() -> Command {
    Command::from_std(receipt_cmd::command(std::path::Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))))
}

#[test]
fn test_tools_jsonschema_output_parses() -> anyhow::Result<()> {
    let output = tokmd()
        .args(["tools", "--format", "jsonschema"])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).context("Output should be valid JSON")?;

    // Check envelope metadata
    assert_eq!(
        parsed.get("schema_version").and_then(Value::as_u64),
        Some(2)
    );
    assert_eq!(parsed.get("name").and_then(Value::as_str), Some("tokmd"));
    assert!(
        parsed
            .get("tools")
            .and_then(Value::as_array)
            .is_some_and(|tools| !tools.is_empty())
    );

    Ok(())
}

#[test]
fn test_tools_contains_known_commands() -> anyhow::Result<()> {
    let output = tokmd()
        .args(["tools", "--format", "jsonschema", "--pretty"])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).context("Output should be valid JSON")?;

    let tools = parsed
        .get("tools")
        .context("missing tools")?
        .as_array()
        .context("tools should be an array")?;

    // Check for known commands
    let tool_names: std::collections::BTreeSet<_> = tools
        .iter()
        .map(|tool| {
            tool.get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .context("missing tool name")
        })
        .collect::<anyhow::Result<_>>()?;
    assert_eq!(tool_names.len(), tools.len(), "duplicate tool names");

    assert!(tool_names.contains("lang"), "Should contain 'lang' command");
    assert!(
        tool_names.contains("module"),
        "Should contain 'module' command"
    );
    assert!(
        tool_names.contains("export"),
        "Should contain 'export' command"
    );
    assert!(
        tool_names.contains("analyze"),
        "Should contain 'analyze' command"
    );
    assert!(
        tool_names.contains("context"),
        "Should contain 'context' command"
    );
    assert!(
        tool_names.contains("tools"),
        "Should contain 'tools' command"
    );
    assert!(tool_names.contains("gate"), "Should contain 'gate' command");

    Ok(())
}

#[test]
fn test_tools_openai_format() -> anyhow::Result<()> {
    let output = tokmd()
        .args(["tools", "--format", "openai"])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).context("Output should be valid JSON")?;

    // OpenAI format has "functions" key
    assert!(
        parsed.get("functions").is_some(),
        "OpenAI format should have 'functions' key"
    );

    let functions = parsed
        .get("functions")
        .context("missing functions")?
        .as_array()
        .context("functions should be an array")?;
    assert!(!functions.is_empty(), "Should have at least one function");

    // Each function should have "parameters"
    for func in functions {
        assert!(
            func.get("parameters").is_some_and(Value::is_object),
            "Each function should have 'parameters'"
        );
    }

    Ok(())
}

#[test]
fn test_tools_anthropic_format() -> anyhow::Result<()> {
    let output = tokmd()
        .args(["tools", "--format", "anthropic"])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).context("Output should be valid JSON")?;

    // Anthropic format has "tools" key
    assert!(
        parsed.get("tools").is_some(),
        "Anthropic format should have 'tools' key"
    );

    let tools = parsed
        .get("tools")
        .context("missing tools")?
        .as_array()
        .context("tools should be an array")?;
    assert!(!tools.is_empty(), "Should have at least one tool");

    // Each tool should have "input_schema"
    for tool in tools {
        assert!(
            tool.get("input_schema").is_some_and(Value::is_object),
            "Each tool should have 'input_schema'"
        );
    }

    Ok(())
}

#[test]
fn test_tools_clap_format() -> anyhow::Result<()> {
    let output = tokmd()
        .args(["tools", "--format", "clap"])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).context("Output should be valid JSON")?;

    // Clap format should have our internal structure
    assert_eq!(
        parsed.get("schema_version").and_then(Value::as_u64),
        Some(2)
    );
    assert!(
        parsed
            .get("tools")
            .and_then(Value::as_array)
            .is_some_and(|tools| !tools.is_empty())
    );

    Ok(())
}

#[test]
fn test_tools_pretty_output() -> anyhow::Result<()> {
    let compact = tokmd()
        .args(["tools", "--format", "jsonschema"])
        .output()
        .context("Failed to execute command")?;
    assert!(compact.status.success(), "command failed: {compact:?}");

    let pretty = tokmd()
        .args(["tools", "--format", "jsonschema", "--pretty"])
        .output()
        .context("Failed to execute command")?;
    assert!(pretty.status.success(), "command failed: {pretty:?}");

    let a: Value = serde_json::from_slice(&compact.stdout)?;
    let b: Value = serde_json::from_slice(&pretty.stdout)?;
    assert_eq!(a, b, "pretty printing changed the tool contract");
    assert!(
        a.get("tools")
            .and_then(Value::as_array)
            .is_some_and(|tools| !tools.is_empty())
    );
    // Pretty output should have newlines and be longer
    let compact_len = compact.stdout.len();
    let pretty_len = pretty.stdout.len();

    assert!(
        pretty_len > compact_len,
        "Pretty output should be longer than compact"
    );

    let pretty_str = String::from_utf8_lossy(&pretty.stdout);
    assert!(
        pretty_str.contains('\n'),
        "Pretty output should contain newlines"
    );

    Ok(())
}

#[test]
fn test_tools_export_formats_enum() -> anyhow::Result<()> {
    let output = tokmd()
        .args(["tools", "--format", "jsonschema", "--pretty"])
        .output()
        .context("Failed to execute command")?;

    assert!(output.status.success());

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: Value = serde_json::from_str(&stdout).context("Output should be valid JSON")?;

    // Find the export tool
    let tools = parsed
        .get("tools")
        .context("missing tools")?
        .as_array()
        .context("expected an array")?;
    let export_tool = tools
        .iter()
        .find(|t| t.get("name").and_then(serde_json::Value::as_str) == Some("export"));

    // The export tool should exist and have parameters object
    let params = export_tool
        .context("missing export tool")?
        .get("parameters")
        .context("missing parameters")?;
    assert!(
        params.is_object(),
        "Export tool should have parameters object"
    );

    // Keep the advertised export formats aligned with the supported CLI values.
    let properties = params.get("properties").context("missing properties")?;
    assert!(properties.is_object(), "Parameters should have properties");
    let values = properties
        .pointer("/format/enum")
        .and_then(Value::as_array)
        .context("missing format values")?;
    let mut names = values
        .iter()
        .map(|v| v.as_str().context("invalid format value"))
        .collect::<anyhow::Result<Vec<_>>>()?;
    names.sort_unstable();
    assert_eq!(names, ["csv", "cyclonedx", "json", "jsonl"]);
    assert!(
        properties.get("format").is_some(),
        "Export should have format parameter"
    );

    Ok(())
}
