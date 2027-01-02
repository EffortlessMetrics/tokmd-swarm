#[cfg(feature = "analysis")]
pub(crate) mod analyze;
#[cfg(feature = "analysis")]
pub(crate) mod badge;
#[cfg(feature = "analysis")]
pub(crate) mod baseline;
pub(crate) mod check_ignore;
pub(crate) mod cockpit;
pub(crate) mod completions;
pub(crate) mod context;
pub(crate) mod diff;
pub(crate) mod evidence_packet;
pub(crate) mod export;
#[cfg(feature = "analysis")]
pub(crate) mod gate;
pub(crate) mod handoff;
pub(crate) mod init;
pub(crate) mod lang;
pub(crate) mod module;
#[cfg(feature = "analysis")]
pub(crate) mod packet;
#[cfg(feature = "analysis")]
pub(crate) mod render;
#[cfg(feature = "analysis")]
pub(crate) mod run;
mod scope;
pub(crate) mod sensor;
#[cfg(feature = "ast")]
pub(crate) mod syntax;
pub(crate) mod tools;

use crate::cli;
use anyhow::{Error, Result};
use clap::ValueEnum;

use crate::config::{self, ConfigContext, ResolvedConfig};

#[derive(Debug)]
pub(crate) struct UsageError(String);

impl UsageError {
    /// Mark a usage error without discarding its typed causes.
    #[cfg(any(feature = "analysis", test))]
    pub(crate) fn context(error: Error, message: &'static str) -> Error {
        error.context(Self(message.to_string()))
    }
}

impl std::fmt::Display for UsageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

/// Validate the winning profile value only when the CLI did not override it.
fn validate_table_profile_format(
    command: &str,
    cli_format: Option<cli::TableFormat>,
    resolved: &ResolvedConfig,
    toml_path: Option<&std::path::Path>,
) -> Result<()> {
    if cli_format.is_none()
        && let Some(value) = resolved.format()
        && cli::TableFormat::from_str(value, true).is_err()
    {
        let source = if resolved
            .toml_view
            .and_then(|view| view.format.as_deref())
            .is_some()
        {
            toml_path.map_or_else(
                || "the selected TOML view".to_string(),
                |path| format!("the selected TOML config {}", path.display()),
            )
        } else {
            "the selected profile".to_string()
        };
        return Err(Error::new(crate::error_hints::InvalidConfigValue(format!(
            "Invalid {command} format {value:?} in {source}; expected md, tsv, json. Fix the selected profile or pass --format json."
        ))));
    }
    Ok(())
}

/// Settle the redaction mode before a command scans or writes file paths.
/// `--redact` supersedes the configuration. Otherwise, an unusable request
/// must stop the command, because ignoring it would write real paths.
fn effective_redact(
    cli_redact: Option<cli::RedactMode>,
    resolved: &ResolvedConfig,
    profile_name: Option<&str>,
    toml_path: Option<&std::path::Path>,
    legacy_failure: Option<Error>,
) -> Result<Option<cli::RedactMode>> {
    if cli_redact.is_some() {
        return Ok(cli_redact);
    }
    let Some(value) = resolved.redact() else {
        // The unreadable legacy profile is the last place that can set a mode.
        return match legacy_failure {
            Some(failure) => Err(failure.context(crate::error_hints::InvalidConfigValue(
                "Cannot determine the redaction mode of the selected profile. Repair the legacy JSON configuration, set redact in the TOML view or pass --redact.".to_string(),
            ))),
            None => Ok(None),
        };
    };
    if let Ok(mode) = cli::RedactMode::from_str(value, true) {
        return Ok(Some(mode));
    }
    let view_sets_redact = resolved.toml_view.is_some_and(|view| view.redact.is_some());
    let key = match profile_name {
        Some(name) if view_sets_redact => format!("view.{name}.redact"),
        _ => "export.redact".to_string(),
    };
    let source = toml_path.map_or_else(
        || "the TOML config".to_string(),
        |path| path.display().to_string(),
    );
    Err(Error::new(crate::error_hints::InvalidConfigValue(format!(
        "Invalid {key} value {value:?} in {source}; expected none, paths, all. Fix the configuration or pass --redact."
    ))))
}

fn reject_implicit_lang_options_with_subcommand(cli: &cli::Cli) -> Result<()> {
    if cli.command.is_some()
        && (cli.lang.format.is_some()
            || cli.lang.top.is_some()
            || cli.lang.files
            || cli.lang.children.is_some())
    {
        return Err(Error::new(UsageError(
            "default `lang` options cannot appear before a subcommand; move them after the command (for example, `tokmd module --format json`)".to_string(),
        )));
    }
    Ok(())
}

