//! Read-only GitHub Release body assembly from a checked Changie history.

use super::super::{COMPONENTS, KINDS};
use super::{FRAGMENT_DIRECTORY, read};
use crate::tasks::release_status::release_kind;
use crate::tasks::version_consistency::{load_workspace_version, validate_citation};
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::collections::BTreeSet;
use std::{fs, path::Path};

const SECTIONS: &[&str] = &[
    "Highlights",
    "Release reliability",
    "Changelog workflow",
    "Documentation and first-hour UX",
    "Compatibility",
    "Known boundaries",
    "Verification",
];

/// The caller has already checked the pin, the ordered batches, history and
/// comparison links. The GitHub action appends its commit list after this body.
pub(super) fn render(root: &Path, latest: &Version, tag: &str) -> Result<String> {
    let key = tag
        .strip_prefix('v')
        .context("expected a release tag vX.Y.Z or vX.Y.Z-rc.N")?;
    let kind = release_kind(key).context("expected a stable tag vX.Y.Z or vX.Y.Z-rc.N")?;
    ensure!(
        key == load_workspace_version(root)?,
        "release tag {tag} must match the workspace version exactly, without build metadata"
    );
    let notes = if kind == "stable" {
        ensure!(
            key == latest.to_string() && format!("{key}.md") != super::BASELINE,
            "no current standalone Changie batch for {tag}"
        );
        for entry in fs::read_dir(root.join(FRAGMENT_DIRECTORY))? {
            ensure!(
                entry?.file_name() == ".gitkeep",
                "batch the remaining fragments before {tag}"
            );
        }
        let batch = read(&root.join(format!(".changes/{key}.md")))?;
        validate_citation(root, key, Some(&batch))?;
        let narrative = stable_notes(root, key)?;
        categorized_changes(&batch)?;
        // Compare complete items. Interpreting the compatibility claims
        // still needs independent review against the selected source.
        let changes = copy_items(&batch)?;
        ensure!(
            changes.is_disjoint(&copy_items(&narrative)?),
            "duplicate Changie entry in narrative"
        );
        format!("{narrative}\n\n{batch}")
    } else {
        format!(
            "# tokmd {key}\n\nThis prerelease is for testing. It does not replace the latest stable release. \
             Select the exact `{tag}` assets to try it."
        )
    };
    // GitHub may return no generated notes, even on a successful request.
    let body = format!(
        "{}\n\n## Merged changes\n\n[Commit history through {tag}](https://github.com/EffortlessMetrics/tokmd/commits/{tag})\n",
        notes.trim_end()
    );
    // The action takes a single environment variable on Linux. Keep it below
    // 128 KiB in UTF-8 and leave room before the action's 125,000-code-point
    // truncation limit for the generated appendix.
    ensure!(
        body.len() <= 120_000,
        "curated release body would be truncated"
    );
    Ok(body)
}

fn visible_copy(line: &str) -> bool {
    super::note_body(line)
        .chars()
        .any(|c| !c.is_whitespace() && !c.is_ascii_punctuation())
}

// Only the documented prose, list and quote subset is accepted. Strip
// containers before checking markers. An ordered list number is not prose.
fn unquote(mut text: &str) -> (usize, &str) {
    let mut depth = 0;
    while let Some(rest) = text.trim_start().strip_prefix('>') {
        text = rest.strip_prefix(' ').unwrap_or(rest);
        depth += 1;
    }
    (depth, text)
}

// Use the same boundaries on both sides. A soft break or repeated quote
// prefix continues the item. A blank line can continue a list only when
// the next paragraph is indented beneath its marker.
fn copy_items(text: &str) -> Result<BTreeSet<String>> {
    check_copy(text)?;
    let mut items = Vec::<String>::new();
    let mut gap = true;
    let mut in_list = false;
    let mut depth = 0;
    for line in text.lines() {
        if (line.starts_with('#') && line.trim_start_matches('#').starts_with(' '))
            || (line.starts_with('[') && line.contains("]:"))
        {
            in_list = false;
            gap = true;
            continue;
        }
        let (quotes, unquoted) = unquote(line);
        let copy = super::note_body(line);
        if copy.is_empty() {
            gap = true;
            continue;
        }
        let marker = copy != unquoted.trim();
        let nested = in_list && (unquoted.starts_with("  ") || unquoted.starts_with('\t'));
        if marker || (gap && !nested) || (quotes != 0 && quotes != depth) {
            items.push(String::new());
            depth = quotes;
            in_list = marker;
        }
        let item = items.last_mut().context("expected release copy")?;
        if !item.is_empty() {
            item.push(if gap { '\n' } else { ' ' });
        }
        item.push_str(copy);
        gap = false;
    }
    ensure!(
        !items.iter().any(|item| item.lines().any(unfinished)),
        "release copy contains an unresolved marker"
    );
    Ok(items
        .into_iter()
        .map(|item| item.replace('\n', " "))
        .collect())
}

