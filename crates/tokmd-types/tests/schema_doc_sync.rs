//! Schema-documentation synchronization tests for tokmd-types constants.
//!
//! Reads CLAUDE.md and docs/SCHEMA.md and verifies that the schema version
//! numbers documented there match the constants exported by this crate.
//! This prevents drift between code and documentation.

use std::path::Path;

fn workspace_root() -> Result<&'static Path, &'static str> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .ok_or("expected the crate under the workspace crates directory")
}

fn one_version<'a>(name: &str, mut values: impl Iterator<Item = &'a str>) -> Result<u32, String> {
    let value = values.next().ok_or_else(|| format!("missing {name}"))?;
    if values.next().is_some() {
        return Err(format!("duplicate {name}"));
    }
    value
        .parse()
        .map_err(|e| format!("invalid version for {name} ({value:?}): {e}"))
}

fn section<'a>(content: &'a str, heading: &str) -> Result<impl Iterator<Item = &'a str>, String> {
    let mut lines = content.lines().map(str::trim);
    if !lines.any(|line| line == heading) {
        return Err(format!("missing {heading}"));
    }
    if lines.clone().any(|line| line == heading) {
        return Err(format!("duplicate {heading}"));
    }
    Ok(lines.take_while(|line| !line.starts_with('#')))
}

fn guide_version(content: &str, name: &str) -> Result<u32, String> {
    let values = section(content, "## Schema Version Sync")?.filter_map(|line| {
        // A definition can have an explanation after its first inline code span.
        let bullet = line
            .strip_prefix(['-', '*', '+'])?
            .strip_prefix(char::is_whitespace)?
            .trim_start();
        let (definition, _) = bullet.strip_prefix('`')?.split_once('`')?;
        let (key, value) = definition.split_once('=')?;
        (key.trim() == name).then_some(value.trim())
    });
    one_version(name, values)
}

fn table_version(content: &str, family: &str, name: &str) -> Result<u32, String> {
    // Different receipt families can share a version number. Check the
    // correspondence in the current table, independent of row order.
    let mut values = Vec::new();
    for line in section(content, "### Current Versions")? {
        // A Markdown row may omit the outer pipes and the Applies To cell.
        let row = line.strip_prefix('|').unwrap_or(line);
        let mut cells = row.split('|').map(str::trim);
        let (Some(label), Some(version), Some(constant)) =
            (cells.next(), cells.next(), cells.next())
        else {
            continue;
        };
        let label = label.trim_matches('*');
        let key = constant.strip_prefix('`').and_then(|s| s.strip_suffix('`'));
        if label != family && key != Some(name) {
            continue;
        }
        if label != family || key != Some(name) {
            return Err(format!(
                "expected {family} / {name}, found {label} / {constant}"
            ));
        }
        values.push(version);
    }
    one_version(name, values.into_iter())
}

#[test]
fn guide_requires_one_exact_version_definition() {
    let parse = |lines: &str| {
        guide_version(
            &format!("## Schema Version Sync\n{lines}"),
            "SCHEMA_VERSION",
        )
    };
    let decoy = "- `CONTEXT_SCHEMA_VERSION = 9`";
    let core = "- `SCHEMA_VERSION = 2`";
    assert!(parse(decoy).is_err());
    assert_eq!(parse(&format!("{decoy}\n{core}")), Ok(2));
    assert!(parse(&format!("{core}\n- `SCHEMA_VERSION = 3`")).is_err());
    assert!(parse("- `SCHEMA_VERSION = 2x`").is_err());
    assert_eq!(parse(&format!("{core} (core receipts)")), Ok(2));
    assert!(parse(&format!("- `SCHEMA_VERSION = 3` (core receipts)\n{core}")).is_err());
    assert!(parse(&format!("{core}\n* `SCHEMA_VERSION = 3`")).is_err());
    assert_eq!(parse("+ `SCHEMA_VERSION = 2`"), Ok(2));
    assert!(parse(&format!("## Example\n{core}")).is_err());
}