pub(crate) fn dispatch(
    cli: cli::Cli,
    resolved: &ResolvedConfig,
    context: &ConfigContext,
    legacy_failure: Option<Error>,
) -> Result<()> {
    reject_implicit_lang_options_with_subcommand(&cli)?;
    let explicit_command = cli.command.is_some();
    let global = &cli.global;
    let redact = |cli_redact| {
        effective_redact(
            cli_redact,
            resolved,
            config::get_profile_name(cli.profile.as_ref()).as_deref(),
            context.toml_path.as_deref(),
            legacy_failure,
        )
    };
    let result = match cli.command.unwrap_or(cli::Commands::Lang(cli.lang.clone())) {
        cli::Commands::Completions(args) => completions::handle(args),
        #[cfg(feature = "analysis")]
        cli::Commands::Run(mut args) => redact(args.redact).and_then(|mode| {
            args.redact = mode;
            run::handle(args, global)
        }),
        cli::Commands::Diff(args) => diff::handle(args, global),
        cli::Commands::Lang(args) => {
            lang::handle(args, global, resolved, context.toml_path.as_deref())
        }
        cli::Commands::Module(args) => {
            module::handle(args, global, resolved, context.toml_path.as_deref())
        }
        cli::Commands::Export(mut args) => redact(args.redact).and_then(|mode| {
            args.redact = mode;
            export::handle(args, global, resolved)
        }),
        #[cfg(feature = "analysis")]
        cli::Commands::Analyze(args) => analyze::handle(args, global),
        #[cfg(feature = "analysis")]
        cli::Commands::Badge(args) => badge::handle(args, global),
        cli::Commands::Init(args) => init::handle(args),
        cli::Commands::Context(args) => context::handle(args, global),
        cli::Commands::CheckIgnore(args) => check_ignore::handle(args, global),
        cli::Commands::Tools(args) => tools::handle(args),
        #[cfg(feature = "analysis")]
        cli::Commands::Gate(args) => gate::handle(args, global, context),
        cli::Commands::Cockpit(args) => cockpit::handle(args, global),
        #[cfg(feature = "analysis")]
        cli::Commands::Baseline(args) => baseline::handle(args, global),
        cli::Commands::Handoff(args) => handoff::handle(args, global),
        cli::Commands::Sensor(args) => sensor::handle(args, global),
        #[cfg(feature = "ast")]
        cli::Commands::Syntax(args) => syntax::handle(args, global),
        cli::Commands::EvidencePacket(args) => evidence_packet::handle(args),
        #[cfg(feature = "analysis")]
        cli::Commands::Render(args) => render::handle(args),
        #[cfg(feature = "analysis")]
        cli::Commands::Packet(args) => packet::handle(args, global, cli.profile.as_deref()),
        #[cfg(not(feature = "analysis"))]
        _ => anyhow::bail!("analysis feature is not enabled"),
    };
    if explicit_command {
        result.map_err(crate::error_hints::command_input_context)
    } else {
        result
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn rejects_default_lang_options_before_a_subcommand() -> Result<()> {
        let cases: &[&[&str]] = &[
            &["tokmd", "--format", "json", "module"],
            &["tokmd", "--top", "5", "module"],
            &["tokmd", "--files", "module"],
            &["tokmd", "--children", "separate", "module"],
            &["tokmd", "--format", "json", "module", "--format", "md"],
            &["tokmd", "--files", "analyze"],
        ];

        for args in cases {
            let parsed = cli::Cli::try_parse_from(*args)?;
            if reject_implicit_lang_options_with_subcommand(&parsed).is_ok() {
                return Err(anyhow::anyhow!(
                    "accepted ignored root option case: {args:?}"
                ));
            }
        }
        Ok(())
    }

    #[test]
    fn accepts_lang_options_after_a_subcommand() -> Result<()> {
        let cases: &[&[&str]] = &[
            &["tokmd", "module", "--format", "json"],
            &["tokmd", "module", "--top", "5"],
            &["tokmd", "module", "--children", "separate"],
        ];
        for args in cases {
            let parsed = cli::Cli::try_parse_from(*args)?;
            reject_implicit_lang_options_with_subcommand(&parsed)?;
        }
        Ok(())
    }

    #[test]
    fn module_subcommand_rejects_lang_only_files_flag() -> Result<()> {
        if cli::Cli::try_parse_from(["tokmd", "module", "--files"]).is_ok() {
            return Err(anyhow::anyhow!(
                "module unexpectedly accepted unsupported --files"
            ));
        }
        Ok(())
    }
}
