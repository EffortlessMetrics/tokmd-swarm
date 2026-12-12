//! Exercise the remaining command families and mixed file/stdout contracts.

use super::{finish, tokmd};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::fs;
use std::process::{Command, Output};
use tempfile::TempDir;

struct Fixture(TempDir);

impl Fixture {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("tokmd.toml"), "")?;
        fs::write(dir.path().join("main.rs"), "fn main() {}\n")?;
        Ok(Self(dir))
    }

    fn command(&self, args: &[&str]) -> Command {
        tokmd(self.0.path(), args)
    }

    fn reject(&self, args: &[&str], artifact: &str) -> Result<()> {
        let (reader, writer) = std::io::pipe()?;
        drop(reader);
        let output = finish(self.command(args).stdout(writer))?;
        assert_transport_error(&output, artifact)?;
        #[cfg(target_os = "linux")]
        {
            let full = fs::OpenOptions::new().write(true).open("/dev/full")?;
            let output = finish(self.command(args).stdout(full))?;
            assert_transport_error(&output, artifact)?;
        }
        Ok(())
    }

    fn recover(&self, args: &[&str], artifact: &str) -> Result<Vec<u8>> {
        self.reject(args, artifact)?;
        let out = finish(&mut self.command(args))?;
        ensure!(
            out.status.success() && !out.stdout.is_empty(),
            "{args:?}: {out:?}"
        );
        Ok(out.stdout)
    }
}

fn assert_transport_error(output: &Output, artifact: &str) -> Result<()> {
    let stderr = std::str::from_utf8(&output.stderr)?;
    ensure!(output.status.code() == Some(1), "{artifact}: {output:?}");
    ensure!(
        stderr.contains(&format!("{artifact} to stdout: ")),
        "{artifact}: {stderr}"
    );
    ensure!(!stderr.contains("panicked"), "{stderr}");
    for hint in ["network", "VPN", "backoff", "transient"] {
        ensure!(!stderr.contains(hint), "misleading stdout advice: {stderr}");
    }
    Ok(())
}

#[test]
fn help_version_config_and_init_report_transport_errors() -> Result<()> {
    let fixture = Fixture::new()?;
    for args in [["--help"].as_slice(), &["--version"], &["help", "lang"]] {
        let bytes = fixture.recover(args, "CLI help or version")?;
        ensure!(bytes.ends_with(b"\n"), "{args:?}");
    }
    let report = fixture.recover(&["--show-config"], "configuration report")?;
    ensure!(report.starts_with(b"tokmd configuration\n"));
    let template = fixture.recover(&["init", "--print"], "init template")?;
    ensure!(template.starts_with(b"# .tokeignore\n"));
    ensure!(!fixture.0.path().join(".tokeignore").exists());
    Ok(())
}

#[test]
fn default_and_explicit_summary_formats_recover() -> Result<()> {
    let fixture = Fixture::new()?;
    let md = b"|Lang|Code|Lines|Bytes|Tokens|\n|---|---:|---:|---:|---:|\n|Rust|1|1|40|10|\n|**Total**|1|1|40|10|\n";
    assert_eq!(fixture.recover(&["main.rs"], "lang report")?, md);
    for cmd in ["lang", "module"] {
        for format in ["md", "tsv", "json"] {
            let bytes = fixture.recover(
                &[cmd, "main.rs", "--format", format],
                &format!("{cmd} report"),
            )?;
            ensure!(bytes.ends_with(b"\n") && !bytes.ends_with(b"\n\n"));
            match (cmd, format) {
                ("lang", "md") => assert_eq!(bytes, md),
                ("module", "tsv") => assert_eq!(bytes, b"Module\tCode\tLines\tFiles\tBytes\tTokens\tAvg\n(root)\t1\t1\t1\t40\t10\t1\nTotal\t1\t1\t1\t40\t10\t1\n"),
                (_, "json") => assert_eq!(serde_json::from_slice::<Value>(&bytes)?["mode"], cmd),
                _ => {}
            }
        }
    }
    Ok(())
}

