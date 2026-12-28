//! The source named by a diff must supply the measured language rows.

use anyhow::{Context, Result};
use assert_cmd::Command;
#[cfg(unix)]
use assert_cmd::assert::OutputAssertExt;
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::time::Duration;
use tempfile::tempdir;

fn tokmd() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command.args(["--no-progress", "--config", "none"]);
    command.timeout(Duration::from_secs(10));
    command
}

fn receipt(code: u64) -> Vec<u8> {
    json!({
        "schema_version": 2, "generated_at_ms": 0,
        "tool": {"name": "tokmd", "version": "test"},
        "mode": "lang", "status": "complete", "warnings": [],
        "scan": {
            "paths": ["fixture-source"], "excluded": [], "config": "none",
            "hidden": false, "no_ignore": false, "no_ignore_parent": false,
            "no_ignore_dot": false, "no_ignore_vcs": false,
            "treat_doc_strings_as_comments": false
        },
        "args": {"format": "json", "top": 0, "with_files": false, "children": "collapse"},
        "rows": [{"lang": "Rust", "code": code, "lines": code, "files": 1,
                  "bytes": code * 10, "tokens": code * 2, "avg_lines": code}],
        "total": {"code": code, "lines": code, "files": 1, "bytes": code * 10,
                  "tokens": code * 2, "avg_lines": code},
        "with_files": false, "children": "collapse", "top": 0
    })
    .to_string()
    .into_bytes()
}

fn assert_delta(from: &Path, to: &Path) -> Result<()> {
    assert_json_delta(from, to, 10, 15)
}

fn assert_json_delta(from: &Path, to: &Path, old: u64, delta: u64) -> Result<()> {
    let output = tokmd()
        .args(["diff", "--format", "json", "--from"])
        .arg(from)
        .arg("--to")
        .arg(to)
        .assert()
        .success()
        .get_output()
        .clone();
    let diff: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(diff["from_source"], from.to_string_lossy().as_ref());
    assert_eq!(diff["to_source"], to.to_string_lossy().as_ref());
    assert_eq!(diff["totals"]["delta_code"], delta);
    let rust = diff
        .get("diff_rows")
        .and_then(Value::as_array)
        .context("diff_rows array")?
        .iter()
        .find(|row| row.get("lang").and_then(Value::as_str) == Some("Rust"))
        .context("Rust diff")?;
    assert_eq!(rust["old_code"], old);
    assert_eq!(rust["new_code"], 25);
    assert_eq!(rust["delta_code"], delta);
    Ok(())
}

#[test]
#[cfg(unix)]
fn a_backslash_in_a_receipt_name_is_not_a_directory_separator() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join(r"reports\lang.json");
    let to = root.path().join("reports/lang.json");
    fs::create_dir(root.path().join("reports"))?;
    fs::write(&from, receipt(10))?;
    fs::write(&to, receipt(25))?;
    assert_delta(&from, &to)
}

#[test]
fn direct_receipt_json_without_sibling_uses_selected_file() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(&from, receipt(10))?;
    fs::write(&to, receipt(25))?;
    assert_delta(&from, &to)
}

#[test]
fn direct_receipt_json_ignores_conflicting_or_malformed_sibling() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    let sibling = root.path().join("lang.json");
    let selected = receipt(10);
    fs::write(&from, &selected)?;
    fs::write(&to, receipt(25))?;
    for unrelated in [receipt(900), b"not JSON".to_vec()] {
        fs::write(&sibling, &unrelated)?;
        assert_delta(&from, &to)?;
        assert_eq!(fs::read(&from)?, selected);
        assert_eq!(fs::read(&sibling)?, unrelated);
    }
    Ok(())
}

