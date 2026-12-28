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

// This layout guard recognizes the flake's quoted and indented literals, not
// arbitrary Nix expressions. Keep literal contents on one logical line so a
// fixture-shaped line inside a multiline string cannot count as a filter rule.
fn active_source(flake: &str) -> String {
    let mut result = String::with_capacity(flake.len());
    let mut chars = flake.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '#' => {
                if chars.any(|c| c == '\n') {
                    result.push('\n');
                }
            }
            '/' if chars.next_if_eq(&'*').is_some() => {
                result.push(' ');
                while let Some(c) = chars.next() {
                    if c == '*' && chars.next_if_eq(&'/').is_some() {
                        break;
                    }
                    if c == '\n' {
                        result.push(c);
                    }
                }
            }
            '"' => {
                result.push(ch);
                let mut escaped = false;
                for c in chars.by_ref() {
                    // A semicolon inside a literal cannot end the filter.
                    result.push(if matches!(c, '\n' | ';') { ' ' } else { c });
                    if c == '"' && !escaped {
                        break;
                    }
                    escaped = c == '\\' && !escaped;
                }
            }
            '\'' if chars.next_if_eq(&'\'').is_some() => {
                // The expected clause uses a double-quoted path. Skip the
                // contents of indented literals, including their escapes.
                result.push_str("''");
                while let Some(c) = chars.next() {
                    if c == '\'' && chars.next_if_eq(&'\'').is_some() {
                        if chars.next_if_eq(&'\\').is_some() {
                            let _ = chars.next();
                        } else if chars.next_if(|&c| matches!(c, '\'' | '$')).is_none() {
                            break;
                        }
                    }
                }
            }
            _ => result.push(ch),
        }
    }
    result
}

// The filter in this flake has an optional, multiline let ... in prelude.
// Its bindings end in semicolons. Only examine the returned disjunction,
// stopping at the first statement boundary, even if another attribute follows.
fn filter_keeps_fixtures<'a>(lines: impl Iterator<Item = &'a str>) -> bool {
    let mut source = lines.take_while(|line| *line != "};").peekable();
    if !source.any(|line| line == "filter = path: type:") {
        return false;
    }
    if source.next_if_eq(&"let").is_some() && !source.any(|line| line == "in") {
        return false;
    }
    let mut found = false;
    for line in source {
        let end = line.split_once(';');
        let expression = end.map_or(line, |(left, _)| left);
        found |= expression
            .strip_prefix("||")
            .is_some_and(|clause| clause.trim() == r#"(pkgs.lib.hasInfix "/fixtures/" p)"#);
        if let Some((_, rest)) = end {
            return rest.trim().is_empty() && found;
        }
    }
    false
}

// Accept the flake's simple, one-line options. A right-hand merge can
// replace src, including via an inherit, computed key or another merge.
fn no_source_override<'a>(lines: &mut impl Iterator<Item = &'a str>, end: &str) -> bool {
    for line in lines {
        if line == end {
            return true;
        }
        let Some((key, value)) = line.strip_suffix(';').and_then(|s| s.split_once('=')) else {
            return false;
        };
        let key = key.trim();
        if key.is_empty()
            || key == "src"
            || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || value.contains([';', '{', '}'])
        {
            return false;
        }
    }
    false
}

