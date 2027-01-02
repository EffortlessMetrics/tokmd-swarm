use anyhow::Context as _;
use anyhow::Result;
use std::collections::BTreeSet;
#[cfg(feature = "analysis")]
use std::env;
use std::fs;
use std::path::Path;
#[cfg(feature = "analysis")]
use std::path::PathBuf;
#[cfg(feature = "analysis")]
use std::sync::{Mutex, OnceLock};

use tempfile::TempDir;
use tokmd_core::{
    InMemoryFile, export_workflow, export_workflow_from_inputs,
    ffi::run_json,
    lang_workflow, lang_workflow_from_inputs, module_workflow, module_workflow_from_inputs,
    settings::{ExportSettings, LangSettings, ModuleSettings, ScanOptions, ScanSettings},
    timed_module_workflow,
};
#[cfg(feature = "analysis")]
use tokmd_core::{analyze_workflow_from_inputs, settings::AnalyzeSettings};
use tokmd_types::{ConfigMode, ModuleReceipt, RedactMode};

fn scan_options() -> ScanOptions {
    ScanOptions {
        excluded: vec![],
        config: ConfigMode::None,
        hidden: false,
        no_ignore: false,
        no_ignore_parent: false,
        no_ignore_dot: false,
        no_ignore_vcs: false,
        treat_doc_strings_as_comments: false,
    }
}

fn auto_scan_options() -> ScanOptions {
    ScanOptions {
        config: ConfigMode::Auto,
        ..scan_options()
    }
}

#[cfg(feature = "analysis")]
static CWD_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[cfg(feature = "analysis")]
struct RestoreCurrentDir(PathBuf);

#[cfg(feature = "analysis")]
impl Drop for RestoreCurrentDir {
    fn drop(&mut self) {
        let _ = env::set_current_dir(&self.0);
    }
}

#[cfg(feature = "analysis")]
fn with_current_dir<T>(path: &Path, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let _lock = CWD_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| anyhow::anyhow!("current directory lock poisoned"))?;
    let original = env::current_dir().context("current dir")?;
    env::set_current_dir(path).context("set current dir")?;
    let _restore = RestoreCurrentDir(original);
    f()
}

fn write_file(root: &Path, rel: &str, contents: &str) -> anyhow::Result<()> {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("create parent dirs")?;
    }
    fs::write(path, contents).context("write file")?;
    Ok(())
}

fn fixture_dir() -> anyhow::Result<TempDir> {
    let dir = TempDir::new().context("temp dir")?;
    write_file(
        dir.path(),
        "crates/app/src/lib.rs",
        "pub fn alpha() -> usize { 1 }\n",
    )?;
    write_file(dir.path(), "src/main.rs", "fn main() {}\n")?;
    write_file(
        dir.path(),
        "tests/basic.py",
        "# TODO: keep smoke\nprint('ok')\n",
    )?;
    Ok(dir)
}

fn fixture_inputs() -> Vec<InMemoryFile> {
    vec![
        InMemoryFile::new("crates/app/src/lib.rs", "pub fn alpha() -> usize { 1 }\n"),
        InMemoryFile::new("src/main.rs", "fn main() {}\n"),
        InMemoryFile::new("tests/basic.py", "# TODO: keep smoke\nprint('ok')\n"),
    ]
}

#[test]
fn lang_workflow_from_inputs_matches_path_workflow_report() -> Result<()> {
    let dir = fixture_dir()?;
    let scan = ScanSettings {
        paths: vec![dir.path().display().to_string()],
        options: scan_options(),
    };
    let lang = LangSettings::default();

    let expected = lang_workflow(&scan, &lang)?;
    let actual = lang_workflow_from_inputs(&fixture_inputs(), &scan.options, &lang)?;

    assert_eq!(actual.report.rows, expected.report.rows);
    assert_eq!(actual.report.total, expected.report.total);
    assert_eq!(
        actual.scan.paths,
        vec!["crates/app/src/lib.rs", "src/main.rs", "tests/basic.py"]
    );

    Ok(())
}

