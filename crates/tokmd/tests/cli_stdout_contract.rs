//! The same argv must recover after a broken stdout consumer.

use std::fs;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use tempfile::TempDir;

#[cfg(all(feature = "analysis", feature = "git"))]
mod common;

struct Fixture(TempDir);

impl Fixture {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("tokmd.toml"), "")?;
        // One Rust line, exactly 40 bytes.
        fs::write(
            dir.path().join("sample.rs"),
            "fn main() {} // 01234567890123456789012\n",
        )?;
        Ok(Self(dir))
    }

    fn command(&self, args: &[&str]) -> Command {
        let root = self.0.path();
        let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("tokmd"));
        cmd.current_dir(root)
            .env("TOKMD_CONFIG", root.join("tokmd.toml"))
            .env("XDG_CONFIG_HOME", root)
            .env("APPDATA", root)
            .env("NO_COLOR", "1")
            .env_remove("CLICOLOR_FORCE")
            .env_remove("FORCE_COLOR")
            .env_remove("TOKMD_PROFILE")
            .env_remove("TOKMD_PROGRESS_EVENTS")
            .env_remove("RUST_BACKTRACE")
            .arg("--no-progress")
            .args(args);
        cmd
    }

    fn rejected(&self, args: &[&str]) -> Result<()> {
        // Closing before spawn removes races with short commands and pipe capacity.
        let (reader, writer) = std::io::pipe()?;
        drop(reader);
        check_error(args, self.command(args).stdout(writer).output()?)?;
        #[cfg(target_os = "linux")]
        {
            let full = fs::OpenOptions::new().write(true).open("/dev/full")?;
            check_error(args, self.command(args).stdout(full).output()?)?;
        }
        Ok(())
    }

    fn writable(&self, args: &[&str], code: i32) -> Result<String> {
        let out = self.command(args).output()?;
        ensure!(
            out.status.code() == Some(code) && out.stderr.is_empty(),
            "{args:?}: {out:?}"
        );
        let text = String::from_utf8(out.stdout)?;
        ensure!(text.ends_with('\n'), "{args:?}: missing trailing newline");
        Ok(text)
    }

    fn retry(&self, args: &[&str]) -> Result<String> {
        self.rejected(args)?;
        self.writable(args, 0)
    }
}

fn check_error(args: &[&str], out: Output) -> Result<()> {
    ensure!(out.status.code() == Some(1), "{args:?}: {out:?}");
    let err = String::from_utf8(out.stderr)?;
    let first = err.lines().next().context("missing I/O diagnostic")?;
    ensure!(
        first.starts_with("Error: ") && first.contains("stdout: ") && first.contains("os error "),
        "{args:?}: {err}"
    );
    for forbidden in ["panicked", "network", "VPN", "proxy", "backoff"] {
        ensure!(!err.contains(forbidden), "{args:?}: {err}");
    }
    Ok(())
}