#[test]
fn every_export_format_recovers_with_consumable_records() -> Result<()> {
    let fixture = Fixture::new()?;
    for format in ["json", "jsonl", "csv", "cyclonedx"] {
        let bytes = fixture.recover(&["export", "main.rs", "--format", format], "export")?;
        ensure!(bytes.ends_with(b"\n") && !bytes.ends_with(b"\n\n"));
        match format {
            "csv" => assert_eq!(bytes, b"path,module,lang,kind,code,comments,blanks,lines,bytes,tokens\nmain.rs,(root),Rust,parent,1,0,0,1,40,10\n"),
            "jsonl" => {
                let mut records = std::str::from_utf8(&bytes)?.lines().map(serde_json::from_str::<Value>);
                assert_eq!(records.next().context("meta")??["type"], "meta");
                assert_eq!(records.next().context("row")??["path"], "main.rs");
                ensure!(records.next().is_none());
            }
            "json" => assert_eq!(serde_json::from_slice::<Value>(&bytes)?["mode"], "export"),
            _ => assert_eq!(serde_json::from_slice::<Value>(&bytes)?["bomFormat"], "CycloneDX"),
        }
    }
    Ok(())
}

#[test]
fn context_writes_log_only_after_transport_succeeds() -> Result<()> {
    for (mode, artifact) in [
        ("bundle", "context bundle"),
        ("list", "context report"),
        ("json", "context report"),
    ] {
        let fixture = Fixture::new()?;
        let args = ["context", "main.rs", "--mode", mode, "--log", "log.jsonl"];
        fixture.reject(&args, artifact)?;
        let log = fixture.0.path().join("log.jsonl");
        ensure!(!log.exists());
        let output = finish(&mut fixture.command(&args))?;
        ensure!(output.status.success(), "{output:?}");
        let log: Value = serde_json::from_slice(&fs::read(log)?)?;
        assert_eq!(log["total_bytes"], output.stdout.len());
        match mode {
            "bundle" => assert_eq!(output.stdout, b"// === main.rs ===\nfn main() {}\n\n"),
            "json" => assert_eq!(
                serde_json::from_slice::<Value>(&output.stdout)?["mode"],
                "context"
            ),
            _ => ensure!(output.stdout.starts_with(b"# Context Pack\n\n")),
        }
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn gate_text_reports_transport_failure_before_policy_verdict() -> Result<()> {
    let fixture = Fixture::new()?;
    let root = fixture.0.path();
    let args = ["gate", "receipt.json", "--policy", "policy.toml"];
    fs::write(root.join("receipt.json"), r#"{"metric":3}"#)?;
    fs::write(root.join("policy.toml"), "rules = []\n")?;
    assert_eq!(
        fixture.recover(&args, "gate text")?,
        b"Gate PASSED (0 rules evaluated)\n\n"
    );
    fs::write(
        root.join("policy.toml"),
        "[[rules]]\nname = \"cap\"\npointer = \"/metric\"\nop = \"lte\"\nvalue = 1\n",
    )?;
    fixture.reject(&args, "gate text")?;
    let output = finish(&mut fixture.command(&args))?;
    assert_eq!(output.status.code(), Some(1));
    ensure!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(output.stdout, b"Gate FAILED: 1 error(s), 0 warning(s)\n\nPolicy Rules:\n  [FAIL] cap (error)\n        Expected: /metric <= 1\n        Actual: 3\n\n");
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn gate_text_consumer_closes_after_reading_a_prefix() -> Result<()> {
    use std::io::Read;
    let fixture = Fixture::new()?;
    let root = fixture.0.path();
    let args = ["gate", "receipt.json", "--policy", "policy.toml"];
    fs::write(root.join("receipt.json"), r#"{"metric":3}"#)?;
    // Larger than a normal Linux or Windows anonymous pipe. The consumer
    // reads one bounded prefix and closes while the final line is in flight.
    let name = "x".repeat(2 * 1024 * 1024);
    fs::write(
        root.join("policy.toml"),
        format!("[[rules]]\nname = \"{name}\"\npointer = \"/metric\"\nop = \"lte\"\nvalue = 3\n"),
    )?;
    let mut child = fixture.command(&args).spawn()?;
    const PREFIX: &[u8] = b"Gate PASSED (1 rules evaluated)\n";
    let mut prefix = [0; PREFIX.len()];
    let read = child
        .stdout
        .take()
        .context("child pipe")?
        .read_exact(&mut prefix);
    let output = child.wait_with_output()?;
    read?;
    assert_eq!(prefix, PREFIX);
    assert_transport_error(&output, "gate text")?;
    let retry = finish(&mut fixture.command(&args))?;
    ensure!(retry.status.success() && retry.stderr.is_empty());
    assert_eq!(
        retry.stdout,
        format!("Gate PASSED (1 rules evaluated)\n\nPolicy Rules:\n  [PASS] {name} (error)\n\n")
            .as_bytes()
    );
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn run_announcement_precedes_files_and_explanations_preserve_newlines() -> Result<()> {
    let fixture = Fixture::new()?;
    let args = ["run", "main.rs", "--output-dir", "out"];
    fixture.reject(&args, "run destination")?;
    let out_dir = fixture.0.path().join("out");
    ensure!(fs::read_dir(&out_dir)?.next().is_none());
    let out = finish(&mut fixture.command(&args))?;
    ensure!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"Writing run artifacts to: out\n");
    ensure!(out_dir.join("receipt.json").is_file());
    fixture.recover(&["analyze", "--explain", "list"], "analysis catalog")?;
    assert_eq!(
        fixture.recover(&["analyze", "--explain", "gini"], "analysis explanation")?,
        b"gini: Inequality of file sizes; higher means concentration in fewer files.\n"
    );
    Ok(())
}

#[cfg(feature = "ast")]
#[test]
fn syntax_receipts_recover() -> Result<()> {
    let bytes = Fixture::new()?.recover(&["syntax", "main.rs"], "syntax receipts")?;
    ensure!(bytes.ends_with(b"}\n"));
    assert_eq!(
        serde_json::from_slice::<Value>(&bytes)?["errors"],
        serde_json::json!([])
    );
    Ok(())
}

#[test]
fn failed_packet_status_follows_stdout_and_manifest_file() -> Result<()> {
    let fixture = Fixture::new()?;
    let args = ["evidence-packet", "main.rs"];
    fixture.reject(&args, "evidence-packet manifest")?;
    let path = fixture.0.path().join("sensors/tokmd/manifest.json");
    assert_eq!(
        serde_json::from_slice::<Value>(&fs::read(path)?)?["status"],
        "failed"
    );
    let output = finish(&mut fixture.command(&args))?;
    assert_eq!(output.status.code(), Some(1));
    ensure!(std::str::from_utf8(&output.stderr)?.contains("evidence packet failed"));
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout)?["status"],
        "failed"
    );
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn rendered_packets_recover_with_terminal_newline() -> Result<()> {
    let bundle = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/tokmd-packets/minimal"
    );
    let bytes = Fixture::new()?.recover(
        &[
            "render",
            "--from-packets",
            bundle,
            "--preset",
            "bun-ub-handoff",
        ],
        "rendered packet",
    )?;
    ensure!(bytes.ends_with(b"\n"));
    ensure!(std::str::from_utf8(&bytes)?.contains("## Candidate Identity"));
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn git_reports_and_packets_recover_after_writing_artifacts() -> Result<()> {
    use super::common;
    let fixture = Fixture::new()?;
    let root = fixture.0.path();
    ensure!(common::init_git_repo(root), "git init");
    ensure!(common::git_add_commit(root, "initial"), "initial commit");
    let base = common::git_head(root).context("initial HEAD")?;
    fs::write(root.join("extra.rs"), "pub fn extra() {}\n")?;
    ensure!(common::git_add_commit(root, "add a file"), "second commit");
    let receipt = fixture.recover(
        &["cockpit", "--base", &base, "--sensor-mode"],
        "cockpit report",
    )?;
    ensure!(serde_json::from_slice::<Value>(&receipt)?.is_object());
    ensure!(root.join("artifacts/tokmd/report.json").exists());
    let comment = fixture.recover(
        &["cockpit", "--base", &base, "--format", "comment"],
        "cockpit report",
    )?;
    ensure!(comment.starts_with(b"## Glass Cockpit Summary\n"));
    for (format, name) in [("md", "comment.md"), ("json", "report.json")] {
        let bytes = fixture.recover(
            &["sensor", "--base", &base, "--format", format],
            "sensor report",
        )?;
        assert_eq!(bytes, fs::read(root.join("artifacts/tokmd").join(name))?);
    }
    #[cfg(feature = "analysis")]
    {
        let bytes = fixture.recover(
            &[
                "packet",
                "generate",
                "--base",
                &base,
                "--preset",
                "receipt",
                "--no-syntax",
                "main.rs",
            ],
            "evidence-packet manifest",
        )?;
        let result = serde_json::from_slice::<Value>(&bytes)?;
        assert_eq!(result["status"], "complete");
        assert_eq!(
            result,
            serde_json::from_slice::<Value>(&fs::read(root.join("sensors/tokmd/manifest.json"))?)?
        );
    }
    Ok(())
}
