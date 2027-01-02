//! Documentation synchronization tests.
//!
//! These tests verify that documentation files stay in sync with code:
//! - docs/schema.json is valid JSON Schema Draft 7
//! - docs/SCHEMA.md version table matches code constants
//! - docs/reference-cli.md covers all CLI subcommands
//! - schema.json `const` values match Rust schema version constants

use anyhow::Context;
use std::path::PathBuf;

use serde_json::Value;

fn workspace_root() -> anyhow::Result<PathBuf> {
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("missing parent directory")?
        .parent()
        .context("missing parent directory")?
        .to_path_buf())
}

#[test]
fn schema_json_is_valid_json_schema_draft7() -> anyhow::Result<()> {
    let schema_path = workspace_root()?.join("docs").join("schema.json");
    let content = std::fs::read_to_string(&schema_path).context("docs/schema.json should exist")?;
    let schema: Value =
        serde_json::from_str(&content).context("docs/schema.json should be valid JSON")?;
    assert_eq!(
        schema
            .get("$schema")
            .and_then(Value::as_str)
            .context("missing schema URI")?,
        "http://json-schema.org/draft-07/schema#",
        "docs/schema.json should declare JSON Schema Draft 7"
    );
    assert!(
        schema["title"].is_string(),
        "docs/schema.json should have a title"
    );
    assert!(
        schema["definitions"].is_object(),
        "docs/schema.json should have a definitions section"
    );
    jsonschema::validator_for(&schema).map_err(|err| anyhow::anyhow!("invalid schema: {err}"))?;

    Ok(())
}

#[test]
fn schema_json_contains_all_receipt_definitions() -> anyhow::Result<()> {
    let schema_path = workspace_root()?.join("docs").join("schema.json");
    let content = std::fs::read_to_string(&schema_path)?;
    let schema: Value = serde_json::from_str(&content)?;
    let defs = schema
        .get("definitions")
        .context("missing definitions")?
        .as_object()
        .context("expected an object")?;
    let required = [
        "LangReceipt",
        "ModuleReceipt",
        "ExportReceipt",
        "AnalysisReceipt",
        "CockpitReceipt",
    ];
    for name in &required {
        assert!(
            defs.contains_key(*name),
            "docs/schema.json missing definition for {name}"
        );
    }

    Ok(())
}

#[test]
fn schema_json_version_consts_match_code_constants() -> anyhow::Result<()> {
    let schema_path = workspace_root()?.join("docs").join("schema.json");
    let content = std::fs::read_to_string(&schema_path)?;
    let schema: Value = serde_json::from_str(&content)?;
    let cases: &[(&str, u32)] = &[
        ("LangReceipt", tokmd_types::SCHEMA_VERSION),
        ("ModuleReceipt", tokmd_types::SCHEMA_VERSION),
        ("ExportReceipt", tokmd_types::SCHEMA_VERSION),
        (
            "AnalysisReceipt",
            tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION,
        ),
        (
            "CockpitReceipt",
            tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION,
        ),
    ];
    for (def_name, expected) in cases {
        let const_val = schema
            .pointer(&format!(
                "/definitions/{def_name}/properties/schema_version/const"
            ))
            .with_context(|| format!("missing schema_version for {def_name}"))?;
        assert_eq!(
            const_val.as_u64().context("invalid schema constant")?,
            *expected as u64,
            "schema.json {def_name}.schema_version const ({}) != code constant ({expected})",
            const_val
        );
    }

    Ok(())
}

