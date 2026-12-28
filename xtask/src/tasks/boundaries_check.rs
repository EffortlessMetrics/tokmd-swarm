use crate::cli::BoundariesCheckArgs;
use crate::proof::policy::load_policy;
use crate::proof::policy_ast::{DependencyBoundary, ProofPolicy};
use crate::proof::validate::validate_policy;
use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};

/// Repo-owned proof policy path. Dependency boundary rules live here so
/// retired packages such as tokmd-config stay guarded by policy, not code.
const PROOF_POLICY_PATH: &str = "ci/proof.toml";

/// Cargo uses the hyphenated spelling when both are present. Older
/// editions also accept the underscore spelling, including under targets.
const DEP_TABLES: &[(&str, Option<&str>)] = &[
    ("dependencies", None),
    ("dev-dependencies", Some("dev_dependencies")),
    ("build-dependencies", Some("build_dependencies")),
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct BoundaryViolation {
    rel_path: String,
    crate_name: String,
    dep_table: String,
    dep: String,
    boundary: String,
}

pub fn run(_args: BoundariesCheckArgs) -> Result<()> {
    let repo_root = std::env::current_dir()?;
    let policy = load_checked_policy(&repo_root.join(PROOF_POLICY_PATH))?;
    let manifests = collect_analysis_manifests(&repo_root)?;
    let violations = collect_boundary_violations(&repo_root, &manifests, &policy)?;

    for violation in &violations {
        eprintln!(
            "::error file={}::{} has {} in [{}] (policy boundary `{}`)",
            violation.rel_path,
            violation.crate_name,
            violation.dep,
            violation.dep_table,
            violation.boundary
        );
    }

    if !violations.is_empty() {
        bail!(
            "Found {} analysis crate dependency boundary violation(s)",
            violations.len()
        );
    }

    println!(
        "All analysis microcrate boundaries OK ({} policy rule(s))",
        policy.dependency_boundary.len()
    );
    Ok(())
}

fn load_checked_policy(path: &Path) -> Result<ProofPolicy> {
    let policy = load_policy(path)?;
    let violations = validate_policy(&policy);
    if !violations.is_empty() {
        for violation in &violations {
            eprintln!("::error file={}::{}", path.display(), violation.message);
        }
        bail!(
            "proof policy is invalid; run `cargo xtask proof-policy --check` before boundaries-check"
        );
    }
    Ok(policy)
}

fn collect_analysis_manifests(repo_root: &Path) -> Result<Vec<PathBuf>> {
    let crates_dir = repo_root.join("crates");
    let entries = std::fs::read_dir(&crates_dir)
        .with_context(|| format!("failed to read {}", crates_dir.display()))?;
    let mut manifests = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("failed to list {}", crates_dir.display()))?;
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with("tokmd-analysis")
        {
            continue;
        }
        let path = entry.path();
        if path
            .metadata()
            .with_context(|| format!("inspect {}", path.display()))?
            .is_dir()
        {
            manifests.push(path.join("Cargo.toml"));
        }
    }
    manifests.sort();
    Ok(manifests)
}

fn read_manifest(path: &Path) -> Result<toml::Table> {
    let content =
        std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    toml::from_str(&content).with_context(|| format!("parse {}", path.display()))
}

// Cargo keeps the package name under `package` for a renamed dependency.
// An inherited declaration takes its identity from the workspace table.
fn dependency_package<'a>(
    key: &'a str,
    value: &'a toml::Value,
    workspace: &'a toml::Table,
) -> Result<&'a str> {
    let declaration = match value.get("workspace") {
        None => value,
        Some(toml::Value::Boolean(true)) => workspace
            .get("workspace")
            .and_then(|w| w.get("dependencies"))
            .and_then(|deps| deps.get(key))
            .with_context(|| format!("missing workspace.dependencies.{key}"))?,
        Some(_) => bail!("invalid workspace flag for {key}, expected true"),
    };
    if declaration.is_str() {
        return Ok(key);
    }
    let spec = declaration
        .as_table()
        .with_context(|| format!("invalid dependency declaration for {key}"))?;
    if spec.contains_key("workspace") {
        bail!("workspace.dependencies.{key} cannot inherit from the workspace");
    }
    match spec.get("package") {
        None => Ok(key),
        Some(name) => name
            .as_str()
            .filter(|name| !name.trim().is_empty())
            .with_context(|| format!("invalid package name for {key}")),
    }
}

