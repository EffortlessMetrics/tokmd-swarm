use crate::{cli::DocsArgs, tasks::doc_artifacts};
use anyhow::{Context, Result, bail};
use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;
use std::process::Command;

const HELP_MARKERS: &[(&str, &str)] = &[
    ("lang", "lang"), // Explicitly use lang subcommand help
    ("module", "module"),
    ("export", "export"),
    ("run", "run"),
    ("analyze", "analyze"),
    ("baseline", "baseline"),
    ("badge", "badge"),
    ("diff", "diff"),
    ("init", "init"),
    ("context", "context"),
    ("handoff", "handoff"),
    ("check-ignore", "check-ignore"),
    ("tools", "tools"),
    ("cockpit", "cockpit"),
    ("sensor", "sensor"),
    ("gate", "gate"),
    ("packet", "packet"),
    // `syntax` is gated behind the `ast` feature, which is on by default, so
    // the default-feature build this generator shells out to always has it.
    ("syntax", "syntax"),
    ("evidence-packet", "evidence-packet"),
    ("render", "render"),
    ("completions", "completions"),
];

pub fn run(args: DocsArgs) -> Result<()> {
    let repo_root = std::env::current_dir()?;
    let ref_md_path = repo_root.join("docs/reference-cli.md");

    if !ref_md_path.exists() {
        bail!("Reference docs not found at {}", ref_md_path.display());
    }

    let content = std::fs::read_to_string(&ref_md_path)?;
    let new_content = refresh_help(&content, get_tokmd_help)?;

    if content != new_content {
        if args.update {
            std::fs::write(&ref_md_path, new_content)?;
            println!("Updated {}", ref_md_path.display());
        } else if args.check {
            bail!(
                "Documentation drift detected in {}. Run `cargo xtask docs --update` to fix.",
                ref_md_path.display()
            );
        }
    } else {
        println!("Documentation is up to date.");
    }

    if args.check {
        let summary = doc_artifacts::check_current_repo(Path::new("policy/doc-artifacts.toml"))?;
        println!("{summary}");
    }

    Ok(())
}

/// Compute every edit against the original document. A marker in an inline
/// example or in freshly generated text must never become a replacement target.
fn refresh_help(content: &str, mut help: impl FnMut(&str) -> Result<String>) -> Result<String> {
    let blocks = validate_help_markers(content)?;
    let mut updated = content.to_owned();
    // Edits at later byte offsets cannot invalidate earlier disjoint ranges.
    for block in blocks.into_iter().rev() {
        let old = content
            .get(block.range.clone())
            .context("Invalid help block range")?;
        let text = help(block.command)?;
        let wrapped = format!("```text\n{}\n```", text.trim());
        if old.trim().replace("\r\n", "\n") != wrapped {
            let replacement = if block.crlf {
                format!("{}\r\n", wrapped.replace('\n', "\r\n"))
            } else {
                format!("{wrapped}\n")
            };
            updated.replace_range(block.range, &replacement);
        }
    }
    Ok(updated)
}

struct HelpBlock {
    command: &'static str,
    range: Range<usize>,
    crlf: bool,
}

fn validate_help_markers(content: &str) -> Result<Vec<HelpBlock>> {
    let configured: BTreeSet<&str> = HELP_MARKERS.iter().map(|(_, marker)| *marker).collect();
    let mut starts = BTreeSet::new();
    let mut blocks = Vec::new();
    let mut open = None;
    let mut offset = 0;
    for raw in content.split_inclusive('\n') {
        let start = offset;
        offset += raw.len();
        let line = raw.trim();
        if let Some(marker) = line
            .strip_prefix("<!-- HELP: ")
            .and_then(|v| v.strip_suffix(" -->"))
        {
            if !starts.insert(marker) {
                bail!("Duplicate help marker pair for {marker:?} in docs/reference-cli.md");
            }
            if let Some((outer, _, _)) = open {
                bail!(
                    "Help markers must not nest in docs/reference-cli.md: {marker:?} inside {outer:?}"
                );
            }
            open = Some((marker, offset, raw.ends_with("\r\n")));
        } else if let Some(marker) = line
            .strip_prefix("<!-- /HELP: ")
            .and_then(|v| v.strip_suffix(" -->"))
        {
            let Some((top, body_start, crlf)) = open.take() else {
                bail!("Help marker {marker:?} closes without an opening in docs/reference-cli.md");
            };
            if top != marker {
                bail!(
                    "Help markers cross in docs/reference-cli.md: {marker:?} closes while {top:?} is still open"
                );
            }
            let &(command, _) = HELP_MARKERS
                .iter()
                .find(|(_, id)| *id == marker)
                .with_context(|| {
                    format!("Unknown help marker {marker:?} in docs/reference-cli.md")
                })?;
            blocks.push(HelpBlock {
                command,
                range: body_start..start,
                crlf,
            });
        }
    }
    if let Some((unclosed, _, _)) = open {
        bail!("Help marker {unclosed:?} is never closed in docs/reference-cli.md");
    }
    if starts != configured {
        bail!(
            "Help marker inventory does not match HELP_MARKERS in docs/reference-cli.md: configured={configured:?}, document={starts:?}"
        );
    }
    Ok(blocks)
}