#[test]
fn schema_md_version_table_matches_code_constants() -> anyhow::Result<()> {
    let md_path = workspace_root()?.join("docs").join("SCHEMA.md");
    let content = std::fs::read_to_string(md_path)?;
    let expected: &[(&str, u32)] = &[
        ("SCHEMA_VERSION", tokmd_types::SCHEMA_VERSION),
        (
            "CONTEXT_SCHEMA_VERSION",
            tokmd_types::CONTEXT_SCHEMA_VERSION,
        ),
        (
            "CONTEXT_BUNDLE_SCHEMA_VERSION",
            tokmd_types::CONTEXT_BUNDLE_SCHEMA_VERSION,
        ),
        (
            "ANALYSIS_SCHEMA_VERSION",
            tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION,
        ),
        (
            "COCKPIT_SCHEMA_VERSION",
            tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION,
        ),
        (
            "HANDOFF_SCHEMA_VERSION",
            tokmd_types::HANDOFF_SCHEMA_VERSION,
        ),
    ];
    for (constant_name, code_value) in expected {
        let pattern = format!("`{constant_name}`");
        let mut entries = content.lines().filter(|line| {
            line.starts_with('|')
                && line
                    .split('|')
                    .nth(3)
                    .is_some_and(|field| field.trim() == pattern)
        });
        let row = entries
            .next()
            .with_context(|| format!("missing SCHEMA.md row for {constant_name}"))?;
        assert!(
            entries.next().is_none(),
            "duplicate SCHEMA.md row for {constant_name}"
        );
        let doc_version: u32 = row
            .split('|')
            .nth(2)
            .context("missing version column")?
            .trim()
            .parse()
            .with_context(|| format!("invalid {constant_name} version in {row}"))?;
        assert_eq!(
            doc_version, *code_value,
            "docs/SCHEMA.md says {constant_name} = {doc_version}, but code says {code_value}"
        );
    }
    Ok(())
}

#[test]
fn reference_cli_has_sections_for_all_subcommands() -> anyhow::Result<()> {
    let ref_path = workspace_root()?.join("docs").join("reference-cli.md");
    let content =
        std::fs::read_to_string(&ref_path).context("docs/reference-cli.md should exist")?;
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .arg("--help")
        .output()
        .context("tokmd --help should succeed")?;
    assert!(output.status.success(), "failed to get help: {output:?}");
    let help = String::from_utf8_lossy(&output.stdout);
    let mut subcommands = Vec::new();
    let mut in_commands = false;
    for line in help.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Commands:") {
            in_commands = true;
            continue;
        }
        if in_commands {
            if trimmed.is_empty()
                || trimmed.starts_with("Arguments:")
                || trimmed.starts_with("Options:")
            {
                break;
            }
            if let Some(name) = trimmed.split_whitespace().next()
                && name != "help"
            {
                subcommands.push(name.to_string());
            }
        }
    }
    assert!(
        !subcommands.is_empty(),
        "Failed to parse subcommands from --help output"
    );
    for cmd in &subcommands {
        let section_pattern = format!("tokmd {cmd}");
        let default_pattern = "tokmd` (Default";
        let found = content.contains(&section_pattern)
            || (cmd == "lang" && content.contains(default_pattern));
        assert!(
            found,
            "docs/reference-cli.md missing section for subcommand `tokmd {cmd}`"
        );
    }

    Ok(())
}

#[test]
fn reference_cli_help_blocks_reference_real_subcommands() -> anyhow::Result<()> {
    let ref_path = workspace_root()?.join("docs").join("reference-cli.md");
    let content = std::fs::read_to_string(&ref_path)?;
    let mut help_blocks: Vec<String> = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("<!-- HELP:")
            && let Some(name) = rest.strip_suffix("-->")
        {
            help_blocks.push(name.trim().to_string());
        }
    }
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .arg("--help")
        .output()
        .context("tokmd --help should succeed")?;
    assert!(output.status.success(), "failed to get help: {output:?}");
    let help = String::from_utf8_lossy(&output.stdout);
    anyhow::ensure!(!help_blocks.is_empty(), "no CLI help blocks found");
    for block_name in &help_blocks {
        assert!(
            help.contains(block_name),
            "reference-cli.md has HELP block for '{block_name}' which is not a known subcommand"
        );
    }

    Ok(())
}