fn keeps_top_level_fixtures(flake: &str) -> bool {
    let active = active_source(flake);
    let mut lines = active
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    if !lines.any(|line| line.starts_with("mkCheckSrc ="))
        || !filter_keeps_fixtures(lines.by_ref())
        || !lines.any(|line| line.starts_with("checks ="))
    {
        return false;
    }

    let mut declarations = lines.by_ref().take_while(|line| *line != "in");
    if !declarations.any(|line| line == "src = mkCheckSrc craneLib pkgs;")
        || !declarations.any(|line| line == "checkArgs = {")
        || declarations.next() != Some("inherit src;")
        || !no_source_override(&mut declarations, "};")
    {
        return false;
    }
    // Consume the rest of the let block. Dependency builders are not checks.
    declarations.for_each(drop);
    lines.next() == Some("{")
        && lines.next() == Some("clippy = craneLib.cargoClippy (checkArgs // {")
        && no_source_override(&mut lines, "});")
        && lines.next() == Some("fmt = craneLib.cargoFmt { inherit src; };")
        && lines.next() == Some("test = craneLib.cargoTest (checkArgs // {")
        && no_source_override(&mut lines, "});")
        && lines.next() == Some("});")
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

fn sample_flake(rules: &str) -> String {
    let check = "mkCheckSrc = lib.cleanSourceWith {\n  filter = path: type:\n    keep path";
    let wiring = r#"checks = forAllSystems (system:
  let
    src = mkCheckSrc craneLib pkgs;
    checkArgs = {
      inherit src;
    };
  in
  {
    clippy = craneLib.cargoClippy (checkArgs // {
    });
    fmt = craneLib.cargoFmt { inherit src; };
    test = craneLib.cargoTest (checkArgs // {
    });
  });"#;
    format!("{check}\n{rules}\n;\n}};\n{wiring}")
}

#[test]
fn quoted_markers_cannot_hide_or_supply_the_fixture_clause() {
    let clause = r#"|| (pkgs.lib.hasInfix "/fixtures/" p)"#;
    let check = |rules: &str| keeps_top_level_fixtures(&sample_flake(rules));
    for value in [
        r##""#notes""##,
        r#""/*""#,
        r##""\"#notes""##,
        "''#notes''",
        "''/*''",
    ] {
        let condition = format!("|| (baseName == {value})");
        assert!(check(&format!("{condition}\n{clause}")), "{value}");
        assert!(!check(&format!("{condition} /*\n{clause}\n*/")), "{value}");
    }
    assert!(!check(&format!("|| (baseName == ''\n{clause}\n'')")));
}

#[test]
fn fixture_clause_must_belong_to_the_check_filter() {
    let clause = r#"|| (pkgs.lib.hasInfix "/fixtures/" p)"#;
    let flake = sample_flake(clause);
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
    let outside = sample_flake("").replace("checks =", &format!("{clause}\nchecks ="));
    assert!(!keeps_top_level_fixtures(&format!("{clause}\n{outside}")));
    assert!(!keeps_top_level_fixtures(
        &flake.replace("mkCheckSrc craneLib pkgs", "mkBuildSrc craneLib")
    ));
    assert!(!keeps_top_level_fixtures(
        &flake.replace("inherit src;", "# inherit src;")
    ));
}

#[test]
fn fixture_clause_must_precede_the_filter_terminator() {
    let clause = r#"|| (pkgs.lib.hasInfix "/fixtures/" p)"#;
    let misplaced = sample_flake(&format!(
        ";\nsrc = let p = \"/fixtures/\"; in\nif false\n{clause}\nthen ./. else ./."
    ));
    assert!(!keeps_top_level_fixtures(&misplaced));
    let last = sample_flake(clause).replace(")\n;", ");");
    assert!(keeps_top_level_fixtures(&last));
    let quoted = sample_flake(&format!("|| (baseName == \"semi;colon\")\n{clause}"));
    assert!(keeps_top_level_fixtures(&quoted));
}

#[test]
fn emitted_checks_must_use_the_filtered_source() {
    let flake = sample_flake(r#"|| (pkgs.lib.hasInfix "/fixtures/" p)"#);
    for call in ["cargoClippy", "cargoTest"] {
        let start = format!("craneLib.{call} (checkArgs // {{");
        for replacement in [
            format!("craneLib.{call} (otherArgs // {{"),
            format!("{start}\nsrc = ./.;"),
            format!("{start}\ninherit (other) src;"),
            format!("{start}\n}} // {{ src = ./.;"),
        ] {
            assert!(!keeps_top_level_fixtures(
                &flake.replace(&start, &replacement)
            ));
        }
    }
    assert!(!keeps_top_level_fixtures(&flake.replace(
        "cargoFmt { inherit src; }",
        "cargoFmt { src = ./.; }"
    )));
    assert!(!keeps_top_level_fixtures(&flake.replace(
        "inherit src;\n    };",
        "inherit src;\n    } // { src = ./.; };"
    )));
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
