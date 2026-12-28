use tokmd::cli::{CliLangArgs, TableFormat as CliTableFormat};
use tokmd::resolve_lang;
use tokmd_settings::Profile;
use tokmd_types::TableFormat;

#[test]
fn test_resolve_lang_no_args_no_profile() {
    let cli = CliLangArgs::default();
    let profile = None;

    let resolved = resolve_lang(&cli, profile);

    // Default fallback values
    assert_eq!(resolved.paths[0].to_string_lossy(), ".");
    assert_eq!(resolved.format, TableFormat::Md);
    assert_eq!(resolved.top, 0);
    assert!(!resolved.files);
}

#[test]
fn test_resolve_lang_cli_overrides_profile() {
    let cli = CliLangArgs {
        top: Some(50),
        format: Some(CliTableFormat::Json),
        ..Default::default()
    };

    let profile = Profile {
        top: Some(10),
        format: Some("csv".to_string()),
        ..Default::default()
    };

    let resolved = resolve_lang(&cli, Some(&profile));

    assert_eq!(resolved.top, 50);
    assert_eq!(resolved.format, TableFormat::Json);
}

#[test]
fn test_resolve_lang_profile_overrides_default() {
    let cli = CliLangArgs::default();

    let profile = Profile {
        top: Some(10),
        format: Some("tsv".to_string()),
        files: Some(true),
        ..Default::default()
    };

    let resolved = resolve_lang(&cli, Some(&profile));

    assert_eq!(resolved.top, 10);
    assert_eq!(resolved.format, TableFormat::Tsv);
    assert!(resolved.files);
}

#[test]
fn test_resolve_lang_partial_overrides() {
    let cli = CliLangArgs {
        files: true, // Override files only
        ..Default::default()
    };

    let profile = Profile {
        top: Some(10),                   // Profile sets top
        format: Some("tsv".to_string()), // Profile sets format
        ..Default::default()
    };

    let resolved = resolve_lang(&cli, Some(&profile));

    assert_eq!(resolved.top, 10); // From profile
    assert_eq!(resolved.format, TableFormat::Tsv); // From profile
    assert!(resolved.files); // From CLI
}

#[test]
fn test_resolve_export_cli_overrides_profile() {
    use tokmd::cli::{CliExportArgs, ExportFormat as CliExportFormat};
    use tokmd::resolve_export;
    use tokmd_types::ExportFormat;

    let cli = CliExportArgs {
        format: Some(CliExportFormat::Csv),
        min_code: Some(50),
        paths: None,
        output: None,
        module_roots: None,
        module_depth: None,
        children: None,
        max_rows: None,
        redact: None,
        meta: None,
        strip_prefix: None,
    };

    let profile = Profile {
        format: Some("json".to_string()),
        min_code: Some(10),
        ..Default::default()
    };

    let resolved = resolve_export(&cli, Some(&profile));

    assert_eq!(resolved.format, ExportFormat::Csv);
    assert_eq!(resolved.min_code, 50);
}

#[test]
fn test_resolve_module_profile_overrides_default() {
    use tokmd::cli::CliModuleArgs;
    use tokmd::resolve_module;

    let cli = CliModuleArgs {
        paths: None,
        format: None,
        top: None,
        module_roots: None,
        module_depth: None,
        children: None,
    };

    let profile = Profile {
        module_depth: Some(5),
        module_roots: Some(vec!["src".to_string()]),
        ..Default::default()
    };

    let resolved = resolve_module(&cli, Some(&profile));

    assert_eq!(resolved.module_depth, 5);
    assert_eq!(resolved.module_roots, vec!["src".to_string()]);
}

#[test]
fn test_resolve_module_cli_overrides_profile_scalars() {
    use tokmd::cli::CliModuleArgs;
    use tokmd::resolve_module;

    let cli = CliModuleArgs {
        paths: None,
        format: Some(CliTableFormat::Tsv),
        top: Some(100),
        module_roots: None,
        module_depth: None,
        children: None,
    };

    let profile = Profile {
        format: Some("json".to_string()),
        top: Some(20),
        ..Default::default()
    };

    let resolved = resolve_module(&cli, Some(&profile));

    assert_eq!(resolved.format, TableFormat::Tsv);
    assert_eq!(resolved.top, 100);
}

#[test]
fn test_resolve_export_with_config() {
    use tokmd::cli::{CliExportArgs, ExportFormat as CliExportFormat};
    use tokmd::{ResolvedConfig, resolve_export_with_config};
    use tokmd_settings::{ExportConfig, TomlConfig};
    use tokmd_types::ExportFormat;

    let cli = CliExportArgs {
        format: Some(CliExportFormat::Csv),
        min_code: None,
        paths: None,
        output: None,
        module_roots: None,
        module_depth: None,
        children: None,
        max_rows: None,
        redact: None,
        meta: None,
        strip_prefix: None,
    };

    let toml = TomlConfig {
        export: ExportConfig {
            min_code: Some(25),
            ..Default::default()
        },
        ..Default::default()
    };

    let mut config = ResolvedConfig::default();
    let toml_ref = &toml;
    config.toml = Some(toml_ref);

    let resolved = resolve_export_with_config(&cli, &config);

    assert_eq!(resolved.format, ExportFormat::Csv);
    assert_eq!(resolved.min_code, 25);
}

#[test]
fn test_resolve_export_profile_overrides_default_format() {
    use tokmd::cli::CliExportArgs;
    use tokmd::resolve_export;
    use tokmd_types::ExportFormat;

    let cli = CliExportArgs {
        paths: None,
        format: None,
        output: None,
        module_roots: None,
        module_depth: None,
        children: None,
        min_code: None,
        max_rows: None,
        redact: None,
        meta: None,
        strip_prefix: None,
    };

    let profile = Profile {
        format: Some("csv".to_string()),
        ..Default::default()
    };

    let resolved = resolve_export(&cli, Some(&profile));

    assert_eq!(resolved.format, ExportFormat::Csv);
}

#[test]
fn test_resolve_module_with_config() {
    use tokmd::cli::CliModuleArgs;
    use tokmd::{ResolvedConfig, resolve_module_with_config};
    use tokmd_settings::{ModuleConfig, TomlConfig};

    let cli = CliModuleArgs {
        paths: None,
        format: None,
        top: None,
        module_roots: None,
        module_depth: None,
        children: None,
    };

    let toml = TomlConfig {
        module: ModuleConfig {
            depth: Some(8),
            roots: Some(vec!["libs".to_string()]),
            ..Default::default()
        },
        ..Default::default()
    };

    let mut config = ResolvedConfig::default();
    let toml_ref = &toml;
    config.toml = Some(toml_ref);

    let resolved = resolve_module_with_config(&cli, &config);

    assert_eq!(resolved.module_depth, 8);
    assert_eq!(resolved.module_roots, vec!["libs".to_string()]);
}

#[test]
fn test_resolve_export_no_args_no_profile() {
    use tokmd::cli::CliExportArgs;
    use tokmd::resolve_export;
    use tokmd_types::ExportFormat;

    let cli = CliExportArgs {
        paths: None,
        format: None,
        output: None,
        module_roots: None,
        module_depth: None,
        children: None,
        min_code: None,
        max_rows: None,
        redact: None,
        meta: None,
        strip_prefix: None,
    };
    let resolved = resolve_export(&cli, None);

    assert_eq!(resolved.paths[0].to_string_lossy(), ".");
    assert_eq!(resolved.format, ExportFormat::Jsonl);
    assert_eq!(
        resolved.module_roots,
        vec!["crates".to_string(), "packages".to_string()]
    );
    assert_eq!(resolved.module_depth, 2);
    assert_eq!(resolved.min_code, 0);
    assert_eq!(resolved.max_rows, 0);
    assert!(resolved.meta);
}

#[test]
fn test_resolve_module_no_args_no_profile() {
    use tokmd::cli::CliModuleArgs;
    use tokmd::resolve_module;

    let cli = CliModuleArgs {
        paths: None,
        format: None,
        top: None,
        module_roots: None,
        module_depth: None,
        children: None,
    };
    let resolved = resolve_module(&cli, None);

    assert_eq!(resolved.paths[0].to_string_lossy(), ".");
    assert_eq!(resolved.format, TableFormat::Md);
    assert_eq!(resolved.top, 0);
    assert_eq!(
        resolved.module_roots,
        vec!["crates".to_string(), "packages".to_string()]
    );
    assert_eq!(resolved.module_depth, 2);
}

