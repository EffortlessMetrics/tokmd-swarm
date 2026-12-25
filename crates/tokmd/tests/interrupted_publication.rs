//! A killed writer must not block its output directory for later commands.
#![cfg(feature = "analysis")]

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};

fn tokmd(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command
        .current_dir(root)
        .env_remove("TOKMD_PROFILE")
        .args(["--no-progress", "--config", "none"])
        .args(args);
    command
}

fn succeeds(root: &Path, args: &[&str]) -> Result<()> {
    let output = bounded(root, args)?;
    ensure!(output.status.success(), "{args:?}: {output:?}");
    Ok(())
}

fn bounded(root: &Path, args: &[&str]) -> Result<std::process::Output> {
    let output = assert_cmd::Command::from_std(tokmd(root, args))
        .timeout(std::time::Duration::from_secs(30))
        .output()?;
    ensure!(
        output.status.code().is_some(),
        "{args:?} timed out or was interrupted"
    );
    Ok(output)
}

fn abandoned(dir: &Path) -> Result<std::path::PathBuf> {
    let stage = dir.join(".tokmd-bundle-stage");
    fs::create_dir_all(&stage)?;
    fs::write(stage.join("owner.lock"), "")?;
    fs::write(stage.join("lang.json"), "{\"unfinished\": true}\n")?;
    Ok(stage)
}

#[cfg(unix)]
#[test]
fn inspection_errors_preserve_the_cause_and_never_trigger_cleanup() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), "fn source() {}\n")?;
    let run = ["run", "src", "--output-dir", "out"];
    let diff = ["diff", "out", "out"];
    succeeds(root, &run)?;
    let public = root.join("out/export.jsonl");
    let before = fs::read(&public)?;
    let stage = abandoned(&root.join("out"))?;
    let marker = stage.join("owner.lock");
    let partial = fs::read(stage.join("lang.json"))?;

    // Only the missing marker should suggest manual recovery.
    fs::remove_file(&marker)?;
    let missing = bounded(root, &run)?;
    ensure!(missing.status.code() == Some(1));
    ensure!(String::from_utf8(missing.stderr)?.contains("move the entire staging directory"));
    fs::write(&marker, "")?;

    for (mode, args) in [(0o400, run.as_slice()), (0o000, diff.as_slice())] {
        fs::set_permissions(&marker, fs::Permissions::from_mode(mode))?;
        // A privileged process may still be able to open this fixture.
        if let Err(denied) = fs::File::options()
            .read(true)
            .write(mode == 0o400)
            .open(&marker)
        {
            ensure!(
                denied.kind() == std::io::ErrorKind::PermissionDenied,
                "{denied}"
            );
            if mode == 0o400 {
                succeeds(root, &diff)?;
            }
            let output = bounded(root, args)?;
            let error = String::from_utf8(output.stderr)?;
            ensure!(output.status.code() == Some(1), "{args:?}: {error}");
            ensure!(error.contains(".tokmd-bundle-stage"), "{error}");
            ensure!(error.contains(&denied.to_string()), "{error}");
            ensure!(
                !error.contains("move the entire staging directory"),
                "{error}"
            );
        }
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o600))?;
        ensure!(fs::read(&public)? == before);
        ensure!(fs::read(stage.join("lang.json"))? == partial);
        ensure!(fs::read(&marker)?.is_empty());
    }
    succeeds(root, &run)?;
    ensure!(!stage.try_exists()?);
    Ok(())
}

#[test]
fn hidden_analysis_to_stdout_omits_only_the_abandoned_input_stage() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let src = root.join("src");
    let stage = abandoned(&src)?;
    fs::write(src.join("lib.rs"), "fn source() {}\n")?;
    fs::create_dir(src.join(".other"))?;
    fs::write(src.join(".other/lang.json"), "{}\n")?;
    let output = bounded(
        root,
        &["--hidden", "analyze", "src", "--no-git", "--format", "json"],
    )?;
    ensure!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let files = report
        .pointer("/derived/totals/files")
        .context("missing file count")?;
    ensure!(files == 2, "expected two live files, saw {files}");
    ensure!(fs::read(stage.join("lang.json"))? == b"{\"unfinished\": true}\n");
    Ok(())
}

