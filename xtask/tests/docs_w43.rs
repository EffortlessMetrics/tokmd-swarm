//! Documentation validation tests.
//!
//! Validates that docs/*.md internal links are valid, JSON schemas parse,
//! and SCHEMA.md version references match actual source constants.

#[path = "support/docs.rs"]
mod docs;

use anyhow::{Context, Result, ensure};
use docs::{check_documented_version, read_json, read_text, workspace_root};
use std::{fs, path::PathBuf};

fn check_cli_recipe_test(source: &str) -> Result<()> {
    // The guide's unqualified --exact filter requires a single enabled test at crate root.
    let file = syn::parse_file(source)?;
    let gate = syn::parse_file(r#"#![cfg(feature = "analysis")]"#)?;
    ensure!(
        file.attrs
            .iter()
            .filter(|attr| !attr.path().is_ident("doc"))
            .eq(&gate.attrs),
        "the CLI test target must require analysis alone"
    );

    let unit: syn::ItemFn =
        syn::parse_str("#[test] fn help_lang_mentions_format_and_children() {}")?;
    let mut fallible = unit.sig.clone();
    fallible.output = syn::parse_str("-> anyhow::Result<()>")?;
    let mut matches = file.items.iter().filter_map(|item| match item {
        syn::Item::Fn(test) if test.sig.ident == unit.sig.ident => Some(test),
        _ => None,
    });
    let test = matches.next().context("missing CLI recipe test")?;
    ensure!(
        matches.next().is_none()
            && test
                .attrs
                .iter()
                .filter(|attr| !attr.path().is_ident("doc"))
                .eq(&unit.attrs)
            && (test.sig == unit.sig || test.sig == fallible),
        "the CLI recipe must name one runnable, unconditionally registered test"
    );
    Ok(())
}

#[test]
fn contributor_cli_recipe_checks_registration_for_both_return_types() -> Result<()> {
    let gate = r#"#![cfg(feature = "analysis")]"#;
    let unit = "#[test]\nfn help_lang_mentions_format_and_children() {}";
    let fallible =
        "#[test]\nfn help_lang_mentions_format_and_children() -> anyhow::Result<()> { Ok(()) }";
    for test in [unit, fallible] {
        check_cli_recipe_test(&format!("{gate}\n//! CLI help\n{test}"))?;
        for invalid in [
            format!("/*\n{test}\n*/"),
            format!("mod nested {{\n{test}\n}}"),
            format!("#[ignore]\n{test}"),
            format!("#[cfg(any())]\n{test}"),
            format!("#![cfg(any())]\n{test}"),
            format!("{test}\n{test}"),
            test.replace("#[test]", ""),
            test.replace("help_lang", "renamed"),
            test.replace("children()", "children(arg: u32)"),
        ] {
            ensure!(
                check_cli_recipe_test(&format!("{gate}\n{invalid}")).is_err(),
                "accepted an unavailable test: {invalid}"
            );
        }
        ensure!(check_cli_recipe_test(test).is_err());
    }
    Ok(())
}

#[test]
fn contributor_cli_recipe_selects_an_enabled_exact_test() -> Result<()> {
    let root = workspace_root()?;
    let guide = fs::read_to_string(root.join("docs/contributor-guide.md"))?.replace("\r\n", "\n");
    let setup = guide
        .split_once("## Choose A First Change")
        .context("missing first-change section")?
        .0;
    ensure!(
        !setup.contains("cargo build"),
        "CLI contributors should reach targeted tests without a prerequisite broad build"
    );
    let recipe = guide
        .split_once("### A Small CLI Change")
        .context("missing targeted CLI recipe")?
        .1
        .split_once("## What To Expect After Opening A PR")
        .context("missing next section")?
        .0;
    let commands = recipe
        .split_once("```bash\n")
        .context("missing CLI recipe commands")?
        .1
        .split_once("```")
        .context("unterminated CLI recipe commands")?
        .0;
    let base = "cargo test --locked -p tokmd --test cli_error_help_w73 --features analysis help_lang_mentions_format_and_children -- --exact";
    let expected = format!("{base} --list\n{base}\n");
    ensure!(
        commands == expected,
        "list and execute the same locked package, target, feature and exact test"
    );

    check_cli_recipe_test(&read_text("crates/tokmd/tests/cli_error_help_w73.rs")?)?;
    let manifest: toml::Value =
        toml::from_str(&fs::read_to_string(root.join("crates/tokmd/Cargo.toml"))?)?;
    ensure!(
        manifest
            .get("features")
            .and_then(|f| f.get("analysis"))
            .is_some()
    );
    ensure!(
        recipe.contains("--no-default-features")
            && recipe.contains("zero tests")
            && recipe.contains("--features analysis"),
        "explain the feature-disabled zero-test trap"
    );
    Ok(())
}

// ── Internal link validation ────────────────────────────────────────────

fn docs_md_files() -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(workspace_root()?.join("docs")).context("list docs/")? {
        let path = entry.context("read docs/ entry")?.path();
        if path.extension().is_some_and(|ext| ext == "md") {
            files.push(path);
        }
    }
    Ok(files)
}

