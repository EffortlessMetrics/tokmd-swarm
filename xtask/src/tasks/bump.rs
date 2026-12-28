//! Version bump task for the tokmd workspace.
//!
//! Updates all version references across the workspace:
//! - [workspace.package].version in root Cargo.toml
//! - [workspace.dependencies] version fields for internal crates
//! - Loose development requirements when entering or leaving a prerelease
//! - Optionally updates schema version constants

mod dev_dependencies;

use std::fs;
use std::path::Path;

use super::dates;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value as JsonValue;

use super::action_manifest::{
    extract_action_container_tags, update_action_container_tags, update_action_default_version,
};
use super::workspace::find_workspace_root;
use crate::cli::BumpArgs;

/// Schema version location for updating.
#[derive(Debug, Clone)]
struct SchemaVersionLocation {
    /// Path relative to workspace root.
    path: &'static str,
    /// Constant name to match.
    constant: &'static str,
}

/// Known schema version locations in the codebase.
const SCHEMA_LOCATIONS: &[SchemaVersionLocation] = &[
    SchemaVersionLocation {
        path: "crates/tokmd-types/src/lib.rs",
        constant: "SCHEMA_VERSION",
    },
    SchemaVersionLocation {
        path: "crates/tokmd-analysis-types/src/lib.rs",
        constant: "ANALYSIS_SCHEMA_VERSION",
    },
    SchemaVersionLocation {
        path: "crates/tokmd-types/src/cockpit.rs",
        constant: "COCKPIT_SCHEMA_VERSION",
    },
    SchemaVersionLocation {
        path: "crates/tokmd/src/tool_schema.rs",
        constant: "TOOL_SCHEMA_VERSION",
    },
    SchemaVersionLocation {
        path: "crates/tokmd-types/src/context.rs",
        constant: "CONTEXT_SCHEMA_VERSION",
    },
    SchemaVersionLocation {
        path: "crates/tokmd-types/src/context.rs",
        constant: "CONTEXT_BUNDLE_SCHEMA_VERSION",
    },
    SchemaVersionLocation {
        path: "crates/tokmd-types/src/context.rs",
        constant: "HANDOFF_SCHEMA_VERSION",
    },
];

const NODE_PACKAGE_MANIFESTS: &[&str] = &[
    "crates/tokmd-node/package.json",
    "crates/tokmd-node/npm/package.json",
];
const CITATION_FILE: &str = "CITATION.cff";

