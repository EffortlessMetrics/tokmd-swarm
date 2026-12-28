//! Exercise checkout discovery and deterministic baseline comparison through the real CLI.
#![cfg(all(feature = "git", feature = "analysis"))]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::Value;

fn isolated(root: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_")
            || name.to_string_lossy().starts_with("TOKMD_")
        {
            command.env_remove(name);
        }
    }
    command
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("XDG_CONFIG_HOME", root.join(".git/xdg"))
        .env("GIT_CONFIG_GLOBAL", root.join(".git/unused"))
        .env("TOKMD_CONFIG", root.join(".git/empty.toml"));
    command
}

fn checkout(root: &Path, file: &str) -> Result<()> {
    fs::create_dir(root)?;
    let git = |args: &[&str]| -> Result<()> {
        let output = isolated(root, "git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()?;
        ensure!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    };
    git(&["init", "-q"])?;
    git(&["symbolic-ref", "HEAD", "refs/heads/main"])?;
    fs::write(root.join(".git/empty.toml"), "")?;
    for function in ["first", "second"] {
        fs::write(root.join(file), format!("fn {function}() {{}}\n"))?;
        git(&["add", "-f", "--", file])?;
        git(&["commit", "-q", "-m", function])?;
    }
    Ok(())
}

fn tokmd(root: &Path) -> assert_cmd::Command {
    let mut command = assert_cmd::Command::from_std(isolated(root, env!("CARGO_BIN_EXE_tokmd")));
    command
        .timeout(Duration::from_secs(15))
        .args(["--config", "none", "--no-progress"]);
    command
}

fn cockpit(root: &Path, baseline: Option<&Path>) -> Result<Value> {
    let mut command = tokmd(root);
    command.args([
        "cockpit", "--base", "HEAD~1", "--head", "HEAD", "--format", "json",
    ]);
    if let Some(file) = baseline {
        command.arg("--baseline").arg(file);
    }
    let output = command.output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[cfg(unix)]
#[test]
fn cockpit_selects_the_checkout_with_a_trailing_space() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let ordinary = dir.path().join("repo");
    let space = dir.path().join("repo ");
    checkout(&ordinary, "ordinary.rs")?;
    checkout(&space, "space.rs")?;
    for (root, expected) in [(&ordinary, "ordinary.rs"), (&space, "space.rs")] {
        let report = cockpit(root, None)?;
        assert_eq!(
            report
                .pointer("/review_plan/0/path")
                .and_then(Value::as_str),
            Some(expected)
        );
    }
    Ok(())
}

// Hash the explicitly listed files in protocol order, independent of the
// production directory walk, normalization and exclusion logic.
fn fixture_hash(root: &Path, names: &[&str]) -> Result<String> {
    let mut hasher = blake3::Hasher::new();
    for name in names {
        let bytes = fs::read(root.join(name))?;
        hasher.update(name.as_bytes());
        hasher.update(&u64::try_from(bytes.len())?.to_le_bytes());
        hasher.update(&bytes);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn check_external_baseline(
    root: &Path,
    outside: &Path,
    status: &str,
    names: &[&str],
) -> Result<()> {
    let report = cockpit(root, Some(outside))?;
    let gate = report
        .pointer("/evidence/determinism")
        .context("missing external comparison")?;
    assert_eq!(gate["status"], status);
    assert_eq!(gate["expected_hash"], fixture_hash(root, &["unit.rs"])?);
    assert_eq!(gate["actual_hash"], fixture_hash(root, names)?);
    Ok(())
}

#[test]
fn relative_and_absolute_baselines_exclude_only_the_selected_receipt() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "unit.rs")?;
    let name = Path::new("baseline.json");
    tokmd(&root)
        .args(["baseline", ".", "--determinism", "--output"])
        .arg(name)
        .assert()
        .success();
    let mut selections = vec![root.join(name), name.to_owned(), Path::new(".").join(name)];
    fs::create_dir(root.join("nested"))?;
    selections.push(Path::new("nested/..").join(name));
    #[cfg(unix)]
    {
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias)?;
        selections.push(alias.join(name));
    }
    for selected in selections {
        let report = cockpit(&root, Some(&selected))?;
        let gate = report
            .pointer("/evidence/determinism")
            .context("missing determinism comparison")?;
        assert_eq!(gate["status"], "pass", "{selected:?}: {gate}");
        assert_eq!(gate["expected_hash"], gate["actual_hash"]);
    }
    // An external receipt must not exclude a same-named file in the repo.
    let outside = dir.path().join(name);
    fs::copy(root.join(name), &outside)?;
    // Reading the in-repo namesake would now fail, and excluding it would
    // produce the wrong two-file digest even though the receipt is external.
    fs::write(root.join(name), "ordinary source data, not a receipt\n")?;
    check_external_baseline(&root, &outside, "warn", &["baseline.json", "unit.rs"])?;
    fs::remove_file(root.join(name))?;
    check_external_baseline(&root, &outside, "pass", &["unit.rs"])?;
    fs::copy(outside, root.join(name))?;

    // A neighboring file is still part of the source hash.
    fs::write(root.join("another.rs"), "fn other() {}\n")?;
    let changed = cockpit(&root, Some(name))?;
    assert_eq!(
        changed
            .pointer("/evidence/determinism/status")
            .and_then(Value::as_str),
        Some("warn")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn excluding_a_literal_backslash_does_not_hide_a_nested_file() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "unit.rs")?;
    let name = Path::new(r"sub\receipt.json");
    tokmd(&root)
        .args(["baseline", ".", "--determinism", "--output"])
        .arg(name)
        .assert()
        .success();
    let initial = cockpit(&root, Some(name))?;
    assert_eq!(initial["evidence"]["determinism"]["status"], "pass");

    fs::create_dir(root.join("sub"))?;
    fs::write(root.join("sub/receipt.json"), "{}\n")?;
    let changed = cockpit(&root, Some(name))?;
    assert_eq!(changed["evidence"]["determinism"]["status"], "warn");
    Ok(())
}

