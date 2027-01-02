#![cfg(feature = "analysis")]

//! End-to-end coverage for the `tokmd packet generate` orchestrator.
//!
//! These tests lock the packet generation status behavior over the real
//! `analyze`, `context`, `syntax`, and `evidence-packet` surfaces: a complete
//! packet writes all artifacts and a valid manifest, `--no-syntax` omits the
//! optional artifact, and unresolved refs fail the run.

mod common;
#[path = "support/scoped.rs"]
mod scoped;

use std::path::Path;
use std::process::Command;

use assert_cmd::assert::OutputAssertExt;
use predicates::prelude::*;
use serde_json::Value;
use tempfile::tempdir;

const EVIDENCE_PACKET_SCHEMA_JSON: &str = include_str!("../schemas/evidence-packet.schema.json");

const SCOPE_FILE: &str = "src/runtime/api/MarkdownObject.rs";

fn init_repo_with_keep_and_skip() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempdir()?;
    common::init_git_repo(dir.path());
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src)?;
    std::fs::write(src.join("keep.rs"), "pub fn keep() {}\n")?;
    std::fs::write(src.join("skip.rs"), "pub fn skip() {}\n")?;
    common::git_add_commit(dir.path(), "initial");
    Ok(dir)
}

fn init_repo_with_scope() -> anyhow::Result<tempfile::TempDir> {
    let dir = tempdir()?;
    common::init_git_repo(dir.path());
    let scope_dir = dir.path().join("src").join("runtime").join("api");
    std::fs::create_dir_all(&scope_dir)?;
    std::fs::write(scope_dir.join("MarkdownObject.rs"), "pub fn old() {}\n")?;
    common::git_add_commit(dir.path(), "initial");
    std::fs::write(
        scope_dir.join("MarkdownObject.rs"),
        "pub fn old() {}\npub fn new_boundary() {}\n",
    )?;
    common::git_add_commit(dir.path(), "change api");
    Ok(dir)
}

fn read_manifest_at(path: &Path) -> anyhow::Result<Value> {
    use anyhow::Context;
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("parsing {}", path.display()))
}

fn assert_validates_against_schema(manifest: &Value) -> anyhow::Result<()> {
    let schema: Value = serde_json::from_str(EVIDENCE_PACKET_SCHEMA_JSON)?;
    let validator = jsonschema::validator_for(&schema).map_err(|err| anyhow::anyhow!("{err}"))?;
    if !validator.is_valid(manifest) {
        let errors: Vec<String> = validator
            .iter_errors(manifest)
            .map(|err| format!("{} at {}", err, err.instance_path()))
            .collect();
        anyhow::bail!(
            "evidence packet manifest did not validate:\n{}\n\n{}",
            errors.join("\n"),
            serde_json::to_string_pretty(manifest)?
        );
    }
    Ok(())
}

#[cfg(feature = "git")]
fn generated_recipe(manifest: &Value) -> anyhow::Result<&str> {
    use anyhow::Context;
    let commands = manifest
        .get("reproduce")
        .and_then(Value::as_array)
        .context("missing packet recipe")?;
    let [command] = commands.as_slice() else {
        anyhow::bail!("expected one packet generation command, got {commands:?}");
    };
    command.as_str().context("expected a command string")
}

