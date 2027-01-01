//! Evidence packet manifest writer.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use tokmd_types::{
    EVIDENCE_PACKET_SCHEMA, EvidencePacketArtifacts, EvidencePacketManifest,
    EvidencePacketReviewPriorityItem, EvidencePacketStatus,
};

use super::scope::{packet_scope_label, scope_label};
use crate::cli;

mod index;
mod syntax_index;

const MAX_REVIEW_PRIORITY_ITEMS: usize = 10;

struct PacketArtifactPaths<'a> {
    analyze_md: &'a Path,
    analyze_json: &'a Path,
    context_md: &'a Path,
    syntax_json: Option<&'a Path>,
}

/// Generated artifacts are inspected in a private directory. Only the
/// published name belongs in diagnostics, references and reproduction steps.
struct Artifact {
    label: PathBuf,
    source: PathBuf,
}

impl Artifact {
    fn new(dir: &Path, stage: Option<&Path>, path: Option<&Path>, name: &str) -> Self {
        let label = path.map(Path::to_owned).unwrap_or_else(|| dir.join(name));
        let source = stage
            .map(|root| root.join(name))
            .unwrap_or_else(|| label.clone());
        Self { label, source }
    }
}

struct GenerationSettings<'a> {
    global: &'a cli::GlobalArgs,
    profile: Option<&'a str>,
}

struct Inputs<'a> {
    analyze_md: Artifact,
    analyze_json: Artifact,
    context_md: Artifact,
    syntax: Artifact,
    generation: Option<GenerationSettings<'a>>,
}

