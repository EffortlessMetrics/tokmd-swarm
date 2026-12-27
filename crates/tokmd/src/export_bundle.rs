use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::cli;
use crate::error_hints::JsonlData;
use anyhow::{Context, Result};
use tokmd_analysis::__cli::SavedInputs;
use tokmd_model as model;
use tokmd_scan as scan;

#[derive(Debug, Clone)]
pub(crate) struct ExportMetaLite {
    original_names: bool,
    /// The recorded paths of the original scan.
    inputs: Vec<PathBuf>,
    pub(crate) schema_version: Option<u32>,
    pub(crate) generated_at_ms: Option<u128>,
    pub(crate) module_roots: Vec<String>,
    pub(crate) module_depth: usize,
    pub(crate) children: tokmd_types::ChildIncludeMode,
}

impl Default for ExportMetaLite {
    fn default() -> Self {
        Self {
            original_names: false,
            inputs: Vec::new(),
            schema_version: None,
            generated_at_ms: None,
            // Expanded defaults to cover standard project structures for ad-hoc scans
            module_roots: vec!["crates".into(), "packages".into(), "src".into()],
            module_depth: 2,
            children: tokmd_types::ChildIncludeMode::Separate,
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ExportBundle {
    pub(crate) export: tokmd_types::ExportData,
    pub(crate) meta: ExportMetaLite,
    /// The path to the actual data file (e.g., export.jsonl)
    pub(crate) export_path: Option<PathBuf>,
    /// The user-provided entry point (e.g., receipt.json or the run directory)
    pub(crate) entry_point: Option<PathBuf>,
    pub(crate) root: PathBuf,
    live: Option<Arc<scan::__cli::AnalysisSelection>>,
}

impl ExportBundle {
    /// Only the loader knows whether the rows came from a live scan. A
    /// saved export can describe the same inputs using different coordinates.
    pub(crate) fn analyze(
        self,
        source: tokmd_analysis_types::AnalysisSource,
        request: tokmd_analysis::AnalysisRequest,
    ) -> Result<tokmd_analysis_types::AnalysisReceipt> {
        let ctx = tokmd_analysis::AnalysisContext {
            export: self.export,
            root: self.root,
            source,
        };
        match self.live {
            Some(selection) => {
                tokmd_analysis::__scan::analyze_scanned(ctx, request, &selection, None)
            }
            None => {
                let mut request = request;
                let omit_effort = !self.meta.original_names && request.effort.is_some();
                if omit_effort {
                    request.effort = None;
                }
                let mut receipt = tokmd_analysis::__scan::analyze_saved(
                    ctx,
                    request,
                    self.meta.original_names,
                    &self.meta.inputs,
                )?;
                if omit_effort {
                    receipt.warnings.push(
                        "effort estimate omitted because the saved export lacks verified original path labels. Analyze the source paths or use an unredacted export with metadata and no stripped prefix".into(),
                    );
                    receipt.status = tokmd_types::ScanStatus::Partial;
                }
                Ok(receipt)
            }
        }
    }
}

pub(crate) fn load_export_from_inputs(
    inputs: &[PathBuf],
    global: &cli::GlobalArgs,
) -> Result<ExportBundle> {
    load_for_analysis(inputs, global, None, &[])
}

pub(crate) fn load_for_analysis(
    inputs: &[PathBuf],
    global: &cli::GlobalArgs,
    max_files: Option<usize>,
    outputs: &[&Path],
) -> Result<ExportBundle> {
    if let Some(saved) = load_saved(inputs, outputs)? {
        return Ok(saved);
    }
    let opts = tokmd_settings::ScanOptions::from(global);
    from_scan(scan_live(inputs, &opts, max_files, outputs)?)
}

/// A killed first write may have left a partial report beside live source.
/// Exclude the inspected input stage even for stdout and unrelated destinations.
fn scan_live(
    inputs: &[PathBuf],
    opts: &tokmd_settings::ScanOptions,
    max_files: Option<usize>,
    outputs: &[&Path],
) -> Result<scan::__cli::AnalysisScan> {
    let default_root = [PathBuf::from(".")];
    let roots = if inputs.is_empty() {
        &default_root
    } else {
        inputs
    };
    let mut stages = Vec::new();
    for root in roots {
        if root.is_dir()
            && let Some(stage) = crate::receipt_input::abandoned_stage(root)?
        {
            stages.push(stage);
        }
    }
    let mut excluded = outputs.to_vec();
    for stage in &stages {
        if !excluded.contains(&stage.as_path()) {
            excluded.push(stage);
        }
    }
    scan::__cli::scan_for_analysis(inputs, opts, max_files, &excluded)
}

/// Reuse the same walk and language reports across a packet. Saved exports
/// supply their own inventory. Only the live context and syntax share a
/// selection in that case.
pub(crate) struct PacketInputs {
    pub(crate) analysis: ExportBundle,
    pub(crate) context: tokmd_types::ExportData,
    pub(crate) selection: Arc<scan::__cli::AnalysisSelection>,
}

pub(crate) fn load_for_packet(
    args: &cli::PacketGenerateArgs,
    global: &cli::GlobalArgs,
    outputs: &[&Path],
) -> Result<PacketInputs> {
    let saved = load_saved(&args.paths, outputs)?;
    let opts = tokmd_settings::ScanOptions::from(global);
    let max_files = if cfg!(feature = "ast") && args.want_syntax() {
        None
    } else if saved.is_some() {
        Some(0)
    } else {
        tokmd_analysis::__cli::file_limit(crate::analysis_utils::map_preset(args.preset), None)
    };
    let scan = scan_live(&args.paths, &opts, max_files, outputs)?;
    let context = model::try_create_export_data(
        &scan.languages,
        &[],
        2,
        tokmd_types::ChildIncludeMode::ParentsOnly,
        None,
        0,
        0,
    )?;
    let (analysis, selection) = match saved {
        Some(saved) => (saved, Arc::new(scan.selection)),
        None => {
            let bundle = from_scan(scan)?;
            let selection = Arc::clone(bundle.live.as_ref().context("Missing packet selection")?);
            (bundle, selection)
        }
    };
    Ok(PacketInputs {
        analysis,
        context,
        selection,
    })
}

fn load_saved(inputs: &[PathBuf], outputs: &[&Path]) -> Result<Option<ExportBundle>> {
    // Saved receipts bypass the native scan. Resolve every output before
    // dispatch so the same destination rules protect both entry paths.
    let targets = outputs
        .iter()
        .map(|path| scan::__cli::destination_path(path))
        .collect::<Result<Vec<_>>>()?;
    for target in &targets {
        anyhow::ensure!(
            !inputs
                .iter()
                .any(|path| path.canonicalize().is_ok_and(|input| input == *target)),
            scan::__cli::DestinationError(format!(
                "Output {} is an explicit input. Choose a different analysis directory",
                target.display()
            ))
        );
    }
    if inputs.len() > 1 {
        return Ok(None);
    }

    let input = inputs
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("."));

    let (entry, run_dir) = if input.is_dir() {
        let Some(artifact) = crate::receipt_input::first_artifact(
            &input,
            &["receipt.json", "export.jsonl", "export.json"],
        )?
        else {
            return Ok(None);
        };
        (artifact, Some(input))
    } else if is_export_file(&input) {
        // A writer can withdraw the index between reads. A temporarily
        // missing receipt must never be reinterpreted as a live source.
        (input, None)
    } else {
        return Ok(None);
    };

    let mut bundle = load_export_from_file(&entry, run_dir, &targets)?;
    bundle.entry_point = Some(entry);
    Ok(Some(bundle))
}

fn from_scan(scan: scan::__cli::AnalysisScan) -> Result<ExportBundle> {
    let scan::__cli::AnalysisScan {
        languages,
        root,
        selection,
    } = scan;
    let meta = ExportMetaLite::default();
    let export = model::try_create_export_data(
        &languages,
        &meta.module_roots,
        meta.module_depth,
        meta.children,
        None,
        0,
        0,
    )?;
    Ok(ExportBundle {
        export,
        meta,
        export_path: None,
        entry_point: None,
        root,
        live: Some(Arc::new(selection)),
    })
}

// Resolve links relative to the original run root. Canonical names are only
// for cycle detection. The user's path stays intact in metadata and errors.
fn follow_export_file(
    manifest: &Path,
    root: &Path,
    export_file: &str,
    seen: &mut BTreeSet<PathBuf>,
) -> Result<PathBuf> {
    if seen.is_empty() {
        seen.insert(
            manifest
                .canonicalize()
                .with_context(|| format!("Failed to resolve run receipt {}", manifest.display()))?,
        );
    }
    let target = root.join(export_file);
    let identity = target.canonicalize().with_context(|| {
        format!(
            "Failed to read {} referenced by export_file in {}",
            target.display(),
            manifest.display()
        )
    })?;
    let problem = if identity.is_dir() {
        "target is a directory"
    } else if !seen.insert(identity) {
        "run receipt cycle"
    } else if !is_export_file(&target) {
        "expected JSON or JSONL"
    } else {
        return Ok(target);
    };
    Err(InvalidExportFile {
        manifest: manifest.to_path_buf(),
        target,
        problem,
    }
    .into())
}

#[derive(Debug)]
pub(crate) struct InvalidExportFile {
    manifest: PathBuf,
    target: PathBuf,
    problem: &'static str,
}

impl std::fmt::Display for InvalidExportFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Invalid export_file in {}: {} ({})",
            self.manifest.display(),
            self.target.display(),
            self.problem
        )
    }
}

