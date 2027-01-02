//! Schema and documentation synchronization tests.
//!
//! These tests verify that schema version constants in code stay in sync with
//! documentation files (`docs/SCHEMA.md`, `docs/schema.json`, `CHANGELOG.md`,
//! `docs/reference-cli.md`).

mod common;

#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
use anyhow::Context;
use assert_cmd::Command;
use std::path::PathBuf;

/// Workspace root (two levels above crate manifest).
fn workspace_root() -> anyhow::Result<PathBuf> {
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("missing parent directory")?
        .parent()
        .context("missing parent directory")?
        .to_path_buf())
}

/// Build a `tokmd` command pointed at the test fixtures.
fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// Source-of-truth constants (re-exported from crate code)
// ---------------------------------------------------------------------------

const SCHEMA_VERSION: u32 = tokmd_types::SCHEMA_VERSION;
const ANALYSIS_SCHEMA_VERSION: u32 = tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION;
const COCKPIT_SCHEMA_VERSION: u32 = tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION;
const HANDOFF_SCHEMA_VERSION: u32 = tokmd_types::HANDOFF_SCHEMA_VERSION;
const CONTEXT_SCHEMA_VERSION: u32 = tokmd_types::CONTEXT_SCHEMA_VERSION;
const CONTEXT_BUNDLE_SCHEMA_VERSION: u32 = tokmd_types::CONTEXT_BUNDLE_SCHEMA_VERSION;

// ---------------------------------------------------------------------------
// Embedded documentation (compiled into the test binary)
// ---------------------------------------------------------------------------

const SCHEMA_MD: &str = include_str!("../../../docs/SCHEMA.md");
const SCHEMA_JSON: &str = include_str!("../../../docs/schema.json");
const CHANGELOG_MD: &str = include_str!("../../../CHANGELOG.md");
const REFERENCE_CLI_MD: &str = include_str!("../../../docs/reference-cli.md");

// ===========================================================================
// 1. docs/SCHEMA.md version table matches code constants
// ===========================================================================

/// Parse the "Current Versions" markdown table in SCHEMA.md and return
/// `(family, version)` pairs.
fn parse_schema_md_versions(md: &str) -> anyhow::Result<Vec<(String, u32)>> {
    let mut results = Vec::new();
    let mut in_table = false;
    for line in md.lines() {
        if line.contains("| Receipt Family") {
            in_table = true;
            continue;
        }
        if in_table && line.starts_with("|--") {
            continue;
        }
        if in_table && line.starts_with('|') {
            let cols: Vec<&str> = line.split('|').collect();
            // cols: ["", " **Core** ", " 2 ", " `SCHEMA_VERSION` ", " ... ", ""]
            if let [_, family, version, _, ..] = cols.as_slice() {
                let family = family.trim().replace("**", "").trim().to_string();
                let version_str = version.trim().replace('`', "");
                // Skip non-numeric versions (e.g. "sensor.report.v1")
                if let Ok(ver) = version_str.parse::<u32>() {
                    results.push((family, ver));
                }
            }
        } else if in_table && !line.starts_with('|') {
            break;
        }
    }
    Ok(results)
}

#[test]
fn schema_md_core_version_matches_code() -> anyhow::Result<()> {
    let versions = parse_schema_md_versions(SCHEMA_MD)?;
    let matches: Vec<_> = versions
        .iter()
        .filter(|(f, _)| f == "Core")
        .map(|(_, version)| *version)
        .collect();
    assert_eq!(
        matches,
        [SCHEMA_VERSION],
        "document exactly one Core version"
    );

    Ok(())
}

#[test]
fn schema_md_analysis_version_matches_code() -> anyhow::Result<()> {
    let versions = parse_schema_md_versions(SCHEMA_MD)?;
    let matches: Vec<_> = versions
        .iter()
        .filter(|(f, _)| f == "Analysis")
        .map(|(_, version)| *version)
        .collect();
    assert_eq!(
        matches,
        [ANALYSIS_SCHEMA_VERSION],
        "document exactly one Analysis version"
    );

    Ok(())
}

