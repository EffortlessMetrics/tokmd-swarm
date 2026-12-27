use std::path::{Path, PathBuf};

use anyhow::Result;
use tokmd_analysis_types::{AnalysisArgsMeta, AnalysisReceipt, AnalysisSource, NearDupScope};
use tokmd_types::{ExportData, ScanStatus, ToolInfo};

#[cfg(feature = "effort")]
use crate::effort::EffortRequest;
use crate::grid::{PresetKind, PresetPlan, preset_plan_for};
use crate::util::now_ms;

mod enrichers;
mod files;
mod inventory;
#[cfg(feature = "git")]
mod scan;
mod scan_roots;
#[cfg(any(feature = "walk", feature = "content"))]
pub(crate) use files::file_label;
pub(crate) use inventory::Inventory;
pub use saved::SavedInputs;
#[cfg(feature = "git")]
pub(crate) use scan::Scan;
pub use scan_roots::ScanRoots;
mod outputs;
mod redaction;
mod saved;
mod setup;

use outputs::AnalysisOutputs;
pub use redaction::{analyze_redacted_inventory, analyze_redacted_selection};

/// Canonical preset enum for analysis orchestration.
pub type AnalysisPreset = PresetKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportGranularity {
    Module,
    File,
}

#[derive(Debug, Clone)]
pub struct AnalysisContext {
    pub export: ExportData,
    pub root: PathBuf,
    pub source: AnalysisSource,
}

#[derive(Debug, Clone)]
pub struct AnalysisRequest {
    pub preset: AnalysisPreset,
    pub args: AnalysisArgsMeta,
    pub limits: tokmd_analysis_types::AnalysisLimits,
    #[cfg(feature = "effort")]
    pub effort: Option<EffortRequest>,
    pub window_tokens: Option<usize>,
    pub git: Option<bool>,
    pub import_granularity: ImportGranularity,
    pub detail_functions: bool,
    /// Enable near-duplicate detection.
    pub near_dup: bool,
    /// Near-duplicate similarity threshold (0.0–1.0).
    pub near_dup_threshold: f64,
    /// Maximum files to analyze for near-duplicates.
    pub near_dup_max_files: usize,
    /// Near-duplicate comparison scope.
    pub near_dup_scope: NearDupScope,
    /// Maximum near-duplicate pairs to emit (truncation guardrail).
    pub near_dup_max_pairs: Option<usize>,
    /// Glob patterns to exclude from near-duplicate analysis.
    pub near_dup_exclude: Vec<String>,
}

fn preset_plan(preset: AnalysisPreset) -> PresetPlan {
    preset_plan_for(preset)
}

/// Analyze an existing inventory. Its metadata may describe a previous scan.
pub fn analyze(ctx: AnalysisContext, req: AnalysisRequest) -> Result<AnalysisReceipt> {
    analyze_input(ctx, req, Input::Discover)
}

/// A legacy CLI file records labels but no worktree identity. A current
/// directory or a directory containing a copy cannot prove its origin.
pub fn analyze_unbound(ctx: AnalysisContext, req: AnalysisRequest) -> Result<AnalysisReceipt> {
    analyze_saved(ctx, req, true, &[])
}

/// Saved labels can only identify local files when the exporter retained
/// the original names. Neither case can establish Git worktree identity.
/// `inputs` are the recorded paths of the original scan.
pub fn analyze_saved(
    ctx: AnalysisContext,
    req: AnalysisRequest,
    original_paths: bool,
    inputs: &[PathBuf],
) -> Result<AnalysisReceipt> {
    analyze_input(
        ctx,
        req,
        Input::Unbound {
            original_paths,
            inputs,
        },
    )
}

enum Input<'a> {
    Discover,
    Unbound {
        original_paths: bool,
        inputs: &'a [PathBuf],
    },
    Scanned(&'a tokmd_scan::__cli::AnalysisSelection, Option<&'a Path>),
    Materialized(&'a tokmd_scan::__cli::MaterializedFiles),
}

