use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tempfile::TempDir;

use super::{Baseline, DIRECTORY, PAGE_SIZE, package_file, package_name, read};
use crate::tasks::no_panic::{
    ALLOWLIST_PATH, evaluate, next_id, read_allowlist, read_allowlist_strict,
};

fn entry(package: &str, id: usize) -> String {
    format!(
        r#"[[allow]]
id = "panic-{id:04}"
path = "crates/{package}/src/lib.rs"
family = "expect"
classification = "test_helper"
owner = "team"
explanation = "fixture"
expires = "2999-01-01"

[allow.selector]
kind = "method_call"
container = "sample"
callee = "expect"
receiver_fingerprint = "value"

"#
    )
}

fn write_fixture(root: &Path, output: &Path, second_id: usize) -> Result<()> {
    let mut writer = Baseline::new(root, output)?;
    for (package, id) in [("zebra", 4), ("alpha", second_id)] {
        let path = format!("crates/{package}/src/lib.rs");
        writer
            .buffer(Path::new(&path))?
            .push_str(&entry(package, id));
    }
    writer.write(output)
}

fn fixture() -> Result<(TempDir, PathBuf)> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(ALLOWLIST_PATH);
    write_fixture(root.path(), &path, 91)?;
    Ok((root, path))
}

#[test]
fn portable_and_indexed_ledgers_have_one_identity_set_and_id_sequence() -> Result<()> {
    let (root, path) = fixture()?;
    let portable = root.path().join("portable.toml");
    write_fixture(root.path(), &portable, 91)?;
    let flat = read_allowlist_strict(&portable)?;
    let split = read_allowlist_strict(&path)?;
    assert_eq!(split.allow.len(), 2);
    assert_eq!(flat.allow.len(), split.allow.len());
    for (left, right) in flat.allow.iter().zip(&split.allow) {
        assert_eq!(left.id, right.id);
        assert_eq!(left.identity(), right.identity());
    }
    assert_eq!(next_id(&split)?, 92);
    assert_eq!(evaluate(&[], &split)?.stale, evaluate(&[], &flat)?.stale);
    assert!(read_allowlist_strict(&root.path().join("missing")).is_err());
    Ok(())
}

#[test]
fn package_assignment_uses_the_same_path_as_identity_matching() -> Result<()> {
    let (root, path) = fixture()?;
    let mut writer = Baseline::new(root.path(), &path)?;
    let dotted = entry("alpha", 7).replace("crates/alpha/", "./crates//alpha/./");
    writer
        .buffer(Path::new("./crates/alpha/src/lib.rs"))?
        .push_str(&dotted);
    writer.write(&path)?;
    let actual = read(&path)?;
    let record = actual.allow.first().context("missing alpha")?;
    let expected = Path::new("crates/alpha/src/lib.rs");
    assert_eq!(record.identity().path, expected);
    let part = path.with_file_name(DIRECTORY).join("alpha.toml");
    let content = fs::read_to_string(&part)?;
    fs::write(part, content.replace("//alpha/", "//zebra/"))?;
    assert!(read(&path).is_err());
    assert_eq!(super::source_package(Path::new("./xtask/a.rs")), "xtask");
    assert_eq!(super::source_package(Path::new("./fuzz/a.rs")), "fuzz");
    assert_eq!(super::source_package(Path::new("tools/a.rs")), "workspace");
    Ok(())
}

#[test]
fn outputs_reject_existing_directories_before_installation() -> Result<()> {
    let (root, index) = fixture()?;
    let base = root.path();
    let directory = base.join("reports");
    fs::create_dir(&directory)?;
    assert!(Baseline::new(base, &directory).is_err());
    assert!(super::output::external(base, &directory).is_err());
    assert!(super::output::receipt(base, &index, &directory).is_err());
    assert!(directory.is_dir());
    assert_eq!(next_id(&read(&index)?)?, 92);
    Ok(())
}

#[cfg(unix)]
#[test]
fn output_paths_cannot_replace_a_socket() -> Result<()> {
    use std::os::unix::fs::FileTypeExt;
    use std::os::unix::net::UnixListener;

    let root = tempfile::tempdir()?;
    let base = root.path();
    let socket = base.join("sock");
    let _listener = UnixListener::bind(&socket)?;
    assert!(Baseline::new(base, &socket).is_err());
    assert!(super::output::external(base, &socket).is_err());
    assert!(fs::symlink_metadata(socket)?.file_type().is_socket());
    Ok(())
}