impl<'a> Inputs<'a> {
    fn new(
        args: &cli::EvidencePacketArgs,
        generated: Option<(&Path, GenerationSettings<'a>)>,
    ) -> Self {
        let (stage, generation) = generated.unzip();
        let dir = args.output.parent().unwrap_or_else(|| Path::new("."));
        let resolve = |path: Option<&Path>, name| Artifact::new(dir, stage, path, name);
        Self {
            analyze_md: resolve(args.analyze_md.as_deref(), "analyze.md"),
            analyze_json: resolve(args.analyze_json.as_deref(), "analyze.json"),
            context_md: resolve(args.context_md.as_deref(), "context.md"),
            syntax: resolve(args.syntax_json.as_deref(), "syntax.json"),
            generation,
        }
    }
}

pub(crate) fn handle(args: cli::EvidencePacketArgs) -> Result<()> {
    let manifest = index::publish(&args)?;
    emit(&manifest)
}

#[cfg(feature = "analysis")]
pub(super) fn stage_manifest(
    args: &cli::EvidencePacketArgs,
    stage: &Path,
    global: &cli::GlobalArgs,
    profile: Option<&str>,
) -> Result<EvidencePacketManifest> {
    let settings = GenerationSettings { global, profile };
    let manifest = build_manifest(args, Inputs::new(args, Some((stage, settings))))?;
    // A failed check on newly built evidence must leave the last known
    // generation intact. Only the standalone index reports failures on disk.
    check_status(&manifest)?;
    write_manifest(&stage.join(crate::bundle_generation::MANIFEST), &manifest)?;
    Ok(manifest)
}

/// Failed verification is itself evidence. Report it after publication.
pub(super) fn emit(manifest: &EvidencePacketManifest) -> Result<()> {
    let json = serde_json::to_string_pretty(&manifest)?;
    crate::stdout::line("evidence packet manifest", json)?;

    check_status(manifest)
}

fn check_status(manifest: &EvidencePacketManifest) -> Result<()> {
    if manifest.status == EvidencePacketStatus::Failed {
        let detail = if manifest.errors.is_empty() {
            "unknown error".to_string()
        } else {
            manifest.errors.join("; ")
        };
        bail!("evidence packet failed: {detail}");
    }

    Ok(())
}

fn build_manifest(
    args: &cli::EvidencePacketArgs,
    inputs: Inputs<'_>,
) -> Result<EvidencePacketManifest> {
    let cwd = std::env::current_dir().context("failed to resolve current directory")?;
    let preset = preset_to_string(args.preset);
    let Inputs {
        analyze_md,
        analyze_json,
        context_md,
        syntax,
        generation,
    } = inputs;
    // Only standalone indexing may discover optional evidence by convention.
    let syntax_json = (args.syntax_json.is_some()
        || (generation.is_none() && syntax.source.is_file()))
    .then_some(syntax);

    let mut warnings = Vec::new();
    let mut errors = Vec::new();
    let mut review_priority = Vec::new();
    let paths = args
        .paths
        .iter()
        .map(|path| packet_scope_label(path, &cwd))
        .collect::<Result<Vec<_>>>()?;

    // Generation preflights its selected checkout before scanning. An
    // independent index operation records validation errors in the manifest.
    if generation.is_none() {
        validate_refs(&cwd, None, &args.base, &args.head, &mut errors);
    }
    require_artifact("analyze_md", &analyze_md, &mut errors);
    require_artifact("analyze_json", &analyze_json, &mut errors);
    require_artifact("context_md", &context_md, &mut errors);
    if let Some(path) = &syntax_json {
        optional_artifact("syntax_json", path, &mut warnings);
    }

    if analyze_json.source.is_file() {
        inspect_analyze_json(
            &analyze_json,
            &cwd,
            preset,
            &paths,
            &mut warnings,
            &mut errors,
        );
    }
    if let Some(path) = &syntax_json
        && path.source.is_file()
    {
        inspect_syntax_json(
            path,
            &cwd,
            &paths,
            &manifest_path(&path.label, &cwd),
            &mut warnings,
            &mut review_priority,
        );
    }

    let status = if !errors.is_empty() {
        EvidencePacketStatus::Failed
    } else if !warnings.is_empty() {
        EvidencePacketStatus::Partial
    } else {
        EvidencePacketStatus::Complete
    };

    let artifacts = EvidencePacketArtifacts {
        analyze_md: manifest_path(&analyze_md.label, &cwd),
        analyze_json: manifest_path(&analyze_json.label, &cwd),
        context_md: manifest_path(&context_md.label, &cwd),
        syntax_json: syntax_json
            .as_ref()
            .map(|path| manifest_path(&path.label, &cwd)),
    };
    let review_priority = rank_review_priority(review_priority);

    Ok(EvidencePacketManifest {
        schema: EVIDENCE_PACKET_SCHEMA.to_string(),
        tokmd_version: env!("CARGO_PKG_VERSION").to_string(),
        preset: preset.to_string(),
        base: args.base.clone(),
        head: args.head.clone(),
        paths: paths.clone(),
        status,
        artifacts,
        review_priority,
        warnings,
        errors,
        non_claims: non_claims_for_preset(preset),
        reproduce: match generation {
            Some(settings) => vec![generation_command(args, settings, preset, &cwd)?],
            None => reproduce_commands(
                args,
                preset,
                &paths,
                PacketArtifactPaths {
                    analyze_md: &analyze_md.label,
                    analyze_json: &analyze_json.label,
                    context_md: &context_md.label,
                    syntax_json: syntax_json.as_ref().map(|path| path.label.as_path()),
                },
                &cwd,
            ),
        },
    })
}

#[cfg(feature = "analysis")]
pub(super) fn check_generation_refs(args: &cli::PacketGenerateArgs) -> Result<()> {
    let cwd = std::env::current_dir().context("failed to resolve current directory")?;
    let mut errors = Vec::new();
    validate_refs(&cwd, Some(&args.paths), &args.base, &args.head, &mut errors);
    if !errors.is_empty() {
        bail!("evidence packet failed: {}", errors.join("; "));
    }
    Ok(())
}

#[cfg(feature = "git")]
fn validate_refs(
    cwd: &Path,
    scope: Option<&[PathBuf]>,
    base: &str,
    head: &str,
    errors: &mut Vec<String>,
) {
    if !tokmd_git::git_available() {
        push_unique(errors, "git is not available on PATH");
        return;
    }
    let repo_root = match scope {
        Some(paths) => {
            tokmd_git::__scan::Worktree::from_roots(cwd, paths).map(|tree| tree.repo().to_owned())
        }
        None => tokmd_git::repo_root(cwd),
    };
    let Some(repo_root) = repo_root else {
        push_unique(
            errors,
            "failed to locate git repository for base/head validation",
        );
        return;
    };
    for rev in [base, head] {
        if !tokmd_git::rev_exists(&repo_root, rev) {
            push_unique(errors, &format!("could not resolve ref '{rev}'"));
        }
    }
}

#[cfg(not(feature = "git"))]
fn validate_refs(
    _cwd: &Path,
    _scope: Option<&[PathBuf]>,
    _base: &str,
    _head: &str,
    errors: &mut Vec<String>,
) {
    push_unique(
        errors,
        "base/head validation requires the tokmd git feature",
    );
}

fn require_artifact(label: &str, path: &Artifact, errors: &mut Vec<String>) {
    if !path.source.is_file() {
        push_unique(
            errors,
            &format!(
                "required artifact {label} missing: {}",
                display_path(&path.label)
            ),
        );
    }
}

fn optional_artifact(label: &str, path: &Artifact, warnings: &mut Vec<String>) {
    if !path.source.is_file() {
        push_unique(
            warnings,
            &format!(
                "optional artifact {label} missing: {}",
                display_path(&path.label)
            ),
        );
    }
}

fn read_utf8_text(label: &str, path: &Artifact) -> Result<String, String> {
    let bytes = match std::fs::read(&path.source) {
        Ok(bytes) => bytes,
        Err(err) => {
            return Err(format!(
                "failed to read {label} {}: {err}",
                display_path(&path.label)
            ));
        }
    };
    String::from_utf8(bytes).map_err(|e| encoding_error(label, path, e.as_bytes()))
}

fn encoding_error(label: &str, path: &Artifact, bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return format!(
            "{label} {} appears to be UTF-16LE (PowerShell `>` redirect writes UTF-16 on Windows); \
             prefer tokmd --output-dir / --output, or Out-File -Encoding utf8; \
             see docs/evidence-packet.md#windows-powershell",
            display_path(&path.label)
        );
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return format!(
            "{label} {} appears to be UTF-16BE; tokmd JSON inputs must be UTF-8; \
             see docs/evidence-packet.md#windows-powershell",
            display_path(&path.label)
        );
    }
    format!(
        "{label} {} is not valid UTF-8; on Windows PowerShell, bare `>` redirect writes UTF-16LE — \
             use tokmd --output-dir / --output or Out-File -Encoding utf8; \
             see docs/evidence-packet.md#windows-powershell",
        display_path(&path.label)
    )
}