#[test]
fn test_resolve_lang_with_config_precedence() {
    use tokmd::cli::{ChildrenMode as CliChildrenMode, CliLangArgs, TableFormat as CliTableFormat};
    use tokmd::{ResolvedConfig, resolve_lang_with_config};
    use tokmd_settings::ViewProfile;
    use tokmd_types::{ChildrenMode, TableFormat};

    let cli = CliLangArgs {
        format: Some(CliTableFormat::Json),
        top: None,
        files: false,
        paths: None,
        children: Some(CliChildrenMode::Separate),
    };

    let view = ViewProfile {
        top: Some(15),
        format: Some("tsv".to_string()),
        files: Some(true),
        children: Some("collapse".to_string()),
        ..Default::default()
    };

    let profile = Profile {
        top: Some(30),
        format: Some("json".to_string()),
        files: Some(false),
        children: Some("separate".to_string()),
        ..Default::default()
    };

    // Keep this exhaustive literal source-compatible with tokmd 1.15.0.
    // TOML path information belongs to ConfigContext.
    let config = ResolvedConfig {
        toml_view: Some(&view),
        json_profile: Some(&profile),
        toml: None,
    };

    let resolved = resolve_lang_with_config(&cli, &config);

    // CLI format and children mode override TOML view and JSON profile.
    assert_eq!(resolved.format, TableFormat::Json);
    assert_eq!(resolved.children, ChildrenMode::Separate);

    // TOML view supplies defaults ahead of JSON profile when CLI omits a value.
    assert_eq!(resolved.top, 15);

    // TOML view files is true, CLI is false, OR logic results in true.
    assert!(resolved.files);

    let fallback_config = ResolvedConfig {
        toml_view: None,
        json_profile: Some(&profile),
        toml: None,
    };
    let fallback_resolved = resolve_lang_with_config(&CliLangArgs::default(), &fallback_config);

    assert_eq!(fallback_resolved.format, TableFormat::Json);
    assert_eq!(fallback_resolved.top, 30);
    assert!(!fallback_resolved.files);
    assert_eq!(fallback_resolved.children, ChildrenMode::Separate);
}

// Exercise the real CLI on an owned ordinary directory, without
// requiring analysis, UI, Git, or any caller-wide environment changes.
fn first_use_command(
    repo: &std::path::Path,
    selected_config: &std::path::Path,
) -> assert_cmd::Command {
    let mut command = assert_cmd::Command::new(env!("CARGO_BIN_EXE_tokmd"));
    command
        .current_dir(repo)
        .env("TOKMD_CONFIG", selected_config)
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .args(["--no-progress", "--config", "none"]);
    command
}

fn first_use_lang_command(
    repo: &std::path::Path,
    selected_config: &std::path::Path,
    source: &std::path::Path,
    format: &str,
) -> assert_cmd::Command {
    let mut command = first_use_command(repo, selected_config);
    command
        .args(["lang", "--format", format, "--files"])
        .arg(source);
    command
}

fn first_use_json(output: &std::process::Output) -> anyhow::Result<serde_json::Value> {
    first_use_json_with_files(output, true)
}

fn first_use_json_with_files(
    output: &std::process::Output,
    with_files: bool,
) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(
        output.status.code() == Some(0) && output.stderr.is_empty(),
        "ordinary lang failed or emitted stderr: {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let receipt: tokmd_types::LangReceipt = serde_json::from_slice(&output.stdout)?;
    anyhow::ensure!(
        receipt.schema_version == tokmd_types::SCHEMA_VERSION
            && receipt.mode == "lang"
            && receipt.status == tokmd_types::ScanStatus::Complete
            && receipt.warnings.is_empty()
            && receipt.args.format == "json"
            && receipt.args.with_files == with_files
            && receipt.report.with_files == with_files
            && receipt.scan.config == tokmd_types::ConfigMode::None,
        "ordinary lang receipt has wrong machine metadata: {receipt:?}"
    );
    let row = receipt
        .report
        .rows
        .first()
        .ok_or_else(|| anyhow::anyhow!("ordinary lang must report the selected Rust source"))?;
    anyhow::ensure!(
        receipt.report.rows.len() == 1
            && row.lang == "Rust"
            && row.code == 2
            && row.lines == 2
            && row.files == 1
            && receipt.report.total.code == 2
            && receipt.report.total.lines == 2
            && receipt.report.total.files == 1,
        "ordinary lang did not inventory the two-line Rust fixture: {receipt:?}"
    );
    let mut semantic: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    let object = semantic
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("ordinary lang receipt must be a JSON object"))?;
    anyhow::ensure!(
        object
            .remove("generated_at_ms")
            .is_some_and(|value| value.is_number()),
        "ordinary lang receipt must have a numeric generated_at_ms"
    );
    Ok(semantic)
}

fn first_use_failure(
    output: &std::process::Output,
    expected_hints: &[&str],
) -> anyhow::Result<String> {
    let stderr = std::str::from_utf8(&output.stderr)?;
    anyhow::ensure!(
        output.status.code() == Some(1) && output.stdout.is_empty(),
        "CLI failure must return code1 with empty stdout: {}: {stderr}",
        output.status
    );
    let hints = stderr
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect::<Vec<_>>();
    anyhow::ensure!(
        hints.as_slice() == expected_hints,
        "wrong entire ordinary lang recovery vector: {hints:?}"
    );
    Ok(stderr.to_string())
}

// Only Linux's pinned config-directory lookup honors XDG_CONFIG_HOME.
// Other platforms use constructed ConfigContext controls in config.rs.
#[cfg(target_os = "linux")]
fn profile_selection_command(
    repo: &std::path::Path,
    selected_config: &std::path::Path,
    user_config: &std::path::Path,
) -> assert_cmd::Command {
    let mut command = first_use_command(repo, selected_config);
    command
        .env("XDG_CONFIG_HOME", user_config)
        .timeout(std::time::Duration::from_secs(30));
    command
}

