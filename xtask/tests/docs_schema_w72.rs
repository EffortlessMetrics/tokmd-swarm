//! W72 – Documentation & schema alignment tests (xtask side).
//!
//! These "meta-tests" verify that documentation files stay in sync with the
//! code: schema versions, CLI command tables, changelog references, and
//! docs/schema.json structure.

#[path = "support/docs.rs"]
mod docs;

use anyhow::{Context, Result};
use docs::{check_documented_version, read_const_u32, read_json, read_text};
use std::collections::BTreeSet;

// ===========================================================================
// 1. docs/SCHEMA.md mentions all current schema version constants
// ===========================================================================

#[test]
fn schema_md_mentions_schema_version() -> Result<()> {
    let md = read_text("docs/SCHEMA.md")?;
    assert!(
        md.contains("`SCHEMA_VERSION`"),
        "docs/SCHEMA.md must mention SCHEMA_VERSION"
    );
    Ok(())
}

#[test]
fn schema_md_mentions_analysis_schema_version() -> Result<()> {
    let md = read_text("docs/SCHEMA.md")?;
    assert!(
        md.contains("`ANALYSIS_SCHEMA_VERSION`"),
        "docs/SCHEMA.md must mention ANALYSIS_SCHEMA_VERSION"
    );
    Ok(())
}

#[test]
fn schema_md_mentions_cockpit_schema_version() -> Result<()> {
    let md = read_text("docs/SCHEMA.md")?;
    assert!(
        md.contains("`COCKPIT_SCHEMA_VERSION`"),
        "docs/SCHEMA.md must mention COCKPIT_SCHEMA_VERSION"
    );
    Ok(())
}

#[test]
fn schema_md_mentions_handoff_schema_version() -> Result<()> {
    let md = read_text("docs/SCHEMA.md")?;
    assert!(
        md.contains("`HANDOFF_SCHEMA_VERSION`"),
        "docs/SCHEMA.md must mention HANDOFF_SCHEMA_VERSION"
    );
    Ok(())
}

#[test]
fn schema_md_mentions_context_schema_version() -> Result<()> {
    let md = read_text("docs/SCHEMA.md")?;
    assert!(
        md.contains("`CONTEXT_SCHEMA_VERSION`"),
        "docs/SCHEMA.md must mention CONTEXT_SCHEMA_VERSION"
    );
    Ok(())
}

#[test]
fn schema_md_mentions_context_bundle_schema_version() -> Result<()> {
    let md = read_text("docs/SCHEMA.md")?;
    assert!(
        md.contains("`CONTEXT_BUNDLE_SCHEMA_VERSION`"),
        "docs/SCHEMA.md must mention CONTEXT_BUNDLE_SCHEMA_VERSION"
    );
    Ok(())
}

#[test]
fn schema_md_mentions_tool_schema_version() -> Result<()> {
    let md = read_text("docs/SCHEMA.md")?;
    assert!(
        md.contains("`TOOL_SCHEMA_VERSION`"),
        "docs/SCHEMA.md must mention TOOL_SCHEMA_VERSION"
    );
    Ok(())
}

// ===========================================================================
// 2. Schema version constants in code match what docs say
// ===========================================================================

#[test]
fn schema_md_core_version_matches_source() -> Result<()> {
    check_documented_version("crates/tokmd-types/src/lib.rs", "SCHEMA_VERSION")
}

#[test]
fn schema_md_analysis_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-analysis-types/src/lib.rs",
        "ANALYSIS_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_cockpit_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/cockpit.rs",
        "COCKPIT_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_handoff_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/context.rs",
        "HANDOFF_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_context_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/context.rs",
        "CONTEXT_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_context_bundle_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/context.rs",
        "CONTEXT_BUNDLE_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_baseline_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-analysis-types/src/baseline.rs",
        "BASELINE_VERSION",
    )
}

#[test]
fn schema_md_tool_version_matches_source() -> Result<()> {
    check_documented_version("crates/tokmd/src/tool_schema.rs", "TOOL_SCHEMA_VERSION")
}

// ===========================================================================
// 3. schema.json structure alignment
// ===========================================================================

#[test]
fn schema_json_is_draft7() -> Result<()> {
    let json = read_json("docs/schema.json")?;
    assert_eq!(
        json.get("$schema").and_then(serde_json::Value::as_str),
        Some("http://json-schema.org/draft-07/schema#"),
        "docs/schema.json must declare JSON Schema Draft 7"
    );
    Ok(())
}

