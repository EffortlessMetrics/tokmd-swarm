//! Cargo excludes every prerelease from a broad stable range unless one
//! comparator explicitly names a prerelease on the same release line.
use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use cargo_metadata::MetadataCommand;
use semver::{Version, VersionReq};

use super::ManifestUpdate;
use crate::tasks::workspace::workspace_dev_dependency;

const STABLE: &str = ">=1.9, <2";

fn requirement(version: &Version) -> String {
    if version.pre.is_empty() {
        STABLE.to_owned()
    } else {
        // Keep older registry versions usable by development cycles. A lower
        // bound on the RC would require a crate which has yet to be published.
        format!("{STABLE}, <={version}")
    }
}

pub(super) fn plan(
    root: &Path,
    current: &str,
    target: &str,
    dry_run: bool,
) -> Result<Vec<ManifestUpdate>> {
    let previous = requirement(&Version::parse(current)?);
    let version = Version::parse(target)?;
    let next = requirement(&version);
    let supported = VersionReq::parse(&next)?.matches(&version);
    if supported && previous == next {
        return Ok(Vec::new());
    }
    let root = root.canonicalize()?;
    let metadata = MetadataCommand::new()
        .current_dir(&root)
        .no_deps()
        .other_options(vec!["--locked".into(), "--offline".into()])
        .exec()
        .context("Inspect development dependencies before bumping versions")?;
    let mut updates = Vec::new();
    for package in metadata.workspace_packages() {
        if package.publish.as_ref().is_some_and(Vec::is_empty) {
            continue;
        }
        let mut names = Vec::new();
        for dep in &package.dependencies {
            if dep.name.starts_with("tokmd-") && workspace_dev_dependency(&metadata, dep).is_some()
            {
                ensure!(
                    dep.target.is_none(),
                    "Review target-specific development dependency {}",
                    dep.name
                );
                names.push(dep.rename.as_deref().unwrap_or(&dep.name));
            }
        }
        if names.is_empty() {
            continue;
        }
        if !supported {
            let message = format!("Review the development dependency range {STABLE} for {version}");
            ensure!(dry_run, "{message}");
            // Arbitrary semver previews are supported even across major versions.
            eprintln!("Warning: {message} before applying this bump.");
            return Ok(Vec::new());
        }
        let manifest = package.manifest_path.as_std_path().canonicalize()?;
        let path = manifest
            .strip_prefix(&root)?
            .to_str()
            .context("Non-UTF-8 member manifest")?
            .to_owned();
        let content = fs::read_to_string(manifest)?;
        let updated_content = rewrite(&content, &names, &previous, &next)
            .with_context(|| format!("Update development dependencies in {path}"))?;
        let changes = names
            .iter()
            .map(|name| format!("{path}: dev-dependency {name} = {previous:?} -> {next:?}"))
            .collect();
        updates.push(ManifestUpdate {
            path,
            updated_content,
            changes,
        });
    }
    Ok(updates)
}

fn rewrite(source: &str, names: &[&str], previous: &str, next: &str) -> Result<String> {
    let doc = toml::de::DeTable::parse(source)?;
    let deps = doc
        .get_ref()
        .get("dev-dependencies")
        .context("Missing dev-dependencies")?;
    let mut edits = Vec::new();
    for &name in names {
        let value = deps
            .get_ref()
            .get(name)
            .and_then(|item| item.get_ref().get("version"))
            .with_context(|| format!("Missing development requirement for {name}"))?;
        ensure!(
            value.get_ref().as_str() == Some(previous),
            "Unexpected development requirement for {name}, expected {previous:?}"
        );
        let span = value.span();
        let literal = source
            .get(span.clone())
            .context("Invalid TOML value span")?;
        let quote = literal.chars().next().context("Empty TOML version")?;
        ensure!(
            matches!(quote, '\'' | '"') && literal == format!("{quote}{previous}{quote}"),
            "Expected a plain version string for {name}"
        );
        edits.push((span, format!("{quote}{next}{quote}")));
    }
    edits.sort_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut output = source.to_owned();
    for (span, text) in edits {
        output.replace_range(span, &text);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prerelease_limits_only_the_top_of_the_range() -> Result<()> {
        let rc = Version::parse("1.16.0-rc.2")?;
        let req = VersionReq::parse(&requirement(&rc))?;
        for candidate in ["1.9.0", "1.15.0", "1.16.0-rc.1", "1.16.0-rc.2"] {
            assert!(req.matches(&Version::parse(candidate)?), "{candidate}");
        }
        for candidate in ["1.8.9", "1.15.0-rc.1", "1.16.0-rc.3", "2.0.0"] {
            assert!(!req.matches(&Version::parse(candidate)?), "{candidate}");
        }
        assert_eq!(requirement(&Version::parse("1.16.0")?), STABLE);
        Ok(())
    }

    #[test]
    fn only_named_requirement_spans_change() -> Result<()> {
        let source = r#"# keep ">=1.9, <2" and λ
[dev-dependencies]
alias = { version = ">=1.9, <2", package = "tokmd-a", path = "../a" }
other = ">=1.9, <2"
[dev-dependencies.tokmd-b]
path = "../b"
version = '>=1.9, <2' # preserve
"#;
        let next = ">=1.9, <2, <=1.16.0-rc.1";
        let names = ["tokmd-b", "alias"];
        let updated = rewrite(source, &names, STABLE, next)?;
        assert_eq!(updated.matches(next).count(), 2);
        assert!(updated.contains("other = \">=1.9, <2\""));
        assert!(updated.contains("version = '>=1.9, <2, <=1.16.0-rc.1' # preserve"));
        assert_eq!(rewrite(&updated, &names, next, STABLE)?, source);
        assert!(rewrite(source, &names, next, STABLE).is_err());
        assert!(rewrite(source, &["other"], STABLE, next).is_err());
        Ok(())
    }
}