fn commit_all(root: &Path) -> Result<()> {
    for args in [["add", "-A", "--", "."], ["commit", "-q", "-m", "change"]] {
        let output = isolated(root, "git")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .output()?;
        ensure!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

#[test]
fn review_uses_real_destinations_binary_rows_and_deletion_sources() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "original.rs")?;
    fs::write(root.join("deleted.rs"), "// obsolete\n")?;
    fs::write(root.join("blob.bin"), b"image\0payload")?;
    commit_all(&root)?;
    fs::create_dir(root.join("tests"))?;
    fs::rename(root.join("original.rs"), root.join("tests/moved file.rs"))?;
    fs::rename(root.join("blob.bin"), root.join("binary.bin"))?;
    fs::remove_file(root.join("deleted.rs"))?;
    commit_all(&root)?;
    let result = cockpit(&root, None)?;
    let mut rows = result
        .get("review_plan")
        .context("review plan")?
        .as_array()
        .context("review plan")?
        .iter()
        .map(|v| {
            Ok((
                v.get("path").and_then(Value::as_str).context("path")?,
                v.get("lines_changed")
                    .and_then(Value::as_u64)
                    .context("churn")?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    rows.sort();
    assert_eq!(
        rows,
        [
            ("binary.bin", 0),
            ("deleted.rs", 1),
            ("tests/moved file.rs", 0)
        ]
    );
    assert_eq!(result["change_surface"]["files_changed"], 3);
    assert_eq!(result["composition"]["test_ratio"], 1.0);
    let complexity = result
        .pointer("/evidence/complexity")
        .context("complexity")?;
    assert_eq!(
        complexity["scope"]["relevant"],
        serde_json::json!(["deleted.rs"])
    );
    assert_eq!(complexity["files_analyzed"], 0);
    assert_eq!(complexity["scope"]["tested"], serde_json::json!([]));
    assert_eq!(complexity["scope"]["ratio"], 0.0);
    assert_eq!(complexity["status"], "pending");
    let output = tokmd(&root)
        .args([
            "cockpit", "--base", "HEAD~1", "--head", "HEAD", "--format", "md",
        ])
        .output()?;
    ensure!(output.status.success(), "cockpit Markdown failed");
    let markdown = String::from_utf8(output.stdout)?;
    assert!(markdown.contains("measured 0/1 Rust files"));
    assert!(!markdown.contains("avg cyclomatic:"));
    Ok(())
}

fn check_partial_packet(packet: &Path) -> Result<Value> {
    let read = |name: &str| -> Result<Value> {
        Ok(serde_json::from_slice(&fs::read(packet.join(name))?)?)
    };
    let partial = read("cockpit.json")?;
    assert_eq!(partial["trend"]["baseline_available"], true);
    assert!(partial["trend"]["complexity"].is_null());
    let gate = partial
        .pointer("/evidence/complexity")
        .context("complexity")?;
    assert_eq!(gate["status"], "pending");
    assert_eq!(gate["scope"]["tested"], serde_json::json!(["seen.rs"]));
    assert_eq!(gate["scope"]["ratio"], 0.5);
    let evidence = read("evidence.json")?;
    let gates = evidence
        .get("gates")
        .and_then(Value::as_array)
        .context("gates")?;
    let cx = gates
        .iter()
        .find(|g| g.get("id").and_then(Value::as_str) == Some("complexity"))
        .context("complexity")?;
    assert_eq!(cx["availability"], "degraded");
    let map = read("review-map.json")?;
    assert!(
        map.pointer("/evidence/groups/degraded")
            .and_then(Value::as_array)
            .context("degraded")?
            .iter()
            .any(|id| id == "complexity")
    );
    let items = map
        .get("items")
        .and_then(Value::as_array)
        .context("review map")?;
    for (name, group) in [("seen.rs", "present"), ("lost.rs", "missing")] {
        let item = items
            .iter()
            .find(|entry| entry.get("path").and_then(Value::as_str) == Some(name))
            .context("item")?;
        assert!(
            item.get("evidence")
                .and_then(|e| e.get(group))
                .and_then(Value::as_array)
                .context("evidence")?
                .iter()
                .any(|id| id == "complexity")
        );
    }

    Ok(partial)
}

#[test]
fn partial_complexity_is_visible_in_the_packet_and_cannot_improve_a_trend() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "lost.rs")?;
    let baseline = dir.path().join("baseline.json");
    fs::write(&baseline, serde_json::to_vec(&cockpit(&root, None)?)?)?;
    fs::remove_file(root.join("lost.rs"))?;
    fs::write(
        root.join("seen.rs"),
        "fn keep() { println!(\"present\"); }\n",
    )?;
    commit_all(&root)?;
    let packet = dir.path().join("packet");
    let output = tokmd(&root)
        .args([
            "cockpit",
            "--base",
            "HEAD~1",
            "--head",
            "HEAD",
            "--format",
            "md",
            "--baseline",
        ])
        .arg(&baseline)
        .arg("--review-packet-dir")
        .arg(&packet)
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for report in [
        String::from_utf8(output.stdout)?,
        fs::read_to_string(packet.join("comment.md"))?,
    ] {
        assert!(report.contains("measured 1/2 Rust files"));
    }
    let mut partial = check_partial_packet(&packet)?;
    // Older receipts could list both paths as tested despite measuring one.
    let gate = partial
        .pointer_mut("/evidence/complexity")
        .and_then(Value::as_object_mut)
        .context("complexity")?;
    let paths = ["lost.rs", "seen.rs"];
    gate.insert(
        "scope".into(),
        serde_json::json!({"relevant": paths, "tested": paths, "ratio": 1.0}),
    );
    gate.insert("status".into(), "pass".into());
    gate.insert("avg_cyclomatic".into(), 12.0.into());
    fs::write(&baseline, serde_json::to_vec(&partial)?)?;
    fs::write(root.join("lost.rs"), "fn back() {}\n")?;
    commit_all(&root)?;
    let repaired = cockpit(&root, Some(&baseline))?;
    assert_eq!(repaired["evidence"]["complexity"]["status"], "pass");
    assert_eq!(repaired["trend"]["baseline_available"], true);
    assert!(repaired["trend"]["complexity"].is_null());
    fs::write(&baseline, serde_json::to_vec(&repaired)?)?;
    let complete = cockpit(&root, Some(&baseline))?;
    assert_eq!(complete["trend"]["complexity"]["avg_cyclomatic_delta"], 0.0);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_deleted_source_under_a_replaced_directory_cannot_borrow_a_sibling() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "init.rs")?;
    for name in ["old", "keep"] {
        fs::create_dir(root.join(name))?;
        fs::write(root.join(name).join("a.rs"), format!("fn {name}() {{}}\n"))?;
    }
    commit_all(&root)?;
    fs::remove_file(root.join("old/a.rs"))?;
    fs::remove_dir(root.join("old"))?;
    std::os::unix::fs::symlink("keep", root.join("old"))?;
    commit_all(&root)?;
    assert_eq!(fs::read_to_string(root.join("old/a.rs"))?, "fn keep() {}\n");
    let report = cockpit(&root, None)?;
    let gate = report
        .pointer("/evidence/complexity")
        .context("complexity")?;
    assert_eq!(gate["scope"]["relevant"], serde_json::json!(["old/a.rs"]));
    assert_eq!(gate["files_analyzed"], 0);
    assert_eq!(gate["scope"]["tested"], serde_json::json!([]));
    assert_eq!(gate["status"], "pending");
    Ok(())
}

#[cfg(unix)]
#[test]
fn git_control_bytes_stay_in_one_markdown_row_and_json_keeps_the_literal_path() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "old.rs")?;
    let new = "tests\\file\n- new row\tλ.rs";
    fs::rename(root.join("old.rs"), root.join(new))?;
    commit_all(&root)?;
    let result = cockpit(&root, None)?;
    assert_eq!(result["review_plan"][0]["path"], new);
    assert_eq!(result["composition"]["code_pct"], 1.0);
    let output = tokmd(&root)
        .args([
            "cockpit", "--base", "HEAD~1", "--head", "HEAD", "--format", "md",
        ])
        .output()?;
    ensure!(output.status.success(), "cockpit markdown failed");
    let text = String::from_utf8(output.stdout)?;
    assert!(text.contains(r"\n- new row\tλ.rs"));
    assert!(!text.contains("\n- new row"));
    Ok(())
}