#[cfg(target_os = "linux")]
fn profile_selection_failure(
    output: &std::process::Output,
    name: &str,
    available: &str,
) -> anyhow::Result<()> {
    let stderr = std::str::from_utf8(&output.stderr)?;
    anyhow::ensure!(
        output.status.code() == Some(2) && output.stdout.is_empty(),
        "unmatched profile must fail before receipt output: {}: stdout={:?}, stderr={stderr}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
    let expected = format!(
        "Error: Unknown profile {name:?}. Available profiles: {available}. Use `tokmd --show-config` to inspect configuration sources, then select or define the profile.\n"
    );
    anyhow::ensure!(
        stderr == expected,
        "wrong entire unmatched-profile diagnostic: {stderr:?}"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn legacy_failure_fixture(malformed: &str, diagnostic: bool) -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    let user_config = dir.path().join("rate_limit").join("timeout base ref");
    let legacy = user_config.join("tokmd").join("config.json");
    let selected_config = dir.path().join("selected.toml");
    std::fs::create_dir(&repo)?;
    std::fs::create_dir_all(
        legacy
            .parent()
            .ok_or_else(|| anyhow::anyhow!("legacy parent"))?,
    )?;
    std::fs::write(&selected_config, "")?;
    let source = repo.join("sample.rs");
    std::fs::write(
        &source,
        "pub fn first_use_one() {}\npub fn first_use_two() {}\n",
    )?;
    let repaired = r#"{"profiles":{"ci":{"format":"json","files":true}},"repos":{}}"#;
    std::fs::write(&legacy, repaired)?;
    let command = || profile_selection_command(&repo, &selected_config, &user_config);
    let run = || {
        command()
            .args(["--profile", "ci", "lang"])
            .arg(&source)
            .output()
    };
    let original = first_use_json(&run()?)?;
    std::fs::write(&legacy, malformed)?;
    if diagnostic {
        let output = command()
            .args(["--profile", "ci", "--show-config", "does-not-exist"])
            .output()?;
        anyhow::ensure!(
            output.status.code() == Some(0) && output.stderr.is_empty(),
            "legacy diagnostics must succeed without scanning: {output:?}"
        );
        let report = std::str::from_utf8(&output.stdout)?;
        anyhow::ensure!(
            report.contains(legacy.to_string_lossy().as_ref())
                && report.to_ascii_lowercase().contains("failed")
                && report.contains("line")
                && report.contains("column"),
            "diagnostics must identify failed legacy source and parser cause: {report}"
        );
    } else {
        let output = run()?;
        anyhow::ensure!(
            output.status.code() == Some(2) && output.stdout.is_empty(),
            "damaged selected legacy config must fail before machine output: {output:?}"
        );
        let stderr = std::str::from_utf8(&output.stderr)?;
        anyhow::ensure!(
            stderr.contains(legacy.to_string_lossy().as_ref())
                && stderr.contains("JSON")
                && stderr.contains("line")
                && stderr.contains("column")
                && stderr.to_ascii_lowercase().contains("repair"),
            "selected legacy failure must name its source, cause and repair: {stderr}"
        );
        anyhow::ensure!(
            !stderr.contains("tokmd JSON receipt")
                && !stderr.contains("git fetch")
                && !stderr.contains("Retry after a short delay")
                && !stderr.contains("rate limit"),
            "local config failure gained unrelated recovery advice: {stderr}"
        );
    }
    std::fs::write(&legacy, repaired)?;
    anyhow::ensure!(
        first_use_json(&run()?)? == original && first_use_json(&run()?)? == original,
        "legacy repair did not restore identical-argv semantic JSON"
    );
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn legacy_failure_selected_syntax_names_source_before_retry() -> anyhow::Result<()> {
    legacy_failure_fixture(r#"{"profiles":{"ci":"#, false)
}

#[test]
#[cfg(target_os = "linux")]
fn legacy_failure_selected_shape_names_source_before_retry() -> anyhow::Result<()> {
    legacy_failure_fixture(r#"{"profiles":[],"repos":{}}"#, false)
}

#[test]
#[cfg(target_os = "linux")]
fn legacy_failure_diagnostic_syntax_names_source_before_retry() -> anyhow::Result<()> {
    legacy_failure_fixture(r#"{"profiles":{"ci":"#, true)
}

#[test]
#[cfg(target_os = "linux")]
fn legacy_failure_diagnostic_shape_names_source_before_retry() -> anyhow::Result<()> {
    legacy_failure_fixture(r#"{"profiles":[],"repos":{}}"#, true)
}

#[test]
#[cfg(target_os = "linux")]
fn legacy_failure_preserves_success_and_toml_errors() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    let user_config = dir.path().join("user-config");
    let legacy = user_config.join("tokmd/config.json");
    let selected = dir.path().join("selected.toml");
    std::fs::create_dir(&repo)?;
    std::fs::create_dir_all(
        legacy
            .parent()
            .ok_or_else(|| anyhow::anyhow!("legacy parent"))?,
    )?;
    let source = repo.join("sample.rs");
    std::fs::write(
        &source,
        "pub fn first_use_one() {}\npub fn first_use_two() {}\n",
    )?;
    std::fs::write(&selected, "[view.ci]\n")?;
    let command = || profile_selection_command(&repo, &selected, &user_config);
    let default = || {
        command()
            .args(["lang", "--format", "json"])
            .arg(&source)
            .output()
    };
    let matching = || {
        command()
            .args(["--profile", "ci", "lang", "--format", "json"])
            .arg(&source)
            .output()
    };
    let original = first_use_json_with_files(&default()?, false)?;
    anyhow::ensure!(
        first_use_json_with_files(&matching()?, false)? == original,
        "empty TOML view changed defaults"
    );
    std::fs::write(&legacy, r#"{"profiles":[]}"#)?;
    anyhow::ensure!(
        first_use_json_with_files(&default()?, false)? == original
            && first_use_json_with_files(&matching()?, false)? == original,
        "malformed legacy JSON changed successful defaults or empty TOML view"
    );
    for selector in ["--profile", "--view"] {
        let output = command()
            .args([selector, "unknown", "lang", "--format", "json"])
            .arg(&source)
            .output()?;
        anyhow::ensure!(
            output.status.code() == Some(2)
                && output.stdout.is_empty()
                && String::from_utf8_lossy(&output.stderr)
                    .contains(legacy.to_string_lossy().as_ref()),
            "selector alias lost legacy failure: {output:?}"
        );
    }
    let output = command()
        .env("TOKMD_PROFILE", "unknown")
        .args(["lang", "--format", "json"])
        .arg(&source)
        .output()?;
    anyhow::ensure!(
        output.status.code() == Some(2)
            && output.stdout.is_empty()
            && String::from_utf8_lossy(&output.stderr).contains(legacy.to_string_lossy().as_ref()),
        "environment selector lost legacy failure: {output:?}"
    );
    std::fs::write(
        &legacy,
        r#"{"profiles":{"ci":{"format":"md","files":true}},"repos":{}}"#,
    )?;
    std::fs::write(&selected, "[view.ci]\nformat = \"json\"\nfiles = false\n")?;
    let output = command()
        .args(["--profile", "ci", "lang"])
        .arg(&source)
        .output()?;
    anyhow::ensure!(
        first_use_json_with_files(&output, false)? == original,
        "TOML precedence changed after legacy repair"
    );
    std::fs::write(&legacy, "{")?;
    std::fs::write(&selected, "[view.ci\n")?;
    for diagnostic in [false, true] {
        let mut cmd = command();
        cmd.args(["--profile", "ci"]);
        if diagnostic {
            cmd.arg("--show-config");
        }
        let output = cmd
            .args(["lang", "--format", "json"])
            .arg(&source)
            .output()?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::ensure!(
            output.status.code() == Some(1)
                && output.stdout.is_empty()
                && stderr.contains("TOML")
                && stderr.contains(selected.to_string_lossy().as_ref())
                && !stderr.contains(legacy.to_string_lossy().as_ref()),
            "TOML failure precedence changed: {output:?}"
        );
    }
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn profile_selection_unknown_cli_recovers_with_same_argv() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    let user_config = dir.path().join("user-config");
    let selected_config = dir.path().join("selected.toml");
    std::fs::create_dir(&repo)?;
    std::fs::create_dir(&user_config)?;
    let source = repo.join("sample.rs");
    std::fs::write(
        &source,
        "pub fn first_use_one() {}\npub fn first_use_two() {}\n",
    )?;
    std::fs::write(
        &selected_config,
        "[view.ci]\nformat = \"json\"\nfiles = true\n",
    )?;
    let command = || profile_selection_command(&repo, &selected_config, &user_config);

    let original = first_use_json(
        &command()
            .args(["lang", "--format", "json", "--files"])
            .arg(&source)
            .output()?,
    )?;
    let selected = first_use_json(
        &command()
            .args(["--profile", "ci", "lang"])
            .arg(&source)
            .output()?,
    )?;
    anyhow::ensure!(selected == original, "valid profile changed the receipt");

    let retry = |explicit_json| {
        let mut selected = command();
        selected.args(["--profile", "c1", "lang"]).arg(&source);
        if explicit_json {
            selected.args(["--format", "json", "--files"]);
        }
        selected.output()
    };
    for explicit_json in [false, true] {
        profile_selection_failure(&retry(explicit_json)?, "c1", "\"ci\"")?;
    }
    std::fs::write(
        &selected_config,
        "[view.ci]\nformat = \"json\"\nfiles = true\n[view.c1]\nformat = \"json\"\nfiles = true\n",
    )?;
    for explicit_json in [false, true] {
        anyhow::ensure!(
            first_use_json(&retry(explicit_json)?)? == original
                && first_use_json(&retry(explicit_json)?)? == original,
            "same-argv profile repair did not restore repeatable JSON"
        );
    }
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn profile_selection_unknown_env_preserves_cli_override_and_diagnostics() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let selected_config = dir.path().join("selected.toml");
    let user_config = dir.path().join("user-config");
    std::fs::create_dir(&user_config)?;
    let source = dir.path().join("sample.rs");
    std::fs::write(
        &source,
        "pub fn first_use_one() {}\npub fn first_use_two() {}\n",
    )?;
    std::fs::write(&selected_config, "")?;
    let command = || {
        let mut command = profile_selection_command(dir.path(), &selected_config, &user_config);
        command.env("TOKMD_PROFILE", "missing");
        command
    };
    let run = || {
        command()
            .args(["lang", "--format", "json", "--files"])
            .arg(&source)
            .output()
    };
    profile_selection_failure(&run()?, "missing", "(none)")?;

    let diagnostic = command().arg("--show-config").arg("not-a-path").output()?;
    anyhow::ensure!(
        diagnostic.status.success() && diagnostic.stderr.is_empty(),
        "unmatched-profile diagnostics failed: {diagnostic:?}"
    );
    let report = std::str::from_utf8(&diagnostic.stdout)?;
    anyhow::ensure!(
        report.contains("missing (from TOKMD_PROFILE)")
            && report.contains("did not match any TOML view or JSON profile"),
        "diagnostics lost unmatched environment selection: {report}"
    );

    // A defined empty view is a match; CLI selection overrides the stale env.
    std::fs::write(&selected_config, "[view.ci]\n")?;
    first_use_json(
        &command()
            .args(["--view", "ci", "lang", "--format", "json", "--files"])
            .arg(&source)
            .output()?,
    )?;
    std::fs::write(&selected_config, "[view.missing]\n")?;
    first_use_json(&run()?)?;
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn profile_selection_legacy_match_sorted_names_and_local_guidance() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let selected_config = dir.path().join("selected.toml");
    let user_config = dir.path().join("user-config");
    std::fs::create_dir_all(user_config.join("tokmd"))?;
    let source = dir.path().join("sample.rs");
    std::fs::write(
        &source,
        "pub fn first_use_one() {}\npub fn first_use_two() {}\n",
    )?;
    std::fs::write(
        &selected_config,
        "[view.shared]\nformat = \"json\"\nfiles = true\n[view.zebra]\n",
    )?;
    std::fs::write(
        user_config.join("tokmd/config.json"),
        r#"{"profiles":{"alpha":{"format":"json","files":true},"shared":{"format":"md","files":false}},"repos":{}}"#,
    )?;
    let command = || profile_selection_command(dir.path(), &selected_config, &user_config);
    for name in ["alpha", "shared"] {
        first_use_json(
            &command()
                .args(["--profile", name, "lang"])
                .arg(&source)
                .output()?,
        )?;
    }
    let marker_name = "rate_limit/timeout base ref";
    profile_selection_failure(
        &command()
            .args(["--profile", marker_name, "lang", "--format", "json"])
            .arg(&source)
            .output()?,
        marker_name,
        "\"alpha\", \"shared\", \"zebra\"",
    )?;
    Ok(())
}

#[test]
fn ordinary_non_git_json_journey_recovers_config_and_source() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    std::fs::create_dir(&repo)?;
    let selected_config = dir.path().join("selected.toml");
    let source = repo.join("sample.rs");
    let content = "pub fn first_use_one() {}\npub fn first_use_two() {}\n";
    std::fs::write(&selected_config, "")?;
    std::fs::write(&source, content)?;
    anyhow::ensure!(
        source.is_absolute() && !repo.join(".git").exists(),
        "fixture must be an ordinary non-Git directory with an absolute source path"
    );

    let run = || first_use_lang_command(&repo, &selected_config, &source, "json").output();
    let original = first_use_json(&run()?)?;
    anyhow::ensure!(
        first_use_json(&run()?)? == original,
        "repeated ordinary lang receipt changed beyond its timestamp"
    );

    std::fs::write(&selected_config, "[scan\n")?;
    let malformed = first_use_failure(
        &run()?,
        &["- Check TOML syntax and key names in the file named above, then retry."],
    )?;
    anyhow::ensure!(
        malformed.starts_with(&format!(
            "Error: Failed to load TOML config from {}",
            selected_config.display()
        )),
        "malformed selected config lost its primary path: {malformed}"
    );
    std::fs::write(&selected_config, "")?;
    anyhow::ensure!(
        first_use_json(&run()?)? == original,
        "rewritten selected config did not restore the same-argv receipt"
    );

    anyhow::ensure!(
        std::fs::read_to_string(&source)? == content,
        "owned source fixture changed before removal"
    );
    std::fs::remove_file(&source)?;
    let missing = first_use_failure(
        &run()?,
        &[
            "- Verify the input path exists and is readable.",
            "- Use an absolute path to avoid working-directory confusion.",
        ],
    )?;
    anyhow::ensure!(
        missing.starts_with(&format!("Error: Path not found: {}", source.display())),
        "missing positional source lost its primary path: {missing}"
    );
    std::fs::write(&source, content)?;
    anyhow::ensure!(
        first_use_json(&run()?)? == original && first_use_json(&run()?)? == original,
        "recreated positional source did not restore repeated same-argv receipts"
    );
    Ok(())
}

#[test]
fn ordinary_lang_invalid_format_returns_argument_exit() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let selected_config = dir.path().join("selected.toml");
    std::fs::write(&selected_config, "")?;
    let output = first_use_lang_command(
        dir.path(),
        &selected_config,
        &dir.path().join("sample.rs"),
        "invalid_format",
    )
    .output()?;
    let stderr = std::str::from_utf8(&output.stderr)?;
    anyhow::ensure!(
        output.status.code() == Some(2)
            && output.stdout.is_empty()
            && stderr.contains("invalid value 'invalid_format'"),
        "invalid lang format must fail during argument parsing with code2: {}: {stderr}",
        output.status
    );
    Ok(())
}

#[test]
fn selected_profile_lang_format_recovers_by_override_or_config_repair() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    std::fs::create_dir(&repo)?;
    let config_dir = dir.path().join("rate_limit").join("timeout");
    std::fs::create_dir_all(&config_dir)?;
    let selected_config = config_dir.join("selected.toml");
    let source = repo.join("sample.rs");
    std::fs::write(
        &source,
        "pub fn first_use_one() {}\npub fn first_use_two() {}\n",
    )?;
    std::fs::write(&selected_config, "[view.ci]\nformat = \"jsno\"\n")?;

    let run = |override_format: Option<&str>| -> anyhow::Result<std::process::Output> {
        let mut command = first_use_command(&repo, &selected_config);
        command.args(["--profile", "ci", "lang"]);
        if let Some(format) = override_format {
            command.args(["--format", format]);
        }
        command.arg("--files").arg(&source);
        Ok(command.output()?)
    };

    let invalid = run(None)?;
    let stderr = std::str::from_utf8(&invalid.stderr)?;
    let selected_path = selected_config.display().to_string();
    let hints = stderr
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect::<Vec<_>>();
    anyhow::ensure!(
        invalid.status.code() == Some(2)
            && invalid.stdout.is_empty()
            && stderr.contains(selected_path.as_str())
            && stderr.contains("format")
            && stderr.contains("jsno")
            && stderr.contains("md, tsv, json")
            && stderr.contains("--format")
            && hints.is_empty(),
        "invalid selected lang format must fail with local repair guidance and no remote hints: {}: {stderr}; hints={hints:?}",
        invalid.status
    );

    let overridden = first_use_json(&run(Some("json"))?)?;
    std::fs::write(&selected_config, "[view.ci]\nformat = \"json\"\n")?;
    anyhow::ensure!(
        first_use_json(&run(None)?)? == overridden && first_use_json(&run(None)?)? == overridden,
        "profile repair did not restore repeatable same-argv JSON receipts"
    );
    Ok(())
}

#[cfg(not(feature = "analysis"))]
#[test]
fn analysis_commands_without_feature_preserve_error() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let selected_config = dir.path().join("selected.toml");
    std::fs::write(&selected_config, "")?;
    let bundle = dir.path().join("absent-bundle");
    let output = first_use_command(dir.path(), &selected_config)
        .args(["render", "--from-packets"])
        .arg(&bundle)
        .args(["--preset", "bun-ub-handoff"])
        .output()?;
    let stderr = first_use_failure(&output, &[])?;
    anyhow::ensure!(
        stderr == "Error: analysis feature is not enabled\n" && !bundle.exists(),
        "disabled Render must retain the feature fallback without reading a bundle: {stderr}"
    );

    let source = dir.path().join("absent-source.rs");
    let output_dir = dir.path().join("absent-run-output");
    anyhow::ensure!(
        !source.exists() && !output_dir.exists(),
        "disabled Run input and output must begin absent"
    );
    let output = first_use_command(dir.path(), &selected_config)
        .args(["run", "--output-dir"])
        .arg(&output_dir)
        .arg(&source)
        .output()?;
    let stderr = first_use_failure(&output, &[])?;
    anyhow::ensure!(
        stderr == "Error: analysis feature is not enabled\n"
            && !source.exists()
            && !output_dir.exists(),
        "disabled Run must retain the feature fallback without creating artifacts: {stderr}"
    );
    Ok(())
}

#[test]
fn ordinary_export_missing_parent_reports_output_and_recovers() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let selected_config = dir.path().join("selected.toml");
    let source = dir.path().join("sample.rs");
    std::fs::write(&selected_config, "")?;
    std::fs::write(&source, "pub fn export_fixture() {}\n")?;

    // These names must never turn a local output failure into provider advice.
    let parent = dir.path().join("rate_limit").join("timeout");
    let output_path = parent.join("inventory.json");
    anyhow::ensure!(
        !parent.exists(),
        "missing output parent fixture already exists"
    );
    let run = || {
        let mut command = first_use_command(dir.path(), &selected_config);
        command
            .args(["export", "--format", "json", "--output"])
            .arg(&output_path)
            .arg(&source);
        command.output()
    };

    let failure = run()?;
    let stderr = std::str::from_utf8(&failure.stderr)?;
    anyhow::ensure!(
        failure.status.code() == Some(1) && failure.stdout.is_empty() && !output_path.exists(),
        "missing-parent export must fail without output: {}: {stderr}",
        failure.status
    );
    anyhow::ensure!(
        stderr.starts_with(&format!(
            "Error: Failed to create output file {}",
            output_path.display()
        )),
        "export error omitted the selected output path: {stderr}"
    );
    let hints = stderr
        .lines()
        .filter(|line| line.starts_with("- "))
        .collect::<Vec<_>>();
    anyhow::ensure!(
        hints == ["- Create the parent directory for the output path named above, then retry."],
        "export output failure gave wrong recovery hints: {hints:?}"
    );

    std::fs::create_dir_all(&parent)?;
    let success = run()?;
    anyhow::ensure!(
        success.status.code() == Some(0) && success.stdout.is_empty() && success.stderr.is_empty(),
        "same-argv export retry failed or emitted console output: {}: {}",
        success.status,
        String::from_utf8_lossy(&success.stderr)
    );
    let receipt: tokmd_types::ExportReceipt =
        serde_json::from_slice(&std::fs::read(&output_path)?)?;
    anyhow::ensure!(
        receipt.mode == "export"
            && receipt.status == tokmd_types::ScanStatus::Complete
            && receipt.data.rows.len() == 1,
        "recovered export file has wrong receipt content: {receipt:?}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn ordinary_export_nonfile_output_paths_keep_local_recovery() -> anyhow::Result<()> {
    for parent_is_file in [false, true] {
        let dir = tempfile::tempdir()?;
        let selected_config = dir.path().join("selected.toml");
        let source = dir.path().join("sample.rs");
        std::fs::write(&selected_config, "")?;
        std::fs::write(&source, "pub fn export_fixture() {}\n")?;

        let rate_limit = dir.path().join("rate_limit");
        let parent = rate_limit.join("timeout");
        let output_path = parent.join("inventory.json");
        std::fs::create_dir(&rate_limit)?;
        if parent_is_file {
            std::fs::write(&parent, "occupied")?;
        } else {
            std::fs::create_dir(&parent)?;
            std::fs::create_dir(&output_path)?;
        }

        let run = || {
            let mut command = first_use_command(dir.path(), &selected_config);
            command
                .args(["export", "--format", "json", "--output"])
                .arg(&output_path)
                .arg(&source);
            command.output()
        };
        let failure = run()?;
        let stderr = std::str::from_utf8(&failure.stderr)?;
        anyhow::ensure!(
            failure.status.code() == Some(1) && failure.stdout.is_empty(),
            "non-file output must fail without stdout: {}: {stderr}",
            failure.status
        );
        anyhow::ensure!(
            stderr.starts_with(&format!(
                "Error: Failed to create output file {}",
                output_path.display()
            )),
            "non-file output error omitted selected path: {stderr}"
        );
        let expected_hint = if parent_is_file {
            "- Replace the non-directory output parent with a directory, then retry."
        } else {
            "- The output path is a directory. Select a file path, then retry."
        };
        let hints = stderr
            .lines()
            .filter(|line| line.starts_with("- "))
            .collect::<Vec<_>>();
        anyhow::ensure!(
            hints == [expected_hint],
            "non-file output received wrong recovery hints: {hints:?}: {stderr}"
        );

        if parent_is_file {
            anyhow::ensure!(
                std::fs::read_to_string(&parent)? == "occupied",
                "owned parent-file fixture changed"
            );
            std::fs::remove_file(&parent)?;
            std::fs::create_dir(&parent)?;
        } else {
            anyhow::ensure!(
                output_path.is_dir() && std::fs::read_dir(&output_path)?.next().is_none(),
                "owned output-directory fixture changed"
            );
            std::fs::remove_dir(&output_path)?;
        }
        let success = run()?;
        anyhow::ensure!(
            success.status.code() == Some(0)
                && success.stdout.is_empty()
                && success.stderr.is_empty(),
            "same-argv non-file repair failed: {}: {}",
            success.status,
            String::from_utf8_lossy(&success.stderr)
        );
        let receipt: tokmd_types::ExportReceipt =
            serde_json::from_slice(&std::fs::read(&output_path)?)?;
        anyhow::ensure!(
            receipt.mode == "export"
                && receipt.status == tokmd_types::ScanStatus::Complete
                && receipt.data.rows.len() == 1,
            "non-file repair did not write export JSON receipt: {receipt:?}"
        );
    }
    Ok(())
}

#[test]
fn typed_export_output_timeout_stays_transient_without_filename_advice() -> anyhow::Result<()> {
    let context = "Failed to create output file rate_limit/timeout/inventory.json";
    for (kind, expected) in [
        (
            std::io::ErrorKind::TimedOut,
            vec![
                "- This looks transient. Retry with backoff after network or service health recovers.",
                "- Check network, VPN, or proxy settings if retries keep failing.",
            ],
        ),
        (std::io::ErrorKind::StorageFull, vec![]),
    ] {
        let error =
            anyhow::Error::new(std::io::Error::new(kind, "operation impossible")).context(context);
        let rendered = tokmd::format_error(&error);
        let hints = rendered
            .lines()
            .filter(|line| line.starts_with("- "))
            .collect::<Vec<_>>();
        anyhow::ensure!(
            hints == expected,
            "wrong typed export output recovery for {kind:?}: {hints:?}"
        );
    }
    Ok(())
}

#[test]
fn typed_export_output_connection_causes_keep_transient_recovery() -> anyhow::Result<()> {
    let context = "Failed to create output file rate_limit/timeout/inventory.json";
    for native in [
        std::io::Error::from(std::io::ErrorKind::ConnectionReset),
        std::io::Error::from(std::io::ErrorKind::ConnectionRefused),
        std::io::Error::from(std::io::ErrorKind::BrokenPipe),
        std::io::Error::other("network error"),
    ] {
        let kind = native.kind();
        let rendered = tokmd::format_error(&anyhow::Error::new(native).context(context));
        let hints = rendered
            .lines()
            .filter(|line| line.starts_with("- "))
            .collect::<Vec<_>>();
        anyhow::ensure!(
            hints
                == [
                    "- This looks transient. Retry with backoff after network or service health recovers.",
                    "- Check network, VPN, or proxy settings if retries keep failing.",
                ],
            "genuine output-creation connection cause {kind:?} lost transient recovery: {hints:?}"
        );
    }
    Ok(())
}

#[test]
fn ordinary_handoff_file_output_reports_directory_repair_and_recovers() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let selected_config = dir.path().join("selected.toml");
    let source = dir.path().join("sample.rs");
    std::fs::write(&selected_config, "")?;
    std::fs::write(&source, "pub fn handoff_fixture() {}\n")?;

    // A local pathname must not become provider advice.
    let parent = dir.path().join("rate_limit").join("timeout");
    std::fs::create_dir_all(&parent)?;
    let output_path = parent.join("handoff");
    std::fs::write(&output_path, "occupied")?;
    let run = |force: bool| {
        let mut command = first_use_command(dir.path(), &selected_config);
        command.args(["handoff", "--no-git", "--preset", "minimal", "--output-dir"]);
        command.arg(&output_path).arg(&source);
        if force {
            command.arg("--force");
        }
        command.output()
    };

    for force in [false, true] {
        let failure = run(force)?;
        let stderr = std::str::from_utf8(&failure.stderr)?;
        anyhow::ensure!(
            failure.status.code() == Some(1) && failure.stdout.is_empty(),
            "file-valued handoff output must fail without stdout: {}: {stderr}",
            failure.status
        );
        anyhow::ensure!(
            stderr.starts_with(&format!(
                "Error: Handoff output path is a file: {}",
                output_path.display()
            )),
            "handoff error omitted the file-valued output path: {stderr}"
        );
        let hints = stderr
            .lines()
            .filter(|line| line.starts_with("- "))
            .collect::<Vec<_>>();
        anyhow::ensure!(
            hints == ["- Select a directory path for handoff output, then retry."],
            "handoff file output gave wrong recovery hints: {hints:?}: {stderr}"
        );
        anyhow::ensure!(
            std::fs::read_to_string(&output_path)? == "occupied",
            "file-valued handoff output was changed"
        );
    }

    std::fs::remove_file(&output_path)?;
    std::fs::create_dir(&output_path)?;
    let success = run(false)?;
    anyhow::ensure!(
        success.status.code() == Some(0) && success.stdout.is_empty(),
        "same-argv handoff retry failed: {}: {}",
        success.status,
        String::from_utf8_lossy(&success.stderr)
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(output_path.join("manifest.json"))?)?;
    anyhow::ensure!(
        manifest.get("mode").and_then(serde_json::Value::as_str) == Some("handoff")
            && output_path.join("work-order.md").is_file()
            && output_path.join("code.txt").is_file(),
        "recovered handoff output has missing or wrong artifacts: {manifest:?}"
    );
    Ok(())
}

// The two physical Rust lines below contain no comments or blanks. This oracle
// uses literal inventory values, including the documented 40-byte/line and
// four-byte/token estimates; it never asks a resolver or formatter for expected
// output.
fn selected_module_json(output: &std::process::Output) -> anyhow::Result<serde_json::Value> {
    anyhow::ensure!(
        output.status.code() == Some(0) && output.stderr.is_empty(),
        "selected module JSON failed or emitted stderr: {}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    let mut receipt: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    anyhow::ensure!(
        receipt["schema_version"] == 2
            && receipt["mode"] == "module"
            && receipt["status"] == "complete"
            && receipt["warnings"] == serde_json::json!([])
            && receipt["args"]["format"] == "json"
            && receipt["scan"]["config"] == "none"
            && receipt["rows"]
                == serde_json::json!([{
                    "module": "(root)", "code": 2, "lines": 2, "files": 1,
                    "bytes": 80, "tokens": 20, "avg_lines": 2
                }])
            && receipt["total"]
                == serde_json::json!({
                    "code": 2, "lines": 2, "files": 1,
                    "bytes": 80, "tokens": 20, "avg_lines": 2
                }),
        "selected module receipt differs from the literal two-line inventory: {receipt}"
    );
    let object = receipt
        .as_object_mut()
        .ok_or_else(|| anyhow::anyhow!("selected module receipt must be a JSON object"))?;
    anyhow::ensure!(
        object
            .remove("generated_at_ms")
            .is_some_and(|value| value.is_number()),
        "selected module receipt must have a numeric generated_at_ms"
    );
    Ok(receipt)
}

fn selected_module_format_failure(
    output: &std::process::Output,
    expected: &str,
) -> anyhow::Result<()> {
    let stderr = std::str::from_utf8(&output.stderr)?;
    anyhow::ensure!(
        output.status.code() == Some(2) && output.stdout.is_empty() && stderr == expected,
        "unsupported selected module format must fail with its exact local diagnostic: {}: stdout={:?}, stderr={stderr:?}",
        output.status,
        String::from_utf8_lossy(&output.stdout)
    );
    Ok(())
}

#[test]
fn selected_profile_module_format_recovers_by_override_or_config_repair() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    std::fs::create_dir(&repo)?;
    let config_dir = dir.path().join("rate_limit").join("timeout");
    std::fs::create_dir_all(&config_dir)?;
    let selected_config = config_dir.join("selected.toml");
    std::fs::write(repo.join("sample.rs"), "fn a() {}\nfn b() {}\n")?;
    let invalid_config = "[view.ci]\nformat = \"jsno\"\n";
    std::fs::write(&selected_config, invalid_config)?;
    let run = |override_format: Option<&str>| -> anyhow::Result<std::process::Output> {
        let mut command = first_use_command(&repo, &selected_config);
        command.args(["--profile", "ci", "module"]);
        if let Some(format) = override_format {
            command.args(["--format", format]);
        }
        Ok(command.arg("sample.rs").output()?)
    };
    let expected = format!(
        "Error: Invalid module format \"jsno\" in the selected TOML config {}; expected md, tsv, json. Fix the selected profile or pass --format json.\n",
        selected_config.display()
    );
    selected_module_format_failure(&run(None)?, &expected)?;
    let absent_source = repo.join("absent.rs");
    anyhow::ensure!(!absent_source.exists(), "absent scan root fixture exists");
    let absent_output = first_use_command(&repo, &selected_config)
        .args(["--profile", "ci", "module"])
        .arg(&absent_source)
        .output()?;
    selected_module_format_failure(&absent_output, &expected)?;
    let overridden = selected_module_json(&run(Some("json"))?)?;
    anyhow::ensure!(
        std::fs::read_to_string(&selected_config)? == invalid_config,
        "an explicit --format override changed the selected config"
    );
    selected_module_format_failure(&run(None)?, &expected)?;

    std::fs::write(&selected_config, "[view.ci]\nformat = \"json\"\n")?;
    anyhow::ensure!(
        selected_module_json(&run(None)?)? == overridden
            && selected_module_json(&run(None)?)? == overridden,
        "module profile repair did not restore repeatable same-argv JSON receipts"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn selected_profile_module_legacy_and_env_format_recovery() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    std::fs::create_dir(&repo)?;
    let selected_config = dir.path().join("selected.toml");
    std::fs::write(&selected_config, "[view.valid]\nformat = \"json\"\n")?;
    std::fs::write(repo.join("sample.rs"), "fn a() {}\nfn b() {}\n")?;
    let user_config = dir.path().join("rate_limit").join("timeout");
    let legacy_dir = user_config.join("tokmd");
    std::fs::create_dir_all(&legacy_dir)?;
    let legacy = legacy_dir.join("config.json");
    let invalid_config = r#"{"profiles":{"ci":{"format":"csv"}},"repos":{}}"#;
    std::fs::write(&legacy, invalid_config)?;
    let run = |from_env: bool, format: Option<&str>, profile: Option<&str>| {
        let mut command = profile_selection_command(&repo, &selected_config, &user_config);
        if from_env {
            command.env("TOKMD_PROFILE", "ci");
        } else {
            command.args(["--profile", "ci"]);
        }
        if let Some(profile) = profile {
            command.args(["--profile", profile]);
        }
        command.arg("module");
        if let Some(format) = format {
            command.args(["--format", format]);
        }
        command.arg("sample.rs").output()
    };
    let expected = "Error: Invalid module format \"csv\" in the selected profile; expected md, tsv, json. Fix the selected profile or pass --format json.\n";
    for from_env in [false, true] {
        selected_module_format_failure(&run(from_env, None, None)?, expected)?;
        selected_module_json(&run(from_env, Some("json"), None)?)?;
        anyhow::ensure!(
            std::fs::read_to_string(&legacy)? == invalid_config,
            "an explicit module format override changed the legacy config"
        );
    }
    // An explicit selector supersedes TOKMD_PROFILE before format validation.
    let original = selected_module_json(&run(true, None, Some("valid"))?)?;
    std::fs::write(
        &legacy,
        r#"{"profiles":{"ci":{"format":"json"}},"repos":{}}"#,
    )?;
    for from_env in [false, true] {
        anyhow::ensure!(
            selected_module_json(&run(from_env, None, None)?)? == original
                && selected_module_json(&run(from_env, None, None)?)? == original,
            "legacy module format repair failed for selector from_env={from_env}"
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn selected_profile_module_valid_toml_formats_override_invalid_legacy() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let selected_config = dir.path().join("selected.toml");
    std::fs::write(dir.path().join("sample.rs"), "fn a() {}\nfn b() {}\n")?;
    let user_config = dir.path().join("user-config");
    let legacy_dir = user_config.join("tokmd");
    std::fs::create_dir_all(&legacy_dir)?;
    let legacy = legacy_dir.join("config.json");
    std::fs::write(
        &legacy,
        r#"{"profiles":{"ci":{"format":"csv"}},"repos":{}}"#,
    )?;
    for (format, expected) in [
        (
            "md",
            "|Module|Code|Lines|Files|Bytes|Tokens|Avg|\n|---|---:|---:|---:|---:|---:|---:|\n|(root)|2|2|1|80|20|2|\n|**Total**|2|2|1|80|20|2|\n",
        ),
        (
            "tsv",
            "Module\tCode\tLines\tFiles\tBytes\tTokens\tAvg\n(root)\t2\t2\t1\t80\t20\t2\nTotal\t2\t2\t1\t80\t20\t2\n",
        ),
        ("json", ""),
    ] {
        std::fs::write(
            &selected_config,
            format!("[view.ci]\nformat = \"{format}\"\n"),
        )?;
        let output = profile_selection_command(dir.path(), &selected_config, &user_config)
            .args(["--profile", "ci", "module", "sample.rs"])
            .output()?;
        if format == "json" {
            selected_module_json(&output)?;
        } else {
            anyhow::ensure!(
                output.status.code() == Some(0)
                    && output.stderr.is_empty()
                    && std::str::from_utf8(&output.stdout)? == expected,
                "valid TOML {format} must supersede invalid legacy format: {output:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn export_redact_precedence_is_cli_then_view_then_section_then_legacy_profile() -> anyhow::Result<()>
{
    use tokmd::cli::{CliExportArgs, RedactMode as CliRedactMode};
    use tokmd::{ResolvedConfig, resolve_export_with_config};
    use tokmd_settings::{ExportConfig, TomlConfig, ViewProfile};
    use tokmd_types::RedactMode;

    let section = |redact: Option<&str>| TomlConfig {
        export: ExportConfig {
            redact: redact.map(str::to_string),
            ..Default::default()
        },
        ..Default::default()
    };
    let (unset, none) = (section(None), section(Some("none")));
    let view = ViewProfile {
        redact: Some("paths".to_string()),
        ..Default::default()
    };
    let legacy = Profile {
        redact: Some(RedactMode::All),
        ..Default::default()
    };

    for (cli, toml_view, toml, expected) in [
        (None, None, &unset, RedactMode::All),
        (None, None, &none, RedactMode::None),
        (None, Some(&view), &none, RedactMode::Paths),
        (
            Some(CliRedactMode::None),
            Some(&view),
            &unset,
            RedactMode::None,
        ),
        (Some(CliRedactMode::Paths), None, &unset, RedactMode::Paths),
    ] {
        let args = CliExportArgs {
            paths: None,
            format: None,
            output: None,
            module_roots: None,
            module_depth: None,
            children: None,
            min_code: None,
            max_rows: None,
            redact: cli,
            meta: None,
            strip_prefix: None,
        };
        let resolved = ResolvedConfig {
            toml_view,
            json_profile: Some(&legacy),
            toml: Some(toml),
        };
        let actual = resolve_export_with_config(&args, &resolved).redact;
        anyhow::ensure!(
            actual == expected,
            "expected {expected:?}, got {actual:?}: cli={cli:?}, view={}, section={:?}",
            toml_view.is_some(),
            toml.export.redact
        );
    }
    Ok(())
}

fn export_redact_fixture(repo: &std::path::Path) -> anyhow::Result<()> {
    let source = repo.join("private_area");
    std::fs::create_dir_all(&source)?;
    std::fs::write(source.join("sample.rs"), "fn a() {}\nfn b() {}\n")?;
    Ok(())
}

fn export_redact_stdout(output: &std::process::Output) -> anyhow::Result<&str> {
    anyhow::ensure!(
        output.status.code() == Some(0) && output.stderr.is_empty(),
        "export failed or emitted stderr: {output:?}"
    );
    let stdout = std::str::from_utf8(&output.stdout)?;
    anyhow::ensure!(
        stdout.contains("\"lang\":\"Rust\""),
        "export has no Rust row: {stdout}"
    );
    Ok(stdout)
}

#[test]
fn export_redact_invalid_toml_value_fails_before_output() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    export_redact_fixture(&repo)?;
    // Words in the pathname must not attract unrelated recovery hints.
    let config_dir = dir.path().join("rate_limit").join("timeout");
    std::fs::create_dir_all(&config_dir)?;
    let selected_config = config_dir.join("selected.toml");

    for (config, key, value) in [
        ("[export]\nredact = \"path\"\n", "export.redact", "path"),
        (
            "[export]\nredact = \"all\"\n[view.audit]\nredact = \"full\"\n",
            "view.audit.redact",
            "full",
        ),
    ] {
        std::fs::write(&selected_config, config)?;
        let run = |extra: &[&str]| {
            first_use_command(&repo, &selected_config)
                .env(
                    "TOKMD_PROFILE",
                    if key == "export.redact" { "" } else { "audit" },
                )
                .arg("export")
                .args(extra)
                .output()
        };
        let output = run(&[])?;
        let stderr = std::str::from_utf8(&output.stderr)?;
        let expected = format!(
            "Error: Invalid {key} value {value:?} in {}; expected none, paths, all. Fix the configuration or pass --redact.\n",
            selected_config.display()
        );
        anyhow::ensure!(
            output.status.code() == Some(2) && output.stdout.is_empty() && stderr == expected,
            "invalid configured redaction must fail before output: {output:?}"
        );
        let destination = repo.join("existing.jsonl");
        std::fs::write(&destination, "keep this receipt")?;
        let file_output = run(&["--output", "existing.jsonl"])?;
        anyhow::ensure!(
            file_output.status.code() == Some(2)
                && file_output.stdout.is_empty()
                && file_output.stderr == output.stderr
                && std::fs::read_to_string(&destination)? == "keep this receipt",
            "invalid redaction wrote a file or changed the diagnostic: {file_output:?}"
        );

        // An explicit mode makes the configured value irrelevant.
        let overridden = run(&["--redact", "all"])?;
        anyhow::ensure!(
            !export_redact_stdout(&overridden)?.contains("private_area"),
            "--redact all did not override the configuration: {overridden:?}"
        );
    }

    // An invalid value that a valid view supersedes cannot affect the output.
    std::fs::write(
        &selected_config,
        "[export]\nredact = \"path\"\n[view.audit]\nredact = \"ALL\"\n",
    )?;
    let output = first_use_command(&repo, &selected_config)
        .args(["--profile", "audit", "export"])
        .output()?;
    anyhow::ensure!(
        !export_redact_stdout(&output)?.contains("private_area"),
        "selected view did not redact: {output:?}"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn export_redact_from_legacy_profile_is_applied_and_reported() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    export_redact_fixture(&repo)?;
    let selected_config = dir.path().join("selected.toml");
    std::fs::write(&selected_config, "")?;
    let user_config = dir.path().join("user-config");
    let legacy_dir = user_config.join("tokmd");
    std::fs::create_dir_all(&legacy_dir)?;
    std::fs::write(
        legacy_dir.join("config.json"),
        r#"{"profiles":{"share":{"redact":"all"}},"repos":{}}"#,
    )?;
    let run = |args: &[&str]| {
        profile_selection_command(&repo, &selected_config, &user_config)
            .args(["--profile", "share"])
            .args(args)
            .output()
    };

    let redacted = run(&["export"])?;
    anyhow::ensure!(
        !export_redact_stdout(&redacted)?.contains("private_area"),
        "legacy profile redaction was dropped: {redacted:?}"
    );
    let overridden = run(&["export", "--redact", "none"])?;
    anyhow::ensure!(
        export_redact_stdout(&overridden)?.contains("private_area/sample.rs"),
        "--redact none did not override the legacy profile: {overridden:?}"
    );
    let report = run(&["--show-config"])?;
    anyhow::ensure!(
        String::from_utf8_lossy(&report.stdout).contains("redact:         all"),
        "--show-config must report the legacy redaction: {report:?}"
    );
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn run_applies_configured_redaction_unless_the_cli_overrides_it() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    export_redact_fixture(&repo)?;
    let selected_config = dir.path().join("selected.toml");

    let cases: [(&str, &[&str], bool, bool); 4] = [
        ("[export]\nredact = \"ALL\"\n", &["run"], false, false),
        (
            "[export]\nredact = \"none\"\n[view.audit]\nredact = \"paths\"\n",
            &["--profile", "audit", "run"],
            false,
            true,
        ),
        // An explicit mode wins, even over an invalid configured value.
        (
            "[view.audit]\nredact = \"all\"\n",
            &["--profile", "audit", "run", "--redact", "none"],
            true,
            true,
        ),
        (
            "[view.audit]\nredact = \"full\"\n",
            &["--profile", "audit", "run", "--redact", "all"],
            false,
            false,
        ),
    ];
    for (index, (config, args, path_visible, module_visible)) in cases.into_iter().enumerate() {
        std::fs::write(&selected_config, config)?;
        let destination = dir.path().join(format!("run-{index}"));
        let output = first_use_command(&repo, &selected_config)
            .args(args)
            .args(["--analysis", "receipt", "--output-dir"])
            .arg(&destination)
            .output()?;
        anyhow::ensure!(
            output.status.code() == Some(0),
            "run failed for {config:?}: {output:?}"
        );
        for name in ["export.jsonl", "analysis.json"] {
            let text = std::fs::read_to_string(destination.join(name))?;
            anyhow::ensure!(
                text.contains("sample.rs") == path_visible
                    && text.contains("private_area") == module_visible,
                "wrong redaction in {name} for {config:?} {args:?}: {text}"
            );
        }
    }
    Ok(())
}

#[cfg(feature = "analysis")]
#[test]
fn run_rejects_invalid_configured_redaction_before_output() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    export_redact_fixture(&repo)?;
    let selected_config = dir.path().join("selected.toml");
    std::fs::write(&selected_config, "[view.audit]\nredact = \"full\"\n")?;
    let destination = dir.path().join("run");
    let output = first_use_command(&repo, &selected_config)
        .args(["--profile", "audit", "run", "--output-dir"])
        .arg(&destination)
        .output()?;
    let expected = format!(
        "Error: Invalid view.audit.redact value \"full\" in {}; expected none, paths, all. Fix the configuration or pass --redact.\n",
        selected_config.display()
    );
    anyhow::ensure!(
        output.status.code() == Some(2)
            && output.stdout.is_empty()
            && std::str::from_utf8(&output.stderr)? == expected
            && !destination.exists(),
        "invalid configured redaction must stop the run before output: {output:?}"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn unreadable_legacy_redaction_stops_export_and_run_before_output() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    export_redact_fixture(&repo)?;
    let selected_config = dir.path().join("selected.toml");
    let user_config = dir.path().join("user-config");
    let legacy = user_config.join("tokmd/config.json");
    std::fs::create_dir_all(user_config.join("tokmd"))?;
    let run = |args: &[&str]| {
        profile_selection_command(&repo, &selected_config, &user_config)
            .args(args)
            .output()
    };
    let destination = repo.join("result");
    let writers: &[&[&str]] = &[
        &["--profile", "share", "export", "--output", "result"],
        #[cfg(feature = "analysis")]
        &["--profile", "share", "run", "--output-dir", "result"],
    ];

    for malformed in [
        r#"{"profiles":{"share":{"redact":"ALL"}},"repos":{}}"#,
        r#"{"profiles":"#,
    ] {
        std::fs::write(&legacy, malformed)?;
        std::fs::write(&selected_config, "[view.share]\nmin_code = 1\n")?;
        for args in writers {
            let output = run(args)?;
            let stderr = std::str::from_utf8(&output.stderr)?;
            anyhow::ensure!(
                output.status.code() == Some(2)
                    && output.stdout.is_empty()
                    && !destination.exists()
                    && stderr.contains("Cannot determine the redaction mode")
                    && stderr.contains("Failed to parse legacy JSON configuration")
                    && stderr.contains(legacy.to_string_lossy().as_ref())
                    && !stderr.contains("Hints:"),
                "unreadable legacy redaction must fail closed: {args:?}: {output:?}"
            );
        }

        // The legacy file cannot matter without its profile, or when the CLI
        // or TOML supplies the mode.
        let unaffected: [&[&str]; 2] = [
            &["export"],
            &["--profile", "share", "export", "--redact", "none"],
        ];
        for args in unaffected {
            let output = run(args)?;
            anyhow::ensure!(
                export_redact_stdout(&output)?.contains("private_area"),
                "unrelated legacy failure changed {args:?}: {output:?}"
            );
        }
        for config in [
            "[view.share]\nredact = \"all\"\n",
            "[export]\nredact = \"all\"\n[view.share]\n",
        ] {
            std::fs::write(&selected_config, config)?;
            let output = run(&["--profile", "share", "export"])?;
            anyhow::ensure!(
                !export_redact_stdout(&output)?.contains("private_area"),
                "TOML redaction was not applied for {config:?}: {output:?}"
            );
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn unusable_selectors_stop_export_and_run_before_output() -> anyhow::Result<()> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    export_redact_fixture(&repo)?;
    let config = "[export]\nredact = \"all\"\n[view.share]\nmin_code = 1\n";
    let selected_config = dir.path().join("selected.toml");
    std::fs::write(&selected_config, "[view.share]\nredact = \"all\"\n")?;
    let writers: &[&[&str]] = &[
        &["export", "--output", "result"],
        #[cfg(feature = "analysis")]
        &["run", "--output-dir", "result"],
    ];
    let rejected = |source: &str, value: &OsStr, output: std::process::Output| {
        let expected = format!(
            "Error: Invalid {source} value {value:?}; expected UTF-8 text without control characters. Correct or remove it, then retry.\n"
        );
        anyhow::ensure!(
            output.status.code() == Some(2)
                && output.stdout.is_empty()
                && String::from_utf8_lossy(&output.stderr) == expected
                && !repo.join("result").exists(),
            "unusable {source} must stop before output: {output:?}"
        );
        Ok(())
    };

    // Both names belong to real files that request redaction.
    for name in [b"rate_limit-\xff.toml".as_slice(), b"base ref-\x01.toml"] {
        let path = dir.path().join(OsStr::from_bytes(name));
        std::fs::write(&path, config)?;
        for args in writers {
            let output = first_use_command(&repo, &path).args(*args).output()?;
            rejected("TOKMD_CONFIG", path.as_os_str(), output)?;
        }
    }
    for value in [b"share\xff".as_slice(), b"sha\x01re"] {
        let value = OsStr::from_bytes(value);
        for args in writers {
            let output = first_use_command(&repo, &selected_config)
                .env("TOKMD_PROFILE", value)
                .args(*args)
                .output()?;
            rejected("TOKMD_PROFILE", value, output)?;
        }
    }
    for args in writers {
        // The environment must not stand in for an unusable command-line choice.
        let output = first_use_command(&repo, &selected_config)
            .env("TOKMD_PROFILE", "share")
            .args(["--profile", "sha\x01re"])
            .args(*args)
            .output()?;
        rejected("--profile", OsStr::new("sha\x01re"), output)?;
    }

    // A usable --profile supersedes the variable, and blank still means unset.
    let superseded = first_use_command(&repo, &selected_config)
        .env("TOKMD_PROFILE", OsStr::from_bytes(b"share\xff"))
        .args(["--profile", "share", "export"])
        .output()?;
    anyhow::ensure!(
        !export_redact_stdout(&superseded)?.contains("private_area"),
        "--profile did not supersede TOKMD_PROFILE: {superseded:?}"
    );
    let blank = profile_selection_command(&repo, std::path::Path::new(" "), dir.path())
        .env("TOKMD_PROFILE", " ")
        .args(["--profile", "", "export"])
        .output()?;
    anyhow::ensure!(
        export_redact_stdout(&blank)?.contains("private_area/sample.rs"),
        "blank selectors must stay unset: {blank:?}"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn unsearchable_legacy_redaction_stops_export_and_run_before_output() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("ordinary-repo");
    export_redact_fixture(&repo)?;
    let selected_config = dir.path().join("selected.toml");
    let user_config = dir.path().join("user-config");
    let locked = user_config.join("tokmd");
    let legacy = locked.join("config.json");
    std::fs::create_dir_all(&locked)?;
    std::fs::write(
        &legacy,
        r#"{"profiles":{"share":{"redact":"all"}},"repos":{}}"#,
    )?;
    let run = |config: &str, args: &[&str]| -> anyhow::Result<std::process::Output> {
        std::fs::write(&selected_config, config)?;
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))?;
        let output = profile_selection_command(&repo, &selected_config, &user_config)
            .args(args)
            .output();
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))?;
        Ok(output?)
    };
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))?;
    // Root can search any directory, so the condition cannot be produced there.
    let enforced = legacy
        .symlink_metadata()
        .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))?;
    if !enforced {
        return Ok(());
    }

    let note = format!("note: skipped config location {}: ", legacy.display());
    let writers: &[&[&str]] = &[
        &["--profile", "share", "export", "--output", "result"],
        #[cfg(feature = "analysis")]
        &["--profile", "share", "run", "--output-dir", "result"],
    ];
    for args in writers {
        let output = run("[view.share]\nmin_code = 1\n", args)?;
        let stderr = std::str::from_utf8(&output.stderr)?;
        anyhow::ensure!(
            output.status.code() == Some(2)
                && output.stdout.is_empty()
                && !repo.join("result").exists()
                && stderr.starts_with(&note)
                && stderr.contains("Cannot determine the redaction mode")
                && stderr.contains("Failed to read legacy JSON configuration")
                && !stderr.contains("Hints:"),
            "unsearchable legacy redaction must fail closed: {args:?}: {output:?}"
        );
    }

    // The hidden file cannot matter without its profile, to a command that
    // never redacts, or when the CLI or TOML supplies the mode.
    let view = "[view.share]\nmin_code = 1\n";
    let unaffected: [(&str, &[&str], bool); 5] = [
        (view, &["export"], true),
        (view, &["--profile", "share", "module"], true),
        (
            view,
            &["--profile", "share", "export", "--redact", "none"],
            true,
        ),
        (
            "[view.share]\nredact = \"all\"\n",
            &["--profile", "share", "export"],
            false,
        ),
        (
            "[export]\nredact = \"all\"\n[view.share]\n",
            &["--profile", "share", "export"],
            false,
        ),
    ];
    for (config, args, visible) in unaffected {
        let output = run(config, args)?;
        let stderr = std::str::from_utf8(&output.stderr)?;
        anyhow::ensure!(
            output.status.success()
                && stderr.starts_with(&note)
                && stderr.lines().count() == 1
                && String::from_utf8_lossy(&output.stdout).contains("private_area") == visible,
            "unsearchable legacy location changed {args:?} for {config:?}: {output:?}"
        );
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn discovered_config_command(
    repo: &std::path::Path,
    user_config: &std::path::Path,
) -> assert_cmd::Command {
    let mut command = profile_selection_command(repo, repo, user_config);
    command.env_remove("TOKMD_CONFIG");
    command
}

#[test]
#[cfg(target_os = "linux")]
fn discovered_config_below_a_file_is_absent() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let source = dir.path().join("sample.rs");
    std::fs::write(&source, "pub fn one() {}\npub fn two() {}\n")?;
    let output = discovered_config_command(dir.path(), &source)
        .args(["lang", "--format", "json"])
        .arg(&source)
        .output()?;
    first_use_json_with_files(&output, false)?;
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn unsearchable_discovered_config_is_absent_with_one_note() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let locked = dir.path().join("locked");
    let repo = locked.join("nested/repo");
    let outside = dir.path().join("outside");
    let absent = dir.path().join("absent");
    std::fs::create_dir_all(&repo)?;
    std::fs::create_dir(&outside)?;
    std::fs::write(repo.join("sample.rs"), "pub fn one() {}\n")?;
    let selected = locked.join("selected.toml");
    std::fs::write(&selected, "")?;
    let local = dir.path().join("local");
    std::fs::create_dir(&local)?;
    std::fs::write(local.join("tokmd.toml"), "")?;

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))?;
    // Root can search any directory, so the condition cannot be produced there.
    let enforced = selected
        .symlink_metadata()
        .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied);
    let user_config = discovered_config_command(&outside, &locked)
        .args(["lang", "--format", "json"])
        .output();
    // The local TOML ends TOML discovery, leaving only the legacy JSON probe.
    let legacy = discovered_config_command(&local, &locked)
        .arg("--show-config")
        .output();
    let explicit = discovered_config_command(&outside, &absent)
        .env("TOKMD_CONFIG", &selected)
        .arg("--show-config")
        .output();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))?;
    // The working directory must be entered before its ancestor is locked.
    let ancestor = assert_cmd::Command::new("sh")
        .args(["-c", "chmod 0 ../.. && exec \"$0\" --show-config"])
        .arg(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(&repo)
        .env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .env("XDG_CONFIG_HOME", &absent)
        .output();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))?;
    if !enforced {
        return Ok(());
    }

    for (output, skipped) in [
        (user_config?, locked.join("tokmd/tokmd.toml")),
        (legacy?, locked.join("tokmd/config.json")),
        (ancestor?, repo.join("tokmd.toml")),
    ] {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::ensure!(
            output.status.success()
                && !output.stdout.is_empty()
                && stderr.lines().count() == 1
                && stderr.starts_with(&format!(
                    "note: skipped config location {}: ",
                    skipped.display()
                )),
            "unsearchable location must be skipped with one note: {output:?}"
        );
    }
    let explicit = explicit?;
    anyhow::ensure!(
        explicit.status.code() == Some(1)
            && explicit.stdout.is_empty()
            && String::from_utf8_lossy(&explicit.stderr)
                .contains(selected.to_string_lossy().as_ref()),
        "TOKMD_CONFIG must stay a hard error: {explicit:?}"
    );
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn existing_discovered_config_that_cannot_load_stays_an_error() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    let user_config = dir.path().join("user-config");
    std::fs::create_dir(&repo)?;
    std::fs::create_dir_all(user_config.join("tokmd"))?;
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, "")?;
    for config in [
        repo.join("tokmd.toml"),
        user_config.join("tokmd/tokmd.toml"),
    ] {
        // The link exists, but its target fails with the same error as a bad parent.
        std::os::unix::fs::symlink(blocker.join("target.toml"), &config)?;
        let output = discovered_config_command(&repo, &user_config)
            .arg("--show-config")
            .output()?;
        anyhow::ensure!(
            output.status.code() == Some(1)
                && output.stdout.is_empty()
                && String::from_utf8_lossy(&output.stderr)
                    .contains(config.to_string_lossy().as_ref()),
            "existing unreadable config must stop the CLI: {output:?}"
        );
        std::fs::remove_file(&config)?;
    }
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn malformed_user_config_error_follows_the_skipped_location_note() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir()?;
    let locked = dir.path().join("locked");
    let repo = locked.join("nested/repo");
    let user_config = dir.path().join("user-config");
    std::fs::create_dir_all(&repo)?;
    std::fs::create_dir_all(user_config.join("tokmd"))?;
    let malformed = user_config.join("tokmd/tokmd.toml");
    std::fs::write(&malformed, "not = [valid")?;
    // The working directory must be entered before its ancestor is locked.
    let output = assert_cmd::Command::new("sh")
        .args(["-c", "chmod 0 ../.. && exec \"$0\" --show-config"])
        .arg(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(&repo)
        .env_remove("TOKMD_CONFIG")
        .env_remove("TOKMD_PROFILE")
        .env("XDG_CONFIG_HOME", &user_config)
        .output();
    // Root can search any directory, so the condition cannot be produced there.
    let enforced = repo
        .symlink_metadata()
        .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied);
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o700))?;
    if !enforced {
        return Ok(());
    }

    let output = output?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    anyhow::ensure!(
        output.status.code() == Some(1)
            && output.stdout.is_empty()
            && stderr.starts_with(&format!(
                "note: skipped config location {}: ",
                repo.join("tokmd.toml").display()
            ))
            && stderr.contains(malformed.to_string_lossy().as_ref()),
        "expected the skipped location and the malformed file: {output:?}"
    );
    Ok(())
}

#[test]
#[cfg(target_os = "linux")]
fn fatal_toml_error_does_not_wait_for_legacy_json() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("tokmd");
    std::fs::create_dir(&config)?;
    // Opening the legacy FIFO without a writer would block the TOML diagnostic.
    assert_cmd::Command::new("mkfifo")
        .arg(config.join("config.json"))
        .assert()
        .success();
    let malformed = dir.path().join("bad.toml");
    std::fs::write(&malformed, "not = [valid")?;
    for selected in [malformed, dir.path().join("missing.toml")] {
        let output = profile_selection_command(dir.path(), &selected, dir.path())
            .arg("--show-config")
            .timeout(std::time::Duration::from_secs(5))
            .output()?;
        anyhow::ensure!(
            output.status.code() == Some(1)
                && output.stdout.is_empty()
                && String::from_utf8_lossy(&output.stderr)
                    .contains(selected.to_string_lossy().as_ref()),
            "expected an immediate error for the selected TOML: {output:?}"
        );
    }
    Ok(())
}
