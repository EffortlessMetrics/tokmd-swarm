#![cfg(feature = "analysis")]

//! End-to-end tests for `tokmd tools` — format variants, tool name
//! enumeration, and structural validation.

mod common;
#[path = "support/scoped.rs"]
mod scoped;

use anyhow::Context;
use assert_cmd::Command;
use serde_json::Value;

fn tokmd_cmd() -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(common::fixture_root());
    cmd
}

// ---------------------------------------------------------------------------
// OpenAI format
// ---------------------------------------------------------------------------

#[test]
fn tools_openai_each_function_has_name_and_description() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "openai"])
        .output()
        .context("failed to run tokmd tools --format openai")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let funcs = json
        .get("functions")
        .and_then(Value::as_array)
        .context("OpenAI functions array is missing or not an array")?;

    assert!(!funcs.is_empty());
    for func in funcs {
        assert!(
            func.get("name").is_some_and(Value::is_string),
            "each function needs a name"
        );
        assert!(
            func.get("description").is_some_and(Value::is_string),
            "each function needs a description"
        );
    }
    Ok(())
}

#[test]
fn tools_openai_contains_lang_and_export() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "openai"])
        .output()
        .context("failed to run tokmd tools --format openai")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let names: Vec<&str> = json
        .get("functions")
        .and_then(Value::as_array)
        .context("OpenAI functions array is missing")?
        .iter()
        .map(|tool| {
            tool.get("name")
                .and_then(Value::as_str)
                .context("missing tool name")
        })
        .collect::<anyhow::Result<_>>()?;

    assert!(names.contains(&"lang"), "should contain lang");
    assert!(names.contains(&"export"), "should contain export");
    Ok(())
}

// ---------------------------------------------------------------------------
// Anthropic format
// ---------------------------------------------------------------------------

#[test]
fn tools_anthropic_each_tool_has_name_and_input_schema() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "anthropic"])
        .output()
        .context("failed to run tokmd tools --format anthropic")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let tools = json
        .get("tools")
        .and_then(Value::as_array)
        .context("Anthropic tools array is missing")?;

    assert!(!tools.is_empty());
    for tool in tools {
        assert!(
            tool.get("name").is_some_and(Value::is_string),
            "each tool needs a name"
        );
        assert!(
            tool.get("input_schema").is_some_and(Value::is_object),
            "each tool needs input_schema"
        );
    }
    Ok(())
}

#[test]
fn tools_anthropic_contains_module_and_analyze() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "anthropic"])
        .output()
        .context("failed to run tokmd tools --format anthropic")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let names: Vec<&str> = json
        .get("tools")
        .and_then(Value::as_array)
        .context("Anthropic tools array is missing")?
        .iter()
        .map(|tool| {
            tool.get("name")
                .and_then(Value::as_str)
                .context("missing tool name")
        })
        .collect::<anyhow::Result<_>>()?;

    assert!(names.contains(&"module"), "should contain module");
    assert!(names.contains(&"analyze"), "should contain analyze");
    Ok(())
}

// ---------------------------------------------------------------------------
// JSON Schema format
// ---------------------------------------------------------------------------

#[test]
fn tools_jsonschema_has_name_and_tools_array() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "jsonschema"])
        .output()
        .context("failed to run tokmd tools --format jsonschema")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert!(
        json.get("name").is_some_and(Value::is_string),
        "envelope should have name"
    );
    assert_eq!(
        json.get("schema_version").and_then(Value::as_u64),
        Some(3),
        "envelope should report tool schema v3"
    );

    let tools = json
        .get("tools")
        .and_then(Value::as_array)
        .context("JSON Schema tools array is missing")?;
    assert!(!tools.is_empty());

    for tool in tools {
        assert!(tool.get("name").is_some_and(Value::is_string));
        assert!(tool.get("parameters").is_some_and(Value::is_object));
    }
    Ok(())
}

#[test]
fn tools_jsonschema_contains_context_and_gate() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "jsonschema"])
        .output()
        .context("failed to run tokmd tools --format jsonschema")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    let names: Vec<&str> = json
        .get("tools")
        .and_then(Value::as_array)
        .context("JSON Schema tools array is missing")?
        .iter()
        .map(|tool| {
            tool.get("name")
                .and_then(Value::as_str)
                .context("missing tool name")
        })
        .collect::<anyhow::Result<_>>()?;

    assert!(names.contains(&"context"), "should contain context");
    assert!(names.contains(&"gate"), "should contain gate");
    Ok(())
}

// ---------------------------------------------------------------------------
// Clap format
// ---------------------------------------------------------------------------