/// Run the version bump task.
pub fn run(args: BumpArgs) -> Result<()> {
    // Validate version format
    validate_semver(&args.version)?;

    let start = std::env::current_dir().context("Failed to get current directory")?;
    let workspace_root = find_workspace_root(&start)?;
    let cargo_toml_path = workspace_root.join("Cargo.toml");

    // Read current Cargo.toml
    let content = fs::read_to_string(&cargo_toml_path).context("Failed to read root Cargo.toml")?;

    // Parse current version
    let current_version = extract_workspace_version(&content)?;

    println!("=== tokmd Version Bump ===\n");
    println!("Current version: {}", current_version);
    println!("New version:     {}", args.version);
    println!();

    // A retry can be a no-op only if every requested schema agrees, too.
    let schemas = plan_schema_updates(&workspace_root, args.schema.as_deref().unwrap_or_default())?;
    if current_version == args.version {
        if let Some(change) = schemas.iter().flat_map(|plan| &plan.changes).next() {
            bail!(
                "Version {current_version} is already set but a schema change is pending: {change}"
            );
        }
        println!("Version is already {}. Nothing to do.", args.version);
        return Ok(());
    }

    // Plan changes
    let mut changes: Vec<String> = Vec::new();

    // 1. Update [workspace.package].version
    let new_content = update_workspace_package_version(&content, &args.version)?;
    changes.push(format!(
        "Cargo.toml: [workspace.package].version = \"{}\" -> \"{}\"",
        current_version, args.version
    ));

    // 2. Update [workspace.dependencies] internal crate versions
    let (final_content, dep_changes) = update_workspace_dependencies(&new_content, &args.version)?;
    changes.extend(dep_changes);

    // 3. Validate every member and Node manifest change before writing any files.
    let mut manifest_updates = plan_node_manifest_updates(&workspace_root, &args.version)?;
    manifest_updates.extend(dev_dependencies::plan(
        &workspace_root,
        &current_version,
        &args.version,
        args.dry_run,
    )?);
    for update in &manifest_updates {
        changes.extend(update.changes.iter().cloned());
    }

    // 4. Pin the composite Action's omitted-version behavior to this release.
    let action_path = workspace_root.join("action.yml");
    let action_content = fs::read_to_string(&action_path).context("Failed to read action.yml")?;
    let (updated_action, old_action_version) =
        update_action_default_version(&action_content, &args.version)?;
    if old_action_version != args.version {
        changes.push(format!(
            "action.yml: inputs.version.default = '{}' -> '{}'",
            old_action_version, args.version
        ));
    }
    let updated_action = update_action_container_tags(&updated_action, &args.version)?;
    let old = extract_action_container_tags(&action_content)?;
    let new = extract_action_container_tags(&updated_action)?;
    if old != new {
        changes.push(format!(
            "action.yml: container_supported_tags = \"{old}\" -> \"{new}\""
        ));
    }
    let action_changed = updated_action != action_content;

    // 5. Keep the software citation record lockstep with the release metadata.
    let citation_path = workspace_root.join(CITATION_FILE);
    let citation_content = fs::read_to_string(&citation_path)
        .with_context(|| format!("Failed to read {}", citation_path.display()))?;
    let release_date = dates::today().to_string();
    let (updated_citation, old_citation_version, old_citation_date) =
        update_citation_metadata(&citation_content, &args.version, &release_date)?;
    if old_citation_version != args.version {
        changes.push(format!(
            "CITATION.cff: version = '{}' -> '{}'",
            old_citation_version, args.version
        ));
    }
    if old_citation_date != release_date {
        changes.push(format!(
            "CITATION.cff: date-released = '{}' -> '{}'",
            old_citation_date, release_date
        ));
    }

    // Print planned changes
    println!("Planned changes:");
    for change in &changes {
        println!("  - {}", change);
    }

    if !schemas.is_empty() {
        println!("\nSchema version updates:");
        for planned in &schemas {
            for change in &planned.changes {
                println!("  - {change}");
            }
        }
        manifest_updates.extend(schemas);
    }

    if args.dry_run {
        println!("\n[DRY RUN] No changes written.");
        return Ok(());
    }

    // Write Cargo.toml changes
    fs::write(&cargo_toml_path, &final_content).context("Failed to write root Cargo.toml")?;
    println!("\nWrote: {}", cargo_toml_path.display());

    if action_changed {
        fs::write(&action_path, &updated_action).context("Failed to write action.yml")?;
        println!("Wrote: {}", action_path.display());
    }

    if old_citation_version != args.version || old_citation_date != release_date {
        fs::write(&citation_path, &updated_citation).context("Failed to write CITATION.cff")?;
        println!("Wrote: {}", citation_path.display());
    }

    for update in &manifest_updates {
        let manifest_path = workspace_root.join(&update.path);
        fs::write(&manifest_path, &update.updated_content)
            .with_context(|| format!("Failed to write {}", update.path))?;
        println!("Wrote: {}", manifest_path.display());
    }

    // Summary
    println!("\n=== Summary ===");
    println!("Version bumped: {} -> {}", current_version, args.version);
    println!(
        "Files modified: {}",
        1 + usize::from(action_changed)
            + usize::from(
                old_citation_version != args.version || old_citation_date != release_date
            )
            + manifest_updates.len()
    );

    println!("\nNext steps:");
    println!("  1. Refresh workspace versions with cargo metadata --format-version 1.");
    println!("  2. Review the lockfile and run cargo metadata --locked --format-version 1.");
    println!("  3. Regenerate and compare the Rust callable baseline receipt.");
    println!(
        "  4. Complete docs/releases/release-checklist.md for {}.",
        args.version
    );

    Ok(())
}

#[derive(Debug, Clone)]
struct ManifestUpdate {
    path: String,
    updated_content: String,
    changes: Vec<String>,
}

/// Validate that a version string is valid semver.
fn validate_semver(version: &str) -> Result<()> {
    let parsed = semver::Version::parse(version)
        .with_context(|| format!("Version must be valid semver, got: {version}"))?;

    if !parsed.build.is_empty() {
        bail!("Version must not include build metadata for release bumps: {version}");
    }

    Ok(())
}