#[test]
fn schema_json_has_required_receipt_definitions() -> Result<()> {
    let json = read_json("docs/schema.json")?;
    let defs = json
        .get("definitions")
        .and_then(serde_json::Value::as_object)
        .context("docs/schema.json missing definitions object")?;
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
fn baseline_schema_json_version_matches_source() -> Result<()> {
    let json = read_json("docs/baseline.schema.json")?;
    let src = read_const_u32(
        "crates/tokmd-analysis-types/src/baseline.rs",
        "BASELINE_VERSION",
    )?;
    let json_ver = json
        .pointer("/properties/baseline_version/const")
        .and_then(serde_json::Value::as_u64)
        .context("docs/baseline.schema.json baseline_version const must be an unsigned integer")?;

    assert_eq!(
        json_ver,
        u64::from(src),
        "baseline.schema.json baseline_version ({json_ver}) != BASELINE_VERSION ({src})"
    );
    Ok(())
}

#[test]
fn schema_json_receipt_versions_match_source() -> Result<()> {
    let json = read_json("docs/schema.json")?;
    let cases: &[(&str, &str, &str)] = &[
        (
            "LangReceipt",
            "crates/tokmd-types/src/lib.rs",
            "SCHEMA_VERSION",
        ),
        (
            "ModuleReceipt",
            "crates/tokmd-types/src/lib.rs",
            "SCHEMA_VERSION",
        ),
        (
            "ExportReceipt",
            "crates/tokmd-types/src/lib.rs",
            "SCHEMA_VERSION",
        ),
        (
            "AnalysisReceipt",
            "crates/tokmd-analysis-types/src/lib.rs",
            "ANALYSIS_SCHEMA_VERSION",
        ),
        (
            "CockpitReceipt",
            "crates/tokmd-types/src/cockpit.rs",
            "COCKPIT_SCHEMA_VERSION",
        ),
    ];
    for (def_name, file, const_name) in cases {
        let src = read_const_u32(file, const_name)?;
        let json_ver = json
            .pointer(&format!(
                "/definitions/{def_name}/properties/schema_version/const"
            ))
            .and_then(serde_json::Value::as_u64)
            .with_context(|| {
                format!(
                    "docs/schema.json {def_name}.schema_version const must be an unsigned integer"
                )
            })?;

        assert_eq!(
            json_ver,
            u64::from(src),
            "schema.json {def_name}.schema_version ({json_ver}) != {const_name} ({src})"
        );
    }
    Ok(())
}

// ===========================================================================
// 4. Browser/WASM capability matrix structure
// ===========================================================================

#[test]
fn wasm_capability_matrix_declares_required_commands_and_fields() -> Result<()> {
    let matrix = read_json("docs/capabilities/wasm.json")?;
    assert_eq!(
        matrix.get("version").and_then(serde_json::Value::as_u64),
        Some(1),
        "WASM capability matrix version should be 1"
    );

    let commands = matrix
        .get("commands")
        .and_then(serde_json::Value::as_object)
        .context("docs/capabilities/wasm.json commands must be an object")?;
    let required_commands = readme_command_names(&read_text("README.md")?);
    let required_fields = [
        "browser_safe",
        "rootless_safe",
        "native_only",
        "requires_filesystem",
        "requires_git_history",
        "requires_host_clock",
        "requires_validated_root",
    ];

    for command in &required_commands {
        let entry = commands
            .get(command.as_str())
            .with_context(|| format!("WASM capability matrix missing command {command}"))?;
        let object = entry
            .as_object()
            .with_context(|| format!("WASM capability entry {command} must be an object"))?;
        for field in required_fields {
            assert!(
                object.contains_key(field),
                "WASM capability entry {command} missing field {field}"
            );
        }
    }
    Ok(())
}

#[test]
fn wasm_capability_matrix_matches_readme_command_surface() -> Result<()> {
    let matrix = read_json("docs/capabilities/wasm.json")?;
    let commands = matrix
        .get("commands")
        .and_then(serde_json::Value::as_object)
        .context("docs/capabilities/wasm.json commands must be an object")?;
    let documented: BTreeSet<String> = readme_command_names(&read_text("README.md")?)
        .into_iter()
        .collect();
    let matrix_commands: BTreeSet<String> = commands.keys().cloned().collect();

    assert!(
        !documented.is_empty(),
        "README.md command table must define the command surface"
    );

    for command in &documented {
        assert!(
            matrix_commands.contains(command),
            "WASM capability matrix missing README command {command}"
        );
    }

    for command in &matrix_commands {
        assert!(
            documented.contains(command),
            "WASM capability matrix lists undocumented command {command}"
        );
    }
    Ok(())
}

#[test]
fn wasm_capability_matrix_uses_allowed_values() -> Result<()> {
    let matrix = read_json("docs/capabilities/wasm.json")?;
    let commands = matrix
        .get("commands")
        .and_then(serde_json::Value::as_object)
        .context("docs/capabilities/wasm.json commands must be an object")?;
    let capability_fields = [
        "browser_safe",
        "rootless_safe",
        "native_only",
        "requires_filesystem",
        "requires_git_history",
        "requires_host_clock",
        "requires_validated_root",
    ];

    for (command, entry) in commands {
        let object = entry
            .as_object()
            .with_context(|| format!("WASM capability entry {command} must be an object"))?;
        for field in capability_fields {
            let value = object
                .get(field)
                .with_context(|| format!("WASM capability entry {command} missing {field}"))?;
            let allowed =
                value.is_boolean() || matches!(value.as_str(), Some("partial" | "native_only"));
            assert!(
                allowed,
                "WASM capability entry {command}.{field} must be true, false, partial, or native_only; got {value}"
            );
        }
    }
    Ok(())
}

fn browser_runner_supported_modes() -> Result<BTreeSet<String>> {
    let js = read_text("web/runner/messages.js")?;
    let mut modes = BTreeSet::new();
    let mut in_supported_modes = false;

    for line in js.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("export const SUPPORTED_MODES") {
            in_supported_modes = true;
            continue;
        }

        if !in_supported_modes {
            continue;
        }

        if trimmed.starts_with("]);") {
            break;
        }

        let candidate = trimmed.trim_end_matches(',').trim();
        if let Some(mode) = candidate
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
        {
            modes.insert(mode.to_string());
        }
    }

    assert!(
        !modes.is_empty(),
        "web/runner/messages.js SUPPORTED_MODES must not be empty"
    );
    Ok(modes)
}