/// Analyze the receipt of a live scan with its original caller roots. The
/// `.gitattributes` for effort come from the context root unless a caller that
/// can scan a repository outside its working directory names another folder.
pub fn analyze_scanned(
    ctx: AnalysisContext,
    req: AnalysisRequest,
    selection: &tokmd_scan::__cli::AnalysisSelection,
    attributes_root: Option<&Path>,
) -> Result<AnalysisReceipt> {
    analyze_input(ctx, req, Input::Scanned(selection, attributes_root))
}

/// An explicit in-memory inventory supplies file contents but has no worktree.
/// In particular the temp directory's parent must never supply Git history.
pub fn analyze_materialized(
    mut ctx: AnalysisContext,
    req: AnalysisRequest,
    files: &tokmd_scan::__cli::MaterializedFiles,
) -> Result<AnalysisReceipt> {
    ctx.root.clear();
    analyze_input(ctx, req, Input::Materialized(files))
}

fn analyze_input(
    ctx: AnalysisContext,
    req: AnalysisRequest,
    input: Input<'_>,
) -> Result<AnalysisReceipt> {
    let mut warnings = Vec::new();
    let analysis_roots =
        matches!(input, Input::Discover).then(|| files::analysis_roots(&ctx.source));
    let plan = preset_plan(req.preset);
    let include_git = req.git.unwrap_or(plan.git);
    let (scanned, attributes_root) = match input {
        Input::Scanned(live, attributes_root) => (Some(live), attributes_root),
        _ => (None, None),
    };
    let replay;
    let live = scanned.map(|scan| (ctx.root.as_path(), scan.inputs(), scan.sources()));
    let mut inventory = Inventory::new(&ctx.root, &ctx.export, live);
    #[cfg(feature = "effort")]
    if let Some(root) = attributes_root {
        inventory.attributes_root = root;
    }
    #[cfg(not(feature = "effort"))]
    let _ = attributes_root;
    if let Input::Unbound { inputs, .. } = input {
        inventory.roots = ScanRoots::new(inputs, None);
        if inventory.roots.has_ambiguous_parent(&ctx.export.rows) {
            warnings.push("saved export has ambiguous scan roots. Test density uses the saved labels. Analyze the original paths or export them separately".to_string());
        }
    }
    let mut derived = setup::build_derived(&inventory, &req);
    let source = setup::source_with_signature(ctx.source, derived.integrity.hash.clone());
    #[cfg(feature = "git")]
    if matches!(input, Input::Unbound { .. }) {
        inventory.disable_unbound_history();
    }
    let has_host_root = files::has_host_root(inventory.root);
    // File reads and history can have different roots. A live scan kept
    // caller paths. SDK files live under a private temporary directory.
    let (file_root, selected) = match input {
        Input::Scanned(scan, _) => (Path::new("."), Some(scan.files())),
        Input::Materialized(files) => (
            files.root().unwrap_or(ctx.root.as_path()),
            Some(files.paths()),
        ),
        _ => (ctx.root.as_path(), None),
    };
    let discovered;
    let (file_slice, file_export, near_export) = match input {
        Input::Unbound {
            original_paths,
            inputs,
        } => {
            replay = saved::select(
                inventory.root,
                &ctx.export,
                original_paths.then(|| SavedInputs::new(inputs)),
                &plan,
                &req,
                &mut warnings,
            );
            #[cfg(feature = "effort")]
            {
                inventory.saved_files = Some(replay.as_ref().map_or(&[], |saved| {
                    saved.marker_files.as_deref().unwrap_or(&saved.files)
                }));
            }
            match replay.as_ref().filter(|saved| !saved.files.is_empty()) {
                Some(saved) => (
                    Some(saved.files.as_slice()),
                    saved.inventory.as_ref(),
                    Some(saved.candidates.as_ref().unwrap_or(&saved.inventory)),
                ),
                None => (None, &ctx.export, None),
            }
        }
        _ => {
            discovered = files::collect_required_files(
                file_root,
                analysis_roots.as_deref().unwrap_or_default(),
                &plan,
                req.limits.max_files,
                selected,
                &mut warnings,
            );
            (discovered.as_deref(), &ctx.export, Some(&ctx.export))
        }
    };
    // Some enrichers still join by labels that treat either slash as a separator.
    // Supply's native asset and lockfile rows can carry a literal Unix backslash.
    #[cfg(all(unix, feature = "effort"))]
    let effort_requested = req.effort.is_some();
    #[cfg(all(unix, not(feature = "effort")))]
    let effort_requested = false;
    #[cfg(unix)]
    {
        // File-backed legacy joins require content support and a successful walk.
        let joined_files = file_slice.filter(|list| {
            cfg!(feature = "content") && !list.is_empty() && req.preset != AnalysisPreset::Supply
        });
        if effort_requested
            || (cfg!(feature = "archetype") && plan.archetype)
            || joined_files.is_some()
        {
            files::check_enricher_paths(&ctx.export, joined_files)?;
        }
    }

    let mut outputs = AnalysisOutputs::default();
    enrichers::inventory::run(
        file_root,
        file_slice,
        scanned.is_some(),
        &plan,
        &mut outputs,
        &mut warnings,
    );
    enrichers::content::run(
        enrichers::content::ContentInput {
            root: file_root,
            export: file_export,
            near_export,
            sources: scanned.map(|scan| scan.sources()),
            files: file_slice,
            plan: &plan,
            req: &req,
            has_host_root: files::has_host_root(file_root),
        },
        &mut derived,
        &mut outputs,
        &mut warnings,
    );
    enrichers::git::run(
        enrichers::git::GitInput {
            inventory: &inventory,
            plan: &plan,
            include_git,
            max_commits: req.limits.max_commits,
            max_commit_files: req.limits.max_commit_files,
            has_host_root,
        },
        &mut outputs,
        &mut warnings,
    )?;
    enrichers::semantic::run(
        inventory.export,
        &derived,
        &plan,
        &mut outputs,
        &mut warnings,
    );
    enrichers::code_quality::run(
        enrichers::code_quality::CodeQualityInput {
            root: file_root,
            selection: scanned,
            export: file_export,
            files: file_slice,
            plan: &plan,
            limits: &req.limits,
            detail_functions: req.detail_functions,
        },
        &mut outputs,
        &mut warnings,
    );

    #[cfg(feature = "effort")]
    let effort = enrichers::effort::run(
        &inventory,
        &derived,
        &outputs,
        req.effort.as_ref(),
        &mut warnings,
    );
    #[cfg(not(feature = "effort"))]
    let effort: Option<tokmd_analysis_types::EffortEstimateReport> = None;
    // History and effort share one join, so report its gaps only once.
    #[cfg(feature = "git")]
    warnings.extend(inventory.unmapped_warning());

    Ok(receipt(
        source, req.args, derived, outputs, effort, warnings,
    ))
}

fn receipt(
    source: AnalysisSource,
    args: AnalysisArgsMeta,
    derived: tokmd_analysis_types::DerivedReport,
    outputs: AnalysisOutputs,
    effort: Option<tokmd_analysis_types::EffortEstimateReport>,
    warnings: Vec<String>,
) -> AnalysisReceipt {
    let status = if warnings.is_empty() {
        ScanStatus::Complete
    } else {
        ScanStatus::Partial
    };

    AnalysisReceipt {
        schema_version: tokmd_analysis_types::ANALYSIS_SCHEMA_VERSION,
        generated_at_ms: now_ms(),
        tool: ToolInfo::current(),
        mode: "analysis".to_string(),
        status,
        warnings,
        source,
        args,
        archetype: outputs.archetype,
        topics: outputs.topics,
        entropy: outputs.entropy,
        predictive_churn: outputs.churn,
        corporate_fingerprint: outputs.fingerprint,
        license: outputs.license,
        derived: Some(derived),
        assets: outputs.assets,
        deps: outputs.deps,
        git: outputs.git,
        imports: outputs.imports,
        dup: outputs.dup,
        complexity: outputs.complexity,
        api_surface: outputs.api_surface,
        effort,
        fun: outputs.fun,
    }
}