#[cfg(feature = "git")]
#[test]
fn packet_recipe_rebuilds_an_empty_destination() -> anyhow::Result<()> {
    use anyhow::Context;
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_keep_and_skip()?;
    let root = dir.path();
    let out = root.join("packet");
    std::fs::write(root.join("tokmd.toml"), "[view.good]\n")?;
    scoped::command(root)
        .env("TOKMD_PROFILE", "missing")
        .args(["--view", "good"])
        .args([
            "packet",
            "generate",
            "--preset",
            "health",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--out",
            "packet",
            "--context-budget",
            "4000",
            "--no-syntax",
            "--hidden",
            "--no-ignore",
            "--no-ignore-dot",
            "--no-ignore-vcs",
            "--treat-doc-strings-as-comments",
            "--exclude",
            "src/skip.rs",
            "src",
        ])
        .assert()
        .success();
    let manifest = read_manifest_at(&out.join("manifest.json"))?;
    let recipe = generated_recipe(&manifest)?;
    assert_eq!(
        recipe,
        "tokmd packet generate --preset health --base=main --head=HEAD \
         --output-dir=packet --context-budget=4000 --no-syntax --config=none --profile=good \
         --hidden --no-ignore --no-ignore-parent --no-ignore-dot --no-ignore-vcs \
         --treat-doc-strings-as-comments --no-progress --exclude=src/skip.rs -- src"
    );

    // Replay only this fixed, space-delimited fixture. A previous packet must
    // not be able to supply missing files to an otherwise broken recipe.
    std::fs::rename(&out, root.join("original"))?;
    Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(root)
        .env("HOME", root)
        .env("USERPROFILE", root)
        .env("XDG_CONFIG_HOME", root)
        .env_remove("TOKMD_CONFIG")
        .env("TOKMD_PROFILE", "missing")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args(recipe.split_ascii_whitespace().skip(1))
        .assert()
        .success();
    let replayed = read_manifest_at(&out.join("manifest.json"))?;
    assert_eq!(replayed, manifest);
    assert_eq!(
        replayed.get("status").and_then(Value::as_str),
        Some("complete")
    );
    for name in ["analyze.md", "analyze.json", "context.md"] {
        assert!(out.join(name).is_file(), "missing {name}");
    }
    assert!(!out.join("syntax.json").try_exists()?);
    let analysis = read_manifest_at(&out.join("analyze.json"))?;
    assert!(analysis.get("effort").is_none_or(Value::is_null));
    let files = analysis
        .pointer("/complexity/files")
        .and_then(Value::as_array)
        .context("missing health complexity rows")?;
    let names: Vec<_> = files
        .iter()
        .map(|f| f.get("path").and_then(Value::as_str))
        .collect();
    assert_eq!(names, [Some("src/keep.rs")]);
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn packet_recipe_preserves_patterns_and_paths_as_arguments() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    std::fs::write(root.join("other file.rs"), "fn second() {}\n")?;
    std::fs::write(root.join("tokmd.toml"), "[view.\"reviewer's view\"]\n")?;
    scoped::command(root)
        .args([
            "packet",
            "generate",
            "--preset",
            "health",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--out",
            "reviewer's packet",
            "--profile",
            "reviewer's view",
            "--exclude",
            "**/scratch*",
            "--exclude",
            "unused dir",
            SCOPE_FILE,
            "other file.rs",
        ])
        .assert()
        .success();
    let manifest = read_manifest_at(&root.join("reviewer's packet/manifest.json"))?;
    let recipe = generated_recipe(&manifest)?;
    assert!(recipe.contains("--output-dir='reviewer'\\''s packet'"));
    assert!(recipe.contains(" --syntax --config=none --profile='reviewer'\\''s view' "));
    assert!(recipe.ends_with(&format!(
        "--exclude='**/scratch*' --exclude='unused dir' -- {SCOPE_FILE} 'other file.rs'"
    )));
    assert!(!recipe.contains(".tokmd-bundle-stage"));
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn packet_recipe_keeps_absolute_analysis_inputs_and_relative_labels() -> anyhow::Result<()> {
    use anyhow::Context;
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path().canonicalize()?;
    let input = root.join("src/other file.rs");
    std::fs::write(&input, "fn second() {}\n")?;
    health_packet(&root, "out")
        .arg("--no-syntax")
        .arg(&input)
        .assert()
        .success();
    let manifest = read_manifest_at(&root.join("out/manifest.json"))?;
    assert_eq!(
        manifest.pointer("/paths/0").and_then(Value::as_str),
        Some("src/other file.rs")
    );
    let analysis = read_manifest_at(&root.join("out/analyze.json"))?;
    let arg = input.to_str().context("UTF-8 fixture path")?;
    assert_eq!(
        analysis.pointer("/source/inputs/0").and_then(Value::as_str),
        Some(arg)
    );
    let quoted = arg.replace('\'', "'\\''");
    assert!(generated_recipe(&manifest)?.ends_with(&format!(" -- '{quoted}'")));
    Ok(())
}

#[cfg(all(unix, feature = "git"))]
#[test]
fn packet_recipe_rejects_a_lossy_output_name_before_publication() -> anyhow::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    let name = std::ffi::OsStr::from_bytes(b"out-\xff");
    scoped::command(root)
        .args([
            "packet", "generate", "--base", "main", "--preset", "health", "--out",
        ])
        .arg(name)
        .args(["--no-syntax", SCOPE_FILE])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "packet output directory must be valid UTF-8",
        ));
    assert!(!root.join(name).try_exists()?);
    assert!(!root.join("out-\u{fffd}").try_exists()?);
    Ok(())
}