fn update_citation_metadata(
    content: &str,
    new_version: &str,
    new_date: &str,
) -> Result<(String, String, String)> {
    let mut result = String::with_capacity(content.len());
    let mut old_version = None;
    let mut old_date = None;

    for line in content.lines() {
        let trimmed = line.trim_start();
        let indent_len = line.len() - trimmed.len();
        let indent = line
            .get(..indent_len)
            .context("CITATION.cff field indentation is outside the current line")?;

        if let Some(value) = trimmed.strip_prefix("version:") {
            let value = value.trim().trim_matches(['\'', '"']);
            if value.is_empty() {
                bail!("CITATION.cff version is empty");
            }
            old_version = Some(value.to_string());
            result.push_str(&format!("{indent}version: {new_version}\n"));
        } else if let Some(value) = trimmed.strip_prefix("date-released:") {
            let value = value.trim().trim_matches(['\'', '"']);
            if value.is_empty() {
                bail!("CITATION.cff date-released is empty");
            }
            old_date = Some(value.to_string());
            result.push_str(&format!("{indent}date-released: {new_date}\n"));
        } else {
            result.push_str(line);
            result.push('\n');
        }
    }

    let old_version = old_version.context("CITATION.cff is missing version")?;
    let old_date = old_date.context("CITATION.cff is missing date-released")?;
    if !content.ends_with('\n') && result.ends_with('\n') {
        result.pop();
    }
    Ok((result, old_version, old_date))
}

/// Read the actual TOML string and its span. Preserve comments, unrelated
/// version-like keys, whitespace and the caller's quote style.
fn version_edit(
    source: &str,
    value: &toml::Spanned<toml::de::DeValue<'_>>,
    next: &str,
) -> Result<(std::ops::Range<usize>, String)> {
    let previous = value
        .get_ref()
        .as_str()
        .context("Expected a version string")?;
    let span = value.span();
    let literal = source
        .get(span.clone())
        .context("Invalid TOML version span")?;
    let quote = literal.chars().next().context("Empty TOML version")?;
    ensure!(
        matches!(quote, '\'' | '"') && literal == format!("{quote}{previous}{quote}"),
        "Expected a plain TOML version string"
    );
    Ok((span, format!("{quote}{next}{quote}")))
}

fn workspace_version<'a, 'src>(
    root: &'a toml::de::DeTable<'src>,
) -> Result<&'a toml::Spanned<toml::de::DeValue<'src>>> {
    root.get("workspace")
        .and_then(|v| v.get_ref().get("package"))
        .and_then(|v| v.get_ref().get("version"))
        .context("Could not find version in [workspace.package]")
}

fn extract_workspace_version(content: &str) -> Result<String> {
    let document = toml::de::DeTable::parse(content)?;
    workspace_version(document.get_ref())?
        .get_ref()
        .as_str()
        .map(str::to_owned)
        .context("Expected a string version in [workspace.package]")
}

fn update_workspace_package_version(content: &str, new_version: &str) -> Result<String> {
    let document = toml::de::DeTable::parse(content)?;
    let version = workspace_version(document.get_ref())?;
    let (span, next) = version_edit(content, version, new_version)?;
    let mut updated = content.to_owned();
    updated.replace_range(span, &next);
    ensure!(
        extract_workspace_version(&updated)? == new_version,
        "Workspace version did not update"
    );
    Ok(updated)
}

fn update_workspace_dependencies(
    content: &str,
    new_version: &str,
) -> Result<(String, Vec<String>)> {
    let document = toml::de::DeTable::parse(content)?;
    let Some(deps) = document
        .get_ref()
        .get("workspace")
        .and_then(|workspace| workspace.get_ref().get("dependencies"))
    else {
        return Ok((content.to_owned(), Vec::new()));
    };
    let deps = deps
        .get_ref()
        .as_table()
        .context("Expected [workspace.dependencies]")?;
    let mut edits = Vec::new();
    for (key, dependency) in deps {
        let name = key.get_ref().as_ref();
        let package = dependency
            .get_ref()
            .get("package")
            .and_then(|p| p.get_ref().as_str())
            .unwrap_or(name);
        if package != "tokmd" && !package.starts_with("tokmd-") {
            continue;
        }
        let Some(version) = dependency.get_ref().get("version") else {
            continue;
        };
        let old = version
            .get_ref()
            .as_str()
            .with_context(|| format!("Expected a version string for {name}"))?;
        let (span, next) = version_edit(content, version, new_version)?;
        let change = format!("Cargo.toml: {name} version = \"{old}\" -> \"{new_version}\"");
        edits.push((span, next, name, change));
    }
    edits.sort_by_key(|(span, ..)| span.start);
    let mut updated = content.to_owned();
    for (span, text, ..) in edits.iter().rev() {
        updated.replace_range(span.clone(), text);
    }
    let check = toml::de::DeTable::parse(&updated)?;
    let mut changes = Vec::new();
    for (_, _, name, change) in edits {
        let actual = check
            .get_ref()
            .get("workspace")
            .and_then(|v| v.get_ref().get("dependencies"))
            .and_then(|v| v.get_ref().get(name))
            .and_then(|v| v.get_ref().get("version"))
            .and_then(|v| v.get_ref().as_str());
        ensure!(
            actual == Some(new_version),
            "Failed to update dependency {name}"
        );
        changes.push(change);
    }
    Ok((updated, changes))
}