fn inspect_analyze_json(
    path: &Artifact,
    cwd: &Path,
    expected_preset: &str,
    expected_paths: &[String],
    warnings: &mut Vec<String>,
    errors: &mut Vec<String>,
) {
    let content = match read_utf8_text("analyze_json", path) {
        Ok(content) => content,
        Err(message) => {
            push_unique(errors, &message);
            return;
        }
    };
    let json: Value = match serde_json::from_str(&content) {
        Ok(json) => json,
        Err(err) => {
            push_unique(
                errors,
                &format!(
                    "failed to parse analyze_json {}: {err}",
                    display_path(&path.label)
                ),
            );
            return;
        }
    };

    match json.get("status").and_then(Value::as_str) {
        Some("complete") => {}
        Some("partial") => push_unique(warnings, "analyze.json status is partial"),
        Some(other) => push_unique(
            errors,
            &format!("analyze.json has unsupported status '{other}'"),
        ),
        None => push_unique(errors, "analyze.json is missing status"),
    }

    let actual_preset = json
        .pointer("/args/preset")
        .or_else(|| json.get("preset"))
        .and_then(Value::as_str);
    match actual_preset {
        Some(actual) if actual == expected_preset => {}
        Some(actual) => push_unique(
            errors,
            &format!(
                "analyze.json preset '{actual}' does not match requested preset '{expected_preset}'"
            ),
        ),
        None => push_unique(errors, "analyze.json is missing args.preset"),
    }

    match json.pointer("/source/inputs").and_then(Value::as_array) {
        Some(inputs) => {
            let actual: Vec<String> = inputs
                .iter()
                .filter_map(Value::as_str)
                .map(|label| evidence_input(label, cwd))
                .collect();
            if actual.len() != inputs.len() {
                push_unique(
                    errors,
                    "analyze.json source.inputs contains non-string values",
                );
            } else if actual != expected_paths {
                push_unique(
                    errors,
                    &format!(
                        "analyze.json source.inputs {:?} do not match requested paths {:?}",
                        actual, expected_paths
                    ),
                );
            }
        }
        None => push_unique(errors, "analyze.json is missing source.inputs"),
    }

    match json.get("warnings").and_then(Value::as_array) {
        Some(items) => {
            for item in items {
                match item.as_str() {
                    Some(warning) if !warning.is_empty() => push_unique(warnings, warning),
                    Some(_) => {}
                    None => push_unique(errors, "analyze.json warnings contains non-string values"),
                }
            }
        }
        None => push_unique(errors, "analyze.json is missing warnings"),
    }
}