// General history permits the historical import and synthetic samples.
// New stable bodies must also have Changie's component and kind grouping.
fn categorized_changes(batch: &str) -> Result<()> {
    let mut component = false;
    let mut kind = false;
    let mut filled = false;
    let mut gap = false;
    for line in batch.lines().skip(1) {
        if line.trim().is_empty() {
            gap = true;
            continue;
        }
        if let Some(name) = line.strip_prefix("### ") {
            ensure!(
                (!component || filled) && COMPONENTS.contains(&name),
                "invalid or empty batch component"
            );
            component = true;
            kind = false;
            filled = false;
        } else if let Some(name) = line.strip_prefix("#### ") {
            ensure!(
                component
                    && (!kind || filled)
                    && KINDS.iter().any(|key| key.eq_ignore_ascii_case(name)),
                "invalid or empty batch kind"
            );
            kind = true;
            filled = false;
        } else if let Some(body) = line.strip_prefix("- ") {
            ensure!(
                kind && visible_copy(body),
                "uncategorized or empty batch entry"
            );
            filled = true;
        } else if line.starts_with('[') && line.contains("]:") {
            // The earlier history check verified the version comparison.
            ensure!(filled, "unexpected comparison link in release batch");
        } else {
            // Changie prefixes just the first line. A soft wrap stays in
            // the list item, but a new paragraph needs list indentation.
            let indented = line.starts_with("  ") || line.starts_with('\t');
            ensure!(
                filled && (indented || (!gap && super::note_body(line) == line.trim())),
                "unexpected block outside a Changie item"
            );
        }
        gap = false;
    }
    ensure!(filled, "missing categorized batch entry");
    Ok(())
}

// tokmd reports TODO Density and counts TODO/FIXME/HACK tags. Those
// product names, and inline code in prose, are not editorial instructions.
fn unfinished(line: &str) -> bool {
    let mut text = line
        .to_ascii_lowercase()
        .replace("todo/fixme/hack", "tags")
        .replace("todo density", "density")
        .replace("todo tags", "tags")
        .replace("fixme tags", "tags");
    if text.contains('`') {
        let prose = text.replace("`todo`", "").replace("`fixme`", "");
        if prose.chars().any(char::is_alphanumeric) {
            text = prose;
        }
    }
    text.split(|c: char| !c.is_alphanumeric())
        .any(|word| matches!(word, "tbd" | "todo" | "fixme" | "placeholder"))
}

fn check_copy(text: &str) -> Result<()> {
    ensure!(
        !text.trim().is_empty()
            && !text.contains(['\0', '\r'])
            && !text.contains("<!--")
            && !text.contains("{{"),
        "release copy contains empty or unresolved content"
    );
    Ok(())
}

// A paragraph made only of standalone links cannot be swallowed by an
// inline code span in surrounding prose. Keep labels plain and visible.
fn record_link(line: &str) -> Option<&str> {
    let (label, target) = line.strip_prefix('[')?.split_once("](")?;
    let url = target.strip_suffix(')')?;
    if !label.chars().any(char::is_alphanumeric)
        || !label
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-'))
        || !url.starts_with("https://")
        || !url
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b":/._-".contains(&c))
    {
        return None;
    }
    Some(url)
}

