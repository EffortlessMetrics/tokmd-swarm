//! Generation integrity, visibility and rollback checks.
use super::*;
use clap::Parser;
use std::collections::BTreeMap;

enum Fault {
    Once { fail_at: usize, seen: usize },
    InstallAndRestore { installed: bool },
}

thread_local! {
    static FAULT: std::cell::RefCell<Option<Fault>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn boundary(op: &str, path: &Path) -> io::Result<()> {
    if matches!(op, "withdraw" | "install") && FAULT.with_borrow(Option::is_some) {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("missing destination"))?;
        if op == "install" && path == parent.join(MANIFEST) {
            let result = verify_visible(parent);
            assert!(
                result.is_ok(),
                "mixed visible generation after {op}: {result:?}"
            );
        } else {
            let public = fs::symlink_metadata(parent.join(MANIFEST));
            assert!(
                matches!(public, Err(ref error) if error.kind() == io::ErrorKind::NotFound),
                "public manifest visible or inaccessible during {op} of {}: {public:?}",
                path.display()
            );
        }
    }
    let fail = FAULT.with_borrow_mut(|fault| match fault {
        Some(Fault::Once { fail_at, seen }) => {
            *seen += 1;
            *seen == *fail_at
        }
        Some(Fault::InstallAndRestore { installed }) => {
            *installed |= op == "install";
            *installed
        }
        None => false,
    });
    if fail {
        return Err(io::Error::other(format!(
            "injected {op} after {}",
            path.display()
        )));
    }
    Ok(())
}

/// Try every single failure on the real writer, then leave the successful generation in place.
fn sweep_failures(command: &str, out: &Path, run: &impl Fn() -> Result<()>) -> Result<()> {
    let previous = snapshot(out)?;
    // Keep a broken counter or a runaway fixture from hanging this suite.
    for fail_at in 1..=512 {
        FAULT.set(Some(Fault::Once { fail_at, seen: 0 }));
        let result = run();
        let Some(Fault::Once { seen, .. }) = FAULT.take() else {
            anyhow::bail!("missing test counter");
        };
        if seen < fail_at {
            result?;
            ensure!(seen > 0, "no {command} failure points exercised");
            return verify_visible(out);
        }
        ensure!(result.is_err(), "{command} fault {fail_at} ignored");
        ensure!(
            snapshot(out)? == previous,
            "{command} fault {fail_at} changed the output directory"
        );
    }
    anyhow::bail!("{command} fault sweep did not finish")
}

fn check_failed_rollback(out: &Path, run: &impl Fn() -> Result<()>) -> Result<()> {
    let previous = snapshot(out)?;
    FAULT.set(Some(Fault::InstallAndRestore { installed: false }));
    let result = run();
    let fault = FAULT.take();
    ensure!(
        matches!(fault, Some(Fault::InstallAndRestore { installed: true })),
        "never reached install"
    );
    let error = result.err().context("accepted a failed rollback")?;
    let message = format!("{error:#}");
    let stage = out.join(STAGE);
    ensure!(
        message.contains("injected install")
            && message.contains("rollback failed: injected write")
            && message.contains(&format!("recover files from {}", stage.display())),
        "missing recovery details: {message}"
    );
    ensure!(
        !out.join(MANIFEST).try_exists()?,
        "advertised an incomplete recovery"
    );
    let retry = run().err().context("overwrote a recovery reservation")?;
    ensure!(
        format!("{retry:#}").contains(&format!(
            "Cannot reserve bundle staging directory {}",
            stage.display()
        )),
        "retry failed for an unrelated reason: {retry:#}"
    );
    for (name, bytes) in previous {
        let path = if members().any(|member| member == name) {
            stage.join(format!("previous-{name}"))
        } else {
            out.join(&name)
        };
        ensure!(fs::read(path)? == bytes, "lost recovery bytes for {name}");
    }
    Ok(())
}

pub(super) fn snapshot(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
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

fn verify_visible(dir: &Path) -> Result<()> {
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

// Keep fault injection on this thread and call the two actual bundle
// handlers. Neither handler consumes the dispatcher's configuration context.
fn run_bundle(cli: crate::cli::Cli) -> Result<()> {
    match cli.command {
        Some(crate::cli::Commands::Context(args)) => {
            crate::commands::context::handle(args, &cli.global)
        }
        Some(crate::cli::Commands::Handoff(args)) => {
            crate::commands::handoff::handle(args, &cli.global)
        }
        _ => anyhow::bail!("expected a context or handoff fixture"),
    }
}

#[test]
fn failed_publication_and_replacement_preserve_every_byte() -> Result<()> {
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
                "--config",
                "none",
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
            run_bundle(crate::cli::Cli::try_parse_from(argv)?)
        };
        fs::write(&source, "fn old() {}")?;
        sweep_failures(command, &out, &run)?;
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
        sweep_failures(command, &out, &run)?;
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
        let new_manifest = fs::read(out.join(MANIFEST))?;
        let old_manifest = previous.get(MANIFEST).context("old manifest")?;
        fs::write(out.join(MANIFEST), old_manifest)?;
        ensure!(verify_visible(&out).is_err(), "accepted stale manifest");
        fs::write(out.join(MANIFEST), new_manifest)?;
        verify_visible(&out)?;
        ensure!(fs::read(out.join("notes"))? == b"user data");
        fs::write(&source, "fn interrupted() {}")?;
        check_failed_rollback(&out, &run)?;
    }
    Ok(())
}

