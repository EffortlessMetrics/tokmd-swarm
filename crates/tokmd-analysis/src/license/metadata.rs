//! Extract license fields from a single, possibly clipped, manifest sample.

use std::path::{Component, Path, PathBuf};

pub(super) struct Metadata {
    pub(super) spdx: Option<String>,
    pub(super) reference: Option<String>,
}

pub(super) fn parse(path: &Path, text: &str) -> Metadata {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("cargo.toml") {
        return Metadata {
            spdx: toml_field(text, "package", "license"),
            reference: toml_field(text, "package", "license-file"),
        };
    }
    let spdx = if name.eq_ignore_ascii_case("pyproject.toml") {
        toml_field(text, "project", "license")
            .or_else(|| toml_field(text, "tool.poetry", "license"))
    } else if name.eq_ignore_ascii_case("package.json") {
        package_json(text)
    } else {
        None
    };
    Metadata {
        spdx,
        reference: None,
    }
}

/// A Cargo license-file is relative to its manifest. Resolve it lexically
/// before matching it against selected native paths. Never open the raw value.
pub(super) fn relative_to_manifest(manifest: &Path, value: &str) -> Option<PathBuf> {
    let mut path = manifest.parent()?.to_path_buf();
    for part in Path::new(value).components() {
        match part {
            Component::Normal(name) => path.push(name),
            Component::CurDir => (),
            Component::ParentDir if path.pop() => (),
            _ => return None,
        }
    }
    (!path.as_os_str().is_empty()).then_some(path)
}

fn toml_field(text: &str, section: &str, key: &str) -> Option<String> {
    let mut in_section = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('[') {
            in_section = line
                .strip_prefix('[')
                .and_then(|s| s.split_once(']'))
                .is_some_and(|(name, _)| name.trim() == section);
        } else if in_section
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            let value = value.trim_start();
            // A PEP 621 inline license table can contain text or a file path.
            // Only the text form is an identifier.
            if section == "project"
                && let Some(table) = value.strip_prefix('{')
            {
                let (field, value) = table.split_once('=')?;
                return (field.trim() == "text")
                    .then(|| quoted(value.trim_start()))
                    .flatten();
            }
            return quoted(value);
        }
    }
    None
}

/// The closing delimiter must be present in the sample. In particular,
/// a byte cap halfway through an SPDX expression must not invent a license.
fn quoted(value: &str) -> Option<String> {
    let text = if let Some(rest) = value.strip_prefix('\'') {
        rest.split_once('\'')?.0.to_owned()
    } else {
        if !value.starts_with('"') {
            return None;
        }
        // Decode a single basic string, allowing a trailing TOML comment.
        serde_json::Deserializer::from_str(value)
            .into_iter::<String>()
            .next()?
            .ok()?
    };
    (!text.trim().is_empty()).then_some(text)
}

fn package_json(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let license = value.get("license")?;
    let id = license
        .as_str()
        .or_else(|| license.get("type")?.as_str())?
        .trim();
    (!id.is_empty()).then(|| id.to_owned())
}