impl std::error::Error for InvalidExportFile {}

fn is_export_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json") || ext.eq_ignore_ascii_case("jsonl"))
}

fn load_export_from_file(
    entry: &Path,
    mut run_dir: Option<PathBuf>,
    targets: &[PathBuf],
) -> Result<ExportBundle> {
    let mut seen = BTreeSet::new();
    let mut path = entry.to_path_buf();
    let require_manifest = run_dir.is_some() && entry.ends_with("receipt.json");
    let (mut export, meta) = loop {
        let json = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
        let content = crate::receipt_input::read_text(&path)?;
        if json {
            match serde_json::from_str::<tokmd_types::RunReceipt>(&content) {
                Ok(receipt) => {
                    let root = run_dir
                        .get_or_insert_with(|| entry.parent().unwrap_or(entry).to_path_buf());
                    path = follow_export_file(&path, root, &receipt.export_file, &mut seen)?;
                    continue;
                }
                // A directory's receipt.json is authoritative. Other JSON files
                // can be direct export receipts or bare arrays of rows.
                Err(error) if require_manifest && seen.is_empty() => {
                    return Err(error).with_context(|| {
                        format!("Failed to parse run receipt from {}", path.display())
                    });
                }
                Err(_) => {}
            }
        }
        let data = if json {
            load_export_json_content(&content)
        } else {
            load_export_jsonl_content(&content)
        };
        break data
            .with_context(|| format!("Failed to parse export rows from {}", path.display()))?;
    };

    // The cycle detector already captured the physical identity of each
    // manifest and the final data file. Without a manifest the directory
    // can still select a link to the destination as its default export.
    if !targets.is_empty() && seen.is_empty() {
        seen.insert(path.canonicalize()?);
    }
    for target in targets {
        anyhow::ensure!(
            !seen.contains(target),
            scan::__cli::DestinationError(format!(
                "Output {} is part of the selected export. Choose a different analysis directory",
                target.display()
            ))
        );
    }
    // Standalone exports keep scan-relative rows. Only a run supplies a
    // directory. Resolve bare inputs against the caller, even in reports/.
    // A bare name has an empty parent, reserved for in-memory analysis.
    let root = std::path::absolute(
        run_dir
            .as_deref()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")),
    )?;
    if meta.original_names && !targets.is_empty() {
        protect_saved_sources(
            &root,
            &export.rows,
            targets,
            &SavedInputs::new(&meta.inputs),
        )?;
    }
    export.module_roots = meta.module_roots.clone();
    export.module_depth = meta.module_depth;
    export.children = meta.children;

    Ok(ExportBundle {
        export,
        meta,
        export_path: Some(path),
        live: None,
        entry_point: None,
        root,
    })
}