#[test]
fn packet_generate_produces_complete_packet() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }

    let dir = init_repo_with_scope()?;

    scoped::command(dir.path())
        .args([
            "packet", "generate", "--base", "main", "--head", "HEAD", SCOPE_FILE,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"complete\""));

    let sensor_dir = dir.path().join("sensors").join("tokmd");
    for artifact in ["analyze.md", "analyze.json", "context.md", "syntax.json"] {
        assert!(
            sensor_dir.join(artifact).is_file(),
            "expected packet artifact {artifact} to exist"
        );
    }

    let manifest = read_manifest_at(&sensor_dir.join("manifest.json"))?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["schema"], "tokmd.evidence-packet/v1");
    assert_eq!(manifest["preset"], "bun-ub");
    assert_eq!(manifest["base"], "main");
    assert_eq!(manifest["head"], "HEAD");
    assert_eq!(manifest["paths"][0], SCOPE_FILE);
    assert_eq!(manifest["status"], "complete");
    assert_eq!(
        manifest["artifacts"]["analyze_json"],
        "sensors/tokmd/analyze.json"
    );
    assert_eq!(
        manifest["artifacts"]["syntax_json"],
        "sensors/tokmd/syntax.json"
    );

    // The generated analyze.json must carry the fields the evidence packet
    // validates against, proving the orchestrator wired real receipts.
    let analyze: Value = read_manifest_at(&sensor_dir.join("analyze.json"))?;
    assert_eq!(analyze["status"], "complete");
    assert_eq!(analyze["args"]["preset"], "bun-ub");
    assert_eq!(analyze["source"]["inputs"][0], SCOPE_FILE);
    Ok(())
}

#[test]
fn packet_generate_no_syntax_omits_optional_artifact() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }

    let dir = init_repo_with_scope()?;

    scoped::command(dir.path())
        .args([
            "packet",
            "generate",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--no-syntax",
            SCOPE_FILE,
        ])
        .assert()
        .success()
        .stdout(predicate::str::contains("\"status\": \"complete\""));

    let sensor_dir = dir.path().join("sensors").join("tokmd");
    assert!(!sensor_dir.join("syntax.json").exists());

    let manifest = read_manifest_at(&sensor_dir.join("manifest.json"))?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "complete");
    assert!(manifest["artifacts"].get("syntax_json").is_none());
    Ok(())
}

#[test]
fn packet_generate_no_syntax_clears_stale_syntax_artifact() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }

    let dir = init_repo_with_scope()?;
    let sensor_dir = dir.path().join("sensors").join("tokmd");
    std::fs::create_dir_all(&sensor_dir)?;
    // A stale syntax.json from a prior run must not leak into a --no-syntax
    // packet via evidence-packet's directory auto-detection.
    std::fs::write(
        sensor_dir.join("syntax.json"),
        "{\"schema\":\"tokmd.syntax_receipts.v1\",\"status\":\"complete\",\"receipts\":[]}",
    )?;

    scoped::command(dir.path())
        .args([
            "packet",
            "generate",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--no-syntax",
            SCOPE_FILE,
        ])
        .assert()
        .success();

    assert!(!sensor_dir.join("syntax.json").exists());
    let manifest = read_manifest_at(&sensor_dir.join("manifest.json"))?;
    assert!(manifest["artifacts"].get("syntax_json").is_none());
    Ok(())
}