fn inspect_syntax_json(
    path: &Artifact,
    cwd: &Path,
    expected_paths: &[String],
    artifact_ref: &str,
    warnings: &mut Vec<String>,
    review_priority: &mut Vec<EvidencePacketReviewPriorityItem>,
) {
    let index = match syntax_index::read(path, artifact_ref) {
        Ok(index) => index,
        Err(message) => {
            push_unique(warnings, &message);
            return;
        }
    };
    let json = index.header;
    match json.get("schema").and_then(Value::as_str) {
        Some("tokmd.syntax_receipts.v1") => {}
        Some(other) => push_unique(
            warnings,
            &format!("syntax_json has unsupported schema '{other}'"),
        ),
        None => push_unique(warnings, "syntax_json is missing schema"),
    }

    match json.get("status").and_then(Value::as_str) {
        Some("complete") => {}
        Some("partial") => push_unique(warnings, "syntax_json status is partial"),
        Some("failed") => push_unique(warnings, "syntax_json status is failed"),
        Some(other) => push_unique(
            warnings,
            &format!("syntax_json has unsupported status '{other}'"),
        ),
        None => push_unique(warnings, "syntax_json is missing status"),
    }

    match json.get("paths").and_then(Value::as_array) {
        Some(inputs) => {
            let actual: Vec<String> = inputs
                .iter()
                .filter_map(Value::as_str)
                .map(|label| evidence_input(label, cwd))
                .collect();
            if actual.len() != inputs.len() {
                push_unique(warnings, "syntax_json paths contains non-string values");
            } else if actual != expected_paths {
                push_unique(
                    warnings,
                    &format!(
                        "syntax_json paths {:?} do not match requested paths {:?}",
                        actual, expected_paths
                    ),
                );
            }
        }
        None => push_unique(warnings, "syntax_json is missing paths"),
    }

    match json.get("warnings").and_then(Value::as_array) {
        Some(items) => {
            for item in items {
                match item.as_str() {
                    Some(warning) if !warning.is_empty() => {
                        warnings.push(format!("syntax_json warning: {warning}"))
                    }
                    Some(_) => {}
                    None => warnings.push("syntax_json warnings contains non-string values".into()),
                }
            }
        }
        None => push_unique(warnings, "syntax_json is missing warnings"),
    }

    match json.get("errors").and_then(Value::as_array) {
        Some(items) => {
            for item in items {
                match item.as_str() {
                    Some(error) if !error.is_empty() => {
                        warnings.push(format!("syntax_json error: {error}"))
                    }
                    Some(_) => {}
                    None => warnings.push("syntax_json errors contains non-string values".into()),
                }
            }
        }
        None => push_unique(warnings, "syntax_json is missing errors"),
    }

    if let Some(rows) = index.rows {
        warnings.extend(rows.warnings);
        review_priority.extend(rows.priority);
    } else {
        warnings.push("syntax_json is missing receipts".into());
    }
    // A tree can have thousands of advisory files. Deduplicate once in
    // first-seen order to avoid a linear scan per message.
    let mut seen = std::collections::BTreeSet::new();
    warnings.retain(|warning| seen.insert(warning.clone()));
}

