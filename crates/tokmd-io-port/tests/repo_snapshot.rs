//! Tests for the experimental [`RepoSnapshot`] portability seam.
//!
//! These cover the minimal proof obligations from
//! `docs/specs/repo-snapshot.md` that this slice implements:
//! host/in-memory parity, deterministic enumeration independent of insertion
//! order, path normalization to the forward-slash rule, reading bytes, and
//! listing files through the snapshot view.
//!
//! Each test returns `Result` and uses `?` / fallible accessors instead of
//! panic-family calls, per the repo no-panic policy.

use std::error::Error;
use std::path::PathBuf;

use tokmd_io_port::{HostFs, MemFs, RepoSnapshot};

type TestResult = Result<(), Box<dyn Error>>;

// ---------------------------------------------------------------------------
// Path normalization
// ---------------------------------------------------------------------------

#[test]
fn normalizes_backslash_root_to_forward_slashes() -> TestResult {
    let fs = MemFs::new();
    // Root normalization is pure string work, so a Windows-style backslash root
    // is normalized deterministically on every platform.
    let snapshot = RepoSnapshot::builder(&fs, "repo\\nested\\root").build();
    assert_eq!(snapshot.root(), "repo/nested/root");
    assert!(snapshot.is_empty());
    Ok(())
}

#[test]
fn snapshot_paths_use_forward_slashes() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_file(PathBuf::from("src/a.rs"), "a");

    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_path("src/a.rs")?;
    let snapshot = builder.build();

    let only = snapshot.paths().collect::<Vec<_>>();
    assert_eq!(only, vec!["src/a.rs"]);
    let first = only.first().ok_or("expected one path")?;
    assert!(!first.contains('\\'));
    Ok(())
}

#[test]
fn strips_leading_dot_slash_and_root_slash() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_file(PathBuf::from("./x.txt"), "x");

    let mut builder = RepoSnapshot::builder(&fs, "./root");
    builder.add_path("./x.txt")?;
    let snapshot = builder.build();

    assert_eq!(snapshot.root(), "root");
    assert_eq!(snapshot.paths().collect::<Vec<_>>(), vec!["x.txt"]);
    Ok(())
}

// ---------------------------------------------------------------------------
// Read bytes / list files via snapshot view
// ---------------------------------------------------------------------------

#[test]
fn captures_bytes_and_length() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_bytes(PathBuf::from("blob.bin"), vec![0xDE, 0xAD, 0xBE, 0xEF]);

    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_path("blob.bin")?;
    let snapshot = builder.build();

    let entry = snapshot.get("blob.bin").ok_or("entry missing")?;
    assert_eq!(entry.bytes(), &[0xDE, 0xAD, 0xBE, 0xEF]);
    assert_eq!(entry.len(), 4);
    assert!(!entry.is_empty());
    Ok(())
}

#[test]
fn empty_file_is_empty() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_bytes(PathBuf::from("empty"), Vec::<u8>::new());

    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_path("empty")?;
    let snapshot = builder.build();

    let entry = snapshot.get("empty").ok_or("entry missing")?;
    assert_eq!(entry.len(), 0);
    assert!(entry.is_empty());
    Ok(())
}

#[test]
fn lists_files_in_sorted_order_independent_of_insertion() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_file(PathBuf::from("z.rs"), "z");
    fs.add_file(PathBuf::from("a.rs"), "a");
    fs.add_file(PathBuf::from("m.rs"), "m");

    // Insert in reverse-sorted order; enumeration must still be sorted.
    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_paths(["z.rs", "m.rs", "a.rs"])?;
    let snapshot = builder.build();

    assert_eq!(snapshot.len(), 3);
    assert_eq!(
        snapshot.paths().collect::<Vec<_>>(),
        vec!["a.rs", "m.rs", "z.rs"]
    );
    Ok(())
}

#[test]
fn re_adding_path_overwrites_entry() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_file(PathBuf::from("f.txt"), "first");

    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_path("f.txt")?;
    let snapshot = builder.build();
    assert_eq!(snapshot.get("f.txt").ok_or("missing")?.bytes(), b"first");

    // A fresh builder over updated provider state captures the new bytes, and
    // re-adding the same path within one build keeps a single entry.
    fs.add_file(PathBuf::from("f.txt"), "second");
    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_path("f.txt")?;
    builder.add_path("f.txt")?;
    let snapshot = builder.build();

    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot.get("f.txt").ok_or("missing")?.bytes(), b"second");
    Ok(())
}

