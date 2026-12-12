use anyhow::Result;
use std::path::PathBuf;

use tokmd_scan::{InMemoryFile, scan_in_memory};
use tokmd_settings::{ConfigMode, ScanOptions};

fn default_scan_options() -> ScanOptions {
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

#[test]
fn host_unicode_aliases_cannot_replace_materialized_input_bytes() -> Result<()> {
    let probe = tempfile::tempdir()?;
    let first = "café.rs";
    let second = "cafe\u{301}.rs";
    std::fs::File::create_new(probe.path().join(first))?;
    let aliases = match std::fs::File::create_new(probe.path().join(second)) {
        Ok(_) => false,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => true,
        Err(error) => return Err(error.into()),
    };
    let inputs = [
        InMemoryFile::new(first, "fn one() {}\n"),
        InMemoryFile::new(second, "fn two() {}\nfn three() {}\n"),
    ];
    let result = scan_in_memory(&inputs, &default_scan_options());
    if aliases {
        assert!(result.is_err_and(|error| error.to_string().contains("Duplicate in-memory path")));
    } else {
        let scan = result?;
        for input in inputs {
            assert_eq!(
                std::fs::read(scan.strip_prefix().join(input.path))?,
                input.bytes
            );
        }
        assert_eq!(
            scan.languages()
                .values()
                .map(|lang| lang.reports.len())
                .sum::<usize>(),
            2
        );
    }
    Ok(())
}

#[test]
fn host_directory_aliases_cannot_change_reported_parent_names() -> Result<()> {
    for (first, second) in [("Src", "src"), ("café", "cafe\u{301}")] {
        let probe = tempfile::tempdir()?;
        std::fs::create_dir(probe.path().join(first))?;
        let aliases = match std::fs::create_dir(probe.path().join(second)) {
            Ok(()) => false,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => true,
            Err(error) => return Err(error.into()),
        };
        let inputs = [
            InMemoryFile::new(format!("{first}/nested/one.rs"), "fn one() {}\n"),
            InMemoryFile::new(format!("{second}/nested/two.rs"), "fn two() {}\n"),
            InMemoryFile::new(format!("{first}/nested/third.rs"), "fn third() {}\n"),
        ];
        let result = scan_in_memory(&inputs, &default_scan_options());
        if aliases {
            assert!(result.is_err_and(|e| e.to_string().contains("Duplicate in-memory path")));
        } else {
            let scan = result?;
            let mut names = scan
                .languages()
                .values()
                .flat_map(|lang| &lang.reports)
                .map(|report| {
                    report
                        .name
                        .strip_prefix(scan.strip_prefix())
                        .map(PathBuf::from)
                })
                .collect::<Result<Vec<_>, _>>()?;
            names.sort();
            let mut expected = inputs.map(|input| input.path);
            expected.sort();
            assert_eq!(names, expected);
        }
    }
    Ok(())
}

#[test]
fn scan_in_memory_preserves_logical_paths_and_materializes_files() -> Result<()> {
    let inputs = vec![
        InMemoryFile::new("src/lib.rs", "pub fn alpha() -> usize { 1 }\n"),
        InMemoryFile::new("tests/basic.py", "print('ok')\n"),
    ];

    let scan = scan_in_memory(&inputs, &default_scan_options())?;
    assert!(scan.languages().get(&tokei::LanguageType::Rust).is_some());
    assert!(scan.languages().get(&tokei::LanguageType::Python).is_some());
    assert_eq!(
        scan.logical_paths(),
        &[PathBuf::from("src/lib.rs"), PathBuf::from("tests/basic.py")]
    );
    assert!(scan.logical_paths().iter().all(|path| path.is_relative()));
    assert!(scan.strip_prefix().join("src/lib.rs").exists());
    assert!(scan.strip_prefix().join("tests/basic.py").exists());

    Ok(())
}

#[test]
fn scan_in_memory_rejects_escaping_paths() {
    let inputs = vec![InMemoryFile::new("../escape.rs", "fn nope() {}\n")];
    let err = scan_in_memory(&inputs, &default_scan_options()).unwrap_err();
    assert!(err.to_string().contains("parent traversal"));
}

#[test]
fn scan_in_memory_rejects_duplicate_logical_paths() {
    let inputs = vec![
        InMemoryFile::new("./src/lib.rs", "fn alpha() {}\n"),
        InMemoryFile::new("src/lib.rs", "fn beta() {}\n"),
    ];
    let err = scan_in_memory(&inputs, &default_scan_options()).unwrap_err();
    assert!(err.to_string().contains("Duplicate in-memory path"));
}

#[test]
fn scan_in_memory_keeps_backing_root_alive_for_metadata_reads() -> Result<()> {
    let scan = scan_in_memory(
        &[InMemoryFile::new("src/lib.rs", "pub fn alpha() {}\n")],
        &default_scan_options(),
    )?;
    let backing_file = scan.strip_prefix().join("src/lib.rs");

    assert!(backing_file.exists());
    assert!(std::fs::metadata(backing_file)?.len() > 0);

    Ok(())
}

#[test]
fn materialized_analysis_only_writes_the_sorted_prefix_and_cleans_it_up() -> Result<()> {
    use tokmd_scan::__cli::LogicalFiles;
    let inputs = [
        InMemoryFile::new("z/ignored.rs", vec![0; 128 * 1024]),
        InMemoryFile::new("./b.rs", "fn b() {}\n"),
        InMemoryFile::new("a.rs", "fn a() {}\n"),
    ];
    let files = LogicalFiles::new(&inputs)?;
    assert_eq!(
        files.paths(),
        ["z/ignored.rs", "b.rs", "a.rs"].map(PathBuf::from)
    );

    let selected = files.materialize(Some(1))?;
    let root = selected
        .root()
        .ok_or_else(|| anyhow::anyhow!("missing materialized file root"))?
        .to_path_buf();
    assert_eq!(selected.paths(), [PathBuf::from("a.rs")]);
    assert_eq!(std::fs::read_to_string(root.join("a.rs"))?, "fn a() {}\n");
    assert_eq!(std::fs::read_dir(&root)?.count(), 1);
    drop(selected);
    assert!(!root.exists());

    let empty = LogicalFiles::new(&inputs)?.materialize(Some(0))?;
    assert!(empty.paths().is_empty());
    assert!(empty.root().is_none());
    assert!(LogicalFiles::new(&[])?.materialize(None)?.root().is_none());
    Ok(())
}