fn plan_node_manifest_updates(
    workspace_root: &Path,
    new_version: &str,
) -> Result<Vec<ManifestUpdate>> {
    let mut updates = Vec::new();

    for path in NODE_PACKAGE_MANIFESTS {
        let manifest_path = workspace_root.join(path);
        let content =
            fs::read_to_string(&manifest_path).with_context(|| format!("Failed to read {path}"))?;
        let (updated_content, changes) = update_node_manifest_versions(&content, path, new_version)
            .with_context(|| format!("Failed to update {path}"))?;

        if !changes.is_empty() {
            updates.push(ManifestUpdate {
                path: path.to_string(),
                updated_content,
                changes,
            });
        }
    }

    Ok(updates)
}

fn update_node_manifest_versions(
    content: &str,
    path: &str,
    new_version: &str,
) -> Result<(String, Vec<String>)> {
    let mut result = String::with_capacity(content.len());
    let mut changes = Vec::new();
    let mut root_version_updated = false;
    let mut current_section: Option<&str> = None;

    for line in content.lines() {
        let trimmed = line.trim();

        if let Some(section) = current_section {
            if trimmed.starts_with('}') {
                current_section = None;
                result.push_str(line);
                result.push('\n');
                continue;
            }

            if trimmed.starts_with("\"@tokmd/") {
                let dependency_name = extract_json_key(trimmed)
                    .with_context(|| format!("Missing dependency name in {path}: {trimmed}"))?;
                let old_version = extract_json_string_value(trimmed)
                    .with_context(|| format!("Missing dependency version in {path}: {trimmed}"))?;

                if old_version != new_version {
                    changes.push(format!(
                        "{path}: {section}.{dependency_name} = \"{old_version}\" -> \"{new_version}\""
                    ));
                    result.push_str(&replace_json_string_value(line, new_version)?);
                    result.push('\n');
                    continue;
                }
            }

            result.push_str(line);
            result.push('\n');
            continue;
        }

        if !root_version_updated && trimmed.starts_with("\"version\":") {
            let old_version = extract_json_string_value(trimmed)
                .with_context(|| format!("Missing top-level version in {path}: {trimmed}"))?;

            if old_version != new_version {
                changes.push(format!(
                    "{path}: version = \"{old_version}\" -> \"{new_version}\""
                ));
                result.push_str(&replace_json_string_value(line, new_version)?);
                result.push('\n');
                root_version_updated = true;
                continue;
            }

            root_version_updated = true;
        }

        if matches!(
            trimmed,
            "\"dependencies\": {" | "\"optionalDependencies\": {" | "\"peerDependencies\": {"
        ) {
            current_section = Some(extract_json_key(trimmed).with_context(|| {
                format!("Missing dependency section name in {path}: {trimmed}")
            })?);
        }

        result.push_str(line);
        result.push('\n');
    }

    if !content.ends_with('\n') && result.ends_with('\n') {
        result.pop();
    }

    if !root_version_updated {
        bail!("Failed to find top-level version in {path}");
    }

    // Changing JSON by line preserves the checked-in layout. Compare the whole
    // result to a structured edit so nested keys and unrelated values cannot
    // produce an apparently successful plan.
    let mut expected: JsonValue = serde_json::from_str(content)?;
    let top = expected
        .get_mut("version")
        .context("Missing package version")?;
    ensure!(top.is_string(), "Non-string package version in {path}");
    *top = new_version.into();
    for section in ["dependencies", "optionalDependencies", "peerDependencies"] {
        if let Some(deps) = expected.get_mut(section) {
            for (name, value) in deps.as_object_mut().context("Expected dependency object")? {
                if name.starts_with("@tokmd/") {
                    ensure!(
                        value.is_string(),
                        "Non-string requirement for {name} in {path}"
                    );
                    *value = new_version.into();
                }
            }
        }
    }
    let updated: JsonValue = serde_json::from_str(&result)
        .with_context(|| format!("Updated {path} is not valid JSON"))?;
    ensure!(
        updated == expected,
        "Unexpected Node manifest changes in {path}"
    );

    Ok((result, changes))
}

fn extract_json_key(line: &str) -> Option<&str> {
    line.trim()
        .strip_prefix('"')?
        .split_once('"')
        .map(|(key, _)| key)
}

fn extract_json_string_value(line: &str) -> Option<String> {
    let (_, value) = line.split_once(':')?;
    let value = value.trim();
    serde_json::from_str(value.strip_suffix(',').unwrap_or(value)).ok()
}