#[test]
fn wasm_capability_matrix_browser_safe_matches_current_runner_modes() -> Result<()> {
    let matrix = read_json("docs/capabilities/wasm.json")?;
    let commands = matrix
        .get("commands")
        .and_then(serde_json::Value::as_object)
        .context("docs/capabilities/wasm.json commands must be an object")?;
    let supported_modes = browser_runner_supported_modes()?;

    for mode in &supported_modes {
        assert!(
            commands.contains_key(mode),
            "WASM capability matrix missing browser runner mode {mode}"
        );
    }

    for (command, entry) in commands {
        let object = entry
            .as_object()
            .with_context(|| format!("WASM capability entry {command} must be an object"))?;
        let browser_safe = object
            .get("browser_safe")
            .with_context(|| format!("WASM capability entry {command} missing browser_safe"))?;
        let native_only = object
            .get("native_only")
            .with_context(|| format!("WASM capability entry {command} missing native_only"))?;

        if supported_modes.contains(command) {
            let runnable =
                browser_safe.as_bool() == Some(true) || browser_safe.as_str() == Some("partial");
            assert!(
                runnable,
                "browser runner mode {command} must be marked browser-safe or partial"
            );
            assert_eq!(
                native_only.as_bool(),
                Some(false),
                "browser runner mode {command} must not be native_only"
            );
        } else {
            assert_eq!(
                browser_safe.as_bool(),
                Some(false),
                "non-runner command {command} must not claim browser safety"
            );
            assert_eq!(
                native_only.as_bool(),
                Some(true),
                "non-runner command {command} must be marked native_only"
            );
        }
    }

    for mode in ["lang", "module", "export"] {
        assert_eq!(
            commands
                .get(mode)
                .and_then(|row| row.get("browser_safe"))
                .and_then(serde_json::Value::as_bool),
            Some(true),
            "{mode} should be fully browser-safe in the current runner"
        );
    }
    assert_eq!(
        commands
            .get("analyze")
            .and_then(|row| row.get("browser_safe"))
            .and_then(serde_json::Value::as_str),
        Some("partial"),
        "analyze is browser-safe only for supported runner presets"
    );
    Ok(())
}