#[test]
fn moved_direct_receipt_json_preserves_metrics_and_selected_identity() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("lang.json");
    let to = root.path().join("new.json");
    fs::write(&from, receipt(10))?;
    fs::write(&to, receipt(25))?;
    assert_delta(&from, &to)?;
    let moved = root.path().join("moved");
    fs::create_dir(&moved)?;
    let moved_from = moved.join("receipt.json");
    fs::rename(from, &moved_from)?;
    assert_delta(&moved_from, &to)
}

#[test]
fn missing_selected_receipt_does_not_use_existing_sibling() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(root.path().join("lang.json"), receipt(10))?;
    fs::write(&to, receipt(25))?;
    let output = tokmd()
        .args(["diff", "--format", "json", "--from"])
        .arg(&from)
        .arg("--to")
        .arg(&to)
        .assert()
        .code(1)
        .get_output()
        .clone();
    assert!(output.stdout.is_empty());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("receipt.json"));
    assert!(error.contains("path does not exist"));
    // Identical argv recovers once the selected baseline actually exists.
    fs::write(&from, receipt(10))?;
    assert_delta(&from, &to)
}

#[test]
fn moved_run_manifest_still_uses_sibling_and_missing_sibling_fails() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    fs::write(run.join("lang.json"), receipt(10))?;
    let manifest = br#"{"schema_version":2,"generated_at_ms":0,"lang_file":"lang.json","module_file":"module.json","export_file":"export.jsonl"}"#;
    fs::write(run.join("receipt.json"), manifest)?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    assert_delta(&run.join("receipt.json"), &to)?;
    assert_delta(&run, &to)?;
    let moved = root.path().join("moved-run");
    fs::rename(run, &moved)?;
    assert_delta(&moved.join("receipt.json"), &to)?;
    fs::remove_file(moved.join("lang.json"))?;
    let output = tokmd()
        .args(["diff", "--format", "json", "--from"])
        .arg(moved.join("receipt.json"))
        .arg("--to")
        .arg(&to)
        .assert()
        .code(1)
        .get_output()
        .clone();
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("lang.json"));
    fs::write(moved.join("lang.json"), receipt(10))?;
    assert_delta(&moved.join("receipt.json"), &to)?;
    assert_eq!(fs::read(moved.join("receipt.json"))?, manifest);
    Ok(())
}

fn manifest(lang_file: &str) -> Value {
    json!({
        "schema_version": 2, "generated_at_ms": 0,
        "lang_file": lang_file, "module_file": "module.json", "export_file": "export.jsonl"
    })
}

fn assert_markdown(from: &Path, to: &Path, old: u64, delta: u64) -> Result<()> {
    for compact in [false, true] {
        let mut cmd = tokmd();
        cmd.args(["diff", "--format", "md", "--color", "never"])
            .arg(from)
            .arg(to);
        if compact {
            cmd.arg("--compact");
        }
        let output = cmd.assert().success();
        let md = std::str::from_utf8(&output.get_output().stdout)?;
        let heading = format!("## Diff: {} → {}", from.display(), to.display());
        assert_eq!(md.lines().next(), Some(heading.as_str()));
        if compact {
            assert!(
                md.contains(&format!(
                    "|From LOC|{old}|\n|To LOC|25|\n|Delta LOC|+{delta}|"
                )),
                "{md}"
            );
        } else {
            assert!(md.contains(&format!("|LOC|{old}|25|+{delta}|")), "{md}");
        }
    }
    Ok(())
}

fn assert_refused(from: &Path, to: &Path) -> Result<String> {
    let output = tokmd()
        .args(["diff", "--format", "json"])
        .arg(from)
        .arg(to)
        .assert()
        .code(1)
        .stdout("");
    let stderr = std::str::from_utf8(&output.get_output().stderr)?;
    assert!(
        stderr.contains(&format!("Failed to load diff source '{}'", from.display())),
        "{stderr}"
    );
    Ok(stderr.to_owned())
}