#[test]
fn hidden_gate_omits_the_abandoned_input_stage() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let src = root.join("src");
    let stage = abandoned(&src)?;
    fs::write(src.join("lib.rs"), "fn source() {}\n")?;
    fs::write(
        root.join("gate.toml"),
        r#"[[rules]]
name = "source files"
pointer = "/derived/totals/files"
op = "eq"
value = 1
level = "error"
"#,
    )?;
    let output = bounded(
        root,
        &[
            "--hidden",
            "gate",
            "src",
            "--format",
            "json",
            "--policy",
            "gate.toml",
        ],
    )?;
    ensure!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    ensure!(report.get("passed") == Some(&serde_json::Value::Bool(true)));
    ensure!(stage.join("lang.json").is_file());
    Ok(())
}

#[test]
fn handoff_without_force_retries_only_an_otherwise_empty_output() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), "fn source() {}\n")?;
    let stage = abandoned(&root.join("out"))?;
    let args = ["handoff", "src", "--no-git", "--output-dir", "out"];
    succeeds(root, &args)?;
    ensure!(root.join("out/manifest.json").is_file() && !stage.try_exists()?);
    let saved = fs::read(root.join("out/manifest.json"))?;
    abandoned(&root.join("out"))?;
    let output = bounded(root, &args)?;
    ensure!(!output.status.success());
    ensure!(fs::read(root.join("out/manifest.json"))? == saved);
    ensure!(stage.join("lang.json").is_file());
    Ok(())
}

#[test]
fn multiply_linked_marker_preserves_the_other_file_and_the_stage() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let stage = abandoned(&root.join("out"))?;
    fs::hard_link(stage.join("owner.lock"), root.join("other"))?;
    fs::create_dir(root.join("src"))?;
    fs::write(root.join("src/lib.rs"), "fn source() {}\n")?;
    let output = bounded(root, &["run", "src", "--output-dir", "out"])?;
    ensure!(
        fs::read(root.join("other"))?.is_empty(),
        "changed a linked file"
    );
    ensure!(!output.status.success());
    ensure!(stage.join("lang.json").is_file());
    Ok(())
}

#[test]
fn an_abandoned_update_is_never_scanned_as_source() -> Result<()> {
    let bundle = ["--output-dir", ".", "--force", "--no-git"];
    let runs = ["--output-dir", ".", "--analysis", "receipt"];
    for (args, abandoned, output) in [
        (
            [&["context", "."], bundle.as_slice()].concat(),
            ".",
            "bundle.txt",
        ),
        (
            [&["handoff", "."], bundle.as_slice()].concat(),
            ".",
            "map.jsonl",
        ),
        (
            [&["run", "."], runs.as_slice()].concat(),
            ".",
            "export.jsonl",
        ),
        (
            vec!["run", ".", ".runs/tokmd/selected", "--name", "next/run"],
            ".runs/tokmd/next/run",
            ".runs/tokmd/next/run/export.jsonl",
        ),
        (
            vec!["run", ".", ".runs/tokmd/selected"],
            ".runs/tokmd/previous",
            "",
        ),
    ] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::create_dir_all(root.join(".runs/tokmd/selected"))?;
        fs::write(root.join(".runs/tokmd/selected/lib.rs"), "fn kept() {}\n")?;
        let stage = root.join(abandoned).join(".tokmd-bundle-stage");
        fs::create_dir_all(&stage)?;
        fs::write(stage.join("owner.lock"), "")?;
        fs::write(stage.join("lang.json"), "{\"unfinished\": true}\n")?;

        succeeds(root, &[&["--hidden"], args.as_slice()].concat())?;
        let mut checked = 0;
        let collection = root.join(".runs/tokmd");
        let outputs = if output.is_empty() {
            fs::read_dir(collection)?
                .map(|entry| Ok(entry?.path().join("export.jsonl")))
                .collect::<Result<Vec<_>>>()?
        } else {
            vec![root.join(output)]
        };
        for path in outputs.iter().filter(|path| path.is_file()) {
            let text = fs::read_to_string(path)?;
            ensure!(text.contains("selected/lib.rs"), "{args:?}: {text}");
            ensure!(
                !text.contains("stage/lang.json") && !text.contains("unfinished"),
                "{args:?} scanned the abandoned update: {text}"
            );
            checked += 1;
        }
        ensure!(checked == 1, "{args:?}: {outputs:?}");
    }
    Ok(())
}

