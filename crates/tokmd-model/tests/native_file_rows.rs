use std::fs;
use std::io;

use tokei::{Config, Languages};
use tokmd_model::try_collect_file_rows;
use tokmd_types::{ChildIncludeMode, ChildrenMode};

#[test]
fn native_file_rows_preserve_distinct_names_under_equivalent_roots() -> io::Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("fixtures");
    fs::create_dir_all(root.join("panel"))?;
    fs::write(root.join("panel/blue.rs"), "fn blue() {}\n")?;
    let distinct = if cfg!(unix) {
        r"panel\blue.rs"
    } else {
        "panel/green.rs"
    };
    fs::write(root.join(distinct), "fn green() {}\nfn lime() {}\n")?;

    let mut languages = Languages::new();
    languages.get_statistics(&[&root], &[], &Config::default());
    let alias = temp.path().join("fixtures//");
    for prefix in [&root, &alias] {
        let rows = try_collect_file_rows(
            &languages,
            &[],
            1,
            ChildIncludeMode::ParentsOnly,
            Some(prefix),
        )?;
        let paths: Vec<_> = rows
            .iter()
            .map(|row| (row.path.as_str(), row.code))
            .collect();
        assert_eq!(paths, [(distinct, 2), ("panel/blue.rs", 1)]);
    }
    Ok(())
}

#[test]
fn distinct_sources_cannot_acquire_the_same_label_when_a_prefix_is_removed() -> std::io::Result<()>
{
    use std::path::Path;
    use tokei::{LanguageType, Report};

    // Both identical and different language keys must detect shared labels.
    for second in [LanguageType::Rust, LanguageType::Text] {
        let mut languages = Languages::new();
        for (lang, name) in [(LanguageType::Rust, "src/work.rs"), (second, "work.rs")] {
            languages
                .entry(lang)
                .or_default()
                .reports
                .push(Report::new(name.into()));
        }
        let rows = try_collect_file_rows(&languages, &[], 1, ChildIncludeMode::ParentsOnly, None)?;
        assert_eq!(rows.len(), 2);
        let err = try_collect_file_rows(
            &languages,
            &[],
            1,
            ChildIncludeMode::ParentsOnly,
            Some(Path::new("src")),
        )
        .err()
        .ok_or_else(|| io::Error::other("unexpected success"))?;
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("strip prefix"));
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn raw_model_inputs_reject_unsupported_bytes_and_preserve_supported_names() -> io::Result<()> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;
    use tokmd_model::{InMemoryRowInput, try_collect_in_memory_file_rows};

    let inputs = [r"literal\name.rs", "literal/name.rs", "literal-�.rs"]
        .map(|path| InMemoryRowInput::new(Path::new(path), b"fn measured() {}\n"));
    let collect = |inputs: &[InMemoryRowInput<'_>]| {
        try_collect_in_memory_file_rows(
            inputs,
            &[],
            1,
            ChildIncludeMode::ParentsOnly,
            &Config::default(),
        )
    };
    let rows = collect(&inputs)?;
    assert_eq!(
        rows.into_iter()
            .map(|row| (row.path, row.module))
            .collect::<Vec<_>>(),
        [
            ("literal-�.rs".into(), "(root)".into()),
            ("literal/name.rs".into(), "literal".into()),
            (r"literal\name.rs".into(), "(root)".into()),
        ],
    );
    for (raw, hex) in [
        (b"x-\xff.rs", "782dff2e7273"),
        (b"x-\xfe.rs", "782dfe2e7273"),
    ] {
        let path = Path::new(OsStr::from_bytes(raw));
        let input = InMemoryRowInput::new(path, b"fn measured() {}\n");
        let err = collect(&[input])
            .err()
            .ok_or_else(|| io::Error::other("unexpected success"))?;
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains(hex), "{err}");

        // Synthetic reports also exercise the checked path on file systems that
        // cannot create these names (for example APFS).
        let mut rust = tokei::Language::new();
        rust.reports.push(tokei::Report::new(path.into()));
        let mut languages = Languages::new();
        languages.insert(tokei::LanguageType::Rust, rust);
        let err = try_collect_file_rows(&languages, &[], 1, ChildIncludeMode::ParentsOnly, None)
            .err()
            .ok_or_else(|| io::Error::other("unexpected success"))?;
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains(hex), "{err}");
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn windows_separators_share_a_label_and_unpaired_surrogates_are_rejected() -> io::Result<()> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::Path;
    use tokmd_model::native_report_path;

    for path in [r"root\src\lib.rs", "root/src/lib.rs"] {
        assert_eq!(
            native_report_path(Path::new(path), Some(Path::new("root")))?,
            "src/lib.rs"
        );
    }
    let invalid = OsString::from_wide(&[0xd800]);
    let failure = native_report_path(Path::new(&invalid), None)
        .err()
        .ok_or_else(|| io::Error::other("unexpected success"))?;
    assert_eq!(failure.kind(), io::ErrorKind::InvalidData);
    assert!(failure.to_string().contains("Rename"));
    assert_eq!(native_report_path(Path::new("�"), None)?, "�");
    Ok(())
}