#[test]
fn positional_json_and_markdown_use_both_selected_receipts() -> Result<()> {
    let root = tempdir()?;
    let next = root.path().join("next");
    fs::create_dir(&next)?;
    let from = root.path().join("receipt.json");
    let to = next.join("receipt.json");
    fs::write(&from, receipt(10))?;
    fs::write(root.path().join("lang.json"), receipt(900))?;
    fs::write(&to, receipt(25))?;
    fs::write(next.join("lang.json"), receipt(700))?;
    let output = tokmd()
        .args(["diff", "--format", "json"])
        .arg(&from)
        .arg(&to)
        .assert()
        .success();
    let json: Value = serde_json::from_slice(&output.get_output().stdout)?;
    assert_eq!(json["from_source"], json!(from));
    assert_eq!(json["to_source"], json!(to));
    assert_eq!(json["totals"]["delta_code"], 15);
    assert_markdown(&from, &to, 10, 15)
}

#[test]
fn malformed_incompatible_or_ambiguous_receipt_never_selects_a_sibling() -> Result<()> {
    let root = tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(root.path().join("lang.json"), receipt(900))?;
    fs::write(&to, receipt(25))?;

    let lang: Value = serde_json::from_slice(&receipt(10))?;
    let mut wrong_mode = lang.clone();
    *wrong_mode.get_mut("mode").context("mode")? = json!("module");
    let mut incompatible = lang.clone();
    *incompatible
        .get_mut("schema_version")
        .context("schema version")? = json!(999);
    let mut ambiguous = lang;
    ambiguous
        .as_object_mut()
        .context("language receipt object")?
        .extend(
            manifest("lang.json")
                .as_object()
                .context("manifest object")?
                .clone(),
        );

    for invalid in [
        "{".to_string(),
        json!(["run"]).to_string(),
        wrong_mode.to_string(),
        incompatible.to_string(),
        ambiguous.to_string(),
        json!({"lang_file":"lang.json"}).to_string(),
        json!({"artifacts":["module.json"]}).to_string(),
        json!({"artifacts":["lang.json"],"rows":[]}).to_string(),
        json!({"artifacts":["lang.json", "lang.json"]}).to_string(),
    ] {
        fs::write(&from, invalid)?;
        let error = assert_refused(&from, &to)?;
        assert!(error.contains("regenerate the receipt"), "{error}");
    }
    fs::write(&from, receipt(10))?;
    assert_delta(&from, &to)
}

fn assert_invalid_manifest(from: &Path, to: &Path) -> Result<()> {
    let error = assert_refused(from, to)?;
    assert!(error.contains("regenerate the receipt"), "{error}");
    for unrelated in [
        "upstream service",
        "Retry-After",
        "network",
        "Check TOML syntax",
    ] {
        assert!(!error.contains(unrelated), "{error}");
    }
    Ok(())
}

#[test]
fn null_discriminators_do_not_hide_mixed_receipt_types() -> Result<()> {
    let root = tempfile::Builder::new()
        .prefix("timeout rate_limit toml")
        .tempdir()?;
    let from = root.path().join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(root.path().join("lang.json"), receipt(900))?;
    fs::write(&to, receipt(25))?;

    let lang: Value = serde_json::from_slice(&receipt(10))?;
    let run = manifest("lang.json");
    for (base, key) in [
        (&run, "rows"),
        (&run, "artifacts"),
        (&run, "mode"),
        (&lang, "lang_file"),
        (&lang, "artifacts"),
    ] {
        let mut mixed = base.clone();
        mixed
            .as_object_mut()
            .context("receipt object")?
            .insert(key.into(), Value::Null);
        fs::write(&from, mixed.to_string())?;
        assert_invalid_manifest(&from, &to)?;
    }
    fs::write(&from, lang.to_string())?;
    assert_delta(&from, &to)
}