pub(super) fn write_fixture(root: &Path, command: &str) -> Result<PathBuf> {
    let out = root.join("out");
    let input = root.join("input");
    fs::create_dir(&input)?;
    fs::write(input.join("tiny.rs"), "fn first() {}\n")?;
    let cli = crate::cli::Cli::try_parse_from([
        "tokmd",
        "--no-progress",
        "--config",
        "none",
        command,
        input.to_str().context("input")?,
        "--no-git",
        "--output-dir",
        out.to_str().context("out")?,
    ])?;
    run_bundle(cli)?;
    Ok(out)
}

fn reject_incomplete_generation(command: &str, required: &str) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let out = write_fixture(tmp.path(), command)?;
    let previous = snapshot(&out)?;
    let original: serde_json::Value = serde_json::from_slice(&fs::read(out.join(MANIFEST))?)?;
    let stage = || -> Result<Generation> {
        let generation = Generation::begin(&out, true)?;
        for (name, data) in &previous {
            if name != MANIFEST {
                fs::write(generation.path().join(name), data)?;
            }
        }
        Ok(generation)
    };
    let reject = |generation: Generation, index: serde_json::Value, reason: &str| -> Result<()> {
        let result = match command {
            "context" => {
                generation.publish(&serde_json::from_value::<ContextBundleManifest>(index)?)
            }
            "handoff" => generation.publish(&serde_json::from_value::<HandoffManifest>(index)?),
            _ => anyhow::bail!("unsupported fixture {command}"),
        };
        let error = result.err().context("published an incomplete generation")?;
        ensure!(format!("{error:#}").contains(reason), "{error:#}");
        assert_eq!(snapshot(&out)?, previous);
        verify_visible(&out)
    };

    let mut manifest = original.clone();
    let list = manifest
        .get_mut("artifacts")
        .and_then(serde_json::Value::as_array_mut)
        .context("artifacts")?;
    let count = list.len();
    list.retain(|item| item.get("path").and_then(serde_json::Value::as_str) != Some(required));
    ensure!(list.len() + 1 == count);
    reject(
        stage()?,
        manifest,
        &format!("Missing bundle member {required}"),
    )?;

    for (field, value) in [
        ("bytes", serde_json::json!(1)),
        (
            "hash",
            serde_json::json!({"algo":"blake3", "hash": "0".repeat(64)}),
        ),
    ] {
        let mut recursive = original.clone();
        let self_entry = recursive
            .get_mut("artifacts")
            .and_then(serde_json::Value::as_array_mut)
            .and_then(|entries| {
                entries.iter_mut().find(|entry| {
                    entry.get("path").and_then(serde_json::Value::as_str) == Some(MANIFEST)
                })
            })
            .and_then(serde_json::Value::as_object_mut)
            .context("manifest self-entry")?;
        self_entry.insert(field.to_owned(), value);
        reject(stage()?, recursive, "Invalid manifest self-entry")?;
    }

    // The length still matches. Only verifying the digest catches stale bytes.
    let damaged = stage()?;
    let payload = damaged.path().join(required);
    let mut bytes = fs::read(&payload)?;
    *bytes.first_mut().context("empty fixture")? ^= 1;
    fs::write(&payload, bytes)?;
    reject(
        damaged,
        original.clone(),
        &format!("Staged artifact mismatch: {required}"),
    )?;

    let absent = stage()?;
    fs::remove_file(absent.path().join(required))?;
    reject(absent, original, required)
}

#[test]
fn context_requires_a_selection_receipt() -> Result<()> {
    reject_incomplete_generation("context", "receipt.json")
}

#[test]
fn handoff_requires_a_map() -> Result<()> {
    reject_incomplete_generation("handoff", "map.jsonl")
}

#[cfg(feature = "analysis")]
#[test]
fn run_replacement_restores_every_artifact_if_installation_fails() -> Result<()> {
    check_run_replacement(false)?;
    check_run_replacement(true)
}