#[cfg(all(unix, not(target_vendor = "apple")))]
#[test]
fn unrepresentable_git_paths_do_not_emit_a_lossy_review_plan() -> Result<()> {
    use std::os::unix::ffi::OsStrExt;
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "old.rs")?;
    fs::rename(
        root.join("old.rs"),
        root.join(std::ffi::OsStr::from_bytes(b"new\xff.rs")),
    )?;
    commit_all(&root)?;
    let output = tokmd(&root)
        .args([
            "cockpit", "--base", "HEAD~1", "--head", "HEAD", "--format", "json",
        ])
        .output()?;
    ensure!(
        !output.status.success() && output.stdout.is_empty(),
        "lossy Git name reported"
    );
    ensure!(
        String::from_utf8_lossy(&output.stderr).contains("non-UTF-8"),
        "unexpected error: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_hotspot_does_not_inject_an_extra_markdown_row_or_reproduction_command() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "old.rs")?;
    let path = "src/runtime/api/source\n- unexpected row.rs";
    fs::create_dir_all(root.join("src/runtime/api"))?;
    fs::write(root.join(path), "// code\n".repeat(501))?;
    commit_all(&root)?;
    let packet = dir.path().join("packet");
    let output = tokmd(&root)
        .args([
            "cockpit",
            "--base",
            "HEAD~1",
            "--head",
            "HEAD",
            "--format",
            "md",
            "--review-packet-dir",
        ])
        .arg(&packet)
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let markdown = String::from_utf8(output.stdout)?;
    ensure!(
        markdown.contains("Hotspots touched"),
        "fixture must produce a hotspot"
    );
    for rendered in [markdown, fs::read_to_string(packet.join("review-map.md"))?] {
        assert!(!rendered.contains("\n- unexpected row"));
        assert!(rendered.contains(r"\n- unexpected row"));
    }
    let map: Value = serde_json::from_slice(&fs::read(packet.join("review-map.json"))?)?;
    assert_eq!(map["items"][0]["path"], path);
    let commands = map
        .pointer("/items/0/reproduce")
        .context("commands")?
        .as_array()
        .context("reproduce commands")?;
    assert_eq!(commands.len(), 2);
    assert!(
        commands
            .iter()
            .all(|v| v.as_str().is_some_and(|s| !s.contains(['\r', '\n'])))
    );
    Ok(())
}