#[test]
fn contains_uses_normalized_lookup() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_file(PathBuf::from("src/lib.rs"), "x");

    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_path("src/lib.rs")?;
    let snapshot = builder.build();

    assert!(snapshot.contains("src/lib.rs"));
    assert!(snapshot.contains("./src/lib.rs"));
    assert!(!snapshot.contains("src/main.rs"));
    Ok(())
}

// ---------------------------------------------------------------------------
// Fail-closed on missing entry
// ---------------------------------------------------------------------------

#[test]
fn missing_path_fails_closed_with_named_error() -> TestResult {
    let fs = MemFs::new();
    let mut builder = RepoSnapshot::builder(&fs, ".");
    let msg = match builder.add_path("nope.rs") {
        Ok(_) => return Err("expected fail-closed error for missing path".into()),
        Err(err) => err.to_string(),
    };
    assert!(msg.contains("nope.rs"), "error names the path: {msg}");
    assert!(msg.contains("not found"), "error names the cause: {msg}");
    Ok(())
}

// ---------------------------------------------------------------------------
// Host / in-memory parity
// ---------------------------------------------------------------------------

#[test]
fn host_and_mem_snapshots_match_for_same_fixture() -> TestResult {
    // Fixture: a small tree of files with identical contents in both backends.
    let fixture: &[(&str, &[u8])] = &[
        ("src/main.rs", b"fn main() {}"),
        ("src/util/helpers.rs", b"pub fn h() {}"),
        ("README.md", b"# demo"),
        ("data/blob.bin", &[0x00, 0x01, 0x02, 0xFF]),
    ];

    // MemFs snapshot, rooted logically at ".".
    let mut mem = MemFs::new();
    for (path, bytes) in fixture {
        mem.add_bytes(PathBuf::from(*path), bytes.to_vec());
    }
    let mut mem_builder = RepoSnapshot::builder(&mem, ".");
    mem_builder.add_paths(fixture.iter().map(|(p, _)| *p))?;
    let mem_snapshot = mem_builder.build();

    // HostFs snapshot over the same fixture written to a temp dir.
    let dir = tempfile::tempdir()?;
    let mut host_paths = Vec::new();
    for (path, bytes) in fixture {
        let full = dir.path().join(path);
        let parent = full.parent().ok_or("fixture path has no parent")?;
        std::fs::create_dir_all(parent)?;
        std::fs::write(&full, bytes)?;
        host_paths.push(full);
    }
    let host = HostFs;
    let mut host_builder = RepoSnapshot::builder(&host, dir.path());
    for full in &host_paths {
        host_builder.add_path(full)?;
    }
    let host_snapshot = host_builder.build();

    for (logical, bytes) in fixture {
        // MemFs side: exact normalized key.
        let mem_entry = mem_snapshot
            .get(logical)
            .ok_or_else(|| format!("mem missing {logical}"))?;
        assert_eq!(mem_entry.bytes(), *bytes);

        // HostFs side: find the entry whose normalized path ends with the
        // logical suffix (temp dir prefix differs per run).
        let host_entry = host_snapshot
            .files()
            .find(|f| f.path().ends_with(logical))
            .ok_or_else(|| format!("host missing {logical}"))?;
        assert_eq!(host_entry.bytes(), *bytes);
        assert_eq!(host_entry.len(), mem_entry.len());
    }

    // Same number of files captured in both backends.
    assert_eq!(host_snapshot.len(), mem_snapshot.len());
    assert_eq!(host_snapshot.len(), fixture.len());
    Ok(())
}

// Keep the 1.15 error surface exhaustive, even for an infallible provider.
fn read_path<E>(error: tokmd_io_port::SnapshotError<E>) -> String {
    match error {
        tokmd_io_port::SnapshotError::Read { path, .. } => path,
    }
}

#[test]
fn provider_read_failures_remain_immediate() -> TestResult {
    let fs = MemFs::new();
    let mut builder = RepoSnapshot::builder(&fs, ".");
    let error = builder
        .add_path("missing.rs")
        .err()
        .ok_or("missing read error")?;
    assert_eq!(read_path(error), "missing.rs");
    Ok(())
}

#[test]
fn rejected_path_stops_requesting_lazy_inputs() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_bytes("a.rs", vec![1]);
    let mut builder = RepoSnapshot::builder(&fs, ".");
    let mut paths = ["a.rs", "./a.rs", "later.rs", "last.rs"].into_iter();
    builder.add_paths(&mut paths)?;
    assert_eq!(paths.as_slice(), ["later.rs", "last.rs"]);
    builder.add_paths(&mut paths)?;
    assert_eq!(paths.as_slice(), ["later.rs", "last.rs"]);
    assert_eq!(
        builder.try_build(),
        Err(tokmd_io_port::SnapshotPathError::ConflictingPaths)
    );
    Ok(())
}