fn collect_receipt_priority(
    receipt: &Value,
    receipt_index: usize,
    artifact_ref: &str,
    warnings: &mut Vec<String>,
    review_priority: &mut Vec<EvidencePacketReviewPriorityItem>,
) {
    let Some(path) = receipt.get("path").and_then(Value::as_str) else {
        warnings.push(format!(
            "syntax_json receipt {receipt_index} is missing path"
        ));
        return;
    };
    let Some(signals) = receipt.get("review_signals").and_then(Value::as_array) else {
        warnings.push(format!(
            "syntax_json receipt {receipt_index} is missing review_signals"
        ));
        return;
    };

    for (signal_index, signal) in signals.iter().enumerate() {
        let Some(category) =
            syntax_signal_string(signal, "category", receipt_index, signal_index, warnings)
        else {
            continue;
        };
        let Some(severity) =
            syntax_signal_string(signal, "severity", receipt_index, signal_index, warnings)
        else {
            continue;
        };
        let Some(kind) =
            syntax_signal_string(signal, "kind", receipt_index, signal_index, warnings)
        else {
            continue;
        };
        let Some(reason) =
            syntax_signal_string(signal, "reason", receipt_index, signal_index, warnings)
        else {
            continue;
        };
        let Some(evidence) =
            syntax_signal_string(signal, "evidence", receipt_index, signal_index, warnings)
        else {
            continue;
        };
        let Some(score) = syntax_signal_score(signal, receipt_index, signal_index, warnings) else {
            continue;
        };

        review_priority.push(EvidencePacketReviewPriorityItem {
            rank: 0,
            path: normalize_manifest_path(path),
            category,
            severity,
            score,
            kind,
            reason,
            evidence,
            refs: vec![format!(
                "{artifact_ref}#/receipts/{receipt_index}/review_signals/{signal_index}"
            )],
        });
    }
}

fn syntax_signal_string(
    signal: &Value,
    field: &str,
    receipt_index: usize,
    signal_index: usize,
    warnings: &mut Vec<String>,
) -> Option<String> {
    match signal.get(field).and_then(Value::as_str) {
        Some(value) if !value.is_empty() => Some(value.to_string()),
        Some(_) => {
            warnings.push(format!(
                    "syntax_json receipt {receipt_index} review_signals {signal_index} has empty {field}"
                ));
            None
        }
        None => {
            warnings.push(format!(
                    "syntax_json receipt {receipt_index} review_signals {signal_index} is missing {field}"
                ));
            None
        }
    }
}

fn syntax_signal_score(
    signal: &Value,
    receipt_index: usize,
    signal_index: usize,
    warnings: &mut Vec<String>,
) -> Option<u32> {
    let Some(score) = signal.get("score").and_then(Value::as_u64) else {
        warnings.push(format!(
            "syntax_json receipt {receipt_index} review_signals {signal_index} is missing score"
        ));
        return None;
    };
    Some(u32::try_from(score).unwrap_or(u32::MAX))
}