#[test]
fn packet_generate_honors_custom_output_dir() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }

    let dir = init_repo_with_scope()?;

    scoped::command(dir.path())
        .args([
            "packet",
            "generate",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--out",
            "review/packet",
            SCOPE_FILE,
        ])
        .assert()
        .success();

    let packet_dir = dir.path().join("review").join("packet");
    assert!(packet_dir.join("manifest.json").is_file());
    assert!(packet_dir.join("analyze.json").is_file());
    assert!(!dir.path().join("sensors").join("tokmd").exists());
    Ok(())
}

#[test]
fn packet_generate_non_effort_preset_does_not_force_effort() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }

    let dir = init_repo_with_scope()?;

    // A non-effort preset (e.g. receipt) must not force an effort request, which
    // would otherwise trip ref validation (and break non-git builds).
    scoped::command(dir.path())
        .args([
            "packet",
            "generate",
            "--preset",
            "receipt",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--no-syntax",
            SCOPE_FILE,
        ])
        .assert()
        .success();

    let manifest = read_manifest_at(
        &dir.path()
            .join("sensors")
            .join("tokmd")
            .join("manifest.json"),
    )?;
    assert_eq!(manifest["preset"], "receipt");
    Ok(())
}

#[test]
fn packet_generate_syntax_honors_global_exclude() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }

    let dir = init_repo_with_keep_and_skip()?;

    scoped::command(dir.path())
        .args([
            "--exclude",
            "**/skip.rs",
            "packet",
            "generate",
            "--base",
            "main",
            "--head",
            "HEAD",
            "src",
        ])
        .assert()
        .success();

    let syntax: Value =
        read_manifest_at(&dir.path().join("sensors").join("tokmd").join("syntax.json"))?;
    let paths: Vec<&str> = syntax
        .get("receipts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|receipt| receipt.get("path").and_then(Value::as_str))
        .collect();
    assert!(
        paths.contains(&"src/keep.rs"),
        "kept file should appear in packet syntax evidence: {paths:?}"
    );
    assert!(
        !paths.iter().any(|path| path.ends_with("skip.rs")),
        "excluded file must not appear in packet syntax evidence: {paths:?}"
    );
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn packet_generate_fails_on_unresolved_ref() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    for preset in ["bun-ub", "health"] {
        for out in ["fresh", "."] {
            std::fs::write(root.join("syntax.json"), "previous")?;
            scoped::command(root)
                .args([
                    "packet",
                    "generate",
                    "--preset",
                    preset,
                    "--out",
                    out,
                    "--base",
                    "does-not-exist",
                    "--head",
                    "HEAD",
                    SCOPE_FILE,
                ])
                .assert()
                .failure()
                .stderr(predicate::str::contains("could not resolve ref"));
            assert!(!root.join("fresh").try_exists()?);
            assert!(!root.join("manifest.json").try_exists()?);
            assert!(!root.join("analyze.json").try_exists()?);
            assert_eq!(
                std::fs::read_to_string(root.join("syntax.json"))?,
                "previous"
            );
        }
    }
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn indexing_existing_files_still_publishes_a_failed_manifest_on_invalid_refs() -> anyhow::Result<()>
{
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    health_packet(root, "out")
        .args(["--no-syntax", SCOPE_FILE])
        .assert()
        .success();
    scoped::command(root)
        .args([
            "evidence-packet",
            "--base",
            "does-not-exist",
            "--head",
            "HEAD",
            "--preset",
            "health",
            "--output",
            "out/manifest.json",
            SCOPE_FILE,
        ])
        .assert()
        .failure()
        .stderr(predicate::str::contains("could not resolve ref"));
    let manifest = read_manifest_at(&root.join("out/manifest.json"))?;
    assert_eq!(
        manifest.get("status").and_then(Value::as_str),
        Some("failed")
    );
    assert!(manifest.to_string().contains("does-not-exist"));
    Ok(())
}

fn health_packet(root: &Path, out: &str) -> Command {
    let mut command = scoped::command(root);
    command.args([
        "packet", "generate", "--base", "main", "--head", "HEAD", "--preset", "health", "--out",
        out,
    ]);
    command
}

#[cfg(all(feature = "git", feature = "ast"))]
#[test]
fn generated_syntax_matches_cli_bytes_and_indexes_advisories() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    std::fs::write(root.join("src/README.md"), "# unsupported\n")?;
    // Exercise several writes and put enough signals in one file to cross a ranking batch.
    let code = (0..300)
        .map(|i| format!("fn sample_{i}(n: Option<u32>) -> u32 {{ n.unwrap() }}\n"))
        .collect::<String>();
    std::fs::write(root.join("src/seams.rs"), code)?;
    common::git_add_commit(root, "add syntax inputs");

    let cli = scoped::command(root)
        .args(["syntax", "src"])
        .assert()
        .success();
    health_packet(root, "out").arg("src").assert().success();
    let syntax = root.join("out/syntax.json");
    let bytes = std::fs::read(&syntax)?;
    let value = read_manifest_at(&syntax)?;
    assert_eq!(value["status"], "partial");
    assert_eq!(value["receipts"].as_array().map(Vec::len), Some(3));
    assert_eq!(bytes, serde_json::to_vec_pretty(&value)?);
    assert_eq!(
        cli.get_output().stdout.strip_suffix(b"\n"),
        Some(bytes.as_slice())
    );

    let manifest = read_manifest_at(&root.join("out/manifest.json"))?;
    assert_validates_against_schema(&manifest)?;
    assert_eq!(manifest["status"], "partial");
    assert!(
        manifest["warnings"]
            .as_array()
            .is_some_and(|warnings| warnings.iter().any(|w| w.as_str().is_some_and(
                |s| s.starts_with("syntax_json warning: src/README.md: unsupported_language")
            )))
    );
    let priority = manifest
        .get("review_priority")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("missing priority"))?;
    assert_eq!(priority.len(), 10);
    for item in priority {
        let pointer = item
            .pointer("/refs/0")
            .and_then(Value::as_str)
            .and_then(|s| s.strip_prefix("out/syntax.json#"))
            .ok_or_else(|| anyhow::anyhow!("missing syntax ref in {item}"))?;
        let signal = value
            .pointer(pointer)
            .ok_or_else(|| anyhow::anyhow!("bad pointer {pointer}"))?;
        assert_eq!(item["path"], "src/seams.rs");
        for field in [
            "score", "severity", "kind", "category", "reason", "evidence",
        ] {
            let expected = signal
                .get(field)
                .ok_or_else(|| anyhow::anyhow!("signal {pointer} missing {field}"))?;
            assert_eq!(item.get(field), Some(expected));
        }
    }
    Ok(())
}

