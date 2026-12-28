//! W101 - Release validation source-closure guards.
//!
//! These tests protect files that hosted Nix validation needs inside filtered
//! check sources. They are intentionally text-level because `flake.nix` owns the
//! actual filter and hosted Nix remains the authoritative sandbox proof.

use std::path::Path;

use anyhow::{Context, Result};

fn workspace_root() -> Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask must have a workspace parent")
}

// Limit the text guard to this flake's filter and check arguments. Treat
// comment-only matches as absent. This is deliberately not a Nix evaluator.
fn without_comments(flake: &str) -> String {
    let mut result = String::with_capacity(flake.len());
    let mut in_comment = false;
    for mut line in flake.lines() {
        loop {
            if in_comment {
                let Some((_, rest)) = line.split_once("*/") else {
                    break;
                };
                line = rest;
                in_comment = false;
            }
            let Some((prefix, rest)) = line
                .split_once("/*")
                .filter(|(prefix, _)| !prefix.contains('#'))
            else {
                result.push_str(line.split_once('#').map_or(line, |(code, _)| code));
                break;
            };
            result.push_str(prefix);
            result.push(' ');
            // A hash after the opener belongs to the comment until its end.
            line = rest;
            in_comment = true;
        }
        result.push('\n');
    }
    result
}

fn keeps_top_level_fixtures(flake: &str) -> bool {
    let active = without_comments(flake);
    let mut lines = active.lines().map(str::trim);
    if !lines.any(|line| line.starts_with("mkCheckSrc =")) {
        return false;
    }
    let mut source = lines.by_ref().take_while(|line| *line != "};");
    if !source.any(|line| line.starts_with("filter ="))
        || !source.any(|line| {
            line.strip_prefix("||")
                .is_some_and(|clause| clause.trim() == r#"(pkgs.lib.hasInfix "/fixtures/" p)"#)
        })
    {
        return false;
    }

    if !lines.any(|line| line.starts_with("checks =")) {
        return false;
    }
    let mut checks = lines.take_while(|line| *line != "in");
    checks.any(|line| line == "src = mkCheckSrc craneLib pkgs;")
        && checks.any(|line| line == "checkArgs = {")
        && checks
            .take_while(|line| *line != "};")
            .any(|line| line == "inherit src;")
}

#[test]
fn nix_check_source_keeps_top_level_fixtures() -> Result<()> {
    let flake = std::fs::read_to_string(workspace_root()?.join("flake.nix"))
        .context("read the workspace flake.nix")?;
    assert!(
        keeps_top_level_fixtures(&flake),
        "mkCheckSrc must keep top-level fixtures and supply the Nix check source"
    );
    Ok(())
}

#[test]
fn fixture_clause_must_belong_to_the_check_filter() {
    let clause = r#"|| (pkgs.lib.hasInfix "/fixtures/" p)"#;
    let check = "mkCheckSrc = lib.cleanSourceWith {\n  filter = path: type:\n    keep path";
    let wiring =
        "checks = let\nsrc = mkCheckSrc craneLib pkgs;\ncheckArgs = {\ninherit src;\n};\nin";
    let flake = format!("{check}\n{clause}\n;\n}};\n{wiring}");
    assert!(keeps_top_level_fixtures(&flake));
    for active in [
        format!("{clause} /* used by CLI */"),
        format!("/* see #523 */\n{clause}"),
        format!("/* see #523 */ {clause} /* used by CLI */ # note"),
    ] {
        assert!(keeps_top_level_fixtures(&flake.replace(clause, &active)));
    }
    for inactive in [format!("# {clause}"), format!("/*\n{clause}\n*/")] {
        assert!(!keeps_top_level_fixtures(&flake.replace(clause, &inactive)));
    }
    assert!(!keeps_top_level_fixtures(&format!(
        "{clause}\n{check};\n}};\n{clause}\n{wiring}"
    )));
    assert!(!keeps_top_level_fixtures(
        &flake.replace("mkCheckSrc craneLib pkgs", "mkBuildSrc craneLib")
    ));
    assert!(!keeps_top_level_fixtures(
        &flake.replace("inherit src;", "# inherit src;")
    ));
}

#[test]
fn syntax_native_boundary_fixture_exists_for_nix_checks() -> Result<()> {
    let fixture = workspace_root()?
        .join("fixtures")
        .join("syntax")
        .join("typescript")
        .join("native_boundary.ts");

    assert!(
        fixture.is_file(),
        "{} must exist for cli_syntax_integration include_str! and Nix checks",
        fixture.display()
    );
    Ok(())
}