fn rank_review_priority(
    mut items: Vec<EvidencePacketReviewPriorityItem>,
) -> Vec<EvidencePacketReviewPriorityItem> {
    items.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| severity_rank(&a.severity).cmp(&severity_rank(&b.severity)))
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.category.cmp(&b.category))
            .then_with(|| a.kind.cmp(&b.kind))
            .then_with(|| a.evidence.cmp(&b.evidence))
    });
    items.truncate(MAX_REVIEW_PRIORITY_ITEMS);
    for (index, item) in items.iter_mut().enumerate() {
        item.rank = u32::try_from(index + 1).unwrap_or(u32::MAX);
    }
    items
}

fn severity_rank(severity: &str) -> u8 {
    match severity {
        "high" => 0,
        "medium" => 1,
        "low" => 2,
        _ => 3,
    }
}

fn write_manifest(path: &Path, manifest: &EvidencePacketManifest) -> Result<()> {
    let mut json = serde_json::to_string_pretty(manifest)?;
    json.push('\n');
    crate::bundle_generation::write_file(path, json.as_bytes())
        .with_context(|| format!("failed to write {}", path.display()))
}

fn preset_to_string(preset: cli::AnalysisPreset) -> &'static str {
    match preset {
        cli::AnalysisPreset::Receipt => "receipt",
        cli::AnalysisPreset::Estimate => "estimate",
        cli::AnalysisPreset::BunUb => "bun-ub",
        cli::AnalysisPreset::Health => "health",
        cli::AnalysisPreset::Risk => "risk",
        cli::AnalysisPreset::Supply => "supply",
        cli::AnalysisPreset::Architecture => "architecture",
        cli::AnalysisPreset::Topics => "topics",
        cli::AnalysisPreset::Security => "security",
        cli::AnalysisPreset::Identity => "identity",
        cli::AnalysisPreset::Git => "git",
        cli::AnalysisPreset::Deep => "deep",
        cli::AnalysisPreset::Fun => "fun",
    }
}

fn non_claims_for_preset(preset: &str) -> Vec<String> {
    if preset == "bun-ub" {
        vec![
            "bun-ub packages review evidence; it does not prove UB exists or is absent".to_string(),
        ]
    } else {
        vec![
            "tokmd evidence packets package scoped review evidence; they do not prove safety, correctness, or merge readiness"
                .to_string(),
        ]
    }
}

/// Replaying the generator keeps analysis, context and syntax on the same
/// selection. Standalone analyze --output-dir writes different filenames.
fn generation_command(
    args: &cli::EvidencePacketArgs,
    settings: GenerationSettings<'_>,
    preset: &str,
    cwd: &Path,
) -> Result<String> {
    // Keep each path and repeated exclusion a single literal POSIX shell word.
    fn word(value: &str) -> String {
        if !value.is_empty()
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_@%+=:,./-".contains(&b))
        {
            value.to_owned()
        } else {
            format!("'{}'", value.replace('\'', "'\\''"))
        }
    }

    let GenerationSettings { global, profile } = settings;
    let out = args.output.parent().unwrap_or_else(|| Path::new("."));
    let syntax = if args.syntax_json.is_some() {
        "--syntax"
    } else {
        "--no-syntax"
    };
    let config = match global.config {
        cli::ConfigMode::Auto => "auto",
        cli::ConfigMode::None => "none",
    };
    let mut command = format!(
        "tokmd packet generate --preset {preset} --base={} --head={} \
         --output-dir={} --context-budget={} {syntax} --config={config}",
        word(&args.base),
        word(&args.head),
        word(&scope_label(out, cwd)?),
        word(&args.context_budget),
    );
    if let Some(name) = profile {
        command.push_str(" --profile=");
        command.push_str(&word(name));
    }
    for (enabled, option) in [
        (global.hidden, "--hidden"),
        (global.no_ignore, "--no-ignore"),
        (global.no_ignore_parent, "--no-ignore-parent"),
        (global.no_ignore_dot, "--no-ignore-dot"),
        (global.no_ignore_vcs, "--no-ignore-vcs"),
        (
            global.treat_doc_strings_as_comments,
            "--treat-doc-strings-as-comments",
        ),
        (global.no_progress, "--no-progress"),
    ] {
        if enabled {
            command.push(' ');
            command.push_str(option);
        }
    }
    for pattern in &global.excluded {
        command.push_str(" --exclude=");
        command.push_str(&word(pattern));
    }
    command.push_str(" --");
    // Portable labels identify the packet scope. Analysis also measures
    // path depth, so replay the actual CLI operands, including any roots.
    for path in &args.paths {
        command.push(' ');
        command.push_str(&word(tokmd_io_port::validate_source_path(path)?));
    }
    Ok(command)
}