#[test]
fn lang_workflow_from_inputs_clamps_scan_config_to_none() -> Result<()> {
    let receipt = lang_workflow_from_inputs(
        &fixture_inputs(),
        &auto_scan_options(),
        &LangSettings::default(),
    )?;

    assert_eq!(receipt.scan.config, ConfigMode::None);

    Ok(())
}

#[test]
fn module_workflow_from_inputs_uses_virtual_relative_module_keys() -> Result<()> {
    let module = ModuleSettings::default();

    let actual = module_workflow_from_inputs(&fixture_inputs(), &scan_options(), &module)?;

    assert_eq!(
        actual
            .report
            .rows
            .iter()
            .map(|row| row.module.as_str())
            .collect::<Vec<_>>(),
        vec!["crates/app", "src", "tests"]
    );
    assert_eq!(actual.report.total.files, 3);
    assert_eq!(actual.report.total.code, 3);

    Ok(())
}

#[test]
fn module_receipts_redact_all_like_export_receipts() -> Result<()> {
    let dir = fixture_dir()?;
    let scan = ScanSettings {
        paths: vec![dir.path().display().to_string()],
        options: scan_options(),
    };
    let module = ModuleSettings {
        redact: Some(RedactMode::All),
        ..Default::default()
    };
    let export_settings = ExportSettings {
        redact: RedactMode::All,
        ..Default::default()
    };
    let export = export_workflow_from_inputs(&fixture_inputs(), &scan.options, &export_settings)?;
    // Timed scans keep the absolute root. Compare them with export using the same keys.
    let timed_export = export_workflow(&scan, &export_settings)?;
    let request = serde_json::json!({
        "paths": scan.paths,
        "module_roots": module.module_roots,
        "redact": "all",
    });
    let mut envelope: serde_json::Value =
        serde_json::from_str(&run_json("module", &request.to_string()))?;
    let ffi: ModuleReceipt = serde_json::from_value(
        envelope
            .get_mut("data")
            .map(serde_json::Value::take)
            .unwrap_or_default(),
    )?;

    for (source, receipt, reference) in [
        ("path", module_workflow(&scan, &module)?, &export),
        (
            "timed",
            timed_module_workflow(&scan, &module)?.receipt,
            &timed_export,
        ),
        (
            "inputs",
            module_workflow_from_inputs(&fixture_inputs(), &scan.options, &module)?,
            &export,
        ),
        ("ffi", ffi, &export),
    ] {
        let export_modules: BTreeSet<_> =
            reference.data.rows.iter().map(|row| &row.module).collect();
        let modules: BTreeSet<_> = receipt.report.rows.iter().map(|row| &row.module).collect();
        assert_eq!(modules, export_modules, "{source}");
        assert_eq!(
            receipt.args.module_roots, reference.args.module_roots,
            "{source}"
        );
        assert_eq!(
            receipt.report.module_roots, reference.data.module_roots,
            "{source}"
        );

        let json = serde_json::to_string(&receipt)?;
        for name in ["crates", "packages", "src", "tests"] {
            assert!(!json.contains(name), "{source} receipt leaks {name}");
        }
    }

    Ok(())
}

#[test]
fn module_receipt_redact_paths_keeps_module_names() -> Result<()> {
    let module = ModuleSettings {
        redact: Some(RedactMode::Paths),
        ..Default::default()
    };
    let receipt = module_workflow_from_inputs(&fixture_inputs(), &scan_options(), &module)?;

    assert_eq!(
        receipt
            .report
            .rows
            .iter()
            .map(|row| row.module.as_str())
            .collect::<Vec<_>>(),
        vec!["crates/app", "src", "tests"]
    );
    assert_eq!(receipt.args.module_roots, module.module_roots);
    assert_eq!(receipt.report.module_roots, module.module_roots);

    Ok(())
}