#[test]
fn moves_out_of_a_contract_keep_the_warning_on_the_openable_path() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "ordinary.rs")?;
    let command = "crates/tokmd/src/commands/old.rs";
    let moves = [
        (command, "internal/new.rs"),
        ("policy/old.md", "internal/guide.md"),
        ("docs/SCHEMA.md", "internal/schema.md"),
        ("Cargo.lock", "internal/version.lock"),
    ];
    fs::create_dir(root.join("internal"))?;
    for (index, (old, _)) in moves.iter().enumerate() {
        fs::create_dir_all(root.join(old).parent().context("parent")?)?;
        fs::write(root.join(old), format!("// distinct {index}\n"))?;
    }
    commit_all(&root)?;
    for (old, new) in moves {
        fs::rename(root.join(old), root.join(new))?;
    }
    commit_all(&root)?;
    let packet = dir.path().join("packet");
    let output = tokmd(&root)
        .args([
            "cockpit",
            "--base",
            "HEAD~1",
            "--head",
            "HEAD",
            "--format",
            "json",
            "--review-packet-dir",
        ])
        .arg(&packet)
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout)?;
    assert_eq!(report["change_surface"]["files_changed"], 4);
    assert_eq!(report["contracts"]["cli_changed"], true);
    let gate = report.pointer("/evidence/contracts").context("contracts")?;
    assert_eq!(gate["cli"]["diff_summary"], "1 command file");
    assert_eq!(gate["schema"]["status"], "pending");
    let relevant = gate
        .pointer("/scope/relevant")
        .context("relevant")?
        .as_array()
        .context("contract scope")?;
    assert_eq!(relevant.len(), 4);
    assert!(relevant.iter().any(|name| name == command));
    let tested = gate
        .pointer("/scope/tested")
        .context("tested")?
        .as_array()
        .context("contract coverage")?;
    assert!(tested.iter().any(|name| name == "internal/new.rs"));
    assert!(!tested.iter().any(|name| name == "internal/schema.md"));
    assert_eq!(tested.len(), 2);
    assert_eq!(gate["scope"]["ratio"], 0.5);
    let lock = report
        .pointer("/evidence/supply_chain/scope")
        .context("supply chain")?;
    assert_eq!(
        lock["relevant"],
        serde_json::json!(["Cargo.lock", "internal/version.lock"])
    );
    assert_eq!(lock["tested"], serde_json::json!([]));
    assert_eq!(lock["ratio"], 0.0);
    let plan = report
        .get("review_plan")
        .context("plan")?
        .as_array()
        .context("review plan")?;
    assert_eq!(plan.len(), 4);
    for path in ["internal/new.rs", "internal/guide.md", "internal/schema.md"] {
        assert!(plan.iter().any(|item| item["path"] == path
            && item["priority"] == 1
            && item["lines_changed"] == 0));
    }
    let map: Value = serde_json::from_slice(&fs::read(packet.join("review-map.json"))?)?;
    let items = map
        .get("items")
        .context("items")?
        .as_array()
        .context("items")?;
    for (name, category, gate) in [
        ("internal/new.rs", "degraded", "contracts"),
        ("internal/schema.md", "missing", "contracts"),
        ("internal/version.lock", "missing", "supply_chain"),
    ] {
        let item = items
            .iter()
            .find(|item| item.get("path").and_then(Value::as_str) == Some(name))
            .context("moved file")?;
        assert!(
            item.get("evidence")
                .and_then(|e| e.get(category))
                .context("category")?
                .as_array()
                .context("evidence")?
                .iter()
                .any(|id| id == gate),
            "{name} expected {gate} in {category}"
        );
    }
    Ok(())
}