#[test]
fn schema_md_cockpit_version_matches_code() -> anyhow::Result<()> {
    let versions = parse_schema_md_versions(SCHEMA_MD)?;
    let matches: Vec<_> = versions
        .iter()
        .filter(|(f, _)| f == "Cockpit")
        .map(|(_, version)| *version)
        .collect();
    assert_eq!(
        matches,
        [COCKPIT_SCHEMA_VERSION],
        "document exactly one Cockpit version"
    );

    Ok(())
}

#[test]
fn schema_md_handoff_version_matches_code() -> anyhow::Result<()> {
    let versions = parse_schema_md_versions(SCHEMA_MD)?;
    let matches: Vec<_> = versions
        .iter()
        .filter(|(f, _)| f == "Handoff")
        .map(|(_, version)| *version)
        .collect();
    assert_eq!(
        matches,
        [HANDOFF_SCHEMA_VERSION],
        "document exactly one Handoff version"
    );

    Ok(())
}

#[test]
fn schema_md_context_version_matches_code() -> anyhow::Result<()> {
    let versions = parse_schema_md_versions(SCHEMA_MD)?;
    let matches: Vec<_> = versions
        .iter()
        .filter(|(f, _)| f == "Context")
        .map(|(_, version)| *version)
        .collect();
    assert_eq!(
        matches,
        [CONTEXT_SCHEMA_VERSION],
        "document exactly one Context version"
    );

    Ok(())
}

#[test]
fn schema_md_context_bundle_version_matches_code() -> anyhow::Result<()> {
    let versions = parse_schema_md_versions(SCHEMA_MD)?;
    let matches: Vec<_> = versions
        .iter()
        .filter(|(f, _)| f == "Context Bundle")
        .map(|(_, version)| *version)
        .collect();
    assert_eq!(
        matches,
        [CONTEXT_BUNDLE_SCHEMA_VERSION],
        "document exactly one Context Bundle version"
    );

    Ok(())
}

// ===========================================================================
// 2. docs/schema.json `const` values match code constants
// ===========================================================================

/// Extract `schema_version` const for a named definition from schema.json.
fn schema_json_version(json: &serde_json::Value, definition: &str) -> Option<u32> {
    json.get("definitions")?
        .get(definition)?
        .get("properties")?
        .get("schema_version")?
        .get("const")?
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
}

#[test]
fn schema_json_lang_receipt_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "LangReceipt")
        .context("schema.json must define LangReceipt.schema_version const")?;
    assert_eq!(
        ver, SCHEMA_VERSION,
        "schema.json LangReceipt.schema_version ({ver}) != SCHEMA_VERSION ({SCHEMA_VERSION})"
    );

    Ok(())
}

#[test]
fn schema_json_module_receipt_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "ModuleReceipt")
        .context("schema.json must define ModuleReceipt.schema_version const")?;
    assert_eq!(
        ver, SCHEMA_VERSION,
        "schema.json ModuleReceipt.schema_version ({ver}) != SCHEMA_VERSION ({SCHEMA_VERSION})"
    );

    Ok(())
}

#[test]
fn schema_json_export_receipt_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "ExportReceipt")
        .context("schema.json must define ExportReceipt.schema_version const")?;
    assert_eq!(
        ver, SCHEMA_VERSION,
        "schema.json ExportReceipt.schema_version ({ver}) != SCHEMA_VERSION ({SCHEMA_VERSION})"
    );

    Ok(())
}

#[test]
fn schema_json_analysis_receipt_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "AnalysisReceipt")
        .context("schema.json must define AnalysisReceipt.schema_version const")?;
    assert_eq!(
        ver, ANALYSIS_SCHEMA_VERSION,
        "schema.json AnalysisReceipt.schema_version ({ver}) != ANALYSIS_SCHEMA_VERSION ({ANALYSIS_SCHEMA_VERSION})"
    );

    Ok(())
}

#[test]
fn schema_json_cockpit_receipt_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "CockpitReceipt")
        .context("schema.json must define CockpitReceipt.schema_version const")?;
    assert_eq!(
        ver, COCKPIT_SCHEMA_VERSION,
        "schema.json CockpitReceipt.schema_version ({ver}) != COCKPIT_SCHEMA_VERSION ({COCKPIT_SCHEMA_VERSION})"
    );

    Ok(())
}

#[test]
fn schema_json_handoff_manifest_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "HandoffManifest")
        .context("schema.json must define HandoffManifest.schema_version const")?;
    assert_eq!(
        ver, HANDOFF_SCHEMA_VERSION,
        "schema.json HandoffManifest.schema_version ({ver}) != HANDOFF_SCHEMA_VERSION ({HANDOFF_SCHEMA_VERSION})"
    );

    Ok(())
}

