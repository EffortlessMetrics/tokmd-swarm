//! # tokmd-analysis
//!
//! **Tier 3 (Orchestration)**
//!
//! Analysis logic and optional enrichers for tokmd receipts. Computes derived
//! metrics and orchestrates optional analysis modules based on presets.
//!
//! ## What belongs here
//! * Analysis orchestration and module coordination
//! * Derived metric computation
//! * Preset-based feature inclusion
//! * Enricher orchestration and adapters (delegated to owner modules)
//!
//! ## What does NOT belong here
//! * Output formatting (use tokmd-format::analysis)
//! * CLI argument parsing
//! * File modification

mod analysis;
#[cfg(all(feature = "content", feature = "walk"))]
mod api_surface;
#[cfg(feature = "archetype")]
mod archetype;
#[cfg(feature = "walk")]
mod assets;
#[cfg(feature = "ast")]
pub mod ast;
mod cocomo81_core;
#[cfg(all(feature = "content", feature = "walk"))]
mod complexity;
#[cfg(feature = "content")]
mod content;
mod derived;
#[cfg(feature = "effort")]
mod effort;
#[cfg(all(feature = "content", feature = "walk"))]
mod entropy;
#[cfg(feature = "git")]
mod fingerprint;
#[cfg(feature = "fun")]
mod fun;
#[cfg(feature = "git")]
mod git;
mod grid;
#[cfg(all(feature = "halstead", feature = "content", feature = "walk"))]
mod halstead;
#[cfg(feature = "content")]
mod imports;
pub mod io_cache;
pub mod io_trace;
#[cfg(all(feature = "content", feature = "walk"))]
mod license;
#[cfg(all(feature = "content", feature = "walk"))]
mod maintainability;
#[cfg(feature = "content")]
mod near_dup;
pub mod source_complexity;
#[cfg(feature = "topics")]
mod topics;
mod util;

pub use analysis::{AnalysisContext, AnalysisPreset, AnalysisRequest, ImportGranularity, analyze};

/// Internal support for the matching tokmd CLI.
#[doc(hidden)]
pub mod __cli {
    pub use crate::analysis::{
        SavedInputs, ScanRoots, analyze_redacted_inventory, analyze_redacted_selection,
    };

    /// Preserve the inventory for all presets, retaining paths only if used.
    pub fn file_limit(preset: crate::AnalysisPreset, max_files: Option<usize>) -> Option<usize> {
        if cfg!(feature = "walk") && crate::preset_plan_for(preset).needs_files() {
            max_files
        } else {
            Some(0)
        }
    }
}

/// Internal support for receipt producers that still have the original scan roots.
#[doc(hidden)]
pub mod __scan {
    pub use crate::analysis::{
        analyze_materialized, analyze_saved, analyze_scanned, analyze_unbound,
    };
}

pub use derived::{build_tree, derive_report};
#[cfg(feature = "effort")]
pub use effort::{EffortLayer, EffortModelKind, EffortRequest};
pub use grid::{
    DisabledFeature, PRESET_GRID, PRESET_KINDS, PresetKind, PresetPlan, preset_plan_for,
    preset_plan_for_name,
};
pub use tokmd_analysis_types::AnalysisLimits;
pub use tokmd_analysis_types::NearDupScope;
pub use util::normalize_root;

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
pub mod readme_doctests {}