#[cfg(all(
    feature = "git",
    feature = "content",
    feature = "walk",
    feature = "ast"
))]
#[test]
fn repeating_a_packet_keeps_siblings_and_omits_only_its_own_files() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    for out in [".", "sensors/[old]"] {
        let dir = init_repo_with_scope()?;
        let root = dir.path();
        let packet = root.join(out);
        std::fs::create_dir_all(&packet)?;
        std::fs::write(packet.join("sibling.rs"), "pub fn kept() {} // TODO\n")?;
        std::fs::write(root.join("src/analyze.md"), "independent notes\n")?;
        common::git_add_commit(root, "add sibling inputs");
        let mut previous = None;
        for round in 0..2 {
            let output = health_packet(root, out)
                .args(["--syntax", "."])
                .assert()
                .success();
            let manifest = read_manifest_at(&packet.join("manifest.json"))?;
            assert_validates_against_schema(&manifest)?;
            assert_eq!(
                serde_json::from_slice::<Value>(&output.get_output().stdout)?,
                manifest
            );
            assert!(!manifest.to_string().contains(".tokmd-bundle-stage"));
            let analysis = read_manifest_at(&packet.join("analyze.json"))?;
            assert_eq!(
                analysis.pointer("/derived/totals/files"),
                Some(&Value::from(3))
            );
            assert_eq!(
                analysis.pointer("/derived/todo/total"),
                Some(&Value::from(1))
            );
            let context = std::fs::read_to_string(packet.join("context.md"))?;
            assert!(context.contains("Files: 3\n"), "{context}");
            assert!(context.contains("sibling.rs") && context.contains("src/analyze.md"));
            let syntax = read_manifest_at(&packet.join("syntax.json"))?;
            let receipts = syntax.get("receipts").and_then(Value::as_array);
            assert_eq!(receipts.map(Vec::len), Some(3), "{syntax}");
            let stable = (context, syntax);
            if let Some(first) = previous.as_ref() {
                assert_eq!(first, &stable);
            }
            previous = Some(stable);
            if round == 0 {
                common::git_add_commit(root, "track the packet, too");
            }
        }
        assert!(!packet.join(".tokmd-bundle-stage").try_exists()?);
    }
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn a_context_error_preserves_the_previous_packet_including_syntax() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    let names = [
        "analyze.json",
        "analyze.md",
        "context.md",
        "manifest.json",
        "syntax.json",
    ];
    for name in names {
        std::fs::write(root.join(name), format!("original {name}"))?;
    }
    health_packet(root, ".")
        .args(["--context-budget", "bad-budget", "--no-syntax", SCOPE_FILE])
        .assert()
        .failure()
        .stderr(predicate::str::contains("budget"))
        .stderr(predicate::str::contains("Wrote ").not());
    for name in names {
        assert_eq!(
            std::fs::read_to_string(root.join(name))?,
            format!("original {name}")
        );
    }
    assert!(!root.join(".tokmd-bundle-stage").try_exists()?);
    Ok(())
}