#[test]
fn conflicting_provider_spellings_do_not_overwrite_prior_bytes() -> TestResult {
    use std::convert::Infallible;
    use std::path::Path;
    use tokmd_io_port::{ReadFs, SnapshotPathError};

    struct Exact;
    impl ReadFs for Exact {
        type Error = Infallible;
        fn read_to_string(&self, path: &Path) -> Result<String, Infallible> {
            Ok(path.to_string_lossy().into_owned())
        }
        fn read_bytes(&self, path: &Path) -> Result<Vec<u8>, Infallible> {
            Ok(path.as_os_str().as_encoded_bytes().to_vec())
        }
        fn exists(&self, _: &Path) -> bool {
            true
        }
        fn is_dir(&self, _: &Path) -> bool {
            false
        }
        fn is_file(&self, _: &Path) -> bool {
            true
        }
    }

    for conflicting in ["src//a.rs", "./src/a.rs", "/src/a.rs"] {
        let mut builder = RepoSnapshot::builder(&Exact, ".");
        builder.add_paths(["src/a.rs", conflicting])?;
        let snapshot = builder.build();
        assert_eq!(
            snapshot.validate(),
            Err(SnapshotPathError::ConflictingPaths)
        );
        assert_eq!(snapshot.len(), 1);
        assert_eq!(
            snapshot.get("src/a.rs").ok_or("original lost")?.bytes(),
            b"src/a.rs"
        );
        let mut checked = RepoSnapshot::builder(&Exact, ".");
        checked.add_paths([conflicting, "src/a.rs"])?;
        assert_eq!(
            checked.try_build(),
            Err(SnapshotPathError::ConflictingPaths)
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn host_snapshot_preserves_literal_backslash_and_rejects_raw_name_aliases() -> TestResult {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    std::fs::create_dir(root.join("literal"))?;
    let nested = root.join("literal/name.rs");
    let literal = root.join(r"literal\name.rs");
    let replacement = root.join("raw-�.rs");
    let entries = [
        (&nested, "nested"),
        (&literal, "literal"),
        (&replacement, "valid"),
    ];
    for (path, bytes) in entries {
        std::fs::write(path, bytes)?;
    }
    let mut builder = RepoSnapshot::builder(&HostFs, root);
    builder.add_paths([&nested, &literal, &replacement])?;
    let snapshot = builder.try_build()?;
    assert_eq!(snapshot.len(), 3);
    for (path, bytes) in entries {
        assert_eq!(
            snapshot.get(path).ok_or("missing captured path")?.bytes(),
            bytes.as_bytes()
        );
    }

    for (name, hex) in [
        (b"raw-\xff.rs", "7261772dff2e7273"),
        (b"raw-\xfe.rs", "7261772dfe2e7273"),
    ] {
        // Exercise raw bytes even if the host filesystem cannot store them.
        let raw = root.join(OsStr::from_bytes(name));
        let mut fs = MemFs::new();
        fs.add_file(raw.clone(), "unsupported");
        let mut builder = RepoSnapshot::builder(&fs, root);
        builder.add_path(&raw)?;
        let error = builder
            .try_build()
            .err()
            .ok_or("captured unsupported name")?;
        let diagnostic = error.to_string();
        assert!(diagnostic.contains(hex) && diagnostic.contains("retry"));
        assert!(!diagnostic.contains(root.to_str().ok_or("UTF-8 fixture root")?));
        assert!(!snapshot.contains(&raw));
    }
    Ok(())
}

#[cfg(windows)]
#[test]
fn drive_relative_and_absolute_provider_paths_are_distinct() -> TestResult {
    let mut fs = MemFs::new();
    fs.add_file(r"C:src\a.rs", "relative");
    fs.add_file(r"C:\src\a.rs", "absolute");
    let mut builder = RepoSnapshot::builder(&fs, ".");
    builder.add_paths([r"C:src\a.rs", r"C:\src\a.rs"])?;
    let snapshot = builder.try_build()?;
    assert_eq!(snapshot.len(), 2);
    assert_eq!(
        snapshot.get("C:src/a.rs").ok_or("drive-relative")?.bytes(),
        b"relative"
    );
    assert_eq!(
        snapshot.get("C:/src/a.rs").ok_or("drive-absolute")?.bytes(),
        b"absolute"
    );
    Ok(())
}