#[test]
fn export_workflow_from_inputs_matches_path_workflow_with_virtual_strip_prefix() -> Result<()> {
    let dir = TempDir::new()?;
    write_file(
        dir.path(),
        "repo/src/lib.rs",
        "pub fn alpha() -> usize { 1 }\n",
    )?;
    write_file(dir.path(), "repo/tests/basic.py", "print('ok')\n")?;

    let scan = ScanSettings {
        paths: vec![dir.path().display().to_string()],
        options: scan_options(),
    };
    let path_export = ExportSettings {
        strip_prefix: Some(dir.path().join("repo").display().to_string()),
        ..Default::default()
    };
    let input_export = ExportSettings {
        strip_prefix: Some("repo".to_string()),
        ..Default::default()
    };
    let inputs = vec![
        InMemoryFile::new("repo/src/lib.rs", "pub fn alpha() -> usize { 1 }\n"),
        InMemoryFile::new("repo/tests/basic.py", "print('ok')\n"),
    ];

    let expected = export_workflow(&scan, &path_export)?;
    let actual = export_workflow_from_inputs(&inputs, &scan.options, &input_export)?;

    assert_eq!(actual.data.rows, expected.data.rows);
    assert_eq!(actual.data.module_roots, expected.data.module_roots);
    assert_eq!(
        actual
            .data
            .rows
            .iter()
            .map(|row| row.path.as_str())
            .collect::<Vec<_>>(),
        vec!["src/lib.rs", "tests/basic.py"]
    );
    assert_eq!(
        actual.scan.paths,
        vec!["repo/src/lib.rs", "repo/tests/basic.py"]
    );

    Ok(())
}