#[cfg(feature = "git")]
#[test]
fn a_packet_must_not_replace_an_explicit_input_or_its_alias() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    for alias in [false, true] {
        let dir = init_repo_with_scope()?;
        let root = dir.path();
        let input = if alias { "source.rs" } else { "context.md" };
        std::fs::write(root.join(input), "fn untouched() {}\n")?;
        if alias {
            std::fs::hard_link(root.join(input), root.join("syntax.json"))?;
        }
        health_packet(root, ".")
            .args(["--no-syntax", input])
            .assert()
            .failure()
            .stderr(predicate::str::contains(if alias {
                "multiple hard links"
            } else {
                "explicit input"
            }));
        assert_eq!(
            std::fs::read_to_string(root.join(input))?,
            "fn untouched() {}\n"
        );
        assert_eq!(root.join("syntax.json").try_exists()?, alias);
        assert!(!root.join("analyze.json").try_exists()?);
        assert!(!root.join(".tokmd-bundle-stage").try_exists()?);
    }
    Ok(())
}

#[cfg(all(feature = "git", not(feature = "ast")))]
#[test]
fn an_unavailable_parser_names_missing_syntax_without_reusing_old_bytes() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    std::fs::write(root.join("syntax.json"), "stale")?;
    let result = health_packet(root, ".")
        .env("TOKMD_PROGRESS_EVENTS", "1")
        .args(["--syntax", SCOPE_FILE])
        .assert()
        .success();
    let events = std::str::from_utf8(&result.get_output().stderr)?
        .lines()
        .map(serde_json::from_str::<Value>)
        .collect::<Result<Vec<_>, _>>()?;
    assert!(events.iter().any(|event| {
        event["event"] == "tokmd.progress"
            && event["kind"] == "update"
            && event["message"]
                .as_str()
                .is_some_and(|m| m.contains("syntax evidence unavailable"))
    }));
    let manifest = read_manifest_at(&root.join("manifest.json"))?;
    assert!(generated_recipe(&manifest)?.contains(" --syntax "));
    assert_eq!(
        manifest.get("status").and_then(Value::as_str),
        Some("partial")
    );
    assert!(
        manifest
            .to_string()
            .contains("optional artifact syntax_json missing: syntax.json")
    );
    assert!(!manifest.to_string().contains(".tokmd-bundle-stage"));
    assert!(!root.join("syntax.json").try_exists()?);
    Ok(())
}