#[test]
fn manifest_directory_suffix_cannot_select_a_regular_file() -> Result<()> {
    let root = tempfile::Builder::new()
        .prefix("timeout rate_limit toml")
        .tempdir()?;
    let run = root.path();
    let from = run.join("receipt.json");
    let to = run.join("new.json");
    fs::write(run.join("lang.json"), receipt(10))?;
    fs::write(&to, receipt(25))?;
    for spelling in [
        "lang.json/",
        "lang.json/.",
        "./lang.json//",
        #[cfg(windows)]
        "lang.json\\",
    ] {
        fs::write(&from, manifest(spelling).to_string())?;
        assert_invalid_manifest(&from, &to)?;
        assert_invalid_manifest(run, &to)?;
    }
    fs::write(&from, manifest("./lang.json").to_string())?;
    assert_delta(&from, &to)?;
    assert_delta(run, &to)
}

#[test]
fn run_directory_and_manifest_follow_declared_language_path_after_move() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir_all(run.join("nested"))?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    fs::write(run.join("lang.json"), receipt(10))?;
    fs::write(
        run.join("receipt.json"),
        manifest("nested/declared.json").to_string(),
    )?;
    for source in [&run, &run.join("receipt.json")] {
        let error = assert_refused(source, &to)?;
        assert!(error.contains("declared.json"), "{error}");
    }
    fs::write(run.join("nested/declared.json"), receipt(5))?;
    assert_json_delta(&run, &to, 5, 20)?;
    assert_json_delta(&run.join("receipt.json"), &to, 5, 20)?;
    let moved = root.path().join("moved");
    fs::rename(&run, &moved)?;
    let selected = moved.join("receipt.json");
    for input in [&moved, &selected] {
        assert_json_delta(input, &to, 5, 20)?;
        assert_markdown(input, &to, 5, 20)?;
    }
    fs::write(&selected, "{")?;
    assert_refused(&moved, &to)?;
    Ok(())
}

#[test]
fn bare_legacy_receipt_resolves_once_and_stays_within_its_run() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    let selected = run.join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    fs::write(run.join("lang.json"), receipt(10))?;
    fs::write(&selected, r#"{"artifacts":["lang.json"]}"#)?;
    let output = tokmd()
        .current_dir(&run)
        .args(["diff", "--format", "json", "receipt.json"])
        .arg(&to)
        .assert()
        .success();
    let json: Value = serde_json::from_slice(&output.get_output().stdout)?;
    assert_eq!(json["from_source"], "receipt.json");
    assert_eq!(json["totals"]["delta_code"], 15);
    for path in ["../new.json", "receipt.json"] {
        fs::write(&selected, manifest(path).to_string())?;
        assert_refused(&selected, &to)?;
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_discovered_pipe_is_rejected_before_opening() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    let from = run.join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    fs::write(run.join("lang.json"), receipt(10))?;
    Command::new("mkfifo").arg(&from).assert().success();

    // No writer connects to this FIFO. Opening it for reading would hang.
    tokmd()
        .timeout(Duration::from_secs(3))
        .args(["diff", "--format", "json"])
        .arg(&run)
        .arg(&to)
        .assert()
        .code(1)
        .stdout("")
        .stderr(predicates::str::contains("regular file"))
        .stderr(predicates::str::contains(from.display().to_string()));

    fs::remove_file(&from)?;
    assert_delta(&run, &to)
}

#[cfg(unix)]
fn stream_diff(from: &Path, to: &Path) -> Command {
    let mut command = tokmd();
    command.args(["diff", "--format", "json"]).arg(from).arg(to);
    command
}

#[cfg(unix)]
#[test]
fn selected_stdin_pipe_is_read() -> Result<()> {
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    stream_diff(Path::new("/dev/stdin"), &to)
        .write_stdin(receipt(10))
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    Ok(())
}

#[cfg(unix)]
#[test]
fn selected_named_pipe_is_read() -> Result<()> {
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    let fifo = root.path().join("old.json");
    Command::new("mkfifo").arg(&fifo).assert().success();
    let writer = std::thread::spawn({
        let fifo = fifo.clone();
        move || fs::write(fifo, receipt(10))
    });
    stream_diff(&fifo, &to)
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("pipe writer panicked"))??;
    Ok(())
}