fn replace_json_string_value(line: &str, new_value: &str) -> Result<String> {
    let (key, raw) = line.split_once(':').context("Expected ':' in JSON field")?;
    let old = raw.trim();
    let old = old.strip_suffix(',').unwrap_or(old).trim_end();
    let _: String = serde_json::from_str(old).context("Expected one JSON string field")?;
    let replacement = serde_json::to_string(new_value)?;
    Ok(format!("{key}:{}", raw.replacen(old, &replacement, 1)))
}

/// Parse a schema bump argument like "SCHEMA_VERSION=3".
fn parse_schema_bump(bump: &str) -> Result<(String, u32)> {
    let (name, number) = bump
        .split_once('=')
        .filter(|(name, value)| !name.trim().is_empty() && !value.contains('='))
        .with_context(|| format!("Schema bump must be in format NAME=VERSION, got: {bump}"))?;
    let version = number
        .trim()
        .parse()
        .with_context(|| format!("Invalid schema version number: {number}"))?;
    Ok((name.trim().to_owned(), version))
}

#[cfg(test)]
pub(super) fn current_schema_version(root: &Path, name: &str) -> Result<u32> {
    let location = SCHEMA_LOCATIONS
        .iter()
        .find(|location| location.constant == name)
        .with_context(|| format!("unknown schema constant {name}"))?;
    let source = fs::read_to_string(root.join(location.path))?;
    Ok(schema_literal(&source, name)?.1)
}

fn schema_literal(source: &str, name: &str) -> Result<(std::ops::Range<usize>, u32)> {
    let file = syn::parse_file(source)?;
    let mut matches = file.items.iter().filter_map(|item| match item {
        syn::Item::Const(c) if c.ident == name => Some(c),
        _ => None,
    });
    let item = matches
        .next()
        .with_context(|| format!("Missing schema constant {name}"))?;
    ensure!(matches.next().is_none(), "Duplicate schema constant {name}");
    ensure!(
        matches!(item.vis, syn::Visibility::Public(_))
            && matches!(item.ty.as_ref(), syn::Type::Path(ty) if ty.path.is_ident("u32")),
        "Expected pub const {name}: u32"
    );
    let syn::Expr::Lit(syn::ExprLit {
        lit: syn::Lit::Int(value),
        ..
    }) = item.expr.as_ref()
    else {
        bail!("Expected an integer literal for {name}");
    };
    // syn strips the UTF-8 BOM and shebang before assigning spans. The
    // replacement is applied to the original source, including both prefixes.
    let prefix = usize::from(source.starts_with('\u{feff}')) * '\u{feff}'.len_utf8()
        + file.shebang.as_ref().map_or(0, String::len);
    let span = value.span().byte_range();
    let span = span.start + prefix..span.end + prefix;
    let token = value.to_string();
    ensure!(
        source.get(span.clone()) == Some(token.as_str()) && matches!(value.suffix(), "" | "u32"),
        "Unexpected schema literal for {name}"
    );
    Ok((span, value.base10_parse()?))
}

