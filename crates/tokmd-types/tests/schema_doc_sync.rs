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

fn guide_version(content: &str, name: &str) -> Result<u32, String> {
    let values = content.lines().filter_map(|line| {
        let definition = line.trim().strip_prefix("- ")?.trim();
        let definition = definition.strip_prefix('`')?.strip_suffix('`')?;
        let (key, value) = definition.split_once('=')?;
        (key.trim() == name).then_some(value.trim())
    });
    one_version(name, values)
}

fn table_version(content: &str, name: &str) -> Result<u32, String> {
    // Read the version and constant cells of the schema table. Later sections
    // also refer to constants in prose and source excerpts.
    let values = content.lines().filter_map(|line| {
        let mut cells = line.trim().strip_prefix('|')?.split('|').map(str::trim);
        let _schema = cells.next()?;
        let version = cells.next()?;
        let key = cells.next()?;
        let key = key.strip_prefix('`')?.strip_suffix('`')?;
        (key == name).then_some(version)
    });
    one_version(name, values)
}

#[test]
fn guide_requires_one_exact_version_definition() {
    let key = "SCHEMA_VERSION";
    let decoy = "- `CONTEXT_SCHEMA_VERSION = 9`";
    let core = "- `SCHEMA_VERSION = 2`";
    assert!(guide_version(decoy, key).is_err());
    assert_eq!(guide_version(&format!("{decoy}\n{core}"), key), Ok(2));
    assert!(guide_version(&format!("{core}\n- `SCHEMA_VERSION = 3`"), key).is_err());
    assert!(guide_version("- `SCHEMA_VERSION = 2x`", key).is_err());
}

#[test]
fn table_requires_one_exact_version_definition() {
    let key = "SCHEMA_VERSION";
    let decoy = "| Context | 9 | `CONTEXT_SCHEMA_VERSION` |";
    let core = "| Core | 2 | `SCHEMA_VERSION` |";
    assert!(table_version(decoy, key).is_err());
    assert_eq!(table_version(&format!("{decoy}\n{core}"), key), Ok(2));
    assert!(table_version(&format!("{core}\n| Core | 3 | `SCHEMA_VERSION` |"), key).is_err());
    assert!(table_version("| Core | bad | `SCHEMA_VERSION` | 2 |", key).is_err());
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
        let doc_val =
            table_version(&schema_md, name).map_err(|e| format!("docs/SCHEMA.md: {e}"))?;
        assert_eq!(
            doc_val, *expected,
            "docs/SCHEMA.md says {name} = {doc_val}, but code says {expected}"
        );
    }
    Ok(())
}
