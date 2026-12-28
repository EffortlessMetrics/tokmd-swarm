//! # tokmd
//!
//! **Tier 5 (CLI Binary)**
//!
//! This is the entry point for the `tokmd` command-line application.
//! It orchestrates all other crates to perform the requested actions.
//!
//! ## What belongs here
//! * Command line argument parsing
//! * Configuration loading and profile resolution
//! * Command dispatch to appropriate handlers
//! * Error handling and exit codes
//!
//! ## What does NOT belong here
//! * Business logic (belongs in lower-tier crates)
//! * Duplicated functionality from other crates
//! * Complex computation (delegate to appropriate crates)
//!
//! This crate should contain minimal business logic.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::print_stderr))]
#![deny(clippy::print_stdout, unused_must_use, clippy::let_underscore_must_use)]

#[cfg(feature = "analysis")]
mod analysis_explain;
#[cfg(feature = "analysis")]
mod analysis_utils;
mod bundle_generation;
pub mod cli;
mod commands;
pub mod config;
mod context_pack;
mod error_hints;
#[cfg(feature = "analysis")]
mod export_bundle;
mod git_support;
#[cfg(feature = "ui")]
mod interactive;
mod progress;
mod receipt_input;
mod stdout;
mod tool_schema;

use crate::cli::Cli;
use anyhow::Result;
use clap::Parser;

pub use config::{
    ConfigContext, ResolvedConfig, resolve_config, resolve_export, resolve_export_with_config,
    resolve_lang, resolve_lang_with_config, resolve_module, resolve_module_with_config,
    resolve_profile,
};

pub fn run() -> Result<()> {
    // Clap's default exit path intentionally discards print failures.
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) if err.use_stderr() => err.exit(),
        Err(err) => return stdout::emit("help or version", |_| Ok(err.print()?)),
    };
    let config::LoadedConfig {
        context: config_ctx,
        legacy_failure,
    } = config::load_config_checked()?;
    let profile_name = config::checked_profile_name(cli.profile.as_ref())?;
    let resolved = config::resolve_config(&config_ctx, profile_name.as_deref());
    if cli.show_config {
        let source = match (cli.profile.as_ref(), profile_name.as_ref()) {
            (Some(_), Some(_)) => config::explain::ProfileSource::Cli,
            (None, Some(_)) => config::explain::ProfileSource::Env,
            _ => config::explain::ProfileSource::None,
        };
        return config::explain::print_config_report_with_failure(
            &config_ctx,
            profile_name.as_deref(),
            source,
            &resolved,
            legacy_failure.as_ref(),
        );
    }
    let legacy_failure =
        config::check_selected_profile(&config_ctx, profile_name.as_deref(), legacy_failure)?;
    commands::dispatch(cli, &resolved, &config_ctx, legacy_failure)
}

/// Diagnostic writes are best effort. A closed stderr must not turn a
/// successful file write into a panic or mask a failed stdout write.
fn diagnostic(message: std::fmt::Arguments<'_>) {
    use std::io::Write;

    writeln!(std::io::stderr().lock(), "{message}").unwrap_or_default();
}

pub fn format_error(err: &anyhow::Error) -> String {
    error_hints::format(err)
}

/// Return the process exit code for a CLI error.
pub fn exit_code(err: &anyhow::Error) -> i32 {
    if err.downcast_ref::<commands::UsageError>().is_some()
        || err.downcast_ref::<config::UnknownProfile>().is_some()
        || err
            .downcast_ref::<error_hints::InvalidConfigValue>()
            .is_some()
    {
        2
    } else {
        1
    }
}
