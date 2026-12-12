//! Extract license fields from a single, possibly clipped, manifest sample.

use std::path::{Component, Path, PathBuf};

#[derive(Default)]
pub(super) struct Metadata {
    pub(super) spdx: Option<String>,
    pub(super) reference: Option<String>,
}

pub(super) fn parse(path: &Path, text: &str) -> Metadata {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if name.eq_ignore_ascii_case("package.json") {
        return Metadata {
            spdx: package_json(text),
            reference: None,
        };
    }

    // An incomplete string cannot create a license or a file reference.
    // A multiline description can itself contain valid-looking TOML keys.
    let Ok(doc) = toml::from_str::<toml::Table>(text) else {
        return Metadata::default();
    };
    if name.eq_ignore_ascii_case("cargo.toml") {
        let field = |name: &str| nonempty(doc.get("package")?.get(name)?.as_str()?);
        return Metadata {
            spdx: field("license"),
            reference: field("license-file"),
        };
    }

    let project = doc.get("project").and_then(|v| v.get("license"));
    let spdx = project
        .and_then(|v| v.as_str().or_else(|| v.get("text")?.as_str()))
        .and_then(nonempty)
        .or_else(|| nonempty(doc.get("tool")?.get("poetry")?.get("license")?.as_str()?));
    Metadata {
        spdx,
        reference: None,
    }
}

fn nonempty(value: &str) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.to_owned())
}

/// A selected file can be relative to the caller, absolute, or reached via
/// a directory alias. Resolve its parent without probing manifest values.
pub(super) fn selected_path(root: &Path, file: &Path) -> Option<PathBuf> {
    let path = root.join(file);
    Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?))
}

/// Only the selected manifest's directory is resolved on disk. Apply a
/// license-file value lexically so it can never extend the file selection.
pub(super) fn relative_to_manifest(root: &Path, manifest: &Path, value: &str) -> Option<PathBuf> {
    let mut path = root.join(manifest).parent()?.canonicalize().ok()?;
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

fn package_json(text: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let license = value.get("license")?;
    let id = license
        .as_str()
        .or_else(|| license.get("type")?.as_str())?
        .trim();
    (!id.is_empty()).then(|| id.to_owned())
}