// Model a shell redirecting both streams to a single closed reader (2>&1).
// Inject the handles ourselves because assert_cmd captures them separately.
fn shared_closed_pipe(cmd: &mut Command, expected_exit: i32) -> Result<()> {
    let (reader, writer) = std::io::pipe()?;
    drop(reader);
    let mut child = cmd.stdout(writer.try_clone()?).stderr(writer).spawn()?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait()? {
            ensure!(status.code() == Some(expected_exit), "{cmd:?}: {status}");
            return Ok(());
        }
        if Instant::now() >= deadline {
            child.kill()?;
            child.wait()?;
            anyhow::bail!("timed out: {cmd:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn shared_pipe_keeps_the_output_error_even_with_progress_or_notes() -> Result<()> {
    let f = Fixture::new()?;
    shared_closed_pipe(&mut f.command(&["--version"]), 1)?;
    #[cfg(feature = "alias-tok")]
    shared_closed_pipe(
        Command::new(assert_cmd::cargo::cargo_bin!("tok")).arg("--version"),
        1,
    )?;

    let progress = || {
        let mut cmd = f.command(&["lang", "sample.rs"]);
        cmd.env("TOKMD_PROGRESS_EVENTS", "1");
        cmd
    };
    shared_closed_pipe(&mut progress(), 1)?;
    assert_cmd::Command::from_std(progress())
        .timeout(Duration::from_secs(20))
        .assert()
        .success()
        .stdout(predicates::str::contains("|Rust|1|1|40|10|"))
        .stderr(predicates::str::contains("tokmd.progress"));

    let args = ["check-ignore", "--verbose", "--no-ignore", "sample.rs"];
    shared_closed_pipe(&mut f.command(&args), 1)?;
    assert_cmd::Command::from_std(f.command(&args))
        .timeout(Duration::from_secs(20))
        .assert()
        .code(1)
        .stdout("sample.rs: not ignored\n")
        .stderr(predicates::str::contains("--no-ignore is set"));
    Ok(())
}

#[cfg(all(feature = "analysis", feature = "git"))]
#[test]
fn shared_pipe_preserves_packet_artifacts_before_the_failed_echo() -> Result<()> {
    let f = Fixture::new()?;
    ensure!(common::init_git_repo(f.0.path()));
    ensure!(common::git_add_commit(f.0.path(), "fixture"));
    let args = [
        "packet",
        "generate",
        "--preset",
        "receipt",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "sample.rs",
    ];
    shared_closed_pipe(&mut f.command(&args), 1)?;
    let manifest = f.0.path().join("sensors/tokmd/manifest.json");
    let _: Value = serde_json::from_slice(&fs::read(&manifest)?)?;
    let retry = assert_cmd::Command::from_std(f.command(&args))
        .timeout(Duration::from_secs(20))
        .output()?;
    assert!(retry.status.success(), "{retry:?}");
    assert!(String::from_utf8(retry.stderr)?.contains("context.md"));
    assert_eq!(
        serde_json::from_slice::<Value>(&retry.stdout)?,
        serde_json::from_slice::<Value>(&fs::read(manifest)?)?
    );
    Ok(())
}

#[test]
fn help_version_config_and_init_preserve_stdout() -> Result<()> {
    let f = Fixture::new()?;
    assert_eq!(
        f.retry(&["--version"])?,
        concat!("tokmd ", env!("CARGO_PKG_VERSION"), "\n")
    );
    for args in [["--help"].as_slice(), &["lang", "--help"]] {
        assert!(f.retry(args)?.contains("Usage: tokmd"));
    }
    assert!(
        f.retry(&["--show-config"])?
            .starts_with("tokmd configuration\n\n")
    );
    assert_eq!(
        f.retry(&["init", "--template", "go", "--print"])?,
        "# .tokeignore (Go)\nvendor/\n**/vendor/\nbin/\n**/bin/\n\n# tokmd outputs\n.runs/\n**/.runs/\n"
    );
    assert!(!f.0.path().join(".tokeignore").exists());
    Ok(())
}

#[test]
fn summaries_and_exports_keep_machine_and_human_formats() -> Result<()> {
    let f = Fixture::new()?;
    assert_eq!(
        f.retry(&["sample.rs"])?,
        "|Lang|Code|Lines|Bytes|Tokens|\n|---|---:|---:|---:|---:|\n|Rust|1|1|40|10|\n|**Total**|1|1|40|10|\n"
    );
    assert_eq!(
        f.retry(&["module", "sample.rs", "--format", "tsv"])?,
        "Module\tCode\tLines\tFiles\tBytes\tTokens\tAvg\n(root)\t1\t1\t1\t40\t10\t1\nTotal\t1\t1\t1\t40\t10\t1\n"
    );
    for cmd in ["lang", "module", "export"] {
        let text = f.retry(&[cmd, "sample.rs", "--format", "json"])?;
        assert_eq!(text.lines().count(), 1);
        let receipt: Value = serde_json::from_str(&text)?;
        assert_eq!(receipt["mode"], cmd);
        assert_eq!(receipt["rows"][0]["code"], 1);
    }
    let stream = f.retry(&["export", "sample.rs", "--format", "jsonl"])?;
    let mut lines = stream.lines();
    let meta: Value = serde_json::from_str(lines.next().context("metadata")?)?;
    let row: Value = serde_json::from_str(lines.next().context("row")?)?;
    assert_eq!(meta["type"], "meta");
    assert_eq!(row["path"], "sample.rs");
    assert!(lines.next().is_none());
    let bom: Value =
        serde_json::from_str(&f.retry(&["export", "sample.rs", "--format", "cyclonedx"])?)?;
    assert_eq!(bom["bomFormat"], "CycloneDX");
    assert_eq!(bom["components"][0]["name"], "sample.rs");
    assert_eq!(
        f.retry(&["export", "sample.rs", "--format", "csv"])?,
        "path,module,lang,kind,code,comments,blanks,lines,bytes,tokens\nsample.rs,(root),Rust,parent,1,0,0,1,40,10\n"
    );
    Ok(())
}

#[test]
fn context_only_logs_completed_output() -> Result<()> {
    let f = Fixture::new()?;
    assert_eq!(
        f.retry(&["context", "--mode", "list", "sample.rs"])?,
        "# Context Pack\n\nBudget: 128000 tokens\nUsed: 10 tokens (0.0%)\nFiles: 1\nStrategy: Greedy\n\n\
         |Path|Module|Lang|Used|Tokens|Policy|Code|\n|---|---|---|---:|---:|---|---:|\n|sample.rs|(root)|Rust|10|10|full|1|\n"
    );
    let args = [
        "context",
        "--mode",
        "json",
        "--log",
        "log.jsonl",
        "sample.rs",
    ];
    let log = f.0.path().join("log.jsonl");
    f.rejected(&args)?;
    assert!(!log.exists());
    let output = f.writable(&args, 0)?;
    let receipt: Value = serde_json::from_str(&output)?;
    assert_eq!(receipt["files"][0]["path"], "sample.rs");
    let record: Value = serde_json::from_slice(&fs::read(log)?)?;
    assert_eq!(record["total_bytes"], output.len());
    Ok(())
}

#[test]
fn closed_diagnostics_do_not_interrupt_file_bundles_or_their_logs() -> Result<()> {
    for (flag, target, payload, destination) in [
        ("--output", "one.txt", "one.txt", "file:one.txt"),
        (
            "--bundle-dir",
            "bundle",
            "bundle/bundle.txt",
            "bundle:bundle",
        ),
    ] {
        let f = Fixture::new()?;
        let args = [
            "context",
            "--mode",
            "bundle",
            flag,
            target,
            "--log",
            "log.jsonl",
            "sample.rs",
        ];
        // The file is the destination. A failed status notice must not skip the log.
        shared_closed_pipe(&mut f.command(&args), 0)?;
        let bytes = fs::read(f.0.path().join(payload))?;
        assert_eq!(
            bytes,
            b"// === sample.rs ===\nfn main() {} // 01234567890123456789012\n\n"
        );
        let record: Value = serde_json::from_slice(&fs::read(f.0.path().join("log.jsonl"))?)?;
        assert_eq!(record["output_destination"], destination);
        assert_eq!(record["total_bytes"], bytes.len());
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn bundle_consumer_closing_after_a_prefix_returns_io_error() -> Result<()> {
    use std::io::Read;
    use std::process::Stdio;

    let f = Fixture::new()?;
    // Exceed Linux's default pipe capacity so the producer cannot finish first.
    let source = format!("//{}\nfn main() {{}}\n", "x".repeat(2 * 1024 * 1024));
    fs::write(f.0.path().join("long.rs"), &source)?;
    let args = [
        "context",
        "--mode",
        "bundle",
        "--budget",
        "unlimited",
        "--max-output-bytes",
        "0",
        "long.rs",
    ];
    let mut child = f
        .command(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut reader = child.stdout.take().context("bundle pipe")?;
    let mut prefix = [0; 16];
    let result = reader.read_exact(&mut prefix);
    drop(reader);
    check_error(&args, child.wait_with_output()?)?;
    result?;
    let expected = format!("// === long.rs ===\n{source}\n");
    assert!(expected.as_bytes().starts_with(&prefix));
    assert_eq!(f.writable(&args, 0)?, expected);
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn text_gate_transport_precedes_pass_and_fail_verdicts() -> Result<()> {
    let f = Fixture::new()?;
    let args = [
        "gate",
        "receipt.json",
        "--policy",
        "policy.toml",
        "--format",
        "text",
    ];
    fs::write(f.0.path().join("receipt.json"), r#"{"metric":3}"#)?;
    let policy = f.0.path().join("policy.toml");
    fs::write(&policy, "rules = []\n")?;
    assert_eq!(f.retry(&args)?, "Gate PASSED (0 rules evaluated)\n\n");
    fs::write(
        policy,
        "[[rules]]\nname = \"cap\"\npointer = \"/metric\"\nop = \"lte\"\nvalue = 1\n",
    )?;
    f.rejected(&args)?;
    assert_eq!(
        f.writable(&args, 1)?,
        "Gate FAILED: 1 error(s), 0 warning(s)\n\nPolicy Rules:\n  [FAIL] cap (error)\n        Expected: /metric <= 1\n        Actual: 3\n\n"
    );
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn explain_and_run_keep_newlines_and_artifact_order() -> Result<()> {
    let f = Fixture::new()?;
    let list = f.retry(&["analyze", "--explain", "list"])?;
    assert!(list.starts_with("Available metric/finding keys:\n- archetype\n"));
    assert!(list.ends_with("- whitespace_ratio\n"));
    assert_eq!(
        f.retry(&["analyze", "--explain", "gini"])?,
        "gini: Inequality of file sizes; higher means concentration in fewer files.\n"
    );
    let args = ["run", "sample.rs", "--output-dir", "run"];
    f.rejected(&args)?;
    let receipt = f.0.path().join("run/receipt.json");
    assert!(!receipt.exists());
    assert_eq!(f.writable(&args, 0)?, "Writing run artifacts to: run\n");
    assert!(receipt.is_file());
    Ok(())
}

#[test]
fn documented_stdout_contract_covers_clap_commands_and_formats() -> Result<()> {
    use clap::CommandFactory;
    use std::collections::{BTreeMap, BTreeSet};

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
        for test in tests.split(',') {
            let file = format!("tests/{}.rs", test.trim());
            ensure!(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(&file)
                    .is_file(),
                "missing {file}"
            );
        }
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

#[cfg(feature = "ast")]
#[test]
fn syntax_reports_output_failure_before_invalid_source() -> Result<()> {
    let fixture = Fixture::new()?;
    let args = ["syntax", "missing.rs"];
    fixture.rejected(&args)?;
    let retry = fixture.command(&args).output()?;
    assert_eq!(retry.status.code(), Some(1));
    let receipt: Value = serde_json::from_slice(&retry.stdout)?;
    assert_eq!(receipt["status"], "failed");
    assert!(retry.stdout.ends_with(b"}\n"));
    assert!(String::from_utf8(retry.stderr)?.contains("syntax receipts failed"));
    Ok(())
}