#[test]
fn table_requires_one_exact_version_definition() {
    let parse = |rows: &str| {
        table_version(
            &format!("### Current Versions\n{rows}"),
            "Core",
            "SCHEMA_VERSION",
        )
    };
    let decoy = "| Context | 9 | `CONTEXT_SCHEMA_VERSION` |";
    let core = "| **Core** | 2 | `SCHEMA_VERSION` |";
    assert!(parse(decoy).is_err());
    assert_eq!(parse(&format!("{decoy}\n{core}")), Ok(2));
    assert!(parse(&format!("{core}\n| Core | 3 | `SCHEMA_VERSION` |")).is_err());
    assert!(parse("| Core | bad | `SCHEMA_VERSION` | 2 |").is_err());
    for row in [
        "| **Core** | 998 | `SCHEMA_VERSION`",
        "Core | 998 | `SCHEMA_VERSION`",
    ] {
        assert!(parse(&format!("{core}\n{row}")).is_err());
        assert_eq!(parse(row), Ok(998));
    }
    let swapped = "| **Context Bundle** | 2 | `SCHEMA_VERSION` |\n| **Core** | 2 | `CONTEXT_BUNDLE_SCHEMA_VERSION` |";
    assert!(parse(swapped).is_err());
    assert!(parse(&format!("### Version Changelog\n{core}")).is_err());
    assert_eq!(
        parse(&format!("{core}\n### Version Changelog\n{swapped}")),
        Ok(2)
    );
}

// ---------------------------------------------------------------------------
// CLAUDE.md synchronization
// ---------------------------------------------------------------------------

#[test]
fn claude_md_schema_version_matches_code() -> Result<(), Box<dyn std::error::Error>> {
    let claude_md = std::fs::read_to_string(workspace_root()?.join("CLAUDE.md"))
        .map_err(|e| format!("cannot read CLAUDE.md: {e}"))?;

    let cases: &[(&str, u32)] = &[
        ("SCHEMA_VERSION", tokmd_types::SCHEMA_VERSION),
        (
            "COCKPIT_SCHEMA_VERSION",
            tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION,
        ),
        (
            "HANDOFF_SCHEMA_VERSION",
            tokmd_types::HANDOFF_SCHEMA_VERSION,
        ),
        (
            "CONTEXT_SCHEMA_VERSION",
            tokmd_types::CONTEXT_SCHEMA_VERSION,
        ),
        (
            "CONTEXT_BUNDLE_SCHEMA_VERSION",
            tokmd_types::CONTEXT_BUNDLE_SCHEMA_VERSION,
        ),
    ];

    for (name, expected) in cases {
        let doc_val = guide_version(&claude_md, name).map_err(|e| format!("CLAUDE.md: {e}"))?;
        assert_eq!(
            doc_val, *expected,
            "CLAUDE.md says {name} = {doc_val}, but code says {expected}"
        );
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// docs/SCHEMA.md synchronization
// ---------------------------------------------------------------------------

#[test]
fn schema_md_version_table_matches_code() -> Result<(), Box<dyn std::error::Error>> {
    let schema_md = std::fs::read_to_string(workspace_root()?.join("docs/SCHEMA.md"))
        .map_err(|e| format!("cannot read docs/SCHEMA.md: {e}"))?;

    let cases: &[(&str, &str, u32)] = &[
        ("Core", "SCHEMA_VERSION", tokmd_types::SCHEMA_VERSION),
        (
            "Cockpit",
            "COCKPIT_SCHEMA_VERSION",
            tokmd_types::cockpit::COCKPIT_SCHEMA_VERSION,
        ),
        (
            "Handoff",
            "HANDOFF_SCHEMA_VERSION",
            tokmd_types::HANDOFF_SCHEMA_VERSION,
        ),
        (
            "Context",
            "CONTEXT_SCHEMA_VERSION",
            tokmd_types::CONTEXT_SCHEMA_VERSION,
        ),
        (
            "Context Bundle",
            "CONTEXT_BUNDLE_SCHEMA_VERSION",
            tokmd_types::CONTEXT_BUNDLE_SCHEMA_VERSION,
        ),
    ];

    for (family, name, expected) in cases {
        let doc_val =
            table_version(&schema_md, family, name).map_err(|e| format!("docs/SCHEMA.md: {e}"))?;
        assert_eq!(
            doc_val, *expected,
            "docs/SCHEMA.md says {name} = {doc_val}, but code says {expected}"
        );
    }
    Ok(())
}
