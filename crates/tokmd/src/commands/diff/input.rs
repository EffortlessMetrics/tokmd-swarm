//! Distinguish directly selected language receipts from run manifests.

use crate::error_hints::InvalidDiffReceipt;
use anyhow::{Context, Result, bail};
use std::path::Path;
use tokmd_types::LangReport;

enum DiffInput {
    Language(LangReport),
    Run(String),
}

pub(super) fn load_lang_report(path: &Path) -> Result<LangReport> {
    let directory = path.is_dir();
    let selected = if directory {
        let manifest = path.join("receipt.json");
        match std::fs::symlink_metadata(&manifest) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return read_language_artifact(&path.join("lang.json"));
            }
            Err(err) => {
                return Err(err).with_context(|| format!("Failed to read {}", manifest.display()));
            }
            Ok(_) => manifest,
        }
    } else {
        path.to_path_buf()
    };

    match read_diff_input(&selected)? {
        DiffInput::Language(report) if !directory => Ok(report),
        DiffInput::Language(_) => bail!("Expected a run manifest at {}", selected.display()),
        DiffInput::Run(lang_file) => {
            let root = selected
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            let artifact =
                tokmd_scan::canonicalize_bounded_path(root, &lang_file).with_context(|| {
                    format!("Invalid lang_file {lang_file:?} in {}", selected.display())
                })?;
            read_language_artifact(&artifact)
        }
    }
}

fn read_language_artifact(path: &Path) -> Result<LangReport> {
    match read_diff_input(path)? {
        DiffInput::Language(report) => Ok(report),
        DiffInput::Run(_) => bail!("Expected a language receipt at {}", path.display()),
    }
}

// Only an absent key may default to None. A null discriminator still
// participates in type selection, even when its value would be skipped.
fn present<'de, T: serde::Deserialize<'de>, D: serde::Deserializer<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(input).map(Some)
}

fn read_diff_input(path: &Path) -> Result<DiffInput> {
    // Inspect only the discriminating keys before decoding the selected type.
    // Both receipt types accept extra fields, so parsing one first can silently
    // accept an ambiguous input. Never infer the type from the filename.
    #[derive(serde::Deserialize)]
    struct Kind {
        #[serde(default, deserialize_with = "present")]
        mode: Option<String>,
        #[serde(default, deserialize_with = "present")]
        rows: Option<serde::de::IgnoredAny>,
        #[serde(default, deserialize_with = "present")]
        lang_file: Option<serde::de::IgnoredAny>,
        #[serde(default, deserialize_with = "present")]
        artifacts: Option<serde::de::IgnoredAny>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LegacyRun {
        artifacts: Vec<String>,
    }

    // A FIFO at a conventional filename would block even directory discovery.
    // Follow symlinks, but require the target to be a regular file before opening it.
    let metadata =
        std::fs::metadata(path).with_context(|| format!("Failed to read {}", path.display()))?;
    if !metadata.is_file() {
        bail!("Expected a regular file at {}", path.display());
    }
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let kind: Kind = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse JSON from {}", path.display()))?;

    match (
        kind.mode.as_deref(),
        kind.rows,
        kind.lang_file,
        kind.artifacts,
    ) {
        (Some("lang"), _, None, None) => {
            let receipt: tokmd_types::LangReceipt = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse lang receipt {}", path.display()))?;
            check_diff_schema(path, receipt.schema_version)?;
            Ok(DiffInput::Language(receipt.report))
        }
        (None, None, Some(_), None) => {
            let run: tokmd_types::RunReceipt = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse run receipt {}", path.display()))?;
            check_diff_schema(path, run.schema_version)?;
            // Component normalization would turn "lang.json/" and
            // "lang.json/." into the name of a readable regular file.
            if matches!(
                run.lang_file.rsplit(std::path::is_separator).next(),
                Some("" | "." | "..")
            ) {
                bail!(InvalidDiffReceipt(format!(
                    "lang_file must name a file in {}",
                    path.display()
                )));
            }
            Ok(DiffInput::Run(run.lang_file))
        }
        (None, None, None, Some(_)) => {
            let run: LegacyRun = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse run receipt {}", path.display()))?;
            if run
                .artifacts
                .iter()
                .filter(|name| *name == "lang.json")
                .count()
                != 1
            {
                bail!("Expected one lang.json artifact in {}", path.display());
            }
            Ok(DiffInput::Run("lang.json".into()))
        }
        _ => bail!(InvalidDiffReceipt(format!(
            "Failed to parse lang receipt from {}: expected an unambiguous language receipt or run manifest",
            path.display()
        ))),
    }
}

fn check_diff_schema(path: &Path, version: u32) -> Result<()> {
    if version != tokmd_types::SCHEMA_VERSION {
        bail!(
            "Unsupported schema_version {version} in {}. Expected {}",
            path.display(),
            tokmd_types::SCHEMA_VERSION
        );
    }
    Ok(())
}