fn reproduce_commands(
    args: &cli::EvidencePacketArgs,
    preset: &str,
    paths: &[String],
    artifact_paths: PacketArtifactPaths<'_>,
    cwd: &Path,
) -> Vec<String> {
    let joined_paths = paths
        .iter()
        .map(|path| quote_arg(path))
        .collect::<Vec<_>>()
        .join(" ");
    let manifest_output = manifest_path(&args.output, cwd);
    let mut packet_command = format!(
        "tokmd evidence-packet --preset {preset} --base {} --head {} --output {} --context-budget {}",
        quote_arg(&args.base),
        quote_arg(&args.head),
        quote_arg(&manifest_output),
        quote_arg(&args.context_budget),
    );
    if args.analyze_md.is_some() {
        packet_command.push_str(&format!(
            " --analyze-md {}",
            quote_arg(&manifest_path(artifact_paths.analyze_md, cwd))
        ));
    }
    if args.analyze_json.is_some() {
        packet_command.push_str(&format!(
            " --analyze-json {}",
            quote_arg(&manifest_path(artifact_paths.analyze_json, cwd))
        ));
    }
    if args.context_md.is_some() {
        packet_command.push_str(&format!(
            " --context-md {}",
            quote_arg(&manifest_path(artifact_paths.context_md, cwd))
        ));
    }
    if let Some(path) = artifact_paths.syntax_json
        && args.syntax_json.is_some()
    {
        packet_command.push_str(&format!(
            " --syntax-json {}",
            quote_arg(&manifest_path(path, cwd))
        ));
    }
    packet_command.push(' ');
    packet_command.push_str(&joined_paths);

    let sensor_dir = manifest_path(
        artifact_paths
            .analyze_json
            .parent()
            .unwrap_or_else(|| Path::new(".")),
        cwd,
    );
    let mut commands = vec![
        format!(
            "tokmd analyze --preset {preset} --format md --effort-base-ref {} --effort-head-ref {} --no-progress --output-dir {} {joined_paths}",
            quote_arg(&args.base),
            quote_arg(&args.head),
            quote_arg(&sensor_dir),
        ),
        format!(
            "tokmd analyze --preset {preset} --format json --effort-base-ref {} --effort-head-ref {} --no-progress --output-dir {} {joined_paths}",
            quote_arg(&args.base),
            quote_arg(&args.head),
            quote_arg(&sensor_dir),
        ),
        format!(
            "tokmd context --budget {} --output {} {joined_paths}",
            quote_arg(&args.context_budget),
            quote_arg(&manifest_path(artifact_paths.context_md, cwd)),
        ),
    ];
    if let Some(path) = artifact_paths.syntax_json {
        commands.push(format!(
            "tokmd syntax --no-progress {joined_paths} > {}",
            quote_arg(&manifest_path(path, cwd)),
        ));
    }
    commands.push(packet_command);
    commands
}

// External evidence may contain absolute inputs. Compare both sides in
// the same caller-relative namespace, without resolving aliases or "..".
fn evidence_input(label: &str, cwd: &Path) -> String {
    if label.is_empty() {
        return String::new();
    }
    scope_label(Path::new(label), cwd).unwrap_or_else(|_| normalize_manifest_path(label))
}