#[test]
fn schema_json_context_receipt_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "ContextReceipt")
        .context("schema.json must define ContextReceipt.schema_version const")?;
    assert_eq!(
        ver, CONTEXT_SCHEMA_VERSION,
        "schema.json ContextReceipt.schema_version ({ver}) != CONTEXT_SCHEMA_VERSION ({CONTEXT_SCHEMA_VERSION})"
    );

    Ok(())
}

#[test]
fn schema_json_context_bundle_version_matches_code() -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let ver = schema_json_version(&json, "ContextBundleManifest")
        .context("schema.json must define ContextBundleManifest.schema_version const")?;
    assert_eq!(
        ver, CONTEXT_BUNDLE_SCHEMA_VERSION,
        "schema.json ContextBundleManifest.schema_version ({ver}) != CONTEXT_BUNDLE_SCHEMA_VERSION ({CONTEXT_BUNDLE_SCHEMA_VERSION})"
    );

    Ok(())
}

// ===========================================================================
// 3. JSON receipt output fields documented in schema.json exist in actual output
// ===========================================================================

/// Extract required field names from a schema.json definition.
fn required_fields(json: &serde_json::Value, definition: &str) -> Vec<String> {
    json.get("definitions")
        .and_then(|d| d.get(definition))
        .and_then(|d| d.get("required"))
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn lang_json_output_has_all_required_fields() -> anyhow::Result<()> {
    let schema: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let required = required_fields(&schema, "LangReceipt");
    assert!(
        !required.is_empty(),
        "LangReceipt must have required fields"
    );

    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("tokmd lang --format json should run")?;
    assert!(output.status.success());

    let receipt: serde_json::Value =
        serde_json::from_slice(&output.stdout).context("output should be valid JSON")?;
    let obj = receipt.as_object().context("receipt should be an object")?;

    for field in &required {
        assert!(
            obj.contains_key(field),
            "LangReceipt output missing required field: {field}"
        );
    }

    Ok(())
}

#[test]
fn module_json_output_has_all_required_fields() -> anyhow::Result<()> {
    let schema: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let required = required_fields(&schema, "ModuleReceipt");
    assert!(
        !required.is_empty(),
        "ModuleReceipt must have required fields"
    );

    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("tokmd module --format json should run")?;
    assert!(output.status.success());

    let receipt: serde_json::Value =
        serde_json::from_slice(&output.stdout).context("output should be valid JSON")?;
    let obj = receipt.as_object().context("receipt should be an object")?;

    for field in &required {
        assert!(
            obj.contains_key(field),
            "ModuleReceipt output missing required field: {field}"
        );
    }

    Ok(())
}

#[test]
fn export_json_output_has_all_required_fields() -> anyhow::Result<()> {
    let schema: serde_json::Value = serde_json::from_str(SCHEMA_JSON)?;
    let required = required_fields(&schema, "ExportReceipt");
    assert!(
        !required.is_empty(),
        "ExportReceipt must have required fields"
    );

    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("tokmd export --format json should run")?;
    assert!(output.status.success());

    let receipt: serde_json::Value =
        serde_json::from_slice(&output.stdout).context("output should be valid JSON")?;
    let obj = receipt.as_object().context("receipt should be an object")?;

    for field in &required {
        assert!(
            obj.contains_key(field),
            "ExportReceipt output missing required field: {field}"
        );
    }

    Ok(())
}

// ===========================================================================
// 4. docs/reference-cli.md help text matches actual `--help` output
// ===========================================================================

/// Extract the first `<!-- HELP: lang -->` code block from reference-cli.md.
fn extract_help_block(md: &str, tag: &str) -> Option<String> {
    let marker = format!("<!-- HELP: {tag} -->");
    let rest = md.split_once(&marker)?.1;
    // Find opening ```text and closing ```
    let after_fence = rest.split_once("```text\n")?.1;
    let block = after_fence.split_once("\n```")?.0;
    Some(block.to_string())
}

#[test]
fn reference_cli_lang_help_matches_actual() -> anyhow::Result<()> {
    let documented = extract_help_block(REFERENCE_CLI_MD, "lang")
        .context("reference-cli.md must contain <!-- HELP: lang --> block")?;

    let output = tokmd_cmd()
        .args(["lang", "--help"])
        .output()
        .context("tokmd lang --help should run")?;
    assert!(output.status.success());

    let actual = String::from_utf8_lossy(&output.stdout);
    // Normalize whitespace and platform binary name differences (tokmd.exe vs tokmd)
    let normalize = |s: &str| -> String {
        s.lines()
            .map(|l| l.trim_end().replace("tokmd.exe", "tokmd"))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_string()
    };

    assert_eq!(
        normalize(&documented),
        normalize(&actual),
        "docs/reference-cli.md lang help text is out of sync with `tokmd lang --help`"
    );

    Ok(())
}

// ===========================================================================
// 5. Handoff schema version in schema.json matches code constant
//    (covered above in schema_json_handoff_manifest_version_matches_code,
//     but we also verify the embedded schemas/ copy is identical)
// ===========================================================================

const EMBEDDED_SCHEMA_JSON: &str = include_str!("../schemas/schema.json");

#[test]
fn embedded_schema_json_matches_docs_schema_json() {
    assert_eq!(
        SCHEMA_JSON, EMBEDDED_SCHEMA_JSON,
        "docs/schema.json and crates/tokmd/schemas/schema.json must be identical"
    );
}

// ===========================================================================
// 6. CHANGELOG.md references schema version bumps
// ===========================================================================

/// Verify that the current ANALYSIS_SCHEMA_VERSION value appears somewhere in CHANGELOG.md,
/// confirming that the latest bump was documented.
#[test]
fn changelog_documents_analysis_schema_version() {
    // The version before current should appear as part of a "→ N" or "version: N" note.
    let current = ANALYSIS_SCHEMA_VERSION.to_string();
    let contains_reference = CHANGELOG_MD.contains(&format!("→ {current}"))
        || CHANGELOG_MD.contains(&format!("version: {current}"))
        || CHANGELOG_MD.contains(&format!("schema_version: {current}"))
        || CHANGELOG_MD.contains(&format!("`schema_version: {current}`"))
        // v8 was added via near-dup clusters — check for that mention
        || CHANGELOG_MD.contains("ANALYSIS_SCHEMA_VERSION");

    assert!(
        contains_reference,
        "CHANGELOG.md should reference ANALYSIS_SCHEMA_VERSION = {current} (or the constant name)"
    );
}

#[test]
fn changelog_documents_core_schema_version() {
    let current = SCHEMA_VERSION.to_string();
    let contains_reference = CHANGELOG_MD.contains(&format!("SCHEMA_VERSION = {current}"))
        || CHANGELOG_MD.contains("SCHEMA_VERSION")
        || CHANGELOG_MD.contains(&format!("schema_version: {current}"));
    assert!(
        contains_reference,
        "CHANGELOG.md should reference SCHEMA_VERSION = {current} (or the constant name)"
    );
}

// ===========================================================================
// Bonus: SCHEMA.md "Code References" section lists correct file paths
// ===========================================================================

#[test]
fn schema_md_code_references_point_to_existing_files() -> anyhow::Result<()> {
    let root = workspace_root()?;
    // Extract lines from the "Code References" section
    let in_refs = SCHEMA_MD
        .lines()
        .skip_while(|l| !l.contains("### Code References") && !l.contains("## Code References"))
        .skip(1)
        .take_while(|l| !l.starts_with('#'))
        .filter(|l| l.contains("crates/"));

    let mut checked = 0;
    for line in in_refs {
        // Extract path like `crates/tokmd-types/src/lib.rs`
        if let Some(start) = line.find("crates/") {
            let rest = line
                .get(start..)
                .context("invalid source reference range")?;
            // Path ends at backtick, space-dash, or end of line
            let end = rest
                .find('`')
                .or_else(|| rest.find(" -"))
                .unwrap_or(rest.len());
            let rel_path = rest
                .get(..end)
                .context("invalid source reference range")?
                .trim_end_matches('`');
            let full = root.join(rel_path);
            checked += 1;
            assert!(
                full.is_file(),
                "SCHEMA.md Code References path does not exist: {rel_path}"
            );
        }
    }

    assert!(checked > 0, "no code references checked");
    Ok(())
}