/// A local source (even an orphan child's file) is an input too. Compare the
/// original names against the same physical root used by replay.
fn protect_saved_sources(
    root: &Path,
    rows: &[tokmd_types::FileRow],
    targets: &[PathBuf],
    inputs: &SavedInputs,
) -> Result<()> {
    let root = root.canonicalize()?;
    let relative = targets
        .iter()
        .filter_map(|target| target.strip_prefix(&root).ok())
        .collect::<BTreeSet<_>>();
    // Even a row that replay will skip (e.g. a symlink) can name
    // existing source data. Only probe aliases during an actual replacement.
    let existing: Vec<_> = targets
        .iter()
        .filter_map(|path| crate::context_pack::file_identity(path).map(|id| (path, id)))
        .collect();
    if relative.is_empty() && existing.is_empty() {
        return Ok(());
    }
    for row in rows {
        if cfg!(windows) && row.path.contains(['\\', ':']) {
            continue;
        }
        let path = Path::new(&row.path);
        let path = path.strip_prefix(".").unwrap_or(path);
        if !inputs.may_be_local(path) || path.has_root() {
            continue;
        }
        let matches_existing = |file: &Path| {
            crate::context_pack::file_identity(file)
                .is_some_and(|id| existing.iter().any(|(_, target)| *target == id))
        };
        let conflicts = if path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
        {
            relative.contains(path) || (!existing.is_empty() && matches_existing(&root.join(path)))
        } else if existing.is_empty() {
            false
        } else if let Some(file) = bounded_source(&root, path) {
            matches_existing(&file)
        } else {
            // Do not follow a saved parent outside the replay root. When
            // identity is uncertain, only withhold same-name replacements.
            existing.iter().any(|(target, _)| {
                target
                    .file_name()
                    .zip(path.file_name())
                    .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
            })
        };
        anyhow::ensure!(
            !conflicts,
            scan::__cli::DestinationError(format!(
                "Output could replace the saved source {}. Choose a different analysis directory",
                root.join(path).display()
            ))
        );
    }
    Ok(())
}