fn normalize_manifest_path(path: &str) -> String {
    #[cfg(windows)]
    let path = tokmd_scan::normalize_slashes(path);
    path.trim_start_matches("./").to_owned()
}

fn manifest_path(path: &Path, cwd: &Path) -> String {
    scope_label(path, cwd).unwrap_or_else(|_| display_path(path))
}

fn display_path(path: &Path) -> String {
    normalize_manifest_path(&path.display().to_string())
}

fn quote_arg(value: &str) -> String {
    if value.is_empty()
        || value.chars().any(|ch| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '"' | '\'' | '$' | '`' | '&' | '|' | '<' | '>' | ';' | '(' | ')'
                )
        })
    {
        format!("\"{}\"", value.replace('"', "\\\""))
    } else {
        value.to_string()
    }
}

fn push_unique(values: &mut Vec<String>, value: &str) {
    if values.iter().all(|existing| existing != value) {
        values.push(value.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_arg_leaves_simple_paths_unquoted() {
        assert_eq!(quote_arg("src/runtime/api"), "src/runtime/api");
    }

    #[test]
    fn quote_arg_quotes_whitespace() {
        assert_eq!(quote_arg("src/runtime api"), "\"src/runtime api\"");
    }

    #[test]
    fn normalize_manifest_path_respects_the_host_separator() {
        let path = r".\src\runtime\api";
        #[cfg(windows)]
        assert_eq!(normalize_manifest_path(path), "src/runtime/api");
        #[cfg(unix)]
        assert_eq!(normalize_manifest_path(path), path);
        assert_eq!(
            normalize_manifest_path("./src/runtime/api"),
            "src/runtime/api"
        );
    }

    #[test]
    fn read_utf8_text_rejects_utf16le_bom() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let artifact = Artifact::new(dir.path(), None, None, "analyze.json");
        std::fs::write(&artifact.source, [0xFF_u8, 0xFE, b'{', b'}'])?;
        let err = read_utf8_text("analyze_json", &artifact)
            .err()
            .context("accepted UTF-16")?;
        assert!(err.contains("UTF-16LE"));
        assert!(err.contains("PowerShell"));
        Ok(())
    }

    #[test]
    fn read_utf8_text_accepts_utf8_json() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let artifact = Artifact::new(dir.path(), None, None, "analyze.json");
        std::fs::write(&artifact.source, r#"{"status":"complete"}"#)?;
        let text = read_utf8_text("analyze_json", &artifact).map_err(anyhow::Error::msg)?;
        assert!(text.contains("complete"));
        Ok(())
    }

    #[cfg(feature = "analysis")]
    #[test]
    fn failed_staged_validation_does_not_replace_the_prior_index() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out = dir.path();
        let index = out.join("manifest.json");
        std::fs::write(&index, "previous index")?;
        let args = cli::EvidencePacketArgs {
            preset: cli::AnalysisPreset::Health,
            base: "main".to_string(),
            head: "HEAD".to_string(),
            output: index.clone(),
            analyze_md: None,
            analyze_json: None,
            context_md: None,
            syntax_json: None,
            context_budget: "20000".to_string(),
            paths: vec![".".into()],
        };
        let generation = crate::bundle_generation::Generation::begin(out, true)?;
        for name in ["analyze.md", "context.md", "analyze.json"] {
            std::fs::write(generation.path().join(name), "broken")?;
        }
        let error = stage_manifest(&args, generation.path(), &cli::GlobalArgs::default(), None)
            .err()
            .context("accepted invalid JSON")?;
        assert!(error.to_string().contains("failed to parse analyze_json"));
        assert!(!generation.path().join("manifest.json").try_exists()?);
        drop(generation);
        assert_eq!(std::fs::read_to_string(&index)?, "previous index");
        assert_eq!(std::fs::read_dir(out)?.count(), 1);
        Ok(())
    }
}