#[cfg(feature = "analysis")]
fn check_run_replacement(with_analysis: bool) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    let inventory = RUN_PAYLOADS.into_iter().chain([RUN_RECEIPT]);
    for name in inventory.clone().chain(RUN_ANALYSIS) {
        fs::write(out.join(name), format!("original {name}"))?;
    }
    fs::write(out.join("user.txt"), "unrelated")?;
    let before = snapshot(out)?;
    // Inject a single failure after each withdrawal, write, copy and install.
    // Stop when the requested boundary is beyond the successful switch.
    for fail_at in 1..150 {
        let generation = Generation::begin(out, true)?;
        for name in inventory
            .clone()
            .chain(RUN_ANALYSIS.into_iter().filter(|_| with_analysis))
        {
            fs::write(generation.path().join(name), format!("updated {name}"))?;
        }
        FAULT.with_borrow_mut(|fault| *fault = Some(Fault::Once { fail_at, seen: 0 }));
        let result = generation.publish_run(with_analysis);
        FAULT.with_borrow_mut(|fault| *fault = None);
        if result.is_ok() {
            assert!(fail_at > 12);
            for name in inventory.clone() {
                assert_eq!(
                    fs::read_to_string(out.join(name))?,
                    format!("updated {name}")
                );
            }
            let expected = if with_analysis { "updated" } else { "original" };
            for name in ["analysis.md", "analysis.json"] {
                assert_eq!(
                    fs::read_to_string(out.join(name))?,
                    format!("{expected} {name}"),
                    "analysis requested: {with_analysis}"
                );
            }
            assert_eq!(fs::read(out.join("user.txt"))?, b"unrelated");
            return Ok(());
        }
        ensure!(
            !out.join(STAGE).try_exists()?,
            "incomplete recovery at boundary {fail_at}: {result:?}"
        );
        assert_eq!(snapshot(out)?, before, "run failure at boundary {fail_at}");
    }
    anyhow::bail!("missing successful run boundary")
}

#[cfg(feature = "analysis")]
#[test]
fn failed_cleanup_is_reported_after_publication_without_undoing_it() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    let generation = Generation::begin(out, true)?;
    for name in RUN_PAYLOADS
        .into_iter()
        .chain(RUN_ANALYSIS)
        .chain([RUN_RECEIPT])
    {
        fs::write(generation.path().join(name), format!("new {name}"))?;
    }
    let extra = generation.path().join("unknown");
    fs::write(&extra, "retain")?;
    let error = generation
        .publish_run(true)
        .err()
        .context("silently left the stage behind")?;
    let message = format!("{error:#}");
    ensure!(
        message.contains("published") && message.contains(STAGE),
        "{message}"
    );
    assert_eq!(
        fs::read_to_string(out.join(RUN_RECEIPT))?,
        "new receipt.json"
    );
    assert_eq!(fs::read_to_string(extra)?, "retain");
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn a_busy_reader_prevents_truncation_and_restores_the_prior_run() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    let generation = Generation::begin(out, true)?;
    for name in RUN_PAYLOADS.into_iter().chain([RUN_RECEIPT]) {
        fs::write(out.join(name), format!("old {name}"))?;
        fs::write(generation.path().join(name), format!("new {name}"))?;
    }
    let export = out.join("export.jsonl");
    let reader = File::open(&export)?;
    reader.try_lock_shared()?;
    assert!(generation.publish_run(false).is_err());
    reader.unlock()?;
    drop(reader);
    for name in RUN_PAYLOADS.into_iter().chain([RUN_RECEIPT]) {
        assert_eq!(fs::read_to_string(out.join(name))?, format!("old {name}"));
    }
    assert!(!out.join(STAGE).try_exists()?);

    let writer = File::options().write(true).open(&export)?;
    writer.try_lock()?;
    assert!(crate::receipt_input::read_text(&export).is_err());
    writer.unlock()?;
    drop(writer);
    assert_eq!(
        crate::receipt_input::read_text(&export)?,
        "old export.jsonl"
    );
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn packet_switch_restores_old_syntax_on_every_failed_replacement_or_retirement() -> Result<()> {
    for with_syntax in [false, true] {
        let dir = tempfile::tempdir()?;
        let out = dir.path();
        for name in packet_members() {
            fs::write(out.join(name), format!("old {name}"))?;
        }
        fs::write(out.join("user.txt"), "unrelated")?;
        sweep_failures("packet", out, &|| {
            let generation = Generation::begin(out, true)?;
            let mut entries = Vec::new();
            for name in PACKET_PAYLOADS
                .into_iter()
                .chain(with_syntax.then_some(SYNTAX))
            {
                let bytes = format!("new {name}");
                write_file(&generation.path().join(name), &bytes)?;
                entries.push(serde_json::json!({
                    "path": name,
                    "name": name,
                    "description": "test",
                    "bytes": bytes.len(),
                    "hash": { "algo": "blake3", "hash": blake3::hash(bytes.as_bytes()).to_string() }
                }));
            }
            // This test index lets the common observer check actual payload
            // bytes at the instant the manifest becomes visible.
            let index = serde_json::json!({"artifacts": entries});
            write_file(&generation.path().join(MANIFEST), index.to_string())?;
            generation.publish_packet(with_syntax)
        })?;
        assert_eq!(fs::read_to_string(out.join("user.txt"))?, "unrelated");
        assert_eq!(out.join(SYNTAX).try_exists()?, with_syntax);
        assert!(!out.join(STAGE).try_exists()?);
    }
    Ok(())
}