/// Resolve each segment before stepping to its physical parent. Keep
/// every result inside the replay root. Never use it to read a marker.
fn bounded_source(root: &Path, path: &Path) -> Option<PathBuf> {
    use std::path::Component;
    let mut relative = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => relative.push(name),
            Component::ParentDir => {
                let folder = scan::canonicalize_bounded_path(root, &relative).ok()?;
                if !folder.is_dir() {
                    return None;
                }
                relative = folder.parent()?.strip_prefix(root).ok()?.to_owned();
            }
            Component::CurDir => {}
            _ => return None,
        }
    }
    scan::canonicalize_bounded_path(root, relative).ok()
}

fn original_names(args: &tokmd_types::ExportArgsMeta, paths: &[PathBuf]) -> bool {
    args.redact == tokmd_types::RedactMode::None
        && args.strip_prefix.is_none()
        && !args.strip_prefix_redacted
        && !paths.is_empty()
        && paths.iter().all(|path| !path.as_os_str().is_empty())
}

fn load_export_jsonl_content(content: &str) -> Result<(tokmd_types::ExportData, ExportMetaLite)> {
    let mut rows = Vec::new();
    let mut meta = ExportMetaLite::default();
    let mut seen_meta = false;

    for (index, line) in content.lines().enumerate() {
        // Count physical lines before skipping blanks, including CRLF input.
        let record_context = || format!("Failed to parse export JSONL line {}", index + 1);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let value: serde_json::Value = serde_json::from_str(line).with_context(record_context)?;
        let ty = value.get("type").and_then(|v| v.as_str()).unwrap_or("row");
        if ty == "meta" {
            if let Some(schema) = value.get("schema_version").and_then(|v| v.as_u64()) {
                meta.schema_version = Some(schema as u32);
            }
            if let Some(generated) = value.get("generated_at_ms").and_then(|v| v.as_u64()) {
                meta.generated_at_ms = Some(generated as u128);
            }
            meta.inputs = value
                .pointer("/scan/paths")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|path| path.as_str().map(PathBuf::from))
                .collect();
            if let Some(args) = value.get("args") {
                let parsed: tokmd_types::ExportArgsMeta = serde_json::from_value(args.clone())
                    .context(JsonlData {
                        line: index + 1,
                        section: "metadata arguments",
                    })?;
                let complete_paths = value
                    .pointer("/scan/paths")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|paths| paths.len() == meta.inputs.len());
                meta.original_names = !seen_meta
                    && rows.is_empty()
                    && complete_paths
                    && original_names(&parsed, &meta.inputs);
                meta.module_roots = parsed.module_roots.clone();
                meta.module_depth = parsed.module_depth;
                meta.children = parsed.children;
            } else {
                meta.original_names = false;
            }
            seen_meta = true;
            continue;
        }

        let row: tokmd_types::FileRow = serde_json::from_value(value).context(JsonlData {
            line: index + 1,
            section: "file row",
        })?;
        rows.push(row);
    }

    Ok((
        tokmd_types::ExportData {
            rows,
            module_roots: meta.module_roots.clone(),
            module_depth: meta.module_depth,
            children: meta.children,
        },
        meta,
    ))
}

