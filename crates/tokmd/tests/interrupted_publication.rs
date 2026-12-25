//! A killed writer must not block its output directory for later commands.
#![cfg(feature = "analysis")]

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Result, ensure};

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
    let output = tokmd(root, args).output()?;
    ensure!(output.status.success(), "{args:?}: {output:?}");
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

// A full stdout pipe holds the writer at a known point. Linux has a fixed
// default pipe capacity.
#[cfg(target_os = "linux")]
mod killed {
    use std::io::Write;
    use std::process::{Child, Stdio};
    use std::time::{Duration, Instant};

    use anyhow::Context;

    use super::*;

    const PIPE_CAPACITY: usize = 64 * 1024;

    struct Killed(Child);

    impl Drop for Killed {
        fn drop(&mut self) {
            drop(self.0.kill());
            drop(self.0.wait());
        }
    }

    fn refused(root: &Path, args: &[&str], reason: &str) -> Result<()> {
        let output = tokmd(root, args).output()?;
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
            // the first artifact. It cannot pass a full pipe.
            let (reader, mut filler) = std::io::pipe()?;
            filler.write_all(&vec![b'x'; PIPE_CAPACITY])?;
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
