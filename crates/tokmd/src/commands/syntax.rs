//! Feature-gated syntax receipt producer.

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Serialize, Serializer};
use tokmd_analysis::ast::{SyntaxParseOptions, SyntaxParseReceipt, parse_selected_syntax_file};
use tokmd_scan::__cli::{SelectedFiles, list_sources};

use super::scope::scope_label;
use crate::cli;

const SYNTAX_RECEIPTS_SCHEMA: &str = "tokmd.syntax_receipts.v1";

// Keep the v1 JSON field order. Expand only the row currently being written,
// including its derived signals, instead of retaining a JSON tree for every file.
#[derive(Serialize)]
pub(super) struct SyntaxPacket {
    errors: Vec<String>,
    max_bytes: usize,
    non_claims: [&'static str; 1],
    paths: Vec<String>,
    receipts: Vec<Receipt>,
    schema: &'static str,
    skip_generated_vendor: bool,
    status: &'static str,
    warnings: Vec<String>,
}

struct Receipt(SyntaxParseReceipt);

impl Serialize for Receipt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.to_value().serialize(serializer)
    }
}

impl SyntaxPacket {
    pub(super) fn write_to(&self, output: impl Write, trailing_newline: bool) -> Result<()> {
        let mut writer = BufWriter::new(output);
        serde_json::to_writer_pretty(&mut writer, self)?;
        if trailing_newline {
            writeln!(writer)?;
        }
        // Both stdout and the staged file must surface a failed final write.
        writer.flush()?;
        Ok(())
    }
}

pub(crate) fn handle(args: cli::SyntaxArgs, global: &cli::GlobalArgs) -> Result<()> {
    let cwd = std::env::current_dir().context("failed to resolve current directory")?;
    let mut errors = Vec::new();
    let selection = collect_files(&args.paths, &cwd, global, &mut errors);
    let packet = build_syntax_packet(&args, &cwd, selection.as_ref(), errors);
    crate::stdout::emit("syntax receipts", |out| packet.write_to(out, true))?;

    if !packet.errors.is_empty() {
        bail!("syntax receipts failed: {}", packet.errors.join("; "));
    }
    Ok(())
}

#[cfg(feature = "analysis")]
pub(super) fn from_selection(
    args: &cli::SyntaxArgs,
    selection: &SelectedFiles,
) -> Result<SyntaxPacket> {
    let cwd = std::env::current_dir().context("failed to resolve current directory")?;
    Ok(build_syntax_packet(args, &cwd, Some(selection), Vec::new()))
}

fn build_syntax_packet(
    args: &cli::SyntaxArgs,
    cwd: &Path,
    selection: Option<&SelectedFiles>,
    mut errors: Vec<String>,
) -> SyntaxPacket {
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
                    receipts.push(Receipt(receipt));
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
    receipts.sort_by(|Receipt(left), Receipt(right)| {
        (&left.path, left.status.as_str()).cmp(&(&right.path, right.status.as_str()))
    });

    let status = if !errors.is_empty() {
        "failed"
    } else if !warnings.is_empty() {
        "partial"
    } else {
        "complete"
    };

    SyntaxPacket {
        errors,
        max_bytes: args.max_bytes,
        non_claims: [
            "syntax receipts package advisory parser evidence; they do not prove reachability, bug presence, UB presence, safety, or merge readiness",
        ],
        paths: requested_paths,
        receipts,
        schema: SYNTAX_RECEIPTS_SCHEMA,
        skip_generated_vendor: !args.include_generated_vendor,
        status,
        warnings,
    }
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

#[cfg(test)]
mod writer_tests {
    use super::*;
    use std::io;

    #[derive(Default)]
    struct Sink {
        writes: usize,
        fail_write: bool,
    }

    impl Write for Sink {
        fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            if self.fail_write {
                return Err(io::Error::other("rejected write"));
            }
            Ok(chunk.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("rejected flush"))
        }
    }

    #[test]
    fn syntax_packet_propagates_intermediate_write_and_final_flush_errors() -> Result<()> {
        let args = cli::SyntaxArgs {
            paths: vec![],
            max_bytes: 4,
            include_generated_vendor: false,
        };
        let errors = (0..5000).map(|i| format!("missing file {i}")).collect();
        let packet = build_syntax_packet(&args, Path::new("."), None, errors);
        for newline in [false, true] {
            let mut sink = Sink::default();
            let flush = packet
                .write_to(&mut sink, newline)
                .err()
                .context("flush must fail")?;
            assert!(flush.to_string().contains("rejected flush"), "{flush}");
            assert!(sink.writes > 1);
            sink.fail_write = true;
            let write = packet
                .write_to(&mut sink, newline)
                .err()
                .context("write must fail")?;
            assert!(write.to_string().contains("rejected write"), "{write}");
        }
        Ok(())
    }
}