fn dependency_tables(manifest: &toml::Table) -> Result<Vec<(String, &toml::Table)>> {
    let mut sections = vec![(String::new(), manifest)];
    if let Some(targets) = manifest.get("target") {
        for (target, section) in targets.as_table().context("invalid target table")? {
            sections.push((
                format!("target.{target}."),
                section.as_table().context("invalid target section")?,
            ));
        }
    }
    let mut tables = Vec::new();
    for (prefix, section) in sections {
        for &(canonical, legacy) in DEP_TABLES {
            let entry = section
                .get_key_value(canonical)
                .or_else(|| legacy.and_then(|name| section.get_key_value(name)));
            if let Some((name, deps)) = entry {
                let label = format!("{prefix}{name}");
                let entries = deps
                    .as_table()
                    .with_context(|| format!("invalid [{label}]"))?;
                tables.push((label, entries));
            }
        }
    }
    Ok(tables)
}

fn collect_boundary_violations(
    repo_root: &Path,
    manifests: &[PathBuf],
    policy: &ProofPolicy,
) -> Result<Vec<BoundaryViolation>> {
    let mut violations = Vec::new();
    let root_manifest = repo_root.join("Cargo.toml");
    let workspace = if root_manifest.try_exists()? {
        read_manifest(&root_manifest)?
    } else {
        toml::Table::new()
    };

    for manifest in manifests {
        let table = read_manifest(manifest)?;
        let crate_name = table
            .get("package")
            .and_then(|p| p.get("name"))
            .and_then(toml::Value::as_str)
            .with_context(|| format!("missing package.name in {}", manifest.display()))?;
        let rel_path = manifest
            .strip_prefix(repo_root)
            .unwrap_or(manifest)
            .display();
        let boundaries = matching_boundaries(&policy.dependency_boundary, crate_name);
        let tables = dependency_tables(&table)
            .with_context(|| format!("read dependency tables in {rel_path}"))?;
        for (dep_table, deps) in tables {
            for (key, value) in deps {
                let package = dependency_package(key, value, &workspace)
                    .with_context(|| format!("{rel_path} [{dep_table}] {key}"))?;
                for boundary in &boundaries {
                    // Keep the original key check as well as the resolved package check.
                    if let Some(dep) = boundary
                        .forbid
                        .iter()
                        .find(|dep| *dep == key || *dep == package)
                    {
                        violations.push(BoundaryViolation {
                            rel_path: rel_path.to_string(),
                            crate_name: crate_name.to_string(),
                            dep_table: dep_table.clone(),
                            dep: dep.clone(),
                            boundary: boundary.name.clone(),
                        });
                    }
                }
            }
        }
    }

    Ok(violations)
}