/// Plan every requested edit before writing anything. Several constants share
/// context.rs, so each next edit must see the previous planned value.
fn plan_schema_updates(root: &Path, bumps: &[String]) -> Result<Vec<ManifestUpdate>> {
    let mut updates = Vec::<ManifestUpdate>::new();
    let mut seen = std::collections::BTreeSet::new();
    for bump in bumps {
        let (name, next) = parse_schema_bump(bump)?;
        ensure!(
            seen.insert(name.clone()),
            "Duplicate schema request for {name}"
        );
        let location = SCHEMA_LOCATIONS
            .iter()
            .find(|l| l.constant == name)
            .with_context(|| {
                format!(
                    "Unknown schema constant: {name}. Known constants: {}",
                    SCHEMA_LOCATIONS
                        .iter()
                        .map(|l| l.constant)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        let path = location.path;
        let update = if let Some(existing) = updates.iter_mut().find(|u| u.path == path) {
            existing
        } else {
            let source = fs::read_to_string(root.join(path))
                .with_context(|| format!("Failed to read {path}"))?;
            updates.push(ManifestUpdate {
                path: path.to_owned(),
                updated_content: source,
                changes: Vec::new(),
            });
            updates
                .last_mut()
                .context("Expected a schema file update")?
        };
        let (span, current) = schema_literal(&update.updated_content, &name)
            .with_context(|| format!("Read {name} in {path}"))?;
        if current == next {
            continue;
        }
        update
            .updated_content
            .replace_range(span, &next.to_string());
        ensure!(
            schema_literal(&update.updated_content, &name)?.1 == next,
            "Could not verify {name} in {path}"
        );
        update
            .changes
            .push(format!("{name}: {current} -> {next} (in {path})"));
    }
    updates.retain(|update| !update.changes.is_empty());
    Ok(updates)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_validate_semver_valid() {
        assert!(validate_semver("1.0.0").is_ok());
        assert!(validate_semver("0.1.0").is_ok());
        assert!(validate_semver("10.20.30").is_ok());
        assert!(validate_semver("1.8.0-rc.1").is_ok());
    }

    #[test]
    fn test_validate_semver_invalid() {
        assert!(validate_semver("1.0").is_err());
        assert!(validate_semver("1.0.0.0").is_err());
        assert!(validate_semver("1.0.a").is_err());
        assert!(validate_semver("").is_err());
        assert!(validate_semver("1.8.0-rc.1+build.5").is_err());
    }

    #[test]
    fn compact_workspace_requirement_is_updated_without_touching_comments() -> Result<()> {
        let before = "[workspace.dependencies]\ntokmd-core={path='crates/core',version=\"1.15.0\"} # version = \"1.15.0\"";
        let (after, changes) = update_workspace_dependencies(before, "1.16.0")?;
        assert_eq!(changes.len(), 1);
        assert_eq!(after, before.replacen("1.15.0", "1.16.0", 1));
        Ok(())
    }

    #[test]
    fn workspace_version_key_is_exact() -> Result<()> {
        let before = "[workspace.package]\nversion_hint = \"0.0.1\"\nversion = \"1.15.0\" # keep";
        assert_eq!(extract_workspace_version(before)?, "1.15.0");
        let after = update_workspace_package_version(before, "1.16.0")?;
        assert_eq!(after, before.replace("1.15.0", "1.16.0"));
        Ok(())
    }

    #[test]
    fn test_extract_workspace_version() -> Result<()> {
        let content = r#"
[workspace]
members = ["crates/foo"]

[workspace.package]
version = "1.2.3"
edition = "2021"
"#;
        assert_eq!(extract_workspace_version(content)?, "1.2.3");
        Ok(())
    }

    #[test]
    fn test_update_workspace_package_version() -> Result<()> {
        let content = r#"[workspace.package]
version = "1.2.3"
edition = "2021"
"#;
        let result = update_workspace_package_version(content, "1.3.0")?;
        assert!(result.contains("version = \"1.3.0\""));
        assert!(!result.contains("version = \"1.2.3\""));
        Ok(())
    }

    #[test]
    fn updates_action_default_version_without_changing_other_inputs() -> Result<()> {
        let content = "inputs:\n  version:\n    description: install version\n    default: 'latest'\n  paths:\n    default: '.'\n";
        let (updated, old) = update_action_default_version(content, "1.15.0")?;
        assert_eq!(old, "latest");
        assert!(updated.contains("default: '1.15.0'"));
        assert!(updated.contains("  paths:\n    default: '.'"));
        Ok(())
    }

    #[test]
    fn updates_action_default_version_preserves_missing_trailing_newline() -> Result<()> {
        let content =
            "inputs:\n  version:\n    description: install version\n    default: 'latest'";
        let (updated, old) = update_action_default_version(content, "1.15.0")?;

        assert_eq!(old, "latest");
        assert_eq!(
            updated,
            "inputs:\n  version:\n    description: install version\n    default: '1.15.0'"
        );
        assert!(!updated.ends_with('\n'));
        Ok(())
    }

    #[test]
    fn updates_only_the_inputs_version_default() -> Result<()> {
        let content = "version:\n  default: 'outer'\ninputs:\n  version:\n    default: 'latest'\n  paths:\n    default: '.'\n";
        let (updated, old) = update_action_default_version(content, "1.15.0")?;

        assert_eq!(old, "latest");
        assert!(updated.contains("version:\n  default: 'outer'"));
        assert!(updated.contains("inputs:\n  version:\n    default: '1.15.0'"));
        assert!(updated.contains("  paths:\n    default: '.'"));
        Ok(())
    }

    #[test]
    fn container_tags_keep_stable_releases_and_replace_prereleases() -> Result<()> {
        let action =
            |tags: &str| format!("  a: 1\n    container_supported_tags=\"{tags}\"\n  b: 2");

        for (old, version, new) in [
            ("1.14.0 1.15.0", "1.15.1", "1.14.0 1.15.0 1.15.1"),
            ("1.14.0", "1.15.0-rc.1", "1.14.0 1.15.0-rc.1"),
            ("1.14.0 1.15.0-rc.1", "1.15.0-rc.2", "1.14.0 1.15.0-rc.2"),
            ("1.14.0 1.15.0-rc.2", "1.15.0", "1.14.0 1.15.0"),
            ("1.14.0 1.15.0", "1.15.0", "1.14.0 1.15.0"),
        ] {
            assert_eq!(
                update_action_container_tags(&action(old), version)?,
                action(new)
            );
        }

        assert!(update_action_container_tags("inputs:\n", "1.15.1").is_err());
        assert!(update_action_container_tags(&action("latest"), "1.15.1").is_err());
        Ok(())
    }

    #[test]
    fn action_container_bump_targets_one_live_declaration() -> Result<()> {
        let tags = r#"container_supported_tags="1.15.0""#;
        let commented = format!("  # {tags}\r\n  {tags}\r\n");
        assert_eq!(
            update_action_container_tags(&commented, "1.15.1")?,
            format!("  # {tags}\r\n  container_supported_tags=\"1.15.0 1.15.1\"\r\n")
        );
        for other in [
            tags,
            "container_supported_tags='1.15.0'",
            "export container_supported_tags=latest",
            "container_supported_tags+=\" latest\"",
        ] {
            let duplicate = format!("{tags}\n{other}\n");
            assert!(
                update_action_container_tags(&duplicate, "1.15.1").is_err(),
                "accepted a second assignment: {other}"
            );
        }
        Ok(())
    }

    #[test]
    fn test_extract_version_from_dep_line() -> Result<()> {
        let source = "[workspace.dependencies]\ntokmd-types = { path = \"crates/tokmd-types\", version = \"1.2.3\" }\ntokmd-core = { path = \"crates/tokmd-core\" }";
        let (after, changes) = update_workspace_dependencies(source, "1.3.0")?;
        assert_eq!(changes.len(), 1);
        assert_eq!(after, source.replace("1.2.3", "1.3.0"));
        Ok(())
    }

    #[test]
    fn test_replace_version_in_dep_line() -> Result<()> {
        let source = r#"[workspace.dependencies]
tokmd-types = { path = "crates/tokmd-types", version = "1.2.3" }
alias = { path = 'crates/tokmd-core', version='1.2.3', package='tokmd-core' }
tokmd-no = { package = "third-party", version = "9" }
[workspace.dependencies.tokmd-analysis]
version='1.2.3' # preserve this
"#;
        let (after, changes) = update_workspace_dependencies(source, "1.3.0")?;
        assert_eq!(changes.len(), 3);
        assert_eq!(after, source.replace("1.2.3", "1.3.0"));
        Ok(())
    }

    #[test]
    fn plan_schema_updates_reads_declarations_and_groups_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("crates/tokmd-types/src/context.rs");
        fs::create_dir_all(path.parent().context("expected parent")?)?;
        let source = "// λ pub const CONTEXT_SCHEMA_VERSION: u32 = 3;\r\npub const CONTEXT_SCHEMA_VERSION: u32 = 71; // keep\r\npub const HANDOFF_SCHEMA_VERSION: u32 = 95;";
        fs::write(&path, source)?;
        let first = "CONTEXT_SCHEMA_VERSION=100".to_string();
        let same = "CONTEXT_SCHEMA_VERSION=71".to_owned();
        assert!(plan_schema_updates(root.path(), std::slice::from_ref(&same))?.is_empty());
        assert!(plan_schema_updates(root.path(), &[same.clone(), same]).is_err());
        let second = "HANDOFF_SCHEMA_VERSION=5".to_string();
        let plans = plan_schema_updates(root.path(), &[first.clone(), second])?;
        let [plan] = plans.as_slice() else {
            bail!("expected one file")
        };
        assert_eq!(
            plan.updated_content,
            source.replace("71;", "100;").replace("95;", "5;")
        );
        assert!(plan.changes.iter().any(|c| c.contains("71 -> 100")));
        assert!(plan.changes.iter().any(|c| c.contains("95 -> 5")));
        assert!(plan_schema_updates(root.path(), &[first.clone(), first.clone()]).is_err());
        assert!(
            plan_schema_updates(root.path(), &[first, "TOOL_SCHEMA_VERSION=3".into()]).is_err()
        );
        assert_eq!(fs::read_to_string(path)?, source);
        Ok(())
    }

    #[test]
    fn schema_literal_keeps_source_offsets_after_file_prefixes() -> Result<()> {
        for prefix in [
            "",
            "\u{feff}",
            "#!/usr/bin/env rustx\n",
            "\u{feff}#!/bin/rust-λ\r\n",
            "#![allow(unused)]\n",
            "\u{feff}#![allow(unused)]\r\n",
        ] {
            let source =
                format!("{prefix}// λ 17u32\r\npub const SCHEMA_VERSION: u32 = 17u32; // keep\r\n");
            let (span, version) = schema_literal(&source, "SCHEMA_VERSION")?;
            assert_eq!(version, 17);
            assert_eq!(source.get(span.clone()), Some("17u32"));
            let mut edited = source.clone();
            edited.replace_range(span, "4");
            assert_eq!(edited, source.replace("= 17u32;", "= 4;"));
        }
        Ok(())
    }

    #[test]
    fn schema_plan_rejects_ambiguous_or_computed_values() {
        for source in [
            "// pub const SCHEMA_VERSION: u32 = 1;",
            "pub const SCHEMA_VERSION: u32 = 1; pub const SCHEMA_VERSION: u32 = 2;",
            "pub const SCHEMA_VERSION: u32 = 1 + 2;",
            "pub const SCHEMA_VERSION: usize = 1;",
        ] {
            assert!(
                schema_literal(source, "SCHEMA_VERSION").is_err(),
                "{source}"
            );
        }
    }

    #[test]
    fn reject_unintended_node_version_edits() {
        for source in [
            "{\n  \"version\": 42, \"name\": \"tokmd\"\n}",
            "{\n  \"meta\": {\n    \"version\": \"1.0.0\"\n  },\n  \"version\": \"2.0.0\"\n}",
            "{\n  \"version\": \"2.0.0\",\n  \"dependencies\": { \"@tokmd/core\": \"2.0.0\" }\n}",
        ] {
            assert!(update_node_manifest_versions(source, "fixture", "3.0.0").is_err());
        }
    }

    #[test]
    fn test_parse_schema_bump() -> Result<()> {
        let (name, version) = parse_schema_bump("SCHEMA_VERSION=3")?;
        assert_eq!(name, "SCHEMA_VERSION");
        assert_eq!(version, 3);

        let (name, version) = parse_schema_bump("ANALYSIS_SCHEMA_VERSION = 5")?;
        assert_eq!(name, "ANALYSIS_SCHEMA_VERSION");
        assert_eq!(version, 5);
        Ok(())
    }

    #[test]
    fn test_parse_schema_bump_invalid() {
        assert!(parse_schema_bump("SCHEMA_VERSION").is_err());
        assert!(parse_schema_bump("SCHEMA_VERSION=abc").is_err());
    }

    #[test]
    fn updates_node_manifest_versions_in_place() -> Result<()> {
        let content = r#"{
  "name": "@tokmd/core",
  "version": "1.8.1",
  "optionalDependencies": {
    "@tokmd/core-win32-x64-msvc": "1.8.1",
    "@tokmd/core-linux-x64-gnu": "1.8.1",
    "chalk": "^5.0.0"
  }
}"#;

        let (updated, changes) =
            update_node_manifest_versions(content, "crates/tokmd-node/package.json", "1.9.0")?;

        assert!(updated.contains("\"version\": \"1.9.0\""));
        assert!(updated.contains("\"@tokmd/core-win32-x64-msvc\": \"1.9.0\""));
        assert!(updated.contains("\"@tokmd/core-linux-x64-gnu\": \"1.9.0\""));
        assert!(updated.contains("\"chalk\": \"^5.0.0\""));
        assert_eq!(changes.len(), 3);
        Ok(())
    }

    #[test]
    fn replace_json_string_value_preserves_json_line_shape() -> Result<()> {
        let line = r#"    "@tokmd/core-linux-x64-gnu": "1.8.1","#;
        let updated = replace_json_string_value(line, "1.9.0")?;
        assert_eq!(updated, r#"    "@tokmd/core-linux-x64-gnu": "1.9.0","#);
        Ok(())
    }

    #[test]
    fn citation_update_changes_version_and_release_date() -> Result<()> {
        let content = "cff-version: 1.2.0\nversion: 1.14.0\ndate-released: 2026-06-25\n";
        let (updated, old_version, old_date) =
            update_citation_metadata(content, "1.15.0-rc.1", "2026-08-03")?;

        assert_eq!(old_version, "1.14.0");
        assert_eq!(old_date, "2026-06-25");
        assert!(updated.contains("version: 1.15.0-rc.1"));
        assert!(updated.contains("date-released: 2026-08-03"));
        assert!(updated.contains("cff-version: 1.2.0"));
        Ok(())
    }

    #[test]
    fn citation_update_rejects_missing_fields() {
        assert!(update_citation_metadata("version: 1.14.0\n", "1.15.0", "2026-08-03").is_err());
        assert!(
            update_citation_metadata("date-released: 2026-06-25\n", "1.15.0", "2026-08-03")
                .is_err()
        );
    }
}