/// Parse a `const NAME: &[&str] = &["a", "b"];` string-slice literal from a Rust
/// source file, matching the source-parse approach the other meta-tests use so
/// this check needs no cross-crate dependency on the wasm binding.
///
/// The declaration may span multiple lines; collection starts at the `= &[`
/// opener and stops at the closing `];`.
fn read_str_slice_const(relative_path: &str, constant_name: &str) -> Result<Vec<String>> {
    let content = read_text(relative_path)?;
    let opener = format!("const {constant_name}: &[&str] = &[");
    let (_, rest) = content
        .split_once(&opener)
        .with_context(|| format!("missing {constant_name} in {relative_path}"))?;
    let (body, _) = rest
        .split_once("];")
        .with_context(|| format!("unterminated {constant_name} in {relative_path}"))?;

    let mut values = Vec::new();
    let mut chars = body.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '"' {
            continue;
        }
        let mut token = String::new();
        for inner in chars.by_ref() {
            if inner == '"' {
                break;
            }
            token.push(inner);
        }
        values.push(token);
    }
    Ok(values)
}

/// Resolve a JSON pointer in the capability matrix to a `Vec<String>`, failing
/// with a descriptive error instead of panicking so the meta-tests stay free of
/// panic-family calls (`expect` / unchecked indexing).
fn matrix_string_array(matrix: &serde_json::Value, pointer: &str) -> Result<Vec<String>> {
    matrix
        .pointer(pointer)
        .and_then(serde_json::Value::as_array)
        .with_context(|| format!("wasm.json {pointer} must be an array"))?
        .iter()
        .map(|value| {
            value
                .as_str()
                .map(str::to_string)
                .with_context(|| format!("wasm.json {pointer} entries must be strings"))
        })
        .collect()
}

/// The browser rootless analyze preset surface in `wasm.json` must mirror the
/// `ROOTLESS_ANALYZE_PRESETS` constant the wasm binding advertises through
/// `capabilities()`. Together with the wasm crate's own
/// `capabilities_reports_rootless_surface` and
/// `validate_analyze_args_accepts_rootless_receipt_and_estimate` tests, this
/// closes the chain from the `supports_rootless_in_memory_analyze_preset`
/// authority through the advertised constant to the documented capability
/// matrix, so widening or narrowing rootless presets cannot silently leave the
/// docs stale.
#[test]
fn wasm_capability_matrix_analyze_presets_match_wasm_rootless_constant() -> Result<()> {
    let source_presets =
        read_str_slice_const("crates/tokmd-wasm/src/lib.rs", "ROOTLESS_ANALYZE_PRESETS")?;
    assert!(
        !source_presets.is_empty(),
        "ROOTLESS_ANALYZE_PRESETS must declare at least one preset"
    );

    let matrix = read_json("docs/capabilities/wasm.json")?;
    let doc_presets = matrix_string_array(&matrix, "/commands/analyze/browser_analyze_presets")?;

    assert_eq!(
        doc_presets, source_presets,
        "wasm.json commands.analyze.browser_analyze_presets ({doc_presets:?}) must match \
         ROOTLESS_ANALYZE_PRESETS in crates/tokmd-wasm/src/lib.rs ({source_presets:?})"
    );
    Ok(())
}

/// The `runJsonBytes` binding row in `wasm.json` must declare the archive
/// byte-mode shape the spec fixes: browser-safe, `archive-zip` gated,
/// `zip_bytes` input, and a `supported_modes` array.
#[test]
fn wasm_capability_matrix_declares_bytes_binding_shape() -> Result<()> {
    let matrix = read_json("docs/capabilities/wasm.json")?;
    let binding = matrix
        .pointer("/bindings/runJsonBytes")
        .and_then(serde_json::Value::as_object)
        .context("wasm.json bindings.runJsonBytes must be an object")?;

    assert_eq!(
        binding
            .get("browser_safe")
            .and_then(serde_json::Value::as_bool),
        Some(true),
        "runJsonBytes must be marked browser_safe"
    );
    assert_eq!(
        binding
            .get("native_only")
            .and_then(serde_json::Value::as_bool),
        Some(false),
        "runJsonBytes must not be native_only"
    );
    assert_eq!(
        binding
            .get("feature_gate")
            .and_then(serde_json::Value::as_str),
        Some("archive-zip"),
        "runJsonBytes must record the archive-zip feature gate"
    );
    assert_eq!(
        binding
            .get("input_format")
            .and_then(serde_json::Value::as_str),
        Some("zip_bytes"),
        "runJsonBytes must record the zip_bytes input format"
    );
    assert!(
        binding
            .get("supported_modes")
            .and_then(serde_json::Value::as_array)
            .is_some(),
        "runJsonBytes must declare a supported_modes array"
    );
    Ok(())
}