fn load_export_json_content(content: &str) -> Result<(tokmd_types::ExportData, ExportMetaLite)> {
    // Try ExportReceipt wrapper first
    if let Ok(receipt) = serde_json::from_str::<tokmd_types::ExportReceipt>(content) {
        let inputs: Vec<_> = receipt.scan.paths.into_iter().map(PathBuf::from).collect();
        let meta = ExportMetaLite {
            original_names: original_names(&receipt.args, &inputs),
            inputs,
            schema_version: Some(receipt.schema_version),
            generated_at_ms: Some(receipt.generated_at_ms),
            module_roots: receipt.args.module_roots.clone(),
            module_depth: receipt.args.module_depth,
            children: receipt.args.children,
        };
        return Ok((receipt.data, meta));
    }

    // Fallback to raw list of rows
    let rows: Vec<tokmd_types::FileRow> =
        serde_json::from_str(content).context("Failed to parse export rows")?;
    let meta = ExportMetaLite::default();

    Ok((
        tokmd_types::ExportData {
            rows,
            module_roots: meta.module_roots.clone(),
            module_depth: meta.module_depth,
            children: meta.children,
        },
        meta,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::GlobalArgs;
    use tempfile::tempdir;
    use tokmd_types::{
        ChildIncludeMode, ConfigMode, ExportArgsMeta, ExportData, ExportFormat, ExportReceipt,
        FileKind, FileRow, RedactMode, RunReceipt, ScanArgs, ScanStatus, ToolInfo,
    };

    #[test]
    fn saved_sources_compare_existing_file_identities_across_case_variants() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let target = root.join("analysis.json");
        std::fs::write(&target, "original")?;
        let mut row = sample_row();
        row.path = "ANALYSIS.JSON".into();
        let alias = root.join(&row.path);
        let conflict =
            protect_saved_sources(&root, &[row], &[target], &SavedInputs::default()).is_err();
        assert_eq!(conflict, alias.is_file());
        Ok(())
    }

    #[test]
    fn mixed_export_protects_local_sources_including_orphans() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let inputs = SavedInputs::new(&[PathBuf::from("out"), PathBuf::from("../sibling")]);
        let target = root.join("out/analysis.json");
        std::fs::create_dir(root.join("out"))?;
        std::fs::write(&target, "keep")?;
        for kind in [FileKind::Parent, FileKind::Child] {
            let mut row = sample_row();
            row.kind = kind;
            row.path = "out/analysis.json".into();
            let result =
                protect_saved_sources(&root, &[row], std::slice::from_ref(&target), &inputs);
            assert!(result.is_err());
        }
        Ok(())
    }

    #[test]
    fn unresolved_parent_names_guard_only_existing_same_name_outputs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let inputs = SavedInputs::new(&[PathBuf::from("../other")]);
        let target = root.join("analysis.json");
        let mut row = sample_row();
        row.path = "../other/analysis.json".into();
        let rows = [row];
        let targets = std::slice::from_ref(&target);
        assert!(bounded_source(&root, Path::new("../other/analysis.json")).is_none());
        protect_saved_sources(&root, &rows, targets, &inputs)?;
        std::fs::write(&target, "old")?;
        assert!(protect_saved_sources(&root, &rows, targets, &inputs).is_err());
        let other = root.join("analysis.md");
        std::fs::write(&other, "unrelated")?;
        protect_saved_sources(&root, &rows, &[other], &inputs)?;
        Ok(())
    }

    fn sample_row() -> FileRow {
        FileRow {
            path: "src/main.rs".to_string(),
            module: "src".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 10,
            comments: 0,
            blanks: 0,
            lines: 10,
            bytes: 120,
            tokens: 50,
        }
    }

    fn sample_args_meta() -> ExportArgsMeta {
        ExportArgsMeta {
            format: ExportFormat::Jsonl,
            module_roots: vec!["src".to_string()],
            module_depth: 1,
            children: ChildIncludeMode::Separate,
            min_code: 0,
            max_rows: 0,
            redact: RedactMode::None,
            strip_prefix: None,
            strip_prefix_redacted: false,
        }
    }

    fn sample_scan_args() -> ScanArgs {
        ScanArgs {
            paths: vec![".".to_string()],
            excluded: Vec::new(),
            excluded_redacted: false,
            config: ConfigMode::Auto,
            hidden: false,
            no_ignore: false,
            no_ignore_parent: false,
            no_ignore_dot: false,
            no_ignore_vcs: false,
            treat_doc_strings_as_comments: false,
        }
    }

    #[test]
    fn jsonl_typed_cause_stays_available_without_printing_data() -> anyhow::Result<()> {
        let mut row = serde_json::to_value(sample_row())?;
        *row.get_mut("code").context("fixture code")? = serde_json::json!("private-value");
        let error = load_export_jsonl_content(&row.to_string())
            .context("Failed to parse export rows from export.jsonl")
            .err()
            .context("expected a typed row error")?;
        let cause = error
            .downcast_ref::<serde_json::Error>()
            .context("native cause")?;
        assert!(cause.is_data());
        assert!(cause.to_string().contains("private-value"));
        let message = crate::format_error(&error);
        assert!(message.contains("JSONL line 1 (file row)"));
        assert!(message.contains("expected usize"));
        assert!(!message.contains("private-value"));
        Ok(())
    }

    #[test]
    fn load_export_jsonl_content_parses_meta_and_rows() -> anyhow::Result<()> {
        let args = sample_args_meta();
        let meta_line = serde_json::json!({
            "type": "meta",
            "schema_version": 2,
            "generated_at_ms": 123,
            "args": args,
        });
        let row = sample_row();
        let content = format!("{}\n{}\n", meta_line, serde_json::to_string(&row)?);

        let (export, meta) = load_export_jsonl_content(&content)?;
        assert_eq!(meta.schema_version, Some(2));
        assert_eq!(meta.generated_at_ms, Some(123));
        assert_eq!(meta.module_roots, vec!["src".to_string()]);
        assert_eq!(meta.module_depth, 1);
        assert_eq!(export.rows.len(), 1);
        assert_eq!(export.rows[0].path, "src/main.rs");
        Ok(())
    }

    #[test]
    fn load_export_json_content_with_receipt() -> anyhow::Result<()> {
        let row = sample_row();
        let args = sample_args_meta();
        let receipt = ExportReceipt {
            schema_version: 2,
            generated_at_ms: 42,
            tool: ToolInfo {
                name: "tokmd".to_string(),
                version: "0.0.0".to_string(),
            },
            mode: "export".to_string(),
            status: ScanStatus::Complete,
            warnings: Vec::new(),
            scan: sample_scan_args(),
            args: args.clone(),
            data: ExportData {
                rows: vec![row.clone()],
                module_roots: args.module_roots.clone(),
                module_depth: args.module_depth,
                children: args.children,
            },
        };
        let content = serde_json::to_string(&receipt)?;

        let (export, meta) = load_export_json_content(&content)?;
        assert_eq!(meta.schema_version, Some(2));
        assert_eq!(meta.generated_at_ms, Some(42));
        assert_eq!(meta.module_roots, vec!["src".to_string()]);
        assert_eq!(export.rows.len(), 1);
        assert_eq!(export.rows[0].path, row.path);
        Ok(())
    }

    #[test]
    fn load_export_json_content_with_raw_rows() -> anyhow::Result<()> {
        let rows = vec![sample_row()];
        let content = serde_json::to_string(&rows)?;

        let (export, meta) = load_export_json_content(&content)?;
        assert!(meta.schema_version.is_none());
        assert_eq!(export.rows.len(), 1);
        assert_eq!(export.rows[0].path, "src/main.rs");
        Ok(())
    }

    #[test]
    fn load_export_from_inputs_prefers_receipt_in_dir() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let export_path = dir.path().join("export.jsonl");
        let receipt_path = dir.path().join("receipt.json");

        let args = sample_args_meta();
        let meta_line = serde_json::json!({
            "type": "meta",
            "schema_version": 2,
            "generated_at_ms": 999,
            "args": args,
        });
        let row = sample_row();
        let jsonl = format!("{}\n{}\n", meta_line, serde_json::to_string(&row)?);
        std::fs::write(&export_path, jsonl)?;

        let receipt = RunReceipt {
            schema_version: 2,
            generated_at_ms: 999,
            lang_file: "lang.json".to_string(),
            module_file: "module.json".to_string(),
            export_file: "export.jsonl".to_string(),
        };
        std::fs::write(&receipt_path, serde_json::to_string(&receipt)?)?;

        let bundle = load_export_from_inputs(&[dir.path().to_path_buf()], &GlobalArgs::default())?;
        assert_eq!(bundle.export.rows.len(), 1);
        assert_eq!(
            bundle
                .export_path
                .as_ref()
                .expect("should exist")
                .file_name()
                .expect("should have name"),
            "export.jsonl"
        );
        assert_eq!(
            bundle
                .entry_point
                .as_ref()
                .expect("should exist")
                .file_name()
                .expect("should have name"),
            "receipt.json"
        );
        Ok(())
    }

    #[test]
    fn long_manifest_chain_preserves_first_entry_and_last_payload() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let entry = dir.path().join("0.json");
        let mut receipt = RunReceipt {
            schema_version: 2,
            generated_at_ms: 123,
            lang_file: "lang.json".into(),
            module_file: "module.json".into(),
            export_file: String::new(),
        };
        for i in 0..512 {
            receipt.export_file = format!("{}.json", i + 1);
            std::fs::write(
                dir.path().join(format!("{i}.json")),
                serde_json::to_vec(&receipt)?,
            )?;
        }
        let payload = dir.path().join("512.json");
        std::fs::write(&payload, serde_json::to_vec(&[sample_row()])?)?;
        let bundle = load_export_from_inputs(std::slice::from_ref(&entry), &GlobalArgs::default())?;
        assert_eq!(bundle.entry_point, Some(entry));
        assert_eq!(bundle.export_path, Some(payload));
        assert_eq!(bundle.root, dir.path());
        assert_eq!(bundle.meta.generated_at_ms, None);
        assert_eq!(bundle.export.rows.len(), 1);
        Ok(())
    }

    #[test]
    fn load_export_from_inputs_scans_non_json_file() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let file_path = dir.path().join("sample.rs");
        std::fs::write(&file_path, "fn main() {}\n")?;

        let bundle =
            load_export_from_inputs(std::slice::from_ref(&file_path), &GlobalArgs::default())?;
        assert!(bundle.export_path.is_none());
        assert!(
            bundle
                .export
                .rows
                .iter()
                .any(|row| row.path.contains("sample.rs"))
        );
        Ok(())
    }
}