fn get_tokmd_help(cmd: &str) -> Result<String> {
    let mut command = Command::new("cargo");
    command
        .arg("run")
        .arg("--locked")
        .arg("-q")
        .arg("-p")
        .arg("tokmd")
        .arg("--");
    if !cmd.is_empty() {
        command.arg(cmd);
    }
    command.arg("--help");

    let output = command.output().context("Failed to run tokmd --help")?;
    if !output.status.success() {
        bail!(
            "tokmd --help failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let mut s = String::from_utf8_lossy(&output.stdout).to_string();

    // Normalize cross-platform drift:
    // - Windows prints `tokmd.exe` in Usage lines; Unix prints `tokmd`
    // - CRLF vs LF line endings
    // - clap may indent otherwise blank description spacer lines
    s = s.replace("\r\n", "\n");
    s = s.replace("tokmd.exe", "tokmd");
    s = s.lines().map(str::trim_end).collect::<Vec<_>>().join("\n");
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::{HELP_MARKERS, refresh_help, validate_help_markers};
    use anyhow::{Result, bail};
    use clap::CommandFactory;
    use std::collections::BTreeSet;

    #[test]
    fn help_markers_match_cli_commands() {
        let marker_names: BTreeSet<&str> =
            HELP_MARKERS.iter().map(|(command, _)| *command).collect();
        let cli_command = tokmd::cli::Cli::command();
        let cli_names: BTreeSet<&str> = cli_command
            .get_subcommands()
            .map(|command| command.get_name())
            .collect();

        assert_eq!(
            HELP_MARKERS.len(),
            marker_names.len(),
            "HELP_MARKERS contains duplicate command names"
        );
        assert_eq!(marker_names, cli_names);
    }

    #[test]
    fn reference_help_markers_match_configured_inventory() -> Result<()> {
        let path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../docs/reference-cli.md");
        let content = std::fs::read_to_string(path)?;
        validate_help_markers(&content)?;
        Ok(())
    }

    #[test]
    fn marker_validation_rejects_reversed_pairs() -> Result<()> {
        let content = "<!-- /HELP: lang -->\nstale\n<!-- HELP: lang -->";
        if validate_help_markers(content).is_ok() {
            bail!("a close before its open must fail");
        }
        Ok(())
    }

    #[test]
    fn marker_validation_rejects_crossed_pairs() -> Result<()> {
        // Each pair is individually ordered, so a per-marker check would pass.
        // The `lang` range still spans `module`'s opening marker, so
        // regenerating `lang` would overwrite it.
        let content = "<!-- HELP: lang -->\n<!-- HELP: module -->\n\
                       <!-- /HELP: lang -->\n<!-- /HELP: module -->";
        if validate_help_markers(content).is_ok() {
            bail!("crossed marker pairs must fail");
        }
        Ok(())
    }

    #[test]
    fn marker_validation_rejects_duplicate_document_ids() -> Result<()> {
        let content =
            "<!-- HELP: lang -->\n<!-- /HELP: lang -->\n<!-- HELP: lang -->\n<!-- /HELP: lang -->";
        if validate_help_markers(content).is_ok() {
            bail!("duplicate marker must fail");
        }
        Ok(())
    }

    #[test]
    fn only_rewrite_original_standalone_marker_pairs() -> Result<()> {
        for newline in ["\n", "\r\n"] {
            let intro = "Example — <!-- /HELP: lang --> and <!-- HELP: module --> tokens.\n";
            let mut content = intro.to_owned();
            let mut expected = intro.to_owned();
            for &(command, id) in HELP_MARKERS {
                let start = format!("  <!-- HELP: {id} -->  {newline}");
                let end = format!("  <!-- /HELP: {id} -->{newline}");
                content.push_str(&format!("{start}stale{newline}{end}"));
                expected.push_str(&format!(
                    "{start}```text{newline}usage {command}{newline}help{newline}```{newline}{end}"
                ));
            }
            let render = |cmd: &str| Ok(format!("usage {cmd}\nhelp\n"));
            let updated = refresh_help(&content, render)?;
            assert_eq!(updated, expected);
            assert_eq!(refresh_help(&updated, render)?, expected);
        }
        Ok(())
    }

    #[test]
    fn reject_nested_markers_before_running_help() {
        let mut content = String::new();
        for &(_, id) in HELP_MARKERS {
            if id != "module" {
                content.push_str(&format!("<!-- HELP: {id} -->\n"));
                if id == "lang" {
                    content.push_str("<!-- HELP: module -->\n<!-- /HELP: module -->\n");
                }
                content.push_str(&format!("<!-- /HELP: {id} -->\n"));
            }
        }
        let mut calls = 0;
        let result = refresh_help(&content, |_| {
            calls += 1;
            Ok(String::new())
        });
        assert!(result.is_err_and(|err| err.to_string().contains("nest")));
        assert_eq!(calls, 0);
    }
}