/// The byte-mode `supported_modes` must equal the browser-safe scan-mode command
/// surface (`native_only == false` commands). This binds the archive byte
/// binding to the same set of input-consuming scan modes the matrix advertises
/// as non-native, with no external hardcoding: adding a browser command or
/// flipping `analyze` to native would fail this check until `supported_modes`
/// is reconciled.
#[test]
fn wasm_capability_matrix_bytes_binding_modes_match_browser_scan_modes() -> Result<()> {
    let matrix = read_json("docs/capabilities/wasm.json")?;

    let supported_modes: BTreeSet<String> =
        matrix_string_array(&matrix, "/bindings/runJsonBytes/supported_modes")?
            .into_iter()
            .collect();

    let commands = matrix
        .pointer("/commands")
        .and_then(serde_json::Value::as_object)
        .context("docs/capabilities/wasm.json commands must be an object")?;
    let browser_scan_modes: BTreeSet<String> = commands
        .iter()
        .filter(|(_, entry)| {
            entry
                .get("native_only")
                .and_then(serde_json::Value::as_bool)
                == Some(false)
        })
        .map(|(command, _)| command.clone())
        .collect();

    assert_eq!(
        supported_modes, browser_scan_modes,
        "runJsonBytes supported_modes ({supported_modes:?}) must equal the non-native_only \
         command surface ({browser_scan_modes:?})"
    );
    Ok(())
}

// ===========================================================================
// 5. Every CLI command in README.md Commands table actually exists
// ===========================================================================

/// Extract subcommand names from the README Commands table.
fn readme_command_names(readme: &str) -> Vec<String> {
    let mut cmds = Vec::new();
    let mut in_table = false;
    for line in readme.lines() {
        if line.contains("| Command") && line.contains("| Purpose") {
            in_table = true;
            continue;
        }
        if in_table && line.starts_with("| :") {
            continue;
        }
        if in_table && line.starts_with('|') {
            if let Some(cell) = line.split('|').nth(1) {
                let cmd_cell = cell.trim().replace('`', "");
                // e.g. "tokmd module" -> "module", "tokmd" -> "lang"
                let name = cmd_cell
                    .strip_prefix("tokmd ")
                    .unwrap_or("lang")
                    .to_string();
                cmds.push(name);
            }
        } else if in_table && !line.starts_with('|') {
            break;
        }
    }
    cmds
}

#[test]
fn readme_commands_table_matches_reference_cli() -> Result<()> {
    let readme = read_text("README.md")?;
    let ref_cli = read_text("docs/reference-cli.md")?;
    let cmds = readme_command_names(&readme);
    assert!(!cmds.is_empty(), "Failed to parse commands from README.md");

    for cmd in &cmds {
        let pattern = format!("tokmd {cmd}");
        let default_pattern = "tokmd` (Default";
        let found =
            ref_cli.contains(&pattern) || (cmd == "lang" && ref_cli.contains(default_pattern));
        assert!(
            found,
            "README.md lists `tokmd {cmd}` but docs/reference-cli.md has no section for it"
        );
    }
    Ok(())
}

// ===========================================================================
// 6. docs/reference-cli.md consistency with subcommands
// ===========================================================================

#[test]
fn reference_cli_global_args_header_exists() -> Result<()> {
    let content = read_text("docs/reference-cli.md")?;
    assert!(
        content.contains("## Global Arguments"),
        "docs/reference-cli.md must have a Global Arguments section"
    );
    Ok(())
}

#[test]
fn reference_cli_commands_section_exists() -> Result<()> {
    let content = read_text("docs/reference-cli.md")?;
    assert!(
        content.contains("## Commands"),
        "docs/reference-cli.md must have a Commands section"
    );
    Ok(())
}

// ===========================================================================
// 7. CHANGELOG.md mentions the latest workspace version
// ===========================================================================

