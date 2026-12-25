//! Diff workflow facade.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::Value;
use tokmd_types::{DiffReceipt, LangReceipt, LangReport};

use crate::settings::{DiffSettings, LangSettings, ScanSettings};

use super::lang::lang_workflow;

/// Runs the diff workflow comparing two receipts or paths.
///
/// # Arguments
///
/// * `settings` - Diff settings (from, to references)
///
/// # Returns
///
/// A `DiffReceipt` showing changes between the two states.
///
/// # Example
///
/// ```rust
/// use tokmd_core::{diff_workflow, settings::DiffSettings};
///
/// let settings = DiffSettings {
///     from: ".".to_string(), // compare current dir to itself as a quick test
///     to: ".".to_string(),
///     ..Default::default()
/// };
///
/// let receipt = diff_workflow(&settings).expect("Diff failed");
/// assert!(receipt.totals.delta_code == 0); // delta is zero
/// ```
pub fn diff_workflow(settings: &DiffSettings) -> Result<DiffReceipt> {
    let from_report = load_lang_report(&settings.from)?;
    let to_report = load_lang_report(&settings.to)?;

    let rows = tokmd_format::compute_diff_rows(&from_report, &to_report);
    let totals = tokmd_format::compute_diff_totals(&rows);

    Ok(tokmd_format::create_diff_receipt(
        &settings.from,
        &settings.to,
        rows,
        totals,
    ))
}

/// Load a language report from a receipt file or scan a compatible source path.
fn load_lang_report(source: &str) -> Result<LangReport> {
    let path = Path::new(source);

    if path.exists() && path.is_file() {
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read {}", path.display()))?;
        match serde_json::from_str::<LangReceipt>(&content) {
            Ok(receipt) => return Ok(receipt.report),
            Err(error) if is_canonical_lang_receipt(path) => {
                let context = format!(
                    "Failed to parse language receipt {}: {error}",
                    path.display()
                );
                return Err(error).context(context);
            }
            Err(_) => {}
        }
    }

    if let Some(lang_path) = run_artifact_lang_path(path) {
        return load_lang_receipt(&lang_path);
    }

    let scan = ScanSettings::for_paths(vec![source.to_string()]);
    let lang = LangSettings::default();
    let receipt = lang_workflow(&scan, &lang)?;
    Ok(receipt.report)
}

fn is_canonical_lang_receipt(path: &Path) -> bool {
    path.file_name() == Some("lang.json".as_ref())
}

/// Resolve repo-owned run artifacts without changing the existing ability to
/// diff arbitrary source directories and files through the binding facade.
fn run_artifact_lang_path(path: &Path) -> Option<PathBuf> {
    let root = if path.is_dir() {
        path
    } else if path.file_name()? == "receipt.json" {
        path.parent().unwrap_or(path)
    } else {
        return None;
    };
    is_run_manifest(&root.join("receipt.json")).then(|| root.join("lang.json"))
}

/// The name alone is not evidence. Source trees contain unrelated receipts,
/// and tokmd context bundles use the same filename.
fn is_run_manifest(path: &Path) -> bool {
    // Reading a pipe or device found in a source tree could block forever.
    if !path.is_file() {
        return false;
    }
    let Some(manifest) = std::fs::read(path)
        .ok()
        .and_then(|content| serde_json::from_slice::<Value>(&content).ok())
    else {
        return false;
    };
    let text = |key| manifest.get(key).and_then(Value::as_str);
    text("mode") == Some("run")
        || ["lang_file", "module_file", "export_file"]
            .into_iter()
            .all(|key| text(key).is_some())
        || manifest
            .get("artifacts")
            .and_then(Value::as_array)
            .is_some_and(|names| names.iter().any(|name| name == "lang.json"))
}

fn load_lang_receipt(path: &Path) -> Result<LangReport> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read run language receipt {}", path.display()))?;
    let receipt: LangReceipt = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse run language receipt {}", path.display()))?;
    Ok(receipt.report)
}