/// Extensions for generated/binary artifacts that we don't validate.
const SKIP_EXTENSIONS: &[&str] = &["svg", "png", "jpg", "jpeg", "gif", "ico", "pdf"];

/// Extract relative link targets from markdown content (excludes http(s), anchors, and images).
fn extract_relative_links(content: &str) -> Vec<String> {
    let mut links = Vec::new();
    // Match [text](target) patterns
    let mut rest = content;
    while let Some((_, after)) = rest.split_once("](") {
        if let Some((target, remainder)) = after.split_once(')') {
            // Skip external URLs and pure anchors
            if !target.starts_with("http://")
                && !target.starts_with("https://")
                && !target.starts_with('#')
                && !target.is_empty()
            {
                // Strip anchor fragment for file existence check
                let file_part = target.split('#').next().unwrap_or(target);
                if !file_part.is_empty() {
                    // Skip generated artifacts (badges, images)
                    let skip = SKIP_EXTENSIONS
                        .iter()
                        .any(|ext| file_part.ends_with(&format!(".{ext}")));
                    if !skip {
                        links.push(file_part.to_string());
                    }
                }
            }
            rest = remainder;
        } else {
            break;
        }
    }
    links
}

#[test]
fn docs_internal_links_are_valid() -> Result<()> {
    let docs_dir = workspace_root()?.join("docs");
    let mut broken = Vec::new();

    for md_file in docs_md_files()? {
        let content =
            fs::read_to_string(&md_file).with_context(|| format!("read {}", md_file.display()))?;
        let links = extract_relative_links(&content);
        let file_name = md_file
            .file_name()
            .context("missing file name in docs/")?
            .to_string_lossy();

        for link in links {
            let target = docs_dir.join(&link);
            if !target.exists() {
                broken.push(format!("{file_name} -> {link}"));
            }
        }
    }

    assert!(
        broken.is_empty(),
        "Broken internal links in docs/:\n  {}",
        broken.join("\n  ")
    );
    Ok(())
}

#[test]
fn docs_directory_has_required_files() -> Result<()> {
    let docs_dir = workspace_root()?.join("docs");
    let required = [
        "SCHEMA.md",
        "schema.json",
        "architecture.md",
        "reference-cli.md",
    ];
    for name in &required {
        assert!(
            docs_dir.join(name).exists(),
            "Required docs file missing: {name}"
        );
    }
    Ok(())
}

#[test]
fn docs_all_md_files_are_nonempty() -> Result<()> {
    for md_file in docs_md_files()? {
        let content =
            fs::read_to_string(&md_file).with_context(|| format!("read {}", md_file.display()))?;
        let name = md_file
            .file_name()
            .context("missing file name in docs/")?
            .to_string_lossy();
        assert!(
            !content.trim().is_empty(),
            "docs/{name} should not be empty"
        );
    }
    Ok(())
}

// ── JSON schema validation ──────────────────────────────────────────────

#[test]
fn schema_json_is_valid_json() -> Result<()> {
    read_json("docs/schema.json")?;
    Ok(())
}

#[test]
fn schema_json_has_schema_field() -> Result<()> {
    let val = read_json("docs/schema.json")?;
    ensure!(
        val.get("$schema").is_some() || val.get("type").is_some(),
        "schema.json should have $schema or type field"
    );
    Ok(())
}

fn check_schema_copies(name: &str) -> Result<()> {
    let documented = read_json(&format!("docs/{name}"))?;
    let embedded = read_json(&format!("crates/tokmd/schemas/{name}"))?;
    ensure!(
        documented == embedded,
        "docs/{name} and crates/tokmd/schemas/{name} have diverged"
    );
    Ok(())
}