#[test]
fn representable_input_keeps_the_published_builder_signatures() -> io::Result<()> {
    use tokmd_model as model;
    use tokmd_types::{ExportData, FileRow, LangReport, ModuleReport};

    let root = tempfile::tempdir()?;
    fs::write(root.path().join("lib.rs"), "fn work() {}\n")?;
    let mut languages = Languages::new();
    languages.get_statistics(&[root.path()], &[], &Config::default());
    let separate = ChildIncludeMode::Separate;
    let lang: LangReport = model::create_lang_report(&languages, 0, true, ChildrenMode::Collapse);
    let module: ModuleReport = model::create_module_report(&languages, &[], 1, separate, 0);
    let export: ExportData = model::create_export_data(&languages, &[], 1, separate, None, 0, 0);
    let files: usize = model::unique_parent_file_count(&languages);
    let rows: Vec<FileRow> = model::collect_file_rows(&languages, &[], 1, separate, None);
    let memory: Vec<FileRow> = model::collect_in_memory_file_rows(
        &[model::InMemoryRowInput::new(
            "lib.rs".as_ref(),
            b"fn work() {}\n",
        )],
        &[],
        1,
        separate,
        &Config::default(),
    );

    assert_eq!(files, 1);
    assert_eq!(memory.len(), 1);
    assert_eq!(memory[0].code, 1);
    assert_eq!(rows.len(), 1);
    assert_eq!(export.rows[0].path, rows[0].path);
    let checked = model::try_create_export_data(&languages, &[], 1, separate, None, 0, 0)?;
    assert_eq!(checked.rows[0].path, export.rows[0].path);
    let checked = model::try_create_lang_report(&languages, 0, true, ChildrenMode::Collapse)?;
    assert_eq!(checked.total.code, lang.total.code);
    let checked = model::try_create_module_report(&languages, &[], 1, separate, 0)?;
    assert_eq!(checked.total.code, module.total.code);
    Ok(())
}

#[cfg(unix)]
#[test]
fn native_count_and_checked_builders_do_not_coalesce_lossy_display_names() -> io::Result<()> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use tokei::{Language, LanguageType, Report};
    use tokmd_model as model;

    let mut rust = Language::new();
    for name in [
        b"bad-\xfe.rs".as_slice(),
        b"bad-\xff.rs",
        "bad-�.rs".as_bytes(),
    ] {
        rust.reports
            .push(Report::new(OsStr::from_bytes(name).into()));
    }
    let mut languages = Languages::new();
    languages.insert(LanguageType::Rust, rust);
    assert_eq!(model::unique_parent_file_count(&languages), 3);
    let separate = ChildIncludeMode::Separate;
    for result in [
        model::try_create_lang_report(&languages, 0, true, ChildrenMode::Collapse).map(|_| ()),
        model::try_create_module_report(&languages, &[], 1, separate, 0).map(|_| ()),
        // Filtering or capping the export cannot hide an unsupported name.
        model::try_create_export_data(&languages, &[], 1, separate, None, 10, 1).map(|_| ()),
    ] {
        let err = result
            .err()
            .ok_or_else(|| io::Error::other("accepted an unsupported path"))?;
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("6261642dfe2e7273"));
    }
    Ok(())
}