fn received_review_paths(received: &Path) -> Result<Vec<String>> {
    let packet: Value = serde_json::from_slice(&fs::read(received.join("cockpit.json"))?)?;
    let map: Value = serde_json::from_slice(&fs::read(received.join("review-map.json"))?)?;
    let items = map
        .get("items")
        .and_then(Value::as_array)
        .context("review map items")?;
    let mut paths = Vec::new();
    for item in items {
        let path = item
            .get("path")
            .and_then(Value::as_str)
            .context("review path")?;
        let index = item
            .get("source_index")
            .and_then(Value::as_u64)
            .context("plan index")?;
        let planned = packet
            .pointer(&format!("/review_plan/{index}/path"))
            .context("plan path")?;
        assert_eq!(planned, path);
        let refs = item
            .get("evidence_refs")
            .and_then(Value::as_array)
            .context("review references")?;
        let reference = format!("cockpit.json#/review_plan/{index}");
        ensure!(
            refs.iter().any(|value| value == &reference),
            "missing {reference}"
        );
        paths.push(path.to_owned());
    }
    Ok(paths)
}

fn check_received_links(bundle: &Path, received: &Path) -> Result<()> {
    let links: Value = serde_json::from_slice(&fs::read(bundle.join("review-links.json"))?)?;
    let linked = links
        .get("review_packet_dir")
        .and_then(Value::as_str)
        .context("packet link")?;
    assert_eq!(Path::new(linked), received);
    assert_eq!(links["semantics"]["copied"], false);
    let artifacts = links
        .get("artifacts")
        .and_then(Value::as_array)
        .context("review links")?;
    let expected = [
        ("manifest", "manifest.json"),
        ("cockpit", "cockpit.json"),
        ("evidence", "evidence.json"),
        ("review_map_json", "review-map.json"),
        ("review_map_md", "review-map.md"),
        ("comment", "comment.md"),
    ];
    assert_eq!(artifacts.len(), expected.len());
    for (name, file) in expected {
        let link = artifacts
            .iter()
            .find(|link| link.get("name").and_then(Value::as_str) == Some(name))
            .with_context(|| format!("missing {file}"))?;
        let path = link
            .get("path")
            .and_then(Value::as_str)
            .context("linked artifact path")?;
        assert_eq!(Path::new(path), received.join(file));
        assert_eq!(link["exists"], true, "{file}");
        assert_eq!(link["bytes"], fs::metadata(path)?.len(), "{file}");
    }
    Ok(())
}