#[test]
fn export_workflow_from_inputs_preserves_path_redaction() -> Result<()> {
    let export = ExportSettings {
        redact: tokmd_types::RedactMode::Paths,
        ..Default::default()
    };
    let receipt = export_workflow_from_inputs(
        &[InMemoryFile::new("src/lib.rs", "pub fn alpha() {}\n")],
        &scan_options(),
        &export,
    )?;

    assert_ne!(receipt.data.rows[0].path, "src/lib.rs");
    assert_ne!(receipt.scan.paths[0], "src/lib.rs");

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analyze_workflow_from_inputs_uses_logical_inputs_and_populates_estimate_receipt() -> Result<()> {
    let analyze = AnalyzeSettings {
        preset: "estimate".to_string(),
        ..Default::default()
    };
    let actual = analyze_workflow_from_inputs(&fixture_inputs(), &scan_options(), &analyze)?;
    let actual_derived = actual
        .derived
        .as_ref()
        .context("estimate should populate derived metrics")?;
    let effort = actual
        .effort
        .as_ref()
        .context("estimate should produce effort")?;

    assert_eq!(actual_derived.totals.files, 3);
    assert_eq!(actual_derived.totals.code, 3);
    assert_eq!(actual_derived.totals.comments, 1);
    assert_eq!(actual_derived.totals.blanks, 0);
    assert_eq!(actual_derived.totals.lines, 4);
    assert!(actual_derived.totals.bytes > 0);
    assert!(actual_derived.totals.tokens > 0);
    assert_eq!(effort.size_basis.total_lines, actual_derived.totals.code);
    assert_eq!(effort.size_basis.authored_lines, 3);
    assert_eq!(effort.size_basis.generated_lines, 0);
    assert_eq!(effort.size_basis.vendored_lines, 0);
    assert!(effort.results.effort_pm_p50 > 0.0);
    assert_eq!(effort.model.to_string(), "cocomo81-basic");
    assert!(actual.git.is_none(), "rootless estimate should skip git");
    assert!(
        actual
            .warnings
            .iter()
            .any(|warning| warning.contains("no host root") && warning.contains("file-backed")),
        "expected file-backed rootless warning, got {:?}",
        actual.warnings
    );
    assert!(
        actual
            .warnings
            .iter()
            .any(|warning| warning.contains("no host root") && warning.contains("git")),
        "expected git rootless warning, got {:?}",
        actual.warnings
    );
    assert_eq!(
        actual.source.inputs,
        vec![
            "crates/app/src/lib.rs".to_string(),
            "src/main.rs".to_string(),
            "tests/basic.py".to_string(),
        ]
    );
    assert!(
        actual
            .source
            .inputs
            .iter()
            .all(|path| !path.contains("/tmp/"))
    );
    assert!(
        actual
            .source
            .inputs
            .iter()
            .all(|path| !path.contains("\\temp\\"))
    );

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analyze_workflow_from_inputs_uses_logical_inputs_and_populates_rootless_receipt() -> Result<()> {
    let analyze = AnalyzeSettings {
        preset: "receipt".to_string(),
        ..Default::default()
    };
    let actual = analyze_workflow_from_inputs(&fixture_inputs(), &scan_options(), &analyze)?;
    let actual_derived = actual
        .derived
        .as_ref()
        .context("receipt should populate derived metrics")?;

    assert_eq!(actual_derived.totals.files, 3);
    assert_eq!(actual_derived.totals.code, 3);
    assert_eq!(actual_derived.totals.comments, 1);
    assert_eq!(actual_derived.totals.blanks, 0);
    assert_eq!(actual_derived.totals.lines, 4);
    assert!(actual_derived.totals.bytes > 0);
    assert!(actual_derived.totals.tokens > 0);
    assert!(
        actual.effort.is_none(),
        "receipt should not imply an effort report"
    );
    assert!(actual.git.is_none(), "rootless receipt should skip git");
    assert!(
        actual
            .warnings
            .iter()
            .any(|warning| warning.contains("no host root") && warning.contains("file-backed")),
        "expected file-backed rootless warning, got {:?}",
        actual.warnings
    );
    assert!(
        actual
            .warnings
            .iter()
            .any(|warning| warning.contains("no host root") && warning.contains("git")),
        "expected git rootless warning, got {:?}",
        actual.warnings
    );
    assert_eq!(
        actual.source.inputs,
        vec![
            "crates/app/src/lib.rs".to_string(),
            "src/main.rs".to_string(),
            "tests/basic.py".to_string(),
        ]
    );
    assert!(
        actual
            .source
            .inputs
            .iter()
            .all(|path| !path.contains("/tmp/"))
    );
    assert!(
        actual
            .source
            .inputs
            .iter()
            .all(|path| !path.contains("\\temp\\"))
    );

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analyze_workflow_from_inputs_ignores_ambient_tokei_config_files() -> Result<()> {
    let analyze = AnalyzeSettings {
        preset: "estimate".to_string(),
        ..Default::default()
    };
    let inputs = vec![
        InMemoryFile::new(".hidden/secret.py", "print('hidden')\n"),
        InMemoryFile::new("src/main.rs", "fn main() {}\n"),
    ];
    let hostile_dir = TempDir::new()?;
    write_file(hostile_dir.path(), "tokei.toml", "hidden = true\n")?;

    let expected = analyze_workflow_from_inputs(&inputs, &scan_options(), &analyze)?;
    let actual = with_current_dir(hostile_dir.path(), || {
        analyze_workflow_from_inputs(&inputs, &auto_scan_options(), &analyze)
    })?;
    let expected_derived = expected
        .derived
        .as_ref()
        .context("estimate should populate derived metrics")?;
    let actual_derived = actual
        .derived
        .as_ref()
        .context("estimate should populate derived metrics")?;
    let expected_effort = expected
        .effort
        .as_ref()
        .context("estimate should produce effort")?;
    let actual_effort = actual
        .effort
        .as_ref()
        .context("estimate should produce effort")?;

    assert_eq!(actual_derived.totals.files, 2);
    assert_eq!(actual_derived.totals.code, 2);
    assert_eq!(
        actual_derived.totals.comments,
        expected_derived.totals.comments
    );
    assert_eq!(actual_derived.totals.blanks, expected_derived.totals.blanks);
    assert_eq!(actual_derived.totals.lines, expected_derived.totals.lines);
    assert_eq!(actual_effort.size_basis.total_lines, 2);
    assert_eq!(actual_effort.size_basis.authored_lines, 2);
    assert_eq!(actual_effort.size_basis.generated_lines, 0);
    assert_eq!(actual_effort.size_basis.vendored_lines, 0);
    assert_eq!(
        actual_effort.size_basis.total_lines,
        expected_effort.size_basis.total_lines
    );
    assert_eq!(
        actual_effort.size_basis.authored_lines,
        expected_effort.size_basis.authored_lines
    );
    assert_eq!(
        actual_effort.size_basis.generated_lines,
        expected_effort.size_basis.generated_lines
    );
    assert_eq!(
        actual_effort.size_basis.vendored_lines,
        expected_effort.size_basis.vendored_lines
    );
    assert_eq!(
        actual.source.inputs,
        vec![".hidden/secret.py".to_string(), "src/main.rs".to_string()]
    );
    assert!(actual.source.inputs.iter().all(|path| !path.contains('\\')));

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analyze_workflow_from_inputs_estimate_ignores_ambient_effort_metadata() -> Result<()> {
    let analyze = AnalyzeSettings {
        preset: "estimate".to_string(),
        ..Default::default()
    };
    let inputs = vec![InMemoryFile::new("src/lib.rs", "pub fn alpha() {}\n")];
    let hostile_dir = TempDir::new()?;
    write_file(
        hostile_dir.path(),
        ".gitattributes",
        "src/lib.rs linguist-generated\n",
    )?;
    write_file(
        hostile_dir.path(),
        "src/lib.rs",
        "// Generated by host workspace\npub fn host_only() {}\n",
    )?;

    let expected = analyze_workflow_from_inputs(&inputs, &scan_options(), &analyze)?;
    let actual = with_current_dir(hostile_dir.path(), || {
        analyze_workflow_from_inputs(&inputs, &scan_options(), &analyze)
    })?;
    let expected_effort = expected
        .effort
        .as_ref()
        .context("estimate should produce effort")?;
    let actual_effort = actual
        .effort
        .as_ref()
        .context("estimate should produce effort")?;

    assert_eq!(
        actual_effort.size_basis.total_lines,
        expected_effort.size_basis.total_lines
    );
    assert_eq!(
        actual_effort.size_basis.authored_lines,
        expected_effort.size_basis.authored_lines
    );
    assert_eq!(
        actual_effort.size_basis.generated_lines,
        expected_effort.size_basis.generated_lines
    );
    assert_eq!(
        actual_effort.size_basis.vendored_lines,
        expected_effort.size_basis.vendored_lines
    );

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analyze_workflow_from_inputs_runs_health_preset_against_materialized_files() -> Result<()> {
    let analyze = AnalyzeSettings {
        preset: "health".to_string(),
        ..Default::default()
    };
    let receipt = analyze_workflow_from_inputs(&fixture_inputs(), &scan_options(), &analyze)?;
    let derived = receipt
        .derived
        .as_ref()
        .context("health should populate derived metrics")?;
    let todo = derived
        .todo
        .as_ref()
        .context("health should populate TODO data")?;

    assert!(todo.total > 0);
    assert!(
        todo.tags
            .iter()
            .any(|tag| tag.tag.eq_ignore_ascii_case("todo"))
    );

    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn analyze_workflow_from_inputs_health_keeps_explicit_hidden_inputs() -> Result<()> {
    let analyze = AnalyzeSettings {
        preset: "health".to_string(),
        ..Default::default()
    };
    let scan = ScanOptions {
        excluded: vec![".hidden/*".to_string()],
        ..ScanOptions::default()
    };
    let inputs = vec![
        InMemoryFile::new(
            ".hidden/secret.py",
            "# TODO: preserve hidden\nprint('hidden')\n",
        ),
        InMemoryFile::new("src/main.rs", "fn main() {}\n"),
    ];

    let receipt = analyze_workflow_from_inputs(&inputs, &scan, &analyze)?;
    let derived = receipt
        .derived
        .as_ref()
        .context("health should populate derived metrics")?;
    let todo = derived
        .todo
        .as_ref()
        .context("health should populate TODO data")?;

    assert_eq!(derived.totals.files, 2);
    assert_eq!(derived.totals.code, 2);
    assert_eq!(
        receipt.source.inputs,
        vec![".hidden/secret.py".to_string(), "src/main.rs".to_string()]
    );
    assert_eq!(todo.total, 1);

    Ok(())
}

#[cfg(unix)]
#[test]
fn virtual_prefix_keeps_unix_backslash_distinct_and_rejects_an_ambiguous_label() -> Result<()> {
    let export = ExportSettings {
        strip_prefix: Some("repo".into()),
        ..Default::default()
    };
    let mut inputs = vec![
        InMemoryFile::new(r"repo/src\work.rs", "fn flat() {}\n"),
        InMemoryFile::new("repo/src/work.rs", "fn nested() {}\n"),
    ];
    let receipt = export_workflow_from_inputs(&inputs, &scan_options(), &export)?;
    assert_eq!(
        receipt
            .data
            .rows
            .iter()
            .map(|r| (r.path.as_str(), r.module.as_str()))
            .collect::<Vec<_>>(),
        [("src/work.rs", "src"), (r"src\work.rs", "(root)")]
    );

    inputs.push(InMemoryFile::new("src/work.rs", "fn third() {}\n"));
    let error = export_workflow_from_inputs(&inputs, &scan_options(), &export).unwrap_err();
    assert!(error.to_string().contains("strip prefix"), "{error}");
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn explicit_in_memory_git_paths_agree_across_presets() -> Result<()> {
    use anyhow::Context;
    let inputs = [
        InMemoryFile::new(".git/synthetic.rs", "fn hidden() {} // TODO\n"),
        InMemoryFile::new("src/a.rs", "fn simple() {}\n"),
    ];
    for preset in ["receipt", "health", "supply"] {
        let receipt = analyze_workflow_from_inputs(
            &inputs,
            &scan_options(),
            &AnalyzeSettings {
                preset: preset.to_owned(),
                git: Some(false),
                ..Default::default()
            },
        )?;
        let totals = receipt.derived.context("missing inventory")?;
        assert_eq!(totals.totals.files, 2, "{preset}");
        if preset == "health" {
            assert_eq!(totals.todo.context("missing tags")?.total, 1);
            assert_eq!(
                receipt
                    .complexity
                    .context("missing complexity")?
                    .total_functions,
                2
            );
        }
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn explicit_inputs_are_independent_of_embedded_ignore_files_in_every_preset() -> Result<()> {
    use anyhow::Context;
    for ignore in [".ignore", ".tokeignore", ".gitignore", ".git/info/exclude"] {
        let inputs = [
            InMemoryFile::new("src/b.rs", "fn b() {} // TODO\n"),
            InMemoryFile::new("src/b.png", [137, 80, 78, 71]),
            InMemoryFile::new("src/a.rs", "fn a() {}\n"),
            InMemoryFile::new(ignore, "src/b.*\n"),
            InMemoryFile::new(".git/synthetic.rs", "fn hidden() {}\n"),
        ];
        for no_ignore in [false, true] {
            let scan = ScanOptions {
                no_ignore,
                excluded: vec!["src/*".to_string()],
                ..auto_scan_options()
            };
            let exported = export_workflow_from_inputs(&inputs, &scan, &ExportSettings::default())?;
            let options = |preset: &str| AnalyzeSettings {
                preset: preset.into(),
                git: Some(false),
                ..Default::default()
            };
            let pure = analyze_workflow_from_inputs(&inputs, &scan, &options("receipt"))?;
            let reference = pure.derived.context("missing inventory")?;
            for preset in ["health", "supply"] {
                let receipt = analyze_workflow_from_inputs(&inputs, &scan, &options(preset))?;
                let totals = receipt.derived.context("missing inventory")?;
                assert_eq!(receipt.source.inputs, exported.scan.paths);
                assert_eq!(
                    totals.totals.files, reference.totals.files,
                    "{ignore} {preset} {no_ignore}"
                );
                assert_eq!(
                    totals.integrity.hash, reference.integrity.hash,
                    "{ignore} {preset} {no_ignore}"
                );
                if preset == "health" {
                    assert_eq!(totals.todo.context("missing tags")?.total, 1, "{ignore}");
                    assert_eq!(
                        receipt
                            .complexity
                            .context("missing complexity")?
                            .total_functions,
                        3,
                        "{ignore}"
                    );
                } else {
                    assert_eq!(
                        receipt.assets.context("missing assets")?.total_files,
                        1,
                        "{ignore}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn in_memory_file_limit_selects_sorted_paths_without_changing_totals_or_source_order() -> Result<()>
{
    use anyhow::Context;
    let mut inputs = [
        InMemoryFile::new("./src/z.rs", "fn z() {} // TODO\n"),
        InMemoryFile::new("src/b.rs", "fn b() {} // TODO\n"),
        InMemoryFile::new("src/./a.rs", "fn a() {}\n"),
    ];
    for _ in 0..inputs.len() {
        let scan = scan_options();
        let export = export_workflow_from_inputs(&inputs, &scan, &ExportSettings::default())?;
        for (cap, tags) in [(0, 0), (1, 0), (2, 1), (3, 2), (4, 2)] {
            let request = AnalyzeSettings {
                preset: "health".into(),
                max_files: Some(cap),
                git: Some(true),
                ..Default::default()
            };
            let receipt = analyze_workflow_from_inputs(&inputs, &scan, &request)?;
            assert_eq!(receipt.source.inputs, export.scan.paths);
            assert!(receipt.git.is_none());
            assert!(
                receipt
                    .warnings
                    .iter()
                    .any(|warning| warning.contains("no host root") && warning.contains("git"))
            );
            let derived = receipt.derived.context("missing inventory")?;
            assert_eq!(derived.totals.files, 3);
            assert_eq!(derived.totals.code, 3);
            assert_eq!(
                derived.todo.context("missing tags")?.total,
                tags,
                "limit {cap}"
            );
            assert_eq!(
                receipt
                    .complexity
                    .context("missing complexity")?
                    .total_functions,
                cap.min(3)
            );
        }
        inputs.rotate_left(1);
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn extensionless_sdk_files_never_inherit_a_host_shebang() -> Result<()> {
    use anyhow::Context;
    let dir = tempfile::tempdir()?;
    for name in ["inventorytask", "plain"] {
        for parent in ["__tokmd_in_memory_detection__", "tools"] {
            write_file(
                dir.path(),
                &format!("{parent}/{name}"),
                "#!/usr/bin/env bash\necho host\n",
            )?;
        }
    }
    let inputs = [
        InMemoryFile::new(
            "tools/inventorytask",
            "#!/usr/bin/env ruby\nputs 'supplied'\n",
        ),
        InMemoryFile::new("tools/plain", "no interpreter\n"),
    ];
    with_current_dir(dir.path(), || -> Result<()> {
        let export =
            export_workflow_from_inputs(&inputs, &scan_options(), &ExportSettings::default())?;
        assert_eq!(export.data.rows.len(), 1);
        let row = export.data.rows.first().context("missing script")?;
        assert_eq!(row.path, "tools/inventorytask");
        assert_eq!(row.lang, "Ruby");
        for preset in ["receipt", "health", "supply"] {
            let receipt = analyze_workflow_from_inputs(
                &inputs,
                &scan_options(),
                &AnalyzeSettings {
                    preset: preset.into(),
                    git: Some(false),
                    ..Default::default()
                },
            )?;
            let report = receipt.derived.context("missing inventory")?;
            assert_eq!(report.totals.files, 1, "{preset}");
            assert_eq!(report.totals.code, 1, "{preset}");
        }
        Ok(())
    })
}