fn workspace_version() -> Result<String> {
    let manifest: toml::Value = toml::from_str(&read_text("Cargo.toml")?)?;
    manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .context("missing workspace.package.version in Cargo.toml")
}

#[test]
fn changelog_mentions_latest_version() -> Result<()> {
    let cl = read_text("CHANGELOG.md")?;
    let ver = workspace_version()?;
    assert!(
        cl.contains(&ver),
        "CHANGELOG.md should mention the latest workspace version ({ver})"
    );
    Ok(())
}

#[test]
fn changelog_has_unreleased_section() -> Result<()> {
    let cl = read_text("CHANGELOG.md")?;
    assert!(
        cl.contains("## [Unreleased]"),
        "CHANGELOG.md should have an [Unreleased] section"
    );
    Ok(())
}

#[test]
fn changelog_follows_keepachangelog() -> Result<()> {
    let cl = read_text("CHANGELOG.md")?;
    assert!(
        cl.contains("keepachangelog.com"),
        "CHANGELOG.md should reference keepachangelog.com"
    );
    Ok(())
}

#[test]
fn changelog_documents_extended_schema_versions() -> Result<()> {
    let cl = read_text("CHANGELOG.md")?;
    let cases = [
        (
            "crates/tokmd-types/src/cockpit.rs",
            "COCKPIT_SCHEMA_VERSION",
        ),
        (
            "crates/tokmd-types/src/context.rs",
            "CONTEXT_SCHEMA_VERSION",
        ),
        (
            "crates/tokmd-types/src/context.rs",
            "CONTEXT_BUNDLE_SCHEMA_VERSION",
        ),
        (
            "crates/tokmd-types/src/context.rs",
            "HANDOFF_SCHEMA_VERSION",
        ),
        ("crates/tokmd/src/tool_schema.rs", "TOOL_SCHEMA_VERSION"),
    ];

    for (path, name) in cases {
        let current = read_const_u32(path, name)?;
        assert!(
            cl.contains(&format!("{name} = {current}")),
            "CHANGELOG.md should mention {name} = {current}"
        );
    }
    Ok(())
}

// ===========================================================================
// 8. Cross-doc consistency
// ===========================================================================

#[test]
fn readme_and_reference_cli_list_same_subcommands() -> Result<()> {
    let readme = read_text("README.md")?;
    let readme_cmds = readme_command_names(&readme);

    let ref_cli = read_text("docs/reference-cli.md")?;
    // Extract subcommand names from reference-cli.md section headers
    let mut ref_cmds: Vec<String> = Vec::new();
    for line in ref_cli.lines() {
        let trimmed = line.trim();
        // Match ### `tokmd <cmd>` patterns
        if trimmed.starts_with("### `tokmd ")
            && let Some(rest) = trimmed.strip_prefix("### `tokmd ")
        {
            let name = rest.trim_end_matches('`').split('`').next().unwrap_or("");
            if !name.is_empty() {
                ref_cmds.push(name.to_string());
            }
        }
        // Match ### `tokmd` (Default / `lang`)
        if trimmed.contains("`tokmd` (Default") {
            ref_cmds.push("lang".to_string());
        }
    }

    // Every README command should appear in reference-cli
    for cmd in &readme_cmds {
        assert!(
            ref_cmds.contains(cmd),
            "README.md lists `{cmd}` but reference-cli.md has no section for it"
        );
    }
    Ok(())
}

#[test]
fn gate_user_docs_use_current_input_shape() -> Result<()> {
    let start_here = read_text("docs/start-here.md")?;
    let troubleshooting = read_text("docs/troubleshooting.md")?;

    assert!(
        start_here.contains("tokmd gate .runs/current/analysis.json --policy tokmd-gate.toml"),
        "start-here should gate the saved analysis metrics, not the run manifest"
    );
    assert!(
        !start_here.contains("tokmd gate --receipt"),
        "start-here should not mention retired gate --receipt flag"
    );
    assert!(
        troubleshooting.contains("tokmd gate . --policy .tokmd-gates.toml --format json"),
        "troubleshooting should validate policies with current gate flags"
    );
    assert!(
        !troubleshooting.contains("--validate"),
        "troubleshooting should not mention nonexistent gate --validate flag"
    );
    assert!(
        !troubleshooting.contains("tokmd gate --policy .tokmd-gates.toml -v"),
        "troubleshooting should not put global -v after the gate subcommand"
    );
    Ok(())
}