#[test]
fn moved_packet_paths_feed_handoff_after_a_rename_and_an_edit() -> Result<()> {
    if !tokmd_git::git_available() {
        return Ok(());
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("repo");
    checkout(&root, "edit.rs")?;
    fs::create_dir(root.join("src"))?;
    let source = (0..100)
        .map(|i| format!("fn row_{i}() {{}}\n"))
        .collect::<String>();
    fs::write(root.join("src/original.rs"), &source)?;
    fs::write(root.join("src/tests.rs"), "fn smoke() {}\n")?;
    commit_all(&root)?;

    fs::create_dir(root.join("src/next"))?;
    let moved = "src/next/moved file.rs";
    let tests = "src/next/tests.rs";
    fs::rename(root.join("src/original.rs"), root.join(moved))?;
    fs::write(root.join(moved), source.replace("row_50", "row_edited"))?;
    fs::rename(root.join("src/tests.rs"), root.join(tests))?;
    fs::write(root.join("edit.rs"), "fn updated() {}\n")?;
    commit_all(&root)?;

    // Move the complete packet, then feed the received paths directly into handoff.
    let sender = dir.path().join("sender");
    let received = dir.path().join("received");
    let output = tokmd(&root)
        .args([
            "cockpit",
            "--base",
            "HEAD~1",
            "--head",
            "HEAD",
            "--format",
            "json",
            "--review-packet-dir",
        ])
        .arg(&sender)
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::rename(&sender, &received)?;
    let mut paths = received_review_paths(&received)?;
    assert_eq!(paths.len(), 3);
    let bundle = dir.path().join("handoff");
    let output = tokmd(&root)
        .args([
            "handoff",
            "--strategy",
            "spread",
            "--budget",
            "8000",
            "--review-packet-dir",
        ])
        .arg(&received)
        .arg("--output-dir")
        .arg(&bundle)
        .args(&paths)
        .output()?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let manifest: Value = serde_json::from_slice(&fs::read(bundle.join("manifest.json"))?)?;
    assert_eq!(manifest["inputs"], serde_json::to_value(&paths)?);
    assert_eq!(manifest["total_files"], 3);
    paths.sort_unstable();
    assert_eq!(paths, ["edit.rs", moved, tests]);
    let code = fs::read_to_string(bundle.join("code.txt"))?;
    for marker in ["fn updated()", "fn row_edited()", "fn smoke()"] {
        ensure!(
            code.contains(marker),
            "missing {marker} in the small handoff"
        );
    }
    check_received_links(&bundle, &received)
}
