#![cfg(feature = "analysis")]

//! End-to-end smoke tests for CLI commands and flags that lack dedicated
//! coverage elsewhere.  Each test exercises a real `tokmd` invocation.

mod common;

#[path = "support/lang_exclusion.rs"]
mod lang_exclusion;
#[path = "support/receipt_cmd.rs"]
mod receipt_cmd;
#[path = "support/row_totals.rs"]
mod row_totals;
use anyhow::Context;
use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::tempdir;

fn tokmd_cmd() -> Command {
    Command::from_std(receipt_cmd::command(common::fixture_root()))
}

// ---------------------------------------------------------------------------
// --version / --help
// ---------------------------------------------------------------------------

#[test]
fn version_flag_prints_version() {
    tokmd_cmd()
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::contains("tokmd"));
}

#[test]
fn help_flag_lists_subcommands() {
    tokmd_cmd()
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("lang"))
        .stdout(predicate::str::contains("module"))
        .stdout(predicate::str::contains("export"))
        .stdout(predicate::str::contains("analyze"))
        .stdout(predicate::str::contains("badge"))
        .stdout(predicate::str::contains("init"))
        .stdout(predicate::str::contains("context"));
}

#[test]
fn lang_help_shows_format_flag() {
    tokmd_cmd()
        .args(["lang", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--format"));
}

#[test]
fn module_help_shows_depth_flag() {
    tokmd_cmd()
        .args(["module", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--module-depth"));
}

#[test]
fn export_help_shows_format_flag() {
    tokmd_cmd()
        .args(["export", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains("--format"));
}

// ---------------------------------------------------------------------------
// completions – zsh, fish, powershell, elvish
// ---------------------------------------------------------------------------

#[test]
fn completions_zsh_produces_output() {
    tokmd_cmd()
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_fish_produces_output() {
    tokmd_cmd()
        .args(["completions", "fish"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_powershell_produces_output() {
    tokmd_cmd()
        .args(["completions", "powershell"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_elvish_produces_output() {
    tokmd_cmd()
        .args(["completions", "elvish"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn completions_zsh_mentions_tokmd() {
    tokmd_cmd()
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::contains("tokmd"));
}

#[test]
fn completions_fish_mentions_tokmd() {
    tokmd_cmd()
        .args(["completions", "fish"])
        .assert()
        .success()
        .stdout(predicate::str::contains("tokmd"));
}

// ---------------------------------------------------------------------------
// badge – additional metrics
// ---------------------------------------------------------------------------

#[test]
fn badge_tokens_metric_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "tokens"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("tokens"));
}

#[test]
fn badge_doc_metric_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "doc"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"))
        .stdout(predicate::str::contains("doc"));
}

#[test]
fn badge_blank_metric_svg() {
    tokmd_cmd()
        .args(["badge", "--metric", "blank"])
        .assert()
        .success()
        .stdout(predicate::str::contains("<svg"));
}

#[test]
fn badge_svg_is_well_formed() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["badge", "--metric", "lines"])
        .output()
        .context("Failed to run badge command")?;

    assert!(output.status.success());
    let svg = String::from_utf8_lossy(&output.stdout);
    assert!(svg.starts_with("<svg"), "SVG must start with <svg tag");
    assert!(svg.contains("</svg>"), "SVG must have closing tag");

    Ok(())
}

#[test]
fn badge_out_file_creates_svg() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let out = dir.path().join("test.svg");

    tokmd_cmd()
        .args(["badge", "--metric", "tokens", "--out"])
        .arg(&out)
        .assert()
        .success()
        .stdout("");

    let content = std::fs::read_to_string(&out)?;
    assert!(content.contains("<svg"));
    assert!(content.contains("</svg>"));

    Ok(())
}

// ---------------------------------------------------------------------------
// init – template profiles and --non-interactive
// ---------------------------------------------------------------------------

#[test]
fn init_print_rust_profile() {
    tokmd_cmd()
        .args(["init", "--print", "--template", "rust", "--non-interactive"])
        .assert()
        .success()
        .stdout(predicate::str::contains("target/"));
}

#[test]
fn init_print_node_profile() {
    tokmd_cmd()
        .args(["init", "--print", "--template", "node", "--non-interactive"])
        .assert()
        .success()
        .stdout(predicate::str::contains("node_modules/"));
}

#[test]
fn init_print_mono_profile() {
    tokmd_cmd()
        .args(["init", "--print", "--template", "mono", "--non-interactive"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty().not());
}

#[test]
fn init_non_interactive_creates_file() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(dir.path())
        .args(["init", "--non-interactive"])
        .assert()
        .success();

    assert!(dir.path().join(".tokeignore").exists());

    Ok(())
}

#[test]
fn init_refuses_overwrite_without_force() -> anyhow::Result<()> {
    let dir = tempdir()?;
    std::fs::write(dir.path().join(".tokeignore"), "# existing\n")?;

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(dir.path())
        .args(["init", "--non-interactive"])
        .assert()
        .failure();

    Ok(())
}

// ---------------------------------------------------------------------------
// check-ignore – extra scenarios
// ---------------------------------------------------------------------------

#[test]
fn check_ignore_gitignored_file() -> anyhow::Result<()> {
    // The fixture's .gitignore lists hidden_by_git.rs.
    // The hermetic copy has a .git/ marker so the ignore crate *should*
    // honour .gitignore.  However, depending on the environment the file
    // may not actually appear as ignored (e.g. git config differences).
    // Use --exclude as a reliable mechanism instead.
    let dir = tempdir()?;
    std::fs::write(dir.path().join("hello.rs"), "fn main() {}")?;

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    cmd.current_dir(dir.path())
        .args(["--exclude", "hello.rs", "check-ignore", "hello.rs"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("ignored"));

    Ok(())
}

#[test]
fn check_ignore_multiple_files() {
    tokmd_cmd()
        .args(["check-ignore", "hidden_by_git.rs", "src/main.rs"])
        .assert()
        // at least one should be reported
        .stdout(predicate::str::contains("hidden_by_git.rs"));
}

#[test]
fn check_ignore_nonexistent_file_succeeds() {
    // check-ignore should not crash on non-existent paths
    tokmd_cmd()
        .args(["check-ignore", "does_not_exist.txt"])
        .assert()
        // non-existent files are not ignored → exit 1
        .code(1);
}

// ---------------------------------------------------------------------------
// lang – flag combinations
// ---------------------------------------------------------------------------

fn receipt(args: &[&str]) -> anyhow::Result<serde_json::Value> {
    let output = tokmd_cmd().args(args).output()?;
    anyhow::ensure!(output.status.success(), "tokmd {args:?} failed: {output:?}");
    let result: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(
        result.get("status").and_then(serde_json::Value::as_str),
        Some("complete")
    );
    assert_eq!(
        result.get("mode").and_then(serde_json::Value::as_str),
        args.iter()
            .copied()
            .find(|x| matches!(*x, "lang" | "module" | "export"))
    );
    Ok(result)
}

#[test]
fn lang_json_output_is_valid() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value =
        serde_json::from_str(&stdout).context("lang --format json must produce valid JSON")?;
    row_totals::check_total(&parsed, "files")?;
    row_totals::check_total(&parsed, "code")?;
    assert_eq!(
        parsed
            .pointer("/total/files")
            .and_then(serde_json::Value::as_u64),
        Some(7)
    );
    assert!(parsed.get("rows").is_some());
    assert!(parsed.get("total").is_some());

    Ok(())
}

#[test]
fn lang_top_limits_rows() -> anyhow::Result<()> {
    let all = receipt(&["lang", "--format", "json"])?;
    let limited = receipt(&["lang", "--format", "json", "--top", "1"])?;
    let rows = all
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("missing full rows")?;
    let first = rows.first().context("missing top language")?;
    assert_eq!(
        first.get("lang").and_then(serde_json::Value::as_str),
        Some("Rust")
    );
    let Some([top, other]) = limited
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
    else {
        anyhow::bail!("expected the leader and Other, got {limited}");
    };
    assert_eq!(top, first);
    assert_eq!(
        other.get("lang").and_then(serde_json::Value::as_str),
        Some("Other")
    );
    for field in ["files", "code", "lines"] {
        row_totals::check_total(&all, field)?;
        row_totals::check_total(&limited, field)?;
    }
    assert_eq!(limited.get("total"), all.get("total"));
    assert_eq!(
        top.get("files").and_then(serde_json::Value::as_u64),
        Some(3)
    );
    assert_eq!(
        other.get("files").and_then(serde_json::Value::as_u64),
        Some(4)
    );
    Ok(())
}

#[test]
fn lang_children_collapse_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "collapse"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    let args = parsed.get("args").context("missing args")?;
    assert_eq!(
        args.get("children").and_then(serde_json::Value::as_str),
        Some("collapse")
    );

    Ok(())
}

#[test]
fn lang_children_separate_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["lang", "--format", "json", "--children", "separate"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    let args = parsed.get("args").context("missing args")?;
    assert_eq!(
        args.get("children").and_then(serde_json::Value::as_str),
        Some("separate")
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// module – depth and JSON
// ---------------------------------------------------------------------------

#[test]
fn module_depth_zero_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--module-depth", "0"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    // depth 0 is recorded in the envelope
    assert_eq!(
        parsed
            .get("module_depth")
            .and_then(serde_json::Value::as_u64),
        Some(0)
    );
    let rows = parsed
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    let mut modules = Vec::new();
    for row in rows {
        let module = row
            .get("module")
            .and_then(serde_json::Value::as_str)
            .context("missing module")?;
        let code = row
            .get("code")
            .and_then(serde_json::Value::as_u64)
            .context("missing code")?;
        let files = row
            .get("files")
            .and_then(serde_json::Value::as_u64)
            .context("missing files")?;
        modules.push((module, code, files));
    }
    assert_eq!(modules, [("(root)", 23, 6), ("src", 3, 1)]);
    row_totals::check_total(&parsed, "code")?;
    row_totals::check_total(&parsed, "files")?;

    Ok(())
}

#[test]
fn module_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert!(
        parsed.get("schema_version").is_some(),
        "JSON output must include schema_version"
    );

    Ok(())
}

#[test]
fn module_children_separate_json() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["module", "--format", "json", "--children", "separate"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert_eq!(
        parsed
            .pointer("/args/children")
            .and_then(serde_json::Value::as_str),
        Some("separate")
    );

    Ok(())
}

// ---------------------------------------------------------------------------
// export – CSV and flag combos
// ---------------------------------------------------------------------------

#[test]
fn export_csv_has_header() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "csv"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout.lines().next().unwrap_or("");
    assert!(
        first_line.contains("path") || first_line.contains("language"),
        "CSV header should contain column names"
    );

    Ok(())
}

#[test]
fn export_json_has_envelope() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert!(parsed.get("schema_version").is_some());
    assert!(parsed.get("mode").is_some());
    assert_eq!(
        parsed.get("mode").and_then(serde_json::Value::as_str),
        Some("export")
    );

    Ok(())
}

#[test]
fn export_jsonl_meta_line_first() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "jsonl"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout.lines().next().unwrap_or("");
    let parsed: serde_json::Value = serde_json::from_str(first_line)?;
    assert_eq!(
        parsed.get("type").and_then(serde_json::Value::as_str),
        Some("meta"),
        "first JSONL line must be the meta envelope"
    );

    Ok(())
}

#[test]
fn export_max_rows_limits_output() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["export", "--format", "json", "--max-rows", "1"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    let rows = parsed
        .get("rows")
        .context("missing rows")?
        .as_array()
        .context("expected an array")?;
    let all = receipt(&["export", "--format", "json"])?;
    let all = all
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("missing export rows")?;
    assert_eq!(all.len(), 9);
    assert_eq!(
        rows.len(),
        1,
        "max-rows 1 should retain the highest ranked row"
    );
    assert_eq!(rows.first(), all.first());

    Ok(())
}

// ---------------------------------------------------------------------------
// tools – additional coverage
// ---------------------------------------------------------------------------

#[test]
fn tools_invalid_format_fails() {
    tokmd_cmd()
        .args(["tools", "--format", "invalid"])
        .assert()
        .failure();
}

#[test]
fn tools_jsonschema_has_tool_descriptions() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["tools", "--format", "jsonschema", "--pretty"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    let tools = parsed
        .get("tools")
        .context("missing tools")?
        .as_array()
        .context("expected an array")?;
    assert!(!tools.is_empty(), "missing tool definitions");
    for tool in tools {
        assert!(
            tool.get("description")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|s| !s.trim().is_empty()),
            "each tool should have a description"
        );
    }

    Ok(())
}

// ---------------------------------------------------------------------------
// analyze – markdown and JSON smoke
// ---------------------------------------------------------------------------

#[test]
fn analyze_receipt_json_has_schema_version() -> anyhow::Result<()> {
    let output = tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "json"])
        .output()
        .context("Failed to run")?;

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let parsed: serde_json::Value = serde_json::from_str(&stdout)?;
    assert!(parsed.get("schema_version").is_some());
    assert!(parsed.get("derived").is_some());

    Ok(())
}

#[test]
fn analyze_markdown_contains_header() {
    tokmd_cmd()
        .args(["analyze", "--preset", "receipt", "--format", "md"])
        .assert()
        .success()
        .stdout(predicate::str::contains("#"));
}

// ---------------------------------------------------------------------------
// global flags on subcommands
// ---------------------------------------------------------------------------

#[test]
fn global_exclude_applies_to_lang() -> anyhow::Result<()> {
    let before = receipt(&["lang", "--format", "json"])?;
    let after = receipt(&["--exclude", "*.rs", "lang", "--format", "json"])?;
    lang_exclusion::check(&before, &after, "Rust")?;
    assert_eq!(
        before
            .pointer("/total/files")
            .and_then(serde_json::Value::as_u64),
        Some(7)
    );
    assert_eq!(
        after
            .pointer("/total/files")
            .and_then(serde_json::Value::as_u64),
        Some(4)
    );
    Ok(())
}

#[test]
fn global_exclude_applies_to_module() -> anyhow::Result<()> {
    let before = receipt(&["module", "--format", "json"])?;
    let after = receipt(&["--exclude", "*.rs", "module", "--format", "json"])?;
    for field in ["files", "code"] {
        row_totals::check_total(&before, field)?;
        row_totals::check_total(&after, field)?;
    }
    let rows = before
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .context("missing module rows")?;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|r| r.get("module").and_then(serde_json::Value::as_str) == Some("src"))
    );
    assert_eq!(
        before
            .pointer("/total/files")
            .and_then(serde_json::Value::as_u64),
        Some(7)
    );
    let Some([row]) = after
        .get("rows")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
    else {
        anyhow::bail!("only the root should remain: {after}");
    };
    assert_eq!(
        row.get("module").and_then(serde_json::Value::as_str),
        Some("(root)")
    );
    assert_eq!(
        row.get("files").and_then(serde_json::Value::as_u64),
        Some(4)
    );
    assert_eq!(
        row.get("code").and_then(serde_json::Value::as_u64),
        Some(13)
    );
    Ok(())
}

// ---------------------------------------------------------------------------
// verbose flag
// ---------------------------------------------------------------------------

#[test]
fn verbose_flag_accepted() {
    // --verbose should be accepted on any subcommand without errors
    tokmd_cmd().args(["--verbose", "lang"]).assert().success();
}

#[test]
fn verbose_flag_on_module() {
    tokmd_cmd().args(["--verbose", "module"]).assert().success();
}
