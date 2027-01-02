use std::fs;
use std::path::Path;

use tempfile::TempDir;
use tokei::{Config, LanguageType, Languages};
use tokmd_model::{InMemoryRowInput, collect_file_rows, collect_in_memory_file_rows};
use tokmd_types::ChildIncludeMode;

fn write_file(root: &Path, rel: &str, contents: &str) -> std::io::Result<()> {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)
}

#[test]
fn collect_in_memory_file_rows_matches_filesystem_rows_with_embedded_children()
-> std::io::Result<()> {
    let tmp = TempDir::new()?;
    let html = "<html>\n<script>\nconst value = 1;\n</script>\n</html>\n";
    let rust = "pub fn alpha() -> usize { 1 }\n";
    write_file(tmp.path(), "web/index.html", html)?;
    write_file(tmp.path(), "src/lib.rs", rust)?;

    let mut languages = Languages::new();
    languages.get_statistics(&[tmp.path().to_path_buf()], &[], &Config::default());
    let expected = collect_file_rows(
        &languages,
        &[],
        1,
        ChildIncludeMode::Separate,
        Some(tmp.path()),
    );

    let inputs = vec![
        InMemoryRowInput::new(Path::new("web/index.html"), html.as_bytes()),
        InMemoryRowInput::new(Path::new("src/lib.rs"), rust.as_bytes()),
    ];
    let actual = collect_in_memory_file_rows(
        &inputs,
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );

    assert_eq!(actual, expected);
    Ok(())
}

#[test]
fn collect_in_memory_file_rows_uses_inline_shebang_instead_of_host_file() -> std::io::Result<()> {
    let tmp = TempDir::new()?;
    let host_path = tmp.path().join("script");
    write_file(
        tmp.path(),
        "script",
        "#!/usr/bin/env python3\nprint('host file')\n",
    )?;

    let inputs = vec![InMemoryRowInput::new(
        host_path.as_path(),
        b"#!/bin/bash\necho inline\n",
    )];
    let actual = collect_in_memory_file_rows(
        &inputs,
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );

    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].lang, LanguageType::Bash.name());
    Ok(())
}

#[test]
fn collect_in_memory_file_rows_supports_env_python_shebangs() {
    let inputs = vec![InMemoryRowInput::new(
        Path::new("script"),
        b"#!/usr/bin/env python3\nprint('ok')\n",
    )];
    let actual = collect_in_memory_file_rows(
        &inputs,
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );

    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].lang, LanguageType::Python.name());
}

#[test]
fn collect_in_memory_file_rows_supports_env_split_string_shebangs() {
    let inputs = vec![InMemoryRowInput::new(
        Path::new("script"),
        b"#!/usr/bin/env -S python3 -u\nprint('ok')\n",
    )];
    let actual = collect_in_memory_file_rows(
        &inputs,
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );

    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].lang, LanguageType::Python.name());
}

#[test]
fn collect_in_memory_file_rows_supports_env_assignment_prefixes() {
    let inputs = vec![InMemoryRowInput::new(
        Path::new("script"),
        b"#!/usr/bin/env VAR=1 python3\nprint('ok')\n",
    )];
    let actual = collect_in_memory_file_rows(
        &inputs,
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );

    assert_eq!(actual.len(), 1);
    assert_eq!(actual[0].lang, LanguageType::Python.name());
}

#[test]
fn collect_in_memory_file_rows_supports_env_flags_with_values() {
    let inputs = vec![
        InMemoryRowInput::new(
            Path::new("script"),
            b"#!/usr/bin/env -u PYTHONPATH python3\nprint('ok')\n",
        ),
        InMemoryRowInput::new(
            Path::new("shell-script"),
            b"#!/usr/bin/env -i bash\necho ok\n",
        ),
    ];
    let actual = collect_in_memory_file_rows(
        &inputs,
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );

    assert_eq!(actual.len(), 2);
    let langs: Vec<&str> = actual.iter().map(|row| row.lang.as_str()).collect();
    assert!(langs.contains(&LanguageType::Python.name()));
    assert!(langs.contains(&LanguageType::Bash.name()));
}

#[test]
fn named_files_use_the_locked_tokei_filename_rules_before_shebangs() -> std::io::Result<()> {
    let config = Config::default();
    for name in [
        "build",
        "WORKSPACE",
        "Module",
        "Dockerfile",
        "Justfile",
        "GNUmakefile",
        "Makefile",
        "PKGBUILD",
        "Rakefile",
        "SConstruct",
        "SConscript",
        "Snakefile",
        "CMakeLists.txt",
        "meson.build",
        "meson_options.txt",
        "nuget.config",
        "packages.config",
        "nugetdefaults.config",
        "lib.RS",
    ] {
        let path = Path::new(name);
        let expected = LanguageType::from_path(path, &config)
            .ok_or_else(|| std::io::Error::other(format!("unknown Tokei name {name}")))?;
        let inputs = [InMemoryRowInput::new(path, b"#!/bin/bash\necho test\n")];
        let rows =
            collect_in_memory_file_rows(&inputs, &[], 1, ChildIncludeMode::ParentsOnly, &config);
        assert_eq!(rows.len(), 1, "{name}");
        assert_eq!(
            rows.first().map(|row| row.lang.as_str()),
            Some(expected.name()),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn inline_direct_shebang_options_keep_the_interpreter() {
    let inputs = [InMemoryRowInput::new(
        Path::new("script"),
        b"#!/bin/bash -eu\necho ok\n",
    )];
    let rows = collect_in_memory_file_rows(
        &inputs,
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );
    assert_eq!(
        rows.first().map(|row| row.lang.as_str()),
        Some(LanguageType::Bash.name())
    );
}