#[cfg(unix)]
fn stdin_diff(stdin: impl Into<std::process::Stdio>, to: &Path) -> std::process::Command {
    // assert_cmd supplies a pipe for stdin. Preserve the actual descriptor.
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command
        .args(["--no-progress", "--config", "none"])
        .args(["diff", "--format", "json", "/dev/stdin"])
        .arg(to)
        .stdin(stdin);
    command
}

#[cfg(unix)]
#[test]
fn selected_unlinked_stdin_file_is_read() -> Result<()> {
    // Shells can store a here-document in a file that no longer has a name.
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    let unlinked = root.path().join("unlinked.json");
    fs::write(&unlinked, receipt(10))?;
    let file = fs::File::open(&unlinked)?;
    fs::remove_file(&unlinked)?;
    stdin_diff(file, &to)
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    Ok(())
}

// Linux and macOS can report the current name of an open file.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn named_stdin_file_still_observes_the_target_reservation() -> Result<()> {
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    let run = root.path().canonicalize()?.join("run");
    fs::create_dir(&run)?;
    let from = run.join("lang.json");
    fs::write(&from, receipt(10))?;
    let stage = run.join(".tokmd-bundle-stage");
    fs::create_dir(&stage)?;
    stdin_diff(fs::File::open(&from)?, &to)
        .assert()
        .failure()
        .stdout("")
        .stderr(predicates::str::contains("Bundle update in progress"))
        .stderr(predicates::str::contains(stage.display().to_string()));
    fs::remove_dir(&stage)?;
    stdin_diff(fs::File::open(&from)?, &to)
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    Ok(())
}