#[cfg(unix)]
#[test]
fn portable_ledgers_must_be_regular_files_for_reading_and_writing() -> Result<()> {
    use std::os::unix::fs::symlink;

    let root = tempfile::tempdir()?;
    let base = root.path();
    let file = base.join("portable.toml");
    write_fixture(base, &file, 91)?;
    let link = base.join("linked.toml");
    symlink(&file, &link)?;
    assert!(read(&link).is_err());
    assert!(write_fixture(base, &link, 99).is_err());
    assert!(super::output::external(base, &link).is_err());
    assert_eq!(fs::read_link(&link)?, file);
    assert_eq!(next_id(&read(&file)?)?, 92);
    Ok(())
}

#[test]
fn replacements_drop_old_parts_and_preserve_global_duplicate_checks() -> Result<()> {
    let (root, path) = fixture()?;
    write_fixture(root.path(), &path, 4)?;
    let report = evaluate(&[], &read(&path)?)?;
    assert!(report.shape.iter().any(|s| s.contains("duplicate id")));

    let mut writer = Baseline::new(root.path(), &path)?;
    writer
        .buffer(Path::new("crates/alpha/src/lib.rs"))?
        .push_str(&entry("alpha", 9));
    writer.write(&path)?;
    assert_eq!(next_id(&read(&path)?)?, 10);
    assert!(!path.with_file_name(DIRECTORY).join("zebra.toml").exists());
    Ok(())
}

#[test]
fn zero_entries_survive_a_files_only_checkout() -> Result<()> {
    let (root, path) = fixture()?;
    Baseline::new(root.path(), &path)?.write(&path)?;
    assert!(read_allowlist_strict(&path)?.allow.is_empty());

    // A Git checkout only recreates a directory when a file needs it.
    let checkout = tempfile::tempdir()?;
    let index = checkout.path().join(ALLOWLIST_PATH);
    fs::create_dir_all(index.parent().context("missing policy directory")?)?;
    fs::copy(&path, &index)?;
    let pages = index.with_file_name(DIRECTORY);
    for page in fs::read_dir(path.with_file_name(DIRECTORY))? {
        let page = page?;
        fs::create_dir_all(&pages)?;
        fs::copy(page.path(), pages.join(page.file_name()))?;
    }

    let checked = read_allowlist_strict(&index)?;
    assert!(checked.allow.is_empty());
    assert_eq!(next_id(&checked)?, 1);
    assert!(read_allowlist(&index)?.allow.is_empty());
    let empty = pages.join("workspace.toml");
    assert!(empty.is_file());
    write_fixture(checkout.path(), &index, 91)?;
    assert!(!empty.exists());
    assert_eq!(next_id(&read_allowlist_strict(&index)?)?, 92);
    Ok(())
}

#[test]
fn missing_unlisted_and_misplaced_entries_are_rejected() -> Result<()> {
    let (root, path) = fixture()?;
    let directory = path.with_file_name(DIRECTORY);
    let first = directory.join("alpha.toml");
    let saved = fs::read(&first)?;
    fs::remove_file(&first)?;
    assert!(read(&path).is_err());
    fs::copy(directory.join("zebra.toml"), &first)?;
    assert!(read(&path).is_err());
    fs::write(first, saved)?;
    let private = directory.join("notes.txt");
    fs::write(&private, "keep me")?;
    assert!(read(&path).is_err());
    assert!(write_fixture(root.path(), &path, 99).is_err());
    assert_eq!(fs::read_to_string(private)?, "keep me");
    Ok(())
}

#[test]
fn an_index_cannot_hide_parts_mix_formats_or_nest() -> Result<()> {
    let (_root, path) = fixture()?;
    let index = fs::read_to_string(&path)?;
    let part = path.with_file_name(DIRECTORY).join("alpha.toml");
    let flat = fs::read_to_string(&part)?;
    let alpha = "    \"alpha.toml\",";
    let duplicate = index.replace(alpha, &format!("{alpha}\n{alpha}"));
    fs::write(&path, duplicate)?;
    let error = read(&path).err().context("expected duplicate part")?;
    assert!(error.to_string().contains("duplicate part alpha.toml"));
    for invalid in [
        index.replace("zebra.toml", "../zebra.toml"),
        index.replace("0.4", "0.5"),
        format!("{index}{}", entry("alpha", 1)),
        flat.clone(),
    ] {
        fs::write(&path, invalid)?;
        assert!(read(&path).is_err());
    }
    fs::write(&path, &index)?;
    fs::write(&part, index)?;
    assert!(read(&path).is_err());
    fs::write(&part, flat.replace("0.3", "0.4"))?;
    assert!(read(&path).is_err());
    Ok(())
}