#[test]
fn handoff_schema_json_is_valid() -> Result<()> {
    check_schema_copies("handoff.schema.json")
}

#[test]
fn evidence_packet_schema_matches_embedded_copy() -> Result<()> {
    check_schema_copies("evidence-packet.schema.json")
}

#[test]
fn baseline_schema_json_is_valid() -> Result<()> {
    read_json("docs/baseline.schema.json")?;
    Ok(())
}

// ── SCHEMA.md version consistency ───────────────────────────────────────

#[test]
fn schema_md_core_version_matches_source() -> Result<()> {
    check_documented_version("crates/tokmd-types/src/lib.rs", "SCHEMA_VERSION")
}

#[test]
fn schema_md_analysis_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-analysis-types/src/lib.rs",
        "ANALYSIS_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_cockpit_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/cockpit.rs",
        "COCKPIT_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_context_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/context.rs",
        "CONTEXT_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_context_bundle_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/context.rs",
        "CONTEXT_BUNDLE_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_handoff_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-types/src/context.rs",
        "HANDOFF_SCHEMA_VERSION",
    )
}

#[test]
fn schema_md_baseline_version_matches_source() -> Result<()> {
    check_documented_version(
        "crates/tokmd-analysis-types/src/baseline.rs",
        "BASELINE_VERSION",
    )
}

// ── Reference-CLI doc markers ───────────────────────────────────────────

#[test]
fn reference_cli_has_help_markers() -> Result<()> {
    let content = read_text("docs/reference-cli.md")?;
    // At minimum, the lang command should have markers
    assert!(
        content.contains("<!-- HELP: lang -->"),
        "reference-cli.md should have HELP markers for lang command"
    );
    assert!(
        content.contains("<!-- /HELP: lang -->"),
        "reference-cli.md should have closing HELP markers"
    );
    Ok(())
}

#[test]
fn reference_cli_markers_are_paired() -> Result<()> {
    let content = read_text("docs/reference-cli.md")?;
    let commands = [
        "lang",
        "module",
        "export",
        "run",
        "analyze",
        "badge",
        "diff",
        "context",
        "tools",
        "cockpit",
        "gate",
        "completions",
    ];
    for cmd in &commands {
        let open = format!("<!-- HELP: {cmd} -->");
        let close = format!("<!-- /HELP: {cmd} -->");
        let has_open = content.contains(&open);
        let has_close = content.contains(&close);
        assert_eq!(
            has_open, has_close,
            "Unpaired HELP marker for {cmd}: open={has_open}, close={has_close}"
        );
    }
    Ok(())
}

/// The operating guide, historical summary and workbench all lead to one
/// active roadmap. General link checks strip fragments and skip the repo root.
#[test]
fn planning_pages_share_one_active_roadmap() -> Result<()> {
    let root = workspace_root()?;
    let index: toml::Value = toml::from_str(&read_text(".tokmd-spec/index.toml")?)?;
    let artifacts = index
        .get("artifact")
        .and_then(toml::Value::as_array)
        .context("missing spec-index artifacts")?;
    let mut active = artifacts.iter().filter(|item| {
        item.get("kind").and_then(toml::Value::as_str) == Some("roadmap")
            && item.get("status").and_then(toml::Value::as_str) == Some("active")
    });
    ensure!(
        active
            .next()
            .and_then(|item| item.get("path"))
            .and_then(toml::Value::as_str)
            == Some("ROADMAP.md")
            && active.next().is_none(),
        "index exactly one active roadmap at the repository root"
    );

    let roadmap = read_text("ROADMAP.md")?;
    ensure!(
        roadmap
            .lines()
            .filter(|line| *line == "## Current Roadmap Status")
            .count()
            == 1,
        "the current roadmap anchor must have a unique destination"
    );
    for link in extract_relative_links(&roadmap) {
        ensure!(root.join(&link).exists(), "broken roadmap link to {link}");
    }
    for path in [
        "docs/ROADMAP.md",
        "docs/NOW.md",
        "docs/NEXT.md",
        "docs/release-readiness.md",
    ] {
        ensure!(
            read_text(path)?.contains("](../ROADMAP.md#current-roadmap-status)"),
            "{path} must link to the current roadmap"
        );
    }
    Ok(())
}