fn matching_boundaries<'a>(
    boundaries: &'a [DependencyBoundary],
    crate_name: &str,
) -> Vec<&'a DependencyBoundary> {
    boundaries
        .iter()
        .filter(|boundary| {
            boundary.packages.iter().any(|selector| {
                selector == "*"
                    || selector == crate_name
                    || (selector.ends_with('*')
                        && crate_name.starts_with(selector.trim_end_matches('*')))
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        BoundaryViolation, collect_analysis_manifests, collect_boundary_violations,
        load_checked_policy, matching_boundaries,
    };
    use crate::proof::policy::parse_policy_str;
    use anyhow::{Context, Result, bail};
    use std::fs;
    use std::path::PathBuf;
    use tempfile::tempdir;

    fn workspace_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
    }

    fn minimal_policy(forbid: &[&str]) -> Result<crate::proof::policy_ast::ProofPolicy> {
        let forbid = forbid
            .iter()
            .map(|dep| format!("\"{dep}\""))
            .collect::<Vec<_>>()
            .join(", ");
        parse_policy_str(&format!(
            r#"
schema = "tokmd.proof_policy.v1"

[[dependency_boundary]]
name = "retired_tokmd_config_must_not_return"
packages = ["*"]
forbid = [{forbid}]
reason = "tokmd-config is retired."
"#
        ))
    }

    fn write_manifest(
        root: &std::path::Path,
        crate_name: &str,
        dependency: &str,
    ) -> Result<PathBuf> {
        let crate_dir = root.join("crates").join(crate_name);
        fs::create_dir_all(&crate_dir)?;
        let manifest = crate_dir.join("Cargo.toml");
        fs::write(
            &manifest,
            format!(
                r#"
[package]
name = "{crate_name}"
version = "0.0.0"
edition = "2024"

[dependencies]
{dependency} = {{ path = "../{dependency}" }}
"#
            ),
        )?;
        Ok(manifest)
    }

    #[test]
    fn repo_policy_loads_dependency_boundaries() -> Result<()> {
        let policy = load_checked_policy(&workspace_root().join("ci/proof.toml"))?;

        assert!(policy.dependency_boundary.iter().any(|boundary| {
            boundary.name == "retired_tokmd_config_must_not_return"
                && boundary.forbid.iter().any(|dep| dep == "tokmd-config")
        }));
        Ok(())
    }

    #[test]
    fn missing_policy_is_reported() -> Result<()> {
        let dir = tempdir()?;
        let Err(err) = load_checked_policy(&dir.path().join("missing.toml")) else {
            bail!("missing policy should fail");
        };
        assert!(err.to_string().contains("failed to read"));
        Ok(())
    }

    #[test]
    fn malformed_policy_is_reported() -> Result<()> {
        let dir = tempdir()?;
        let path = dir.path().join("proof.toml");
        fs::write(&path, "schema = [")?;

        let Err(err) = load_checked_policy(&path) else {
            bail!("malformed policy should fail");
        };
        assert!(err.to_string().contains("failed to parse"));
        Ok(())
    }

    #[test]
    fn matching_boundaries_supports_star_and_prefix_selectors() -> Result<()> {
        let policy = parse_policy_str(
            r#"
schema = "tokmd.proof_policy.v1"

[[dependency_boundary]]
name = "all"
packages = ["*"]
forbid = ["tokmd-config"]
reason = "all packages"

[[dependency_boundary]]
name = "analysis"
packages = ["tokmd-analysis*"]
forbid = ["tokmd-core"]
reason = "analysis packages"
"#,
        )?;

        let matches = matching_boundaries(&policy.dependency_boundary, "tokmd-analysis");

        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].name, "all");
        assert_eq!(matches[1].name, "analysis");
        Ok(())
    }

    #[test]
    fn policy_rule_detects_forbidden_dependency() -> Result<()> {
        let dir = tempdir()?;
        let manifest = write_manifest(dir.path(), "tokmd-analysis-demo", "tokmd-config")?;
        let policy = minimal_policy(&["tokmd-config"])?;

        let violations = collect_boundary_violations(dir.path(), &[manifest], &policy)?;

        assert_eq!(
            violations,
            vec![BoundaryViolation {
                rel_path: "crates\\tokmd-analysis-demo\\Cargo.toml"
                    .replace('\\', std::path::MAIN_SEPARATOR_STR),
                crate_name: "tokmd-analysis-demo".to_string(),
                dep_table: "dependencies".to_string(),
                dep: "tokmd-config".to_string(),
                boundary: "retired_tokmd_config_must_not_return".to_string(),
            }]
        );
        Ok(())
    }

    #[test]
    fn analysis_manifest_collection_remains_sorted() -> Result<()> {
        let dir = tempdir()?;
        write_manifest(dir.path(), "tokmd-analysis-zed", "tokmd-types")?;
        write_manifest(dir.path(), "tokmd-analysis-alpha", "tokmd-types")?;
        write_manifest(dir.path(), "tokmd-model", "tokmd-types")?;

        let manifests = collect_analysis_manifests(dir.path())?;
        let names = manifests
            .iter()
            .map(|path| {
                path.parent()
                    .and_then(|p| p.file_name())
                    .context("manifest has no parent name")
                    .map(|name| name.to_string_lossy())
            })
            .collect::<Result<Vec<_>>>()?;

        assert_eq!(names, vec!["tokmd-analysis-alpha", "tokmd-analysis-zed"]);
        Ok(())
    }

    #[test]
    fn check_resolves_aliases_across_dependency_tables() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path();
        fs::write(
            root.join("Cargo.toml"),
            r#"
[workspace.dependencies]
old = { package = "tokmd-config", path = "crates/tokmd-config" }
new = { package = "tokmd-settings", path = "crates/tokmd-settings" }
"#,
        )?;
        let manifest = write_manifest(root, "tokmd-analysis-demo", "tokmd-types")?;
        fs::write(
            &manifest,
            r#"
[package]
name = "tokmd-analysis-demo"
version = "0.0.0"
edition = "2024"

[dependencies]
old.workspace = true
new.workspace = true

[dev-dependencies]
old = { package = "tokmd-config", path = "../tokmd-config" }

[target.'cfg(windows)'.build-dependencies]
old = { package = "tokmd-config", path = "../tokmd-config" }

[target.'cfg(target_os = "macos")'.dependencies]
old.workspace = true
new.workspace = true
"#,
        )?;
        let policy = minimal_policy(&["tokmd-config"])?;
        let violations = collect_boundary_violations(root, &[manifest], &policy)?;
        assert!(violations.iter().all(|v| v.dep == "tokmd-config"));
        let mut tables = violations
            .iter()
            .map(|v| v.dep_table.as_str())
            .collect::<Vec<_>>();
        tables.sort_unstable();
        assert_eq!(
            tables,
            [
                "dependencies",
                "dev-dependencies",
                r#"target.cfg(target_os = "macos").dependencies"#,
                "target.cfg(windows).build-dependencies",
            ]
        );
        Ok(())
    }

    #[test]
    fn legacy_table_spellings_are_fallbacks_within_each_target() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path();
        let manifest = write_manifest(root, "tokmd-analysis-demo", "tokmd-types")?;
        let policy = minimal_policy(&["tokmd-config"])?;
        for kind in ["dev", "build"] {
            for (prefix, label) in [("", ""), ("target.'cfg(windows)'.", "target.cfg(windows).")] {
                let legacy = format!(
                    r#"[package]
name = "tokmd-analysis-demo"
version = "0.0.0"
edition = "2021"
[{prefix}{kind}_dependencies]
renamed = {{ package = "tokmd-config", path = "../tokmd-config" }}
"#
                );
                fs::write(&manifest, &legacy)?;
                let manifests = std::slice::from_ref(&manifest);
                let blocked = collect_boundary_violations(root, manifests, &policy)?;
                let [violation] = blocked.as_slice() else {
                    bail!("expected one violation for {prefix}{kind}_dependencies");
                };
                assert_eq!(violation.dep_table, format!("{label}{kind}_dependencies"));
                assert_eq!(violation.dep, "tokmd-config");

                let both =
                    format!("{legacy}[{prefix}{kind}-dependencies]\ntokmd-settings = \"1\"\n");
                fs::write(&manifest, both)?;
                assert!(collect_boundary_violations(root, manifests, &policy)?.is_empty());
            }
        }
        Ok(())
    }

    #[test]
    fn invalid_declarations_cannot_be_treated_as_package_names() -> Result<()> {
        let dir = tempdir()?;
        let root = dir.path();
        let manifest = write_manifest(root, "tokmd-analysis-demo", "alias")?;
        let policy = minimal_policy(&["tokmd-config"])?;
        let inherited = "{ workspace = true }";
        for (local, shared, message) in [
            (r#"{ workspace = "true" }"#, "1", "workspace flag"),
            ("{ workspace = false }", "1", "workspace flag"),
            ("42", "1", "invalid dependency declaration"),
            (inherited, "42", "invalid dependency declaration"),
            (inherited, inherited, "cannot inherit"),
            (inherited, "{ package = 42 }", "invalid package"),
            ("{ package = 42 }", "1", "invalid package"),
            (r#"{ package = "" }"#, "1", "invalid package"),
        ] {
            fs::write(
                root.join("Cargo.toml"),
                format!("[workspace.dependencies]\nalias = {shared}\n"),
            )?;
            fs::write(
                &manifest,
                format!(
                    "[package]\nname = \"tokmd-analysis-demo\"\n[dependencies]\nalias = {local}\n"
                ),
            )?;
            let Err(err) =
                collect_boundary_violations(root, std::slice::from_ref(&manifest), &policy)
            else {
                bail!("accepted local {local} with workspace declaration {shared}");
            };
            let diagnostic = format!("{err:#}");
            assert!(diagnostic.contains("tokmd-analysis-demo"));
            assert!(diagnostic.contains("[dependencies] alias"));
            assert!(diagnostic.contains(message), "{diagnostic}");
        }
        Ok(())
    }

    #[test]
    fn forbidden_local_dependency_key_still_fails() -> Result<()> {
        let dir = tempdir()?;
        let manifest = write_manifest(dir.path(), "tokmd-analysis-demo", "tokmd-config")?;
        let text = fs::read_to_string(&manifest)?.replace(
            r#"path = "../tokmd-config""#,
            r#"package = "tokmd-settings", path = "../tokmd-settings""#,
        );
        fs::write(&manifest, text)?;
        let policy = minimal_policy(&["tokmd-config"])?;
        let violations = collect_boundary_violations(dir.path(), &[manifest], &policy)?;
        assert_eq!(violations.len(), 1);
        assert!(violations.iter().all(|v| v.dep == "tokmd-config"));
        Ok(())
    }

    #[test]
    fn unresolved_workspace_dependency_reports_its_manifest() -> Result<()> {
        let dir = tempdir()?;
        let manifest = write_manifest(dir.path(), "tokmd-analysis-demo", "legacy")?;
        let text =
            fs::read_to_string(&manifest)?.replace(r#"path = "../legacy""#, "workspace = true");
        fs::write(&manifest, text)?;
        let policy = minimal_policy(&["tokmd-config"])?;
        let Err(err) = collect_boundary_violations(dir.path(), &[manifest], &policy) else {
            bail!("missing workspace dependency was accepted");
        };
        let diagnostic = format!("{err:#}");
        assert!(diagnostic.contains("tokmd-analysis-demo"));
        assert!(diagnostic.contains("missing workspace.dependencies.legacy"));
        Ok(())
    }

    #[test]
    fn incomplete_analysis_directory_cannot_silently_drop_out() -> Result<()> {
        let dir = tempdir()?;
        fs::create_dir_all(dir.path().join("crates/tokmd-analysis-incomplete"))?;
        let manifests = collect_analysis_manifests(dir.path())?;
        let policy = minimal_policy(&["tokmd-config"])?;
        let Err(err) = collect_boundary_violations(dir.path(), &manifests, &policy) else {
            bail!("missing analysis manifest was accepted");
        };
        assert!(err.to_string().contains("tokmd-analysis-incomplete"));
        Ok(())
    }
}