#[test]
fn a_failed_single_report_switch_preserves_the_previous_index() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    fs::write(out.join(MANIFEST), "old index")?;
    fs::write(out.join("unrelated"), "untouched")?;
    let name = String::from(MANIFEST);
    sweep_failures("standalone index", out, &|| {
        Generation::begin(out, true)?.publish_report(&name, |path| {
            write_file(path, br#"{"artifacts":[]}"#)?;
            Ok(())
        })
    })?;
    assert_eq!(fs::read(out.join("unrelated"))?, b"untouched");
    assert!(!out.join(STAGE).try_exists()?);
    Ok(())
}

/// Leave the reservation as a killed process would.
fn abandon(mut generation: Generation) -> Result<()> {
    generation.keep = true;
    let owner = generation.owner.as_ref().context("missing marker")?;
    // A child forked by another test can hold a copy of the handle.
    owner.unlock()?;
    Ok(())
}

#[test]
fn an_abandoned_update_is_reclaimed_only_while_the_public_files_are_intact() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    let stage = out.join(STAGE);
    let refused = |reason: &str| -> Result<()> {
        let error = Generation::begin(out, true)
            .err()
            .context("took over a reservation")?
            .to_string();
        ensure!(
            error.contains(&stage.display().to_string()) && error.contains(reason),
            "{error}"
        );
        Ok(())
    };

    let live = Generation::begin(out, true)?;
    write_file(&live.path().join(RUN_RECEIPT), "partial")?;
    refused("another tokmd process is using it")?;
    assert!(crate::receipt_input::ensure_available(out).is_err());
    ensure!(fs::read(stage.join(RUN_RECEIPT))? == b"partial");
    abandon(live)?;
    crate::receipt_input::ensure_available(out)?;

    // Not even an empty destination counts the abandoned update as content.
    let next = Generation::begin(out, false)?;
    assert!(!stage.join(RUN_RECEIPT).try_exists()?);

    // A file from elsewhere stops the removal of everything beside it.
    write_file(&next.path().join(RUN_RECEIPT), "partial")?;
    fs::write(stage.join("notes"), "keep")?;
    abandon(next)?;
    let before = snapshot(&stage)?;
    refused("move the entire staging directory aside")?;
    assert!(crate::receipt_input::ensure_available(out).is_err());
    assert_eq!(snapshot(&stage)?, before);
    fs::remove_file(stage.join("notes"))?;

    // A first publication has no backups. The marker alone records the switch.
    let switching = Generation::begin(out, true)?;
    switching
        .owner
        .as_ref()
        .context("missing marker")?
        .set_len(1)?;
    abandon(switching)?;
    refused("move the entire staging directory aside")?;
    assert!(crate::receipt_input::ensure_available(out).is_err());
    assert!(stage.is_dir());
    Ok(())
}

#[test]
fn interrupted_standalone_reports_reclaim_only_the_private_payload() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let out = dir.path();
    for name in [
        "owner.lock",
        "single-report",
        "custom.json",
        "analysis.html",
    ] {
        fs::write(out.join(name), b"published")?;
        let mut old = Generation::begin(out, true)?;
        old.single = Some(name.to_owned());
        write_file(&old.path().join(REPORT), "unfinished")?;
        abandon(old)?;
        crate::receipt_input::ensure_available(out)?;
        let retry = Generation::begin(out, true)?;
        assert_eq!(fs::read(out.join(name))?, b"published");
        retry.publish_report(name, |path| {
            assert_eq!(path.file_name(), Some(REPORT.as_ref()));
            write_file(path, b"complete")?;
            Ok(())
        })?;
        assert_eq!(fs::read(out.join(name))?, b"complete");
        assert!(!out.join(STAGE).try_exists()?);
    }
    Ok(())
}