#[test]
fn package_pages_are_bounded_and_cannot_escape_the_directory() -> Result<()> {
    assert_eq!(package_file("alpha", PAGE_SIZE - 1), "alpha.toml");
    assert_eq!(package_file("alpha", PAGE_SIZE), "alpha.2.toml");
    assert_eq!(package_name("alpha.2.toml")?, "alpha");
    for bad in [
        "../outside.toml",
        "/abs.toml",
        "a\\b.toml",
        "a.0.toml",
        "a.1.toml",
        "a.02.toml",
        ".toml",
    ] {
        assert!(package_name(bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn malformed_staged_content_does_not_replace_the_previous_ledger() -> Result<()> {
    let (root, path) = fixture()?;
    let mut writer = Baseline::new(root.path(), &path)?;
    writer.buffer(Path::new("xtask/src/main.rs"))?.push('[');
    assert!(writer.write(&path).is_err());
    assert_eq!(next_id(&read(&path)?)?, 92);

    // An absent staged index fails after directory replacement.
    let stage = tempfile::tempdir_in(path.parent().context("missing parent")?)?;
    fs::create_dir(stage.path().join(DIRECTORY))?;
    assert!(super::baseline::install(&path, stage).is_err());
    assert_eq!(next_id(&read(&path)?)?, 92);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_symlink_cannot_stand_in_for_an_index_or_part() -> Result<()> {
    use std::os::unix::fs::symlink;

    let (root, path) = fixture()?;
    let part = path.with_file_name(DIRECTORY).join("alpha.toml");
    for file in [&part, &path] {
        let saved = root.path().join("saved");
        fs::rename(file, &saved)?;
        symlink(&saved, file)?;
        assert!(read(&path).is_err());
        fs::remove_file(file)?;
        fs::rename(saved, file)?;
        read(&path)?;
    }
    Ok(())
}

#[test]
fn only_an_entirely_absent_ledger_is_optional_in_advisory_mode() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(ALLOWLIST_PATH);
    assert!(read_allowlist(&path)?.allow.is_empty());
    assert!(read_allowlist_strict(&path).is_err());
    write_fixture(root.path(), &path, 4)?;
    fs::remove_file(&path)?;
    assert!(read_allowlist(&path).is_err());
    assert!(read_allowlist_strict(&path).is_err());
    Ok(())
}

#[test]
fn outputs_cannot_replace_an_index_or_create_files_in_its_directory() -> Result<()> {
    let (root, index) = fixture()?;
    let base = root.path();
    let parts = index.with_file_name(DIRECTORY);
    let nested = parts.join("new/report.json");
    for path in [
        parts.join("alpha.toml"),
        parts.join("proposed.toml"),
        nested,
    ] {
        assert!(Baseline::new(base, &path).is_err());
        assert!(super::output::external(base, &path).is_err());
        assert!(super::output::receipt(base, &index, &path).is_err());
    }
    assert!(!parts.join("new").exists());
    assert!(super::output::external(base, &index).is_err());
    let portable = base.join("portable.toml");
    assert!(super::output::receipt(base, &portable, &portable).is_err());
    assert_eq!(next_id(&read(&index)?)?, 92);
    Ok(())
}

#[cfg(unix)]
#[test]
fn output_checks_cover_aliases_and_dangling_indexes() -> Result<()> {
    use std::os::unix::fs::symlink;

    let (root, index) = fixture()?;
    let base = root.path();
    let parts = index.with_file_name(DIRECTORY);
    let alias = base.join("linked");
    symlink(&parts, &alias)?;
    let hard = base.join("hard");
    fs::hard_link(parts.join("alpha.toml"), &hard)?;
    for path in [alias.join("external.json"), hard] {
        assert!(Baseline::new(base, &path).is_err());
        assert!(super::output::external(base, &path).is_err());
    }
    let dangling = base.join("dangling");
    symlink(base.join("absent"), &dangling)?;
    assert!(read_allowlist(&dangling).is_err());
    Ok(())
}

#[test]
fn a_new_export_can_reveal_an_alias_on_case_insensitive_volumes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let base = root.path();
    let output = base.join("Baseline.toml");
    let receipt = base.join("baseline.toml");
    write_fixture(base, &output, 91)?;
    let check = super::output::receipt(base, &output, &receipt);
    assert_eq!(check.is_err(), receipt.try_exists()?);
    assert_eq!(next_id(&read(&output)?)?, 92);
    Ok(())
}
