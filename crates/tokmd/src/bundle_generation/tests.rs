//! Generation integrity, visibility and rollback checks.
use super::*;
use clap::Parser;
use std::collections::BTreeMap;

fn snapshot(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        files.insert(
            entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid test name"))?,
            fs::read(entry.path())?,
        );
    }
    Ok(files)
}

pub(super) fn verify_visible(dir: &Path) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Manifest {
        artifacts: Vec<ArtifactEntry>,
    }
    let manifest: Manifest = serde_json::from_slice(&fs::read(dir.join(MANIFEST))?)?;
    for entry in manifest.artifacts {
        if entry.path == MANIFEST {
            continue;
        }
        let bytes = fs::read(dir.join(entry.path))?;
        let hash = entry.hash.context("missing hash")?;
        ensure!(
            entry.bytes == bytes.len() as u64
                && hash.algo == "blake3"
                && hash.hash == blake3::hash(&bytes).to_hex().as_str(),
            "digest mismatch"
        );
    }
    Ok(())
}

#[test]
fn file_destination_reports_the_path_without_replacing_it() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dest = root.path().join("my-bundle");
    fs::write(&dest, "retained")?;
    let error = Generation::begin(&dest, true)
        .err()
        .context("accepted a file destination")?;
    ensure!(
        error.to_string() == format!("Failed to create bundle directory: {}", dest.display()),
        "missing destination context: {error:#}"
    );
    ensure!(fs::read(&dest)? == b"retained");
    Ok(())
}

#[test]
fn failed_replacement_preserves_every_byte() -> Result<()> {
    for command in ["context", "handoff"] {
        let tmp = tempfile::tempdir()?;
        let input = tmp.path().join("input");
        let out = tmp.path().join("output");
        fs::create_dir(&input)?;
        fs::create_dir(&out)?;
        fs::write(out.join("notes"), "user data")?;
        let source = input.join("demo.rs");
        let run = || -> Result<()> {
            let mut argv = vec![
                "tokmd",
                "--no-progress",
                command,
                input.to_str().context("fixture path")?,
                "--no-git",
                "--force",
                "--output-dir",
                out.to_str().context("fixture path")?,
            ];
            if command == "handoff" {
                let link = input.to_str().context("fixture path")?;
                argv.extend([
                    "--review-packet-dir",
                    link,
                    "--proof-plan",
                    link,
                    "--evidence-packet",
                    link,
                ]);
            }
            let cli = crate::cli::Cli::try_parse_from(argv)?;
            crate::commands::dispatch(cli, &crate::ResolvedConfig::default())
        };
        fs::write(&source, "fn old() {}")?;
        run()?;
        let member = out.join(if command == "context" {
            "receipt.json"
        } else {
            "map.jsonl"
        });
        let member_bytes = fs::read(&member)?;
        fs::write(&member, vec![b'x'; member_bytes.len()])?;
        ensure!(verify_visible(&out).is_err());
        fs::remove_file(&member)?;
        ensure!(verify_visible(&out).is_err());
        fs::write(&member, member_bytes)?;
        ensure!(Generation::begin(&out, false).is_err());
        fs::create_dir(out.join(STAGE))?;
        fs::write(out.join(STAGE).join("notes"), "keep")?;
        ensure!(run().is_err());
        ensure!(fs::read(out.join(STAGE).join("notes"))? == b"keep");
        fs::remove_file(out.join(STAGE).join("notes"))?;
        fs::remove_dir(out.join(STAGE))?;
        let permissions = member.metadata()?.permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&member, readonly)?;
        ensure!(run().is_err());
        verify_visible(&out)?;
        fs::set_permissions(&member, permissions)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&member, fs::Permissions::from_mode(0o600))?;
        }
        let alias = tmp.path().join("alias");
        fs::hard_link(&member, &alias)?;
        ensure!(run().is_err(), "accepted multiply-linked output");
        ensure!(fs::read(&alias)? == fs::read(&member)?);
        fs::remove_file(alias)?;
        #[cfg(unix)]
        let original_inode = std::os::unix::fs::MetadataExt::ino(&member.metadata()?);
        let previous = snapshot(&out)?;
        fs::write(&source, "fn replacement() {}")?;
        for fail_at in 1.. {
            FAULT.set(Some((fail_at, 0)));
            let result = run();
            let (_, count) = FAULT.take().context("missing test counter")?;
            if count < fail_at {
                result?;
                break;
            }
            ensure!(result.is_err(), "fault {fail_at} ignored");
            ensure!(
                snapshot(&out)? == previous,
                "{command} fault {fail_at} damaged previous generation"
            );
        }
        let payload = if command == "context" {
            "bundle.txt"
        } else {
            "code.txt"
        };
        ensure!(fs::read_to_string(out.join(payload))?.contains("replacement"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(member.metadata()?.permissions().mode() & 0o777 == 0o600);
            ensure!(std::os::unix::fs::MetadataExt::ino(&member.metadata()?) == original_inode);
        }
        let old_manifest = previous.get(MANIFEST).context("old manifest")?;
        fs::write(out.join(MANIFEST), old_manifest)?;
        ensure!(verify_visible(&out).is_err(), "accepted stale manifest");
        ensure!(fs::read(out.join("notes"))? == b"user data");
    }
    Ok(())
}
