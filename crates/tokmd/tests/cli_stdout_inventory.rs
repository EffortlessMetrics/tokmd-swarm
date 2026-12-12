//! Compare the documented format list both to Clap and to the executable cases.
//! An existing but unrelated integration target is not a regression owner.

use anyhow::{Context, Result, ensure};
use std::collections::BTreeSet;

// These are the cases that fail a sink and verify the writable retry. File-only
// commands instead verify the files they create. Keep the choices explicit:
// adding a format in Clap and the manual must still require a test decision.
fn regression(command: &str, choice: &str) -> Result<(&'static str, &'static str)> {
    let case = match (command, choice) {
        ("lang" | "module", "md" | "tsv" | "json")
        | ("export", "csv" | "jsonl" | "json" | "cyclonedx") => (
            "cli_stdout_contract",
            "summaries_and_exports_keep_machine_and_human_formats",
        ),
        (
            "analyze",
            "md" | "json" | "jsonld" | "xml" | "svg" | "mermaid" | "obj" | "midi" | "tree" | "html",
        ) => (
            "cli_analysis_stdout",
            "closed_analysis_stdout_returns_error_and_same_argv_recovers",
        ),
        ("badge", "—") => (
            "cli_badge_stdout",
            "badge_closed_stdout_returns_error_and_same_argv_recovers",
        ),
        ("init", "—") => (
            "cli_stdout_contract",
            "help_version_config_and_init_preserve_stdout",
        ),
        ("completions", "bash" | "elvish" | "fish" | "powershell" | "zsh") => (
            "cli_completions_stdout",
            "closed_pipe_returns_error_then_same_arguments_recover",
        ),
        ("run", "—") => (
            "cli_stdout_contract",
            "explain_and_run_keep_newlines_and_artifact_order",
        ),
        ("diff", "md") => (
            "cli_diff_stdout",
            "markdown_closed_pipe_returns_error_and_retries",
        ),
        ("diff", "json") => (
            "cli_diff_stdout",
            "json_closed_pipe_returns_error_and_retries",
        ),
        ("context", "list" | "json" | "bundle") => {
            ("cli_stdout_contract", "context_only_logs_completed_output")
        }
        ("check-ignore", "—") => (
            "cli_check_ignore_stdout",
            "closed_consumer_returns_io_error_then_identical_argv_recovers",
        ),
        ("tools", "openai" | "anthropic" | "jsonschema" | "clap") => {
            ("cli_tools_stdout", "journey")
        }
        ("gate", "text") => (
            "cli_stdout_contract",
            "text_gate_transport_precedes_pass_and_fail_verdicts",
        ),
        ("gate", "json") => (
            "cli_gate_json_stdout",
            "passing_gate_closed_pipe_returns_io_error_and_can_retry",
        ),
        ("cockpit", "json" | "md" | "comment" | "sections") | ("sensor", "json" | "md") => (
            "cli_stdout_contract",
            "git_reports_preserve_artifacts_and_exact_framing",
        ),
        ("baseline", "—") => ("baseline_integration", "baseline_generates_output_file"),
        ("handoff", "—") => ("handoff_integration", "test_handoff_creates_expected_files"),
        ("syntax", "—") => (
            "cli_stdout_contract",
            "syntax_reports_output_failure_before_invalid_source",
        ),
        ("evidence-packet", "—") => (
            "cli_stdout_contract",
            "failed_manifest_is_saved_before_transport_and_status_errors",
        ),
        ("packet", "generate") => (
            "cli_stdout_contract",
            "shared_pipe_preserves_packet_artifacts_before_the_failed_echo",
        ),
        (
            "render",
            "bun-ub-handoff" | "bun-ub-pr-body" | "bun-ub-ledger-note" | "bun-ub-review-map"
            | "bun-ub-next-pick",
        ) => (
            "cli_stdout_contract",
            "rendered_packets_retry_with_a_final_newline",
        ),
        _ => anyhow::bail!("missing executable case for {command} {choice}"),
    };
    Ok(case)
}

fn check_owners(command: &str, choices: &str, tests: &str) -> Result<()> {
    let mut expected = BTreeSet::new();
    for choice in choices.split(',').map(str::trim) {
        let (suite, case) = regression(command, choice)?;
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/{suite}.rs"));
        let source = std::fs::read_to_string(path)?;
        ensure!(
            source.contains(&format!("fn {case}(")),
            "missing {suite}::{case} for {command} {choice}"
        );
        if command == "tools" {
            // The tools suite generates the tests from a macro table.
            ensure!(
                source.contains(&format!(r#"{choice}_compact: ("{choice}", false)"#)),
                "missing tools case for {choice}"
            );
        }
        expected.insert(suite);
    }
    let listed = tests.split(',').map(str::trim).collect::<BTreeSet<_>>();
    ensure!(
        listed == expected,
        "{command} lists {listed:?}, expected {expected:?}"
    );
    Ok(())
}

#[test]
fn rejects_an_unrelated_test_or_uncovered_format() {
    assert!(check_owners("lang", "md", "cli_badge_stdout").is_err());
    assert!(check_owners("gate", "json, text", "cli_gate_json_stdout").is_err());
    assert!(check_owners("lang", "new", "cli_stdout_contract").is_err());
}

#[test]
fn documented_stdout_contract_covers_clap_commands_and_formats() -> Result<()> {
    use clap::CommandFactory;
    use std::collections::BTreeMap;

    let table = include_str!("../../../docs/reference-cli.md")
        .split_once("<!-- stdout-inventory -->")
        .and_then(|(_, body)| body.split_once("<!-- /stdout-inventory -->"))
        .context("stdout inventory")?
        .0;
    let mut documented = BTreeMap::new();
    for row in table.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<_> = row.trim_matches('|').split('|').map(str::trim).collect();
        let [name, choices, _, _, tests] = cells.as_slice() else {
            anyhow::bail!("malformed stdout row: {row}");
        };
        let command = name.trim_matches('`');
        let formats: BTreeSet<_> = choices
            .split(',')
            .map(str::trim)
            .filter(|v| *v != "—")
            .map(str::to_owned)
            .collect();
        ensure!(
            documented.insert(command, formats).is_none(),
            "duplicate command {command}"
        );
        check_owners(command, choices, tests)?;
    }
    if !cfg!(feature = "ast") {
        documented.remove("syntax");
    }
    for command in tokmd::cli::Cli::command().get_subcommands() {
        let name = command.get_name();
        let formats = documented
            .remove(name)
            .with_context(|| format!("missing stdout row for {name}"))?;
        let mut expected: BTreeSet<_> = command
            .get_subcommands()
            .map(|cmd| cmd.get_name().to_owned())
            .collect();
        for arg in command.get_arguments() {
            if arg.get_long() == Some("format")
                || matches!(
                    (name, arg.get_long()),
                    ("context", Some("mode")) | ("render", Some("preset"))
                )
                || (name == "completions" && arg.is_positional())
            {
                for value in arg.get_possible_values() {
                    expected.insert(value.get_name().to_owned());
                }
            }
        }
        assert_eq!(formats, expected, "stdout choices for {name}");
    }
    ensure!(documented.is_empty(), "stale stdout rows: {documented:?}");
    Ok(())
}