#[test]
fn tools_clap_format_has_tools_with_parameters() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "clap"])
        .output()
        .context("failed to run tokmd tools --format clap")?;

    assert!(output.status.success());
    let json: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        json.get("schema_version").and_then(Value::as_u64),
        Some(3),
        "clap envelope should report tool schema v3"
    );

    let tools = json
        .get("tools")
        .and_then(Value::as_array)
        .context("Clap tools array is missing")?;
    assert!(!tools.is_empty());
    for tool in tools {
        assert!(tool.get("name").is_some_and(Value::is_string));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Error case
// ---------------------------------------------------------------------------

#[test]
fn tools_invalid_format_fails() -> anyhow::Result<()> {
    tokmd_cmd()
        .args(["tools", "--format", "yaml"])
        .assert()
        .failure();
    Ok(())
}

fn check_property(format: &str, tool: &str, arg: &str, property: &Value) -> anyhow::Result<()> {
    if let Some(default) = property.get("default") {
        anyhow::ensure!(
            format == "jsonschema",
            "{format} leaked a default for {tool}.{arg}"
        );
        anyhow::ensure!(
            jsonschema::validator_for(property)?.is_valid(default),
            "{format} {tool}.{arg} has an invalid default"
        );
    }
    match property.get("type").and_then(Value::as_str) {
        Some("boolean") => {
            let validator = jsonschema::validator_for(property)?;
            for flag in [false, true] {
                anyhow::ensure!(
                    validator.is_valid(&Value::Bool(flag))
                        && !validator.is_valid(&Value::String(flag.to_string())),
                    "{format} {tool}.{arg} must accept {flag} only as a boolean"
                );
            }
        }
        Some("array") => anyhow::ensure!(
            property.pointer("/items/type").and_then(Value::as_str) == Some("string"),
            "{format} {tool}.{arg} needs string elements"
        ),
        _ => {}
    }
    Ok(())
}

fn check_packet(format: &str, schema: &Value) -> anyhow::Result<()> {
    use serde_json::json;
    let validate = jsonschema::validator_for(schema)?;
    let fields = schema.get("properties").context("packet properties")?;
    for arg in [
        "command",
        "preset",
        "base",
        "head",
        "out",
        "syntax",
        "no_syntax",
        "context_budget",
        "paths",
    ] {
        anyhow::ensure!(fields.get(arg).is_some(), "{format} omitted packet.{arg}");
    }
    let valid = json!({
        "command": "generate", "paths": ["src", "lib.rs"], "preset": "health",
        "base": "main", "head": "HEAD", "out": "review", "context_budget": "8000",
        "no_syntax": true
    });
    anyhow::ensure!(validate.is_valid(&valid));
    anyhow::ensure!(validate.is_valid(&json!({"command":"generate","paths":["src"]})));
    for invalid in [
        json!({}),
        json!({"paths":["src"]}),
        json!({"command":"generate"}),
        json!({"command":"other","paths":["src"]}),
        json!({"command":"generate","paths":[]}),
        json!({"command":"generate","paths":[false]}),
        json!({"command":"generate","paths":"src"}),
    ] {
        anyhow::ensure!(!validate.is_valid(&invalid), "{format} accepted {invalid}");
    }
    for (key, invalid) in [
        ("preset", json!("unknown")),
        ("syntax", json!("true")),
        ("no_syntax", json!("false")),
        ("out", json!(["review"])),
        ("context_budget", json!(8000)),
    ] {
        let field = fields.get(key).context("packet argument")?;
        anyhow::ensure!(
            !jsonschema::validator_for(field)?.is_valid(&invalid),
            "{format} accepted {key}={invalid}"
        );
    }
    if format == "jsonschema" {
        for (key, default) in [
            ("preset", "bun-ub"),
            ("head", "HEAD"),
            ("base", "origin/main"),
            ("out", "sensors/tokmd"),
            ("context_budget", "64000"),
        ] {
            anyhow::ensure!(
                fields
                    .pointer(&format!("/{key}/default"))
                    .and_then(Value::as_str)
                    == Some(default)
            );
        }
    }
    Ok(())
}

fn check_invocations(format: &str, name: &str, schema: &Value) -> anyhow::Result<()> {
    use serde_json::json;
    let validator = jsonschema::validator_for(schema)?;
    match name {
        "packet" => check_packet(format, schema)?,
        "diff" => {
            anyhow::ensure!(validator.is_valid(&json!({"refs":["main","HEAD"]})));
            anyhow::ensure!(validator.is_valid(&json!({"from":"main","to":"HEAD"})));
            for refs in [vec![], vec!["main"], vec!["main", "HEAD", "extra"]] {
                anyhow::ensure!(!validator.is_valid(&json!({"refs":refs})));
            }
        }
        "check-ignore" | "syntax" | "evidence-packet" => {
            anyhow::ensure!(!validator.is_valid(&json!({"paths":[]})));
            anyhow::ensure!(validator.is_valid(&json!({"paths":["src","lib.rs"]})));
        }
        "analyze" => {
            anyhow::ensure!(validator.is_valid(&json!({"inputs":["src","lib.rs"], "no_git":true})));
            anyhow::ensure!(!validator.is_valid(&json!({"inputs":["src"], "no_git":"true"})));
            anyhow::ensure!(!validator.is_valid(&json!({"inputs":[false]})));
        }
        _ => {}
    }
    if format == "jsonschema" && matches!(name, "run" | "analyze" | "badge") {
        let key = if name == "run" { "paths" } else { "inputs" };
        anyhow::ensure!(
            schema.pointer(&format!("/properties/{key}/default")) == Some(&json!(["."])),
            "{name}.{key} needs an array default"
        );
    }
    Ok(())
}

#[test]
fn tools_emit_typed_array_items_and_usable_defaults() -> anyhow::Result<()> {
    for (format, container, schema_key) in [
        ("jsonschema", "tools", "parameters"),
        ("openai", "functions", "parameters"),
        ("anthropic", "tools", "input_schema"),
    ] {
        let output = tokmd_cmd().args(["tools", "--format", format]).output()?;
        anyhow::ensure!(output.status.success());
        let parsed: Value = serde_json::from_slice(&output.stdout)?;
        if format == "jsonschema" {
            anyhow::ensure!(
                parsed.get("schema_version") == Some(&serde_json::json!(3)),
                "jsonschema envelope must report tool schema v3"
            );
        }
        let tools = parsed
            .get(container)
            .and_then(Value::as_array)
            .context("advertised tools")?;
        let mut seen = std::collections::BTreeSet::new();
        for tool in tools {
            let name = tool
                .get("name")
                .and_then(Value::as_str)
                .context("tool name")?;
            anyhow::ensure!(seen.insert(name), "{format} repeats {name}");
            let schema = tool.get(schema_key).context("tool schema")?;
            let properties = schema
                .get("properties")
                .and_then(Value::as_object)
                .context("parameters")?;
            for (key, property) in properties {
                check_property(format, name, key, property)?;
            }
            check_invocations(format, name, schema)?;
        }
        for name in [
            "packet",
            "diff",
            "check-ignore",
            "evidence-packet",
            "analyze",
            "badge",
            "run",
        ] {
            anyhow::ensure!(seen.contains(name), "{format} omitted {name}");
        }
        #[cfg(feature = "ast")]
        anyhow::ensure!(seen.contains("syntax"), "{format} omitted syntax");
    }
    Ok(())
}

#[test]
fn tools_packet_command_generates_a_manifest() -> anyhow::Result<()> {
    use serde_json::json;
    let output = tokmd_cmd().args(["tools", "--format", "clap"]).output()?;
    anyhow::ensure!(output.status.success());
    let parsed: Value = serde_json::from_slice(&output.stdout)?;
    anyhow::ensure!(
        parsed.get("schema_version") == Some(&json!(3)),
        "clap envelope must report tool schema v3"
    );
    let args = parsed
        .get("tools")
        .and_then(Value::as_array)
        .context("tool list")?
        .iter()
        .find(|tool| tool.get("name") == Some(&json!("packet")))
        .and_then(|tool| tool.get("parameters"))
        .and_then(Value::as_array)
        .context("packet parameters")?;
    let field = |name: &str| {
        args.iter()
            .find(|p| p.get("name").and_then(Value::as_str) == Some(name))
            .with_context(|| format!("missing packet.{name}"))
    };
    let command = field("command")?;
    anyhow::ensure!(command.get("required") == Some(&json!(true)));
    anyhow::ensure!(command.get("enum_values") == Some(&json!(["generate"])));
    let token = command
        .pointer("/enum_values/0")
        .and_then(Value::as_str)
        .context("packet command")?;
    let paths = field("paths")?;
    anyhow::ensure!(paths.get("required") == Some(&json!(true)));
    anyhow::ensure!(paths.get("type") == Some(&json!("array")));
    let budget = field("context_budget")?
        .get("default")
        .and_then(Value::as_str)
        .context("budget")?;
    anyhow::ensure!(budget == "64000");
    verify_packet_generation(token, budget)
}

fn verify_packet_generation(token: &str, budget: &str) -> anyhow::Result<()> {
    use serde_json::json;
    let dir = tempfile::tempdir()?;
    std::fs::write(dir.path().join("scope.rs"), "fn example() {}\n")?;
    if cfg!(feature = "git") {
        if !common::git_available() {
            return Ok(());
        }
        common::try_init_git_repo(dir.path())?;
        common::try_git_add_commit(dir.path(), "scope")?;
    }
    let result = scoped::command(dir.path())
        .args([
            "packet",
            token,
            "--base",
            "main",
            "--output-dir",
            "review",
            "--context-budget",
            budget,
            "--no-syntax",
            "scope.rs",
        ])
        .output()?;
    if !cfg!(feature = "git") {
        anyhow::ensure!(!result.status.success());
        anyhow::ensure!(
            String::from_utf8_lossy(&result.stderr)
                .contains("base/head validation requires the tokmd git feature"),
            "{result:?}"
        );
        anyhow::ensure!(!dir.path().join("review/manifest.json").try_exists()?);
        return Ok(());
    }
    anyhow::ensure!(result.status.success(), "{result:?}");
    let manifest: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("review/manifest.json"))?)?;
    anyhow::ensure!(manifest.get("paths") == Some(&json!(["scope.rs"])));
    anyhow::ensure!(manifest.get("status") == Some(&json!("complete")));
    anyhow::ensure!(manifest.pointer("/artifacts/syntax_json").is_none());
    Ok(())
}
