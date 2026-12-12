//! The same argv must recover after a broken stdout consumer.

use std::fs;
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use tempfile::TempDir;

#[cfg(feature = "git")]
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

    #[cfg(target_os = "linux")]
    fn reject_after_prefix(&self, args: &[&str], expected: &[u8]) -> Result<()> {
        use std::io::Read;
        use std::process::Stdio;
        let mut child = self
            .command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut prefix = vec![0; expected.len()];
        let read = child
            .stdout
            .take()
            .context("child pipe")?
            .read_exact(&mut prefix);
        check_error(args, child.wait_with_output()?)?;
        read?;
        assert_eq!(prefix, expected);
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
        f.retry(&["lang", "sample.rs", "--format", "md"])?,
        f.writable(&["sample.rs"], 0)?
    );
    assert_eq!(
        f.retry(&["lang", "sample.rs", "--format", "tsv"])?,
        "Lang\tCode\tLines\tBytes\tTokens\nRust\t1\t1\t40\t10\nTotal\t1\t1\t40\t10\n"
    );
    assert_eq!(
        f.retry(&["module", "sample.rs", "--format", "md"])?,
        "|Module|Code|Lines|Files|Bytes|Tokens|Avg|\n|---|---:|---:|---:|---:|---:|---:|\n|(root)|1|1|1|40|10|1|\n|**Total**|1|1|1|40|10|1|\n"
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
    assert_eq!(
        f.retry(&["context", "--mode", "bundle", "sample.rs"])?,
        "// === sample.rs ===\nfn main() {} // 01234567890123456789012\n\n"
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

#[test]
fn bundle_input_failure_after_header_keeps_the_source_diagnostic() -> Result<()> {
    let f = Fixture::new()?;
    let path = f.0.path().join("sample.rs");
    let args = [
        "context",
        "--mode",
        "bundle",
        "--compress",
        "--log",
        "log.jsonl",
        "sample.rs",
    ];
    // Compression reads UTF-8 lines after the renderer writes the header.
    fs::write(&path, b"fn main() {} // \xff\n")?;
    let out = f.command(&args).output()?;
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stdout, b"// === sample.rs ===\n");
    let err = String::from_utf8(out.stderr)?;
    assert!(
        err.contains("Failed to read file: sample.rs") && !err.contains("stdout"),
        "{err}"
    );
    assert!(!f.0.path().join("log.jsonl").exists());
    fs::write(path, "fn main() {}\n")?;
    assert_eq!(
        f.writable(&args, 0)?,
        "// === sample.rs ===\nfn main() {}\n\n"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn bundle_consumer_closing_after_a_prefix_returns_io_error() -> Result<()> {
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
        "--log",
        "log.jsonl",
        "long.rs",
    ];
    f.reject_after_prefix(&args, b"// === long.rs ===\n")?;
    let log = f.0.path().join("log.jsonl");
    assert!(!log.exists());
    let expected = format!("// === long.rs ===\n{source}\n");
    assert_eq!(f.writable(&args, 0)?, expected);
    let record: Value = serde_json::from_slice(&fs::read(log)?)?;
    assert_eq!(record["total_bytes"], expected.len());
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

#[cfg(all(target_os = "linux", feature = "analysis"))]
#[test]
fn text_gate_consumer_closing_after_a_prefix_preempts_success() -> Result<()> {
    let f = Fixture::new()?;
    let args = ["gate", "receipt.json", "--policy", "policy.toml"];
    fs::write(f.0.path().join("receipt.json"), r#"{"metric":3}"#)?;
    // Keep a final report line in flight when the consumer closes.
    let name = "x".repeat(2 * 1024 * 1024);
    fs::write(
        f.0.path().join("policy.toml"),
        format!("[[rules]]\nname = \"{name}\"\npointer = \"/metric\"\nop = \"lte\"\nvalue = 3\n"),
    )?;
    f.reject_after_prefix(&args, b"Gate PASSED (1 rules evaluated)\n")?;
    assert_eq!(
        f.writable(&args, 0)?,
        format!("Gate PASSED (1 rules evaluated)\n\nPolicy Rules:\n  [PASS] {name} (error)\n\n")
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

#[cfg(feature = "ast")]
#[test]
fn syntax_reports_output_failure_before_invalid_source() -> Result<()> {
    let fixture = Fixture::new()?;
    let valid: Value = serde_json::from_str(&fixture.retry(&["syntax", "sample.rs"])?)?;
    assert_eq!(valid["status"], "complete");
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

#[cfg(all(feature = "analysis", feature = "git"))]
#[test]
fn evidence_packet_retries_after_rejected_stdout() -> Result<()> {
    let f = Fixture::new()?;
    ensure!(common::init_git_repo(f.0.path()));
    ensure!(common::git_add_commit(f.0.path(), "fixture"));
    let dir = f.0.path().join("sensors/tokmd");
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("analyze.md"), "# Analysis\n")?;
    fs::write(dir.join("context.md"), "# Context\n")?;
    fs::write(
        dir.join("analyze.json"),
        r#"{"status":"complete","warnings":[],"args":{"preset":"receipt"},"source":{"inputs":["sample.rs"]}}"#,
    )?;
    let args = [
        "evidence-packet",
        "--preset",
        "receipt",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "sample.rs",
    ];
    f.rejected(&args)?;
    let path = dir.join("manifest.json");
    let saved: Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(saved["status"], "complete");
    let output = f.writable(&args, 0)?;
    assert_eq!(
        serde_json::from_str::<Value>(&output)?,
        serde_json::from_slice::<Value>(&fs::read(path)?)?
    );
    Ok(())
}

#[test]
fn failed_manifest_is_saved_before_transport_and_status_errors() -> Result<()> {
    let f = Fixture::new()?;
    let args = ["evidence-packet", "sample.rs"];
    f.rejected(&args)?;
    let path = f.0.path().join("sensors/tokmd/manifest.json");
    let saved: Value = serde_json::from_slice(&fs::read(&path)?)?;
    assert_eq!(saved["status"], "failed");
    let retry = f.command(&args).output()?;
    assert_eq!(retry.status.code(), Some(1));
    assert!(String::from_utf8(retry.stderr)?.contains("evidence packet failed"));
    assert!(retry.stdout.ends_with(b"}\n"));
    assert_eq!(serde_json::from_slice::<Value>(&retry.stdout)?, saved);
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn rendered_packets_retry_with_a_final_newline() -> Result<()> {
    let bundle = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/tokmd-packets/minimal"
    );
    let f = Fixture::new()?;
    // Raw stdout from the pre-change binary at 366bfe4e. These presets have
    // no timestamps or paths specific to the checkout.
    for (preset, digest) in [
        (
            "bun-ub-handoff",
            "54bda12b18ad1c3b11f004d6bf5bc4af583344abe078b7195484a32ffa0484b1",
        ),
        (
            "bun-ub-pr-body",
            "81730724c5ed9147a8c546dc5f6637228532f3633eb3478c117e4eda969e3004",
        ),
        (
            "bun-ub-ledger-note",
            "b84dbe43fc0b5dc46bee7fa84a1d4b464d373abaecf38748c858f54556c68748",
        ),
        (
            "bun-ub-review-map",
            "da3493750dd8c57068acc127fa2000678774698add05f59a59201bf0f6fa3be8",
        ),
        (
            "bun-ub-next-pick",
            "855519f5d684014eafd4a72399bf02c0d25e41f23989c325ab295fdb7c654bc7",
        ),
    ] {
        let text = f.retry(&["render", "--from-packets", bundle, "--preset", preset])?;
        assert_eq!(
            blake3::hash(text.as_bytes()).to_hex().as_str(),
            digest,
            "{preset}: {text}"
        );
        assert!(text.contains(&format!("\nPreset: `{preset}`\n")));
        assert!(text.ends_with("- Does not provide a merge verdict.\n"));
        if preset == "bun-ub-handoff" {
            assert!(text.starts_with("# Bun UB implementer handoff\n"));
            assert!(text.contains("## Candidate Identity"));
        }
    }
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn git_reports_preserve_artifacts_and_exact_framing() -> Result<()> {
    let f = Fixture::new()?;
    let root = f.0.path();
    ensure!(common::init_git_repo(root));
    ensure!(common::git_add_commit(root, "fixture"));
    let artifacts = root.join("artifacts/tokmd");
    let sensor_mode = ["cockpit", "--base", "HEAD", "--sensor-mode"];
    f.rejected(&sensor_mode)?;
    assert!(artifacts.join("report.json").is_file());
    let retry = f.command(&sensor_mode).output()?;
    ensure!(retry.status.success() && retry.stdout.ends_with(b"}"));
    assert_eq!(
        serde_json::from_slice::<Value>(&retry.stdout)?["mode"],
        "cockpit"
    );

    // JSON includes the generation time. Check the framing and the literal
    // result of comparing HEAD to itself. Text reports are stable byte-for-byte.
    let args = ["cockpit", "--base", "HEAD", "--format", "json"];
    f.rejected(&args)?;
    let json = f.command(&args).output()?;
    ensure!(json.status.success() && json.stderr.is_empty(), "{json:?}");
    assert!(json.stdout.starts_with(b"{\n  \""));
    assert!(json.stdout.ends_with(b"\n}"));
    let receipt: Value = serde_json::from_slice(&json.stdout)?;
    assert_eq!(receipt["mode"], "cockpit");
    assert_eq!(receipt["change_surface"]["files_changed"], 0);
    for (format, heading, digest) in [
        (
            "md",
            "## Glass Cockpit\n",
            "1b14228b41fcbc782a22637ac0423dffa80376844c4600fc7c57beadb31c10f4",
        ),
        (
            "comment",
            "## Glass Cockpit Summary\n",
            "ca67d5dbe2a9aaa33faa7541f2d8565e13d4b09da4a4d0b17ff3e3d30e7310a7",
        ),
        (
            "sections",
            "<!-- SECTION:COCKPIT -->\n",
            "bc61152aa1cae037d387b71ff13c1876234163332c4b2f1e510dd2abd2b735b4",
        ),
    ] {
        let text = f.retry(&["cockpit", "--base", "HEAD", "--format", format])?;
        assert!(
            text.starts_with(heading) && text.ends_with("\n\n"),
            "{format}"
        );
        assert_eq!(
            blake3::hash(text.as_bytes()).to_hex().as_str(),
            digest,
            "{format}: {text}"
        );
    }

    for (format, name) in [("md", "comment.md"), ("json", "report.json")] {
        // Neither the cockpit invocation nor the previous format may supply
        // the files that must already exist when this stdout write fails.
        let artifacts = root.join(format);
        let report = format!("{format}/report.json");
        let args = [
            "sensor", "--base", "HEAD", "--format", format, "--output", &report,
        ];
        f.rejected(&args)?;
        for path in ["comment.md", "report.json", "extras/cockpit_receipt.json"] {
            ensure!(
                artifacts.join(path).metadata()?.len() > 0,
                "{format}: empty {path}"
            );
        }
        let retry = f.command(&args).output()?;
        ensure!(retry.status.success(), "{retry:?}");
        assert_eq!(retry.stdout.ends_with(b"\n"), format == "md");
        assert_eq!(retry.stdout, fs::read(artifacts.join(name))?);
    }
    Ok(())
}