fn stable_notes(root: &Path, key: &str) -> Result<String> {
    let dir = root.join("docs").join("releases");
    ensure!(
        fs::symlink_metadata(root.join("docs"))?.is_dir()
            && fs::symlink_metadata(&dir)?.is_dir()
            && dir.canonicalize()? == root.canonicalize()?.join("docs").join("releases"),
        "expected a regular docs/releases directory"
    );
    // A case-insensitive local checkout must not pass a link that is broken on GitHub.
    let names = fs::read_dir(&dir)?
        .map(|entry| entry.map(|file| file.file_name()))
        .collect::<std::io::Result<BTreeSet<_>>>()?;
    let checked = |name: &str| -> Result<String> {
        ensure!(
            names.contains(std::ffi::OsStr::new(name)),
            "missing exact filename {name}"
        );
        read(&dir.join(name))
    };
    let text = checked(&format!("{key}.md"))?;
    let mut lines = text.lines();
    let title = format!("# tokmd {key}");
    ensure!(lines.next() == Some(title.as_str()), "expected {title}");
    let mut sections = SECTIONS.iter();
    let mut has_text = false;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        if let Some(heading) = line.strip_prefix("## ") {
            ensure!(has_text, "missing thesis or empty section before {heading}");
            ensure!(
                sections.next().copied() == Some(heading),
                "unexpected or out-of-order section {heading}"
            );
            has_text = false;
        } else {
            // Keep this narrative from redefining the comparison link or
            // turning the rest of the combined release into a code block.
            super::validate_note(line)?;
            let indent = line
                .strip_suffix(line.trim_start())
                .context("invalid release indentation")?;
            ensure!(
                indent.len() < 4 && !indent.contains('\t'),
                "indented release copy"
            );
            has_text |= visible_copy(line);
        }
    }
    ensure!(
        has_text && sections.next().is_none(),
        "missing release section or verification text"
    );

    // A relative Markdown link in a repository file points somewhere else
    // when copied to a GitHub Release. Bind both references to this exact tag.
    let (_, verification) = text
        .split_once("\n## Verification\n")
        .context("missing verification section")?;
    let lines = verification.lines().collect::<Vec<_>>();
    let references = lines
        .split(|line| line.trim_matches([' ', '\t']).is_empty())
        .filter_map(|paragraph| {
            paragraph
                .iter()
                .copied()
                .map(record_link)
                .collect::<Option<Vec<_>>>()
        })
        .flatten()
        .collect::<BTreeSet<_>>();
    for kind in ["readiness", "ledger"] {
        let name = format!("{key}-{kind}.md");
        let link =
            format!("https://github.com/EffortlessMetrics/tokmd/blob/v{key}/docs/releases/{name}");
        ensure!(
            references.contains(link.as_str()),
            "missing exact {kind} link {link}"
        );
        ensure!(!checked(&name)?.trim().is_empty(), "empty {name}");
    }
    Ok(text.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::{
        comparison, prepare,
        tests::{install, sample},
    };
    use super::*;

    fn workspace(root: &Path, version: &str) -> Result<()> {
        fs::write(
            root.join("Cargo.toml"),
            format!("[workspace.package]\nversion = '{version}'\n"),
        )?;
        Ok(())
    }

    fn stable() -> Result<tempfile::TempDir> {
        let tmp = sample()?;
        let root = tmp.path();
        workspace(root, "1.16.0")?;
        fs::write(
            root.join("CITATION.cff"),
            "version: 1.16.0\ndate-released: 2026-12-01\n",
        )?;
        let dir = root.join("docs").join("releases");
        fs::create_dir_all(&dir)?;
        let mut text = String::from("# tokmd 1.16.0\n\nA release for testing.\n");
        for section in SECTIONS {
            text.push_str(&format!("\n## {section}\n\nDetails for {section}.\n"));
        }
        text.push('\n');
        for kind in ["readiness", "ledger"] {
            let name = format!("1.16.0-{kind}.md");
            fs::write(
                dir.join(&name),
                "These records document the reviewed scope.\n",
            )?;
            text.push_str(&format!("[{kind}](https://github.com/EffortlessMetrics/tokmd/blob/v1.16.0/docs/releases/{name})\n"));
        }
        fs::write(dir.join("1.16.0.md"), text)?;
        let link = comparison(&Version::new(1, 15, 0), &Version::new(1, 16, 0));
        install(
            root,
            "1.16.0",
            &format!(
                "## [1.16.0] - 2026-12-01\n\n### CLI\n\n#### fixed\n\n- A distinct fix.\n\n{link}\n"
            ),
        )?;
        Ok(tmp)
    }

    fn body(root: &Path, tag: &str) -> Result<String> {
        let staged = tempfile::tempdir()?;
        let (_, latest) = prepare(root, staged.path(), None)?;
        render(root, &latest, tag)
    }

    #[test]
    fn release_narrative_precedes_one_exact_batch_then_generated_appendix() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        let batch = read(&root.join(".changes/1.16.0.md"))?;
        let narrative = read(&root.join("docs/releases/1.16.0.md"))?;
        let actual = body(root, "v1.16.0")?;
        ensure!(
            actual
                == format!(
                    "{narrative}\n{batch}\n## Merged changes\n\n[Commit history through v1.16.0](https://github.com/EffortlessMetrics/tokmd/commits/v1.16.0)\n"
                )
        );
        ensure!(actual.matches("A distinct fix.").count() == 1);
        fs::write(root.join("CHANGELOG.md"), "stale")?;
        ensure!(body(root, "v1.16.0").is_err());
        Ok(())
    }

    #[test]
    fn stable_body_requires_the_matching_citation_version_and_date() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        let path = root.join("CITATION.cff");
        let original = body(root, "v1.16.0")?;
        fs::remove_file(&path)?;
        ensure!(body(root, "v1.16.0").is_err());
        for (version, date) in [("1.15.0", "2026-12-01"), ("1.16.0", "2026-11-30")] {
            fs::write(
                &path,
                format!("version: {version}\ndate-released: {date}\n"),
            )?;
            ensure!(body(root, "v1.16.0").is_err(), "{version} {date}");
        }
        fs::write(&path, "version: 1.16.0\ndate-released: '2026-12-01'\n")?;
        ensure!(body(root, "v1.16.0")? == original);
        Ok(())
    }

    #[test]
    fn wrong_tag_unbatched_change_and_missing_evidence_fail() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        for tag in [
            "1.16.0",
            "v1.15.0",
            "v1.16.0-rc.1",
            "v1.16.0+build",
            "v1.16.0/rc",
        ] {
            ensure!(body(root, tag).is_err(), "{tag}");
        }
        workspace(root, "1.17.0")?;
        ensure!(body(root, "v1.17.0").is_err());
        workspace(root, "1.16.0")?;
        let new = root.join(FRAGMENT_DIRECTORY).join("CLI-fixed-new.yaml");
        fs::write(&new, "component: CLI\nkind: fixed\nbody: Another change.\n")?;
        ensure!(body(root, "v1.16.0").is_err());
        fs::remove_file(new)?;
        ensure!(body(root, "v1.16.0").is_ok());
        fs::remove_file(root.join("docs/releases/1.16.0-ledger.md"))?;
        ensure!(body(root, "v1.16.0").is_err());
        Ok(())
    }

    #[test]
    fn stale_links_placeholders_and_empty_sections_are_rejected() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        let path = root.join("docs/releases/1.16.0.md");
        let text = read(&path)?;
        for bad in [
            text.replace("blob/v1.16.0", "blob/main"),
            text.replace("Details for Highlights.", ""),
            text.replace("tokmd 1.16.0", "tokmd 1.15.0"),
            text.replace("## Verification", "## Plan"),
            text.replace("Details for Highlights.", "ToDo"),
            text.replace("Details for Highlights.", "- A distinct fix."),
            text.replace("A release for testing.", ""),
            format!("{text}\n<!-- outstanding -->"),
            format!("{text}\n{}", "x".repeat(125_000)),
        ] {
            fs::write(&path, bad)?;
            ensure!(body(root, "v1.16.0").is_err());
        }
        fs::remove_file(path)?;
        ensure!(body(root, "v1.16.0").is_err());
        Ok(())
    }

    #[test]
    fn narrative_preserves_batch_comparison_and_appendix() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        let path = root.join("docs/releases/1.16.0.md");
        let text = read(&path)?;
        for suffix in [
            "[1.16.0]: https://github.com/EffortlessMetrics/tokmd/compare/v1.14.0...v1.15.0",
            "> - [1.16.0]: https://example.org",
            "```",
            "~~~text",
            "<pre>",
            "    hidden",
        ] {
            fs::write(&path, format!("{text}\n{suffix}\n"))?;
            ensure!(body(root, "v1.16.0").is_err(), "{suffix}");
        }
        Ok(())
    }

    #[test]
    fn verification_requires_visible_record_links() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        let path = root.join("docs/releases/1.16.0.md");
        let text = read(&path)?;
        let (intro, links) = text.trim_end().rsplit_once("\n\n").context("records")?;
        for bad in [
            format!("```\n{links}\n```"),
            format!("See `records\n{links}\n`"),
            format!("`{links}`"),
            format!("\\{links}"),
            format!("!{links}"),
            format!("    {links}"),
            links.replace("[readiness]", "]"),
            links.replace("[ledger]", "[ ]"),
        ] {
            fs::write(&path, format!("{intro}\n\n{bad}\n"))?;
            ensure!(body(root, "v1.16.0").is_err(), "{bad}");
        }
        let separate = links
            .replace(")\n[", ")\n\n[")
            .replace("[ledger]", "[Résumé]");
        fs::write(&path, format!("{intro} See `tokmd`.\n\n{separate}\n"))?;
        ensure!(body(root, "v1.16.0")?.contains("[Résumé]("));
        Ok(())
    }

    #[test]
    fn wrapped_changie_body_and_product_terms_remain_renderable() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        for name in [".changes/1.16.0.md", "CHANGELOG.md"] {
            let file = root.join(name);
            fs::write(
                &file,
                read(&file)?.replace("A distinct fix.", "Faster scans.\nNo flags are needed."),
            )?;
        }
        let path = root.join("docs/releases/1.16.0.md");
        let copy = read(&path)?
            .replace(
                "Details for Highlights.",
                "> - The TODO Density report counts TODO/FIXME/HACK tags.",
            )
            .replace(
                "Details for Verification.\n\n",
                "Read the `TODO` tags.\n \t \n",
            );
        fs::write(&path, &copy)?;
        ensure!(body(root, "v1.16.0")?.contains("- Faster scans.\nNo flags are needed."));
        for duplicate in [
            "1. Faster scans. No flags are needed.",
            "* Faster scans.\nNo flags are needed.",
        ] {
            fs::write(&path, copy.replace("Details for Compatibility.", duplicate))?;
            ensure!(body(root, "v1.16.0").is_err());
        }
        Ok(())
    }

    #[test]
    fn empty_markers_and_repeated_list_items_are_not_release_copy() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        let path = root.join("docs/releases/1.16.0.md");
        let text = read(&path)?;
        for invalid in [
            ">",
            "> - >",
            "*",
            "1.",
            "`TODO`",
            "TODO: explain.",
            "Please FIXME.",
        ] {
            for replace in ["A release for testing.", "Details for Highlights."] {
                fs::write(&path, text.replace(replace, invalid))?;
                ensure!(body(root, "v1.16.0").is_err(), "{replace} {invalid}");
            }
        }
        for prefix in ["* ", "+ ", "1. ", "2) ", "1.\t", "> - "] {
            fs::write(
                &path,
                text.replace(
                    "Details for Highlights.",
                    &format!("{prefix}A distinct fix."),
                ),
            )?;
            ensure!(body(root, "v1.16.0").is_err(), "{prefix}");
        }
        Ok(())
    }

    #[test]
    fn compare_complete_entries_across_list_and_quote_styles() -> Result<()> {
        let batch = copy_items("- Faster scans.\nNo flags are needed.")?;
        for copy in [
            "> Faster scans.\n> No flags are needed.",
            "> - Faster scans.\n>   No flags are needed.",
            "1. Faster scans.\n\n   No flags are needed.",
            "> 1. Faster scans.\n>\n>    No flags are needed.",
            "- Faster scans.\n\n  No flags are needed.",
        ] {
            ensure!(copy_items(copy)? == batch, "{copy}");
        }
        for distinct in [
            "1. Faster scans.\n2. No flags are needed.",
            "* Faster scans.\n+ No flags are needed.",
            "Faster scans.\n\nNo flags are needed.",
            "> - Faster scans.\n>   Two flags are needed.",
        ] {
            ensure!(copy_items(distinct)?.is_disjoint(&batch), "{distinct}");
        }
        ensure!(copy_items("- > A distinct fix.")? == copy_items("1. A distinct fix.")?);
        Ok(())
    }

    #[test]
    fn list_numbers_are_not_prose_around_editorial_markers() -> Result<()> {
        for marker in ["1. `TODO`", "2) `FIXME`", "> - 3. `TODO`", "- 1. `TODO`"] {
            ensure!(copy_items(marker).is_err(), "{marker}");
        }
        for valid in [
            "1. See `TODO` and `FIXME` tags.",
            "- The TODO\nDensity report lists generated files.",
            "> The TODO\n> Density report lists generated files.",
        ] {
            ensure!(copy_items(valid).is_ok(), "{valid}");
        }
        Ok(())
    }

    #[test]
    fn import_and_uncategorized_release_bodies_are_rejected() -> Result<()> {
        let tmp = sample()?;
        workspace(tmp.path(), "1.15.0")?;
        let error = body(tmp.path(), "v1.15.0")
            .err()
            .context("accepted historical import")?;
        ensure!(error.to_string().contains("standalone"));
        for bad in [
            "- Ungrouped",
            "### CLI\n- No kind",
            "#### Fixed\n- No component",
            "### Wrong\n#### Fixed\n- Invalid",
            "### CLI\n#### Added\n#### Fixed\n- Empty section",
            "### CLI\n#### Fixed\n- >",
            "### CLI\n#### Fixed\n- A change\n\nOutside the list",
            "### CLI\n#### Fixed\n- A change\n+ Other list",
            "### CLI\n#### Fixed\n- A change\n1. Different list",
            "### CLI\n#### Fixed\n- A change\n> New quote",
            "### CLI\n#### Fixed\n- A change\n### Release",
        ] {
            ensure!(categorized_changes(&format!("## [1.16.0] - 2026-12-01\n{bad}\n")).is_err());
        }
        Ok(())
    }

    #[test]
    fn matched_but_unfinished_batch_is_rejected() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path();
        for name in [".changes/1.16.0.md", "CHANGELOG.md"] {
            let file = root.join(name);
            fs::write(&file, read(&file)?.replace("A distinct fix.", "TBD"))?;
        }
        let staged = tempfile::tempdir()?;
        let (_, latest) = prepare(root, staged.path(), None)?;
        ensure!(render(root, &latest, "v1.16.0").is_err());
        Ok(())
    }

    #[test]
    fn rc_uses_matching_version_without_a_stable_batch_or_promotion() -> Result<()> {
        let tmp = sample()?;
        let root = tmp.path();
        workspace(root, "1.16.0-rc.1")?;
        let actual = body(root, "v1.16.0-rc.1")?;
        ensure!(actual.starts_with("# tokmd 1.16.0-rc.1\n\nThis prerelease"));
        ensure!(actual.ends_with(
            "[Commit history through v1.16.0-rc.1](https://github.com/EffortlessMetrics/tokmd/commits/v1.16.0-rc.1)\n"
        ));
        ensure!(actual.contains("does not replace the latest stable release"));
        ensure!(!actual.contains("## [1.15.0]"));
        for key in [
            "1.16.0-rc",
            "1.16.0-beta.1",
            "1.16.0-rc.01",
            "1.16.0-rc.2.3",
            "1.16.0-rc.1+build",
        ] {
            workspace(root, key)?;
            ensure!(body(root, &format!("v{key}")).is_err());
        }
        Ok(())
    }

    #[test]
    fn release_inputs_accept_crlf_and_unicode_but_need_exact_filenames() -> Result<()> {
        let tmp = stable()?;
        let root = tmp.path().join("checkout ünicode");
        fs::create_dir(&root)?;
        for item in [
            ".changes",
            ".changie.yaml",
            ".changie-version",
            "CHANGELOG.md",
            "Cargo.toml",
            "CITATION.cff",
            "docs",
        ] {
            fs::rename(tmp.path().join(item), root.join(item))?;
        }
        let file = root.join("docs/releases/1.16.0.md");
        fs::write(
            &file,
            read(&file)?
                .replace("A release for testing.", "Résumé.")
                .replace('\n', "\r\n"),
        )?;
        let actual = body(&root, "v1.16.0")?;
        ensure!(actual.contains("Résumé.") && !actual.contains('\r'));
        let renamed = file.with_extension("MD");
        fs::rename(&file, &renamed)?;
        ensure!(body(&root, "v1.16.0").is_err());
        Ok(())
    }

    #[test]
    fn tag_workflow_passes_validated_body_before_appendix() -> Result<()> {
        let workflow =
            include_str!("../../../../../.github/workflows/release.yml").replace("\r\n", "\n");
        let (_, job) = workflow
            .split_once("\n  create-release:\n")
            .context("create-release job")?;
        let (job, _) = job
            .split_once("\n  publish-crates:\n")
            .context("end of create-release")?;
        let (_, rest) = job
            .split_once(r#"cargo --locked xtask changelog-check --release-tag "$GITHUB_REF_NAME" > "$RUNNER_TEMP/tokmd-release.md""#)
            .context("exact-tag checker")?;
        ensure!(rest.contains(r#"test -s "$RUNNER_TEMP/tokmd-release.md""#));
        let (_, action) = rest
            .split_once("uses: softprops/action-gh-release@")
            .context("release action follows validator")?;
        ensure!(rest.contains(r#">> "$GITHUB_OUTPUT""#));
        ensure!(action.contains("body: ${{ steps.release-notes.outputs.body }}"));
        ensure!(!action.contains("body_path:"));
        ensure!(action.contains("generate_release_notes: true"));
        ensure!(action.contains("make_latest: false"));
        Ok(())
    }
}