#[cfg(unix)]
#[test]
fn stdin_file_behind_an_unsearchable_directory_is_read() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    let private = root.path().join("private");
    fs::create_dir(&private)?;
    let from = private.join("old.json");
    fs::write(&from, receipt(10))?;
    let link = root.path().join("link.json");
    std::os::unix::fs::symlink(&from, &link)?;
    let file = fs::File::open(&from)?;

    fs::set_permissions(&private, fs::Permissions::from_mode(0o000))?;
    // The superuser can search every directory, so only check a real denial.
    let denied = fs::metadata(&from).is_err();
    let descriptor = stdin_diff(file, &to).output();
    let named = stream_diff(&link, &to).output();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700))?;

    descriptor?
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    // Only an inherited descriptor avoids the pathname. A link needs it.
    if denied {
        named?.assert().failure().stdout("");
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn stdin_file_is_read_after_only_its_opened_name_is_removed() -> Result<()> {
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    let from = root.path().join("old.json");
    fs::write(&from, receipt(10))?;
    fs::hard_link(&from, root.path().join("backup.json"))?;
    let file = fs::File::open(&from)?;
    // A new file at the old name must not replace the selected one.
    fs::remove_file(&from)?;
    fs::write(&from, receipt(20))?;
    stdin_diff(file, &to)
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    Ok(())
}

#[cfg(unix)]
#[test]
fn stdin_file_is_read_after_a_file_replaces_its_directory() -> Result<()> {
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    let from = run.join("old.json");
    fs::write(&from, receipt(10))?;
    // The second name keeps the file linked, so its first name is looked up.
    fs::hard_link(&from, root.path().join("backup.json"))?;
    let file = fs::File::open(&from)?;
    fs::remove_dir_all(&run)?;
    fs::write(&run, "")?;
    stdin_diff(file, &to)
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    Ok(())
}

#[cfg(unix)]
#[test]
fn selected_stdin_socket_is_read() -> Result<()> {
    use std::io::Write;
    // Node connects a child's piped stdin through a socket pair.
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    let (mut parent, child) = std::os::unix::net::UnixStream::pair()?;
    parent.write_all(&receipt(10))?;
    drop(parent);
    stdin_diff(std::os::fd::OwnedFd::from(child), &to)
        .assert()
        .success()
        .stdout(predicates::str::contains(r#""delta_code":15"#));
    Ok(())
}

// A stream is already selected by its descriptor. Reopening a socket via
// the procfs link fails on Linux, even though the original handle is readable.
#[cfg(any(target_os = "linux", target_os = "macos"))]
fn socket_command(args: &[&str], last: &Path) -> Result<std::process::Output> {
    use std::io::Write;
    use std::net::Shutdown;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    let (mut parent, child) = UnixStream::pair()?;
    parent.write_all(&receipt(10))?;
    parent.shutdown(Shutdown::Write)?;
    // Keep the peer open through child exit. The original stdin test also
    // covers a peer that has completely closed before launch.
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .args(["--no-progress", "--config", "none"])
        .args(args)
        .arg(last)
        .stdin(OwnedFd::from(child))
        .output()?;
    drop(parent);
    Ok(output)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn diff_reads_the_socket_from_stdin_descriptor_paths() -> Result<()> {
    let root = tempdir()?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    for input in [
        "/dev/stdin",
        "/dev/fd/0",
        #[cfg(target_os = "linux")]
        "/proc/self/fd/0",
    ] {
        let output = socket_command(&["diff", "--format", "json", input], &to)?;
        assert!(output.status.success(), "{input}: {output:?}");
        let diff: Value = serde_json::from_slice(&output.stdout)?;
        assert_eq!(diff["from_source"], input);
        assert_eq!(diff["totals"]["delta_code"], 15);
    }
    Ok(())
}

#[cfg(all(feature = "analysis", any(target_os = "linux", target_os = "macos")))]
#[test]
fn gate_uses_the_inherited_socket_receipt() -> Result<()> {
    let root = tempdir()?;
    let policy = root.path().join("gate.toml");
    fs::write(
        &policy,
        "[[rules]]\nname = \"code\"\npointer = \"/total/code\"\nop = \"lte\"\nvalue = 10\n",
    )?;
    let output = socket_command(
        &["gate", "/dev/fd/0", "--format", "json", "--policy"],
        &policy,
    )?;
    assert!(output.status.success(), "{output:?}");
    let result: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(result["passed"], true);
    assert_eq!(
        result.pointer("/policy/rule_results/0/actual"),
        Some(&json!(10))
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn dangling_manifest_does_not_fall_back_to_language_data() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("run");
    fs::create_dir(&run)?;
    fs::write(run.join("lang.json"), receipt(10))?;
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    std::os::unix::fs::symlink("missing.json", run.join("receipt.json"))?;
    let output = tokmd().arg("diff").arg(&run).arg(&to).output()?;
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("receipt.json"));
    fs::write(run.join("missing.json"), r#"{"artifacts":["lang.json"]}"#)?;
    assert_delta(&run, &to)
}

#[test]
fn semantic_errors_in_noisy_paths_only_suggest_local_receipt_repair() -> Result<()> {
    let root = tempdir()?;
    let run = root.path().join("timeout rate_limit toml");
    fs::create_dir(&run)?;
    let from = run.join("receipt.json");
    let to = root.path().join("new.json");
    fs::write(&to, receipt(25))?;
    fs::write(run.join("lang.json"), receipt(900))?;

    let mut incompatible = manifest("lang.json");
    *incompatible.get_mut("schema_version").context("version")? = json!(999);
    for malformed in [
        json!({"artifacts":["module.json"]}),
        json!({"mode":"module"}),
        json!({"mode":null,"lang_file":"lang.json"}),
        json!({"mode":"lang","artifacts":null}),
        incompatible,
        manifest("../new.json"),
        manifest("receipt.json"),
    ] {
        fs::write(&from, malformed.to_string())?;
        for source in [&from, &run] {
            assert_invalid_manifest(source, &to)?;
        }
    }

    fs::write(&from, receipt(10))?;
    assert_delta(&from, &to)
}