#[cfg(all(feature = "git", feature = "ast"))]
#[test]
fn syntax_uses_the_scanned_inputs_once_even_with_aliases_and_exclusions() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_keep_and_skip()?;
    let root = dir.path();
    std::fs::create_dir(root.join("out"))?;
    std::fs::write(root.join("out/context.md"), "fn stale() {}")?;
    std::fs::write(root.join("src/askip.rs"), "fn similar() {}")?;
    std::fs::write(root.join("src/.hidden.rs"), "fn hidden() {}")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink("../out/context.md", root.join("src/prior.rs"))?;
    common::git_add_commit(root, "add tracked inputs and old evidence");
    std::fs::write(root.join("src/untracked.rs"), "fn extra() {}")?;
    for _ in 0..2 {
        health_packet(root, "out")
            .args([
                "--syntax",
                "--exclude",
                "**/skip.rs",
                ".",
                "./src",
                "src/keep.rs",
            ])
            .assert()
            .success();
        let syntax = read_manifest_at(&root.join("out/syntax.json"))?;
        let paths = syntax
            .get("receipts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|r| r.get("path")?.as_str())
            .collect::<Vec<_>>();
        assert_eq!(paths, ["src/askip.rs", "src/keep.rs", "src/untracked.rs"]);
        let analysis = read_manifest_at(&root.join("out/analyze.json"))?;
        assert_eq!(
            analysis.pointer("/derived/totals/files"),
            Some(&Value::from(3))
        );
        let context = std::fs::read_to_string(root.join("out/context.md"))?;
        assert!(context.contains("Files: 3\n"), "{context}");
    }
    Ok(())
}

#[cfg(all(feature = "git", feature = "ast"))]
#[test]
fn packet_matches_an_absolute_input_to_its_caller_relative_syntax_label() -> anyhow::Result<()> {
    use anyhow::Context;
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path().canonicalize()?;
    let response = health_packet(&root, "out")
        .arg("--syntax")
        .arg(root.join(SCOPE_FILE))
        .output()?;
    anyhow::ensure!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stderr)
    );
    let manifest: Value = serde_json::from_slice(&response.stdout)?;
    let syntax = read_manifest_at(&root.join("out/syntax.json"))?;
    assert_eq!(
        syntax.pointer("/paths/0").and_then(Value::as_str),
        Some(SCOPE_FILE)
    );
    assert_eq!(manifest.get("paths"), syntax.get("paths"));
    let warnings = manifest
        .get("warnings")
        .and_then(Value::as_array)
        .context("warnings")?;
    assert!(
        !warnings
            .iter()
            .any(|w| w.as_str().is_some_and(|s| s.contains("paths"))),
        "{warnings:?}"
    );
    Ok(())
}

#[cfg(all(
    feature = "git",
    feature = "content",
    feature = "walk",
    feature = "ast"
))]
#[test]
fn a_hidden_packet_does_not_index_an_abandoned_input_stage() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = init_repo_with_scope()?;
    let root = dir.path();
    let stage = root.join("src/.tokmd-bundle-stage");
    std::fs::create_dir(&stage)?;
    std::fs::write(stage.join("owner.lock"), "")?;
    std::fs::write(stage.join("lang.json"), "{\"partial\":")?;
    let output = health_packet(root, "out")
        .args(["--hidden", "--syntax", "src"])
        .assert()
        .success();
    let manifest: Value = serde_json::from_slice(&output.get_output().stdout)?;
    assert_validates_against_schema(&manifest)?;
    let analysis: Value = serde_json::from_slice(&std::fs::read(root.join("out/analyze.json"))?)?;
    assert_eq!(
        analysis.pointer("/derived/totals/files"),
        Some(&Value::from(1))
    );
    for name in ["analyze.json", "context.md", "syntax.json", "manifest.json"] {
        let report = std::fs::read_to_string(root.join("out").join(name))?;
        assert!(!report.contains(".tokmd-bundle-stage"), "{name}");
    }
    assert_eq!(std::fs::read(stage.join("lang.json"))?, b"{\"partial\":");
    Ok(())
}