// Hold the writer at its first stdout message without assuming a kernel
// pipe capacity or doing a blocking write before the test timeout.
#[cfg(target_os = "linux")]
mod killed {
    use std::io::{ErrorKind, Write};
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::{Child, Stdio};
    use std::time::{Duration, Instant};

    use super::*;

    fn blocked_stdout() -> Result<(UnixStream, Stdio)> {
        let (reader, mut writer) = UnixStream::pair()?;
        writer.set_nonblocking(true)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            ensure!(Instant::now() < deadline, "could not fill stdout buffer");
            match writer.write(&[b'x'; 4096]) {
                Ok(0) => anyhow::bail!("closed stdout before spawn"),
                Ok(_) => {}
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                Err(err) => return Err(err.into()),
            }
        }
        writer.set_nonblocking(false)?;
        Ok((reader, Stdio::from(OwnedFd::from(writer))))
    }

    struct Killed(Child);

    impl Drop for Killed {
        fn drop(&mut self) {
            drop(self.0.kill());
            drop(self.0.wait());
        }
    }

    fn refused(root: &Path, args: &[&str], reason: &str) -> Result<()> {
        let output = bounded(root, args)?;
        let error = String::from_utf8(output.stderr)?;
        ensure!(
            output.status.code() == Some(1) && error.contains(reason),
            "{args:?}: {error}"
        );
        Ok(())
    }

    #[test]
    fn a_killed_run_leaves_its_directory_usable() -> Result<()> {
        let run = ["run", "src", "--output-dir", "out"];
        let diff = ["diff", "out", "out"];
        let analyze = [
            "--hidden",
            "analyze",
            ".",
            "--no-git",
            "--format",
            "json",
            "--output-dir",
            "out",
        ];
        for next in [run.as_slice(), analyze.as_slice()] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let stage = root.join("out/.tokmd-bundle-stage");
            fs::create_dir(root.join("src"))?;
            fs::write(root.join("src/lib.rs"), "fn first() {}\n")?;
            succeeds(root, &run)?;
            fs::write(root.join("out/notes"), "user data")?;
            let previous = fs::read(root.join("out/export.jsonl"))?;

            // The run announces its destination after the reservation and before
            // the first artifact. No reader drains the buffer.
            let (reader, filler) = blocked_stdout()?;
            let mut writer = Killed(
                tokmd(root, &run)
                    .stdout(filler)
                    .stderr(Stdio::null())
                    .spawn()?,
            );
            let deadline = Instant::now() + Duration::from_secs(30);
            while !stage.join("owner.lock").try_exists()? {
                ensure!(writer.0.try_wait()?.is_none(), "the writer finished early");
                ensure!(Instant::now() < deadline, "no reservation");
                std::thread::sleep(Duration::from_millis(5));
            }

            // A live writer keeps its reservation.
            refused(root, &run, "another tokmd process is using it")?;
            refused(root, &diff, "in progress or requires recovery")?;
            ensure!(writer.0.try_wait()?.is_none() && stage.is_dir());

            writer.0.kill()?;
            writer.0.wait()?;
            drop(reader);
            fs::write(stage.join("lang.json"), "{\"partial\":")?;
            succeeds(root, &diff)?;
            ensure!(stage.is_dir(), "a reader changed the directory");
            ensure!(fs::read(root.join("out/export.jsonl"))? == previous);

            succeeds(root, next)?;
            ensure!(!stage.try_exists()?, "{next:?} left the abandoned update");
            ensure!(fs::read(root.join("out/notes"))? == b"user data");
            if next == analyze {
                let report = fs::read_to_string(root.join("out/analysis.json"))?;
                let report: serde_json::Value = serde_json::from_str(&report)?;
                let files = report
                    .pointer("/derived/totals/files")
                    .context("missing file count")?;
                // src/lib.rs and the three JSON files of the earlier run.
                ensure!(files == 4, "scanned the abandoned update: {files}");
            }
        }
        Ok(())
    }
}
