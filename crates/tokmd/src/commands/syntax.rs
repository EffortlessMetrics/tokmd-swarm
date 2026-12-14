//! Feature-gated syntax receipt producer.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use tokmd_analysis::ast::{SyntaxParseOptions, SyntaxParseReceipt, parse_selected_syntax_file};
use tokmd_scan::__cli::{SelectedFiles, list_sources};

use super::scope::scope_label;
use crate::cli;

const SYNTAX_RECEIPTS_SCHEMA: &str = "tokmd.syntax_receipts.v1";

pub(crate) fn handle(args: cli::SyntaxArgs, global: &cli::GlobalArgs) -> Result<()> {
    let cwd = std::env::current_dir().context("failed to resolve current directory")?;
    let mut errors = Vec::new();
    let selection = collect_files(&args.paths, &cwd, global, &mut errors);
    let packet = build_syntax_packet(&args, &cwd, selection.as_ref(), errors);
    crate::stdout::line("syntax receipts", serde_json::to_string_pretty(&packet)?)?;

    if let Some(errors) = packet.get("errors").and_then(Value::as_array)
        && !errors.is_empty()
    {
        let detail = errors
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join("; ");
        bail!("syntax receipts failed: {detail}");
    }

    Ok(())
}

#[cfg(feature = "analysis")]
pub(super) fn from_selection(args: &cli::SyntaxArgs, selection: &SelectedFiles) -> Result<Value> {
    let cwd = std::env::current_dir().context("failed to resolve current directory")?;
    Ok(build_syntax_packet(args, &cwd, Some(selection), Vec::new()))
}

fn build_syntax_packet(
    args: &cli::SyntaxArgs,
    cwd: &Path,
    selection: Option<&SelectedFiles>,
    mut errors: Vec<String>,
) -> Value {
    let mut requested_paths = Vec::new();
    for path in &args.paths {
        match scope_label(path, cwd) {
            Ok(label) => requested_paths.push(label),
            Err(err) => errors.push(err.to_string()),
        }
    }
    let options = SyntaxParseOptions {
        max_bytes: args.max_bytes,
        skip_generated_vendor: !args.include_generated_vendor,
    };
    let mut receipts = Vec::new();
    let mut warnings = Vec::new();
    if let Some(selection) = selection {
        // Selected targets use canonical paths. A Windows working directory
        // can use a short name (e.g. RUNNER~1) or a junction instead. Rebase
        // targets against the same physical directory, once per selection.
        let physical = if cfg!(windows) {
            cwd.canonicalize().ok()
        } else {
            None
        };
        let target_cwd = physical.as_deref().unwrap_or(cwd);
        for path in selection.paths() {
            match parse_selected(selection, path, cwd, target_cwd, options) {
                Ok(receipt) => {
                    push_advisory_warning(&receipt, &mut warnings);
                    receipts.push(receipt.to_value());
                }
                Err(err) => errors.push(format!("{err:#}")),
            }
        }
    }
    if receipts.is_empty() && errors.is_empty() {
        warnings.push("no files matched syntax path scope".into());
    }
    // Order by caller names, independent of traversal and symlink targets.
    // Avoid searching all previous warnings once per unsupported file.
    for messages in [&mut warnings, &mut errors] {
        messages.sort_unstable();
        messages.dedup();
    }
    receipts.sort_by(|left, right| {
        fn key(value: &Value) -> (Option<&str>, Option<&str>) {
            (
                value.get("path").and_then(Value::as_str),
                value.get("status").and_then(Value::as_str),
            )
        }
        key(left).cmp(&key(right))
    });

    let status = if !errors.is_empty() {
        "failed"
    } else if !warnings.is_empty() {
        "partial"
    } else {
        "complete"
    };

    json!({
        "schema": SYNTAX_RECEIPTS_SCHEMA,
        "status": status,
        "paths": requested_paths,
        "max_bytes": args.max_bytes,
        "skip_generated_vendor": !args.include_generated_vendor,
        "receipts": receipts,
        "warnings": warnings,
        "errors": errors,
        "non_claims": [
            "syntax receipts package advisory parser evidence; they do not prove reachability, bug presence, UB presence, safety, or merge readiness"
        ],
    })
}

// Use the same caller-facing path in errors as in successful receipts.
fn input_name(path: &Path, cwd: &Path) -> String {
    scope_label(path, cwd).unwrap_or_else(|error| error.to_string())
}

fn collect_files(
    paths: &[PathBuf],
    cwd: &Path,
    global: &cli::GlobalArgs,
    errors: &mut Vec<String>,
) -> Option<SelectedFiles> {
    // Preserve receipts for usable roots when one requested input is missing.
    // A single native walk then handles overlap, ignores and explicit aliases.
    let mut roots = Vec::new();
    for path in paths {
        if let Err(err) = tokmd_io_port::validate_source_path(path) {
            errors.push(err.to_string());
            continue;
        }
        match path.metadata() {
            Ok(meta) if meta.is_file() || meta.is_dir() => roots.push(path.clone()),
            Ok(_) => errors.push(format!(
                "expected a regular syntax input: {}",
                input_name(path, cwd)
            )),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                errors.push(format!("syntax input missing: {}", input_name(path, cwd)));
            }
            Err(err) => errors.push(format!(
                "failed to inspect syntax input {}: {err}",
                input_name(path, cwd)
            )),
        }
    }
    if roots.is_empty() {
        return None;
    }
    let options = tokmd_settings::ScanOptions::from(global);
    let mut list = |paths: &[PathBuf]| match list_sources(paths, &options) {
        Ok(selection) => Some(selection),
        Err(err) => {
            errors.push(format!("failed to list syntax inputs: {err:#}"));
            None
        }
    };
    let selection = list(&roots);
    if selection.is_some() || roots.len() == 1 {
        return selection;
    }

    // Keep the failure and salvage the other roots. Only a failed combined
    // walk needs isolation. Recombine survivors to preserve overlap and alias
    // precedence, just as on the successful path.
    roots.retain(|root| list(std::slice::from_ref(root)).is_some());
    if roots.is_empty() {
        return None;
    }
    list(&roots)
}

fn parse_selected(
    selection: &SelectedFiles,
    path: &Path,
    cwd: &Path,
    target_cwd: &Path,
    options: SyntaxParseOptions,
) -> Result<SyntaxParseReceipt> {
    let label = scope_label(path, cwd)?;
    let original = selection.original_path(path);
    // A shared host ancestor such as "vendor" is outside the requested
    // scope. Only a target on another volume needs its full native label.
    let source = (path != original.as_ref())
        .then(|| {
            scope_label(&original, target_cwd)
                .or_else(|_| tokmd_io_port::source_path_label(&original))
        })
        .transpose()?;
    parse_selected_syntax_file(&original, label, source.as_deref(), options)
        .with_context(|| format!("failed to read syntax input {}", input_name(path, cwd)))
}

fn push_advisory_warning(receipt: &SyntaxParseReceipt, warnings: &mut Vec<String>) {
    if receipt.status.is_advisory() {
        let reason = receipt.reason.as_deref().unwrap_or("no reason recorded");
        warnings.push(format!(
            "{}: {}: {reason}",
            receipt.path,
            receipt.status.as_str()
        ));
    }
}
