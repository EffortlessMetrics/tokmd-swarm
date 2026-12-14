use crate::cli::FixtureBlobsCheckArgs;
use crate::proof::policy::load_policy;
use crate::proof::policy_ast::{FixtureBlobRule, ProofPolicy};
use crate::proof::validate::validate_policy;
use anyhow::{Context, Result, bail};
use globset::{Glob, GlobSet, GlobSetBuilder};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Repo-owned proof policy path. Fixture blob rules live here so the crypto
/// guardrail stays aligned with the broader proof control plane.
const PROOF_POLICY_PATH: &str = "ci/proof.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Violation {
    path: String,
    reason: String,
}

#[derive(Debug)]
struct CheckedRule {
    spec: FixtureBlobRule,
    allow: GlobSet,
}

#[derive(Debug)]
struct FixtureBlobPolicy {
    rules: Vec<CheckedRule>,
}

impl FixtureBlobPolicy {
    // An exception narrows only the rule that declares it.
    fn applicable<'a>(&'a self, path: &'a Path) -> impl Iterator<Item = &'a FixtureBlobRule> {
        self.rules
            .iter()
            .filter(move |rule| !rule.allow.is_match(path))
            .map(|rule| &rule.spec)
    }
}

fn load_checked_policy(path: &Path) -> Result<ProofPolicy> {
    let policy = load_policy(path)?;
    let violations = validate_policy(&policy);
    if !violations.is_empty() {
        for violation in &violations {
            eprintln!("::error file={}::{}", path.display(), violation.message);
        }
        bail!(
            "proof policy is invalid; run `cargo xtask proof-policy --check` before fixture-blobs-check"
        );
    }
    Ok(policy)
}

fn fixture_blob_policy(policy: &ProofPolicy) -> Result<FixtureBlobPolicy> {
    if policy.forbid.fixture_blob.is_empty() {
        bail!("proof policy must include at least one forbid.fixture_blob rule");
    }

    let mut rules = Vec::with_capacity(policy.forbid.fixture_blob.len());
    for spec in &policy.forbid.fixture_blob {
        let mut builder = GlobSetBuilder::new();
        for pattern in &spec.allow {
            builder.add(
                Glob::new(pattern)
                    .with_context(|| format!("invalid fixture blob allow glob `{pattern}`"))?,
            );
        }
        rules.push(CheckedRule {
            spec: spec.clone(),
            allow: builder
                .build()
                .context("failed to build fixture blob allowlist")?,
        });
    }
    Ok(FixtureBlobPolicy { rules })
}

fn forbidden_extension(rule: &FixtureBlobRule, path: impl AsRef<Path>) -> Option<String> {
    let extension = path.as_ref().extension()?.to_str()?;
    rule.extensions
        .iter()
        .any(|forbidden| forbidden.eq_ignore_ascii_case(extension))
        .then(|| extension.to_ascii_lowercase())
}

const BLOCK: usize = 64 * 1024;

/// A match may straddle two reads, including in the middle of a Unicode scalar.
/// Keep enough original bytes to find it. The first marker in policy order
/// wins, even if it occurs later in the file than a lower priority marker.
fn scan_markers<'a>(
    mut reader: impl std::io::Read,
    mut markers: &[&'a str],
) -> std::io::Result<Option<&'a str>> {
    use std::io::Read;

    let Some(longest) = markers.iter().map(|marker| marker.len()).max() else {
        return Ok(None);
    };
    let overlap = longest.saturating_sub(1);
    let mut bytes = Vec::new();
    let mut found = None;
    loop {
        if reader.by_ref().take(BLOCK as u64).read_to_end(&mut bytes)? == 0 {
            return Ok(found);
        }
        // Inspect valid runs directly. A malformed byte must never turn into
        // a synthetic match for a marker containing the replacement character.
        for chunk in bytes.utf8_chunks() {
            let text = chunk.valid();
            if text.is_empty() {
                continue;
            }
            if let Some(index) = markers.iter().position(|&m| text.contains(m)) {
                let (earlier, matched) = markers.split_at(index);
                found = matched.first().copied();
                if earlier.is_empty() {
                    return Ok(found);
                }
                markers = earlier;
            }
        }
        let consumed = bytes.len().saturating_sub(overlap);
        bytes.drain(..consumed);
    }
}

enum Entry {
    Regular(fs::File),
    Link(Vec<u8>),
    Directory,
}

fn require_regular(file: fs::File) -> std::io::Result<Entry> {
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("expected a regular file"));
    }
    Ok(Entry::Regular(file))
}

// Git records the link text. Never read a link target or follow a directory
// that has replaced a tracked path's parent in the working tree.
#[cfg(unix)]
fn inspect_entry(root: &Path, path: &Path) -> std::io::Result<Entry> {
    use rustix::fs::{AtFlags, FileType, Mode, OFlags, open, openat, readlinkat, statat};

    let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOFOLLOW;
    let directory = flags | OFlags::DIRECTORY;
    let mut parent = open(root, directory, Mode::empty())?;
    let mut components = path.iter();
    let name = components
        .next_back()
        .ok_or_else(|| std::io::Error::other("empty tracked path"))?;
    for part in components {
        parent = openat(&parent, part, directory, Mode::empty())?;
    }
    let stat = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    match FileType::from_raw_mode(stat.st_mode) {
        FileType::Directory => Ok(Entry::Directory),
        FileType::Symlink => {
            let target = readlinkat(&parent, name, Vec::new())?;
            Ok(Entry::Link(target.into_bytes()))
        }
        FileType::RegularFile => {
            let file = openat(&parent, name, flags, Mode::empty())?;
            require_regular(file.into())
        }
        _ => Err(std::io::Error::other("unsupported tracked entry")),
    }
}

#[cfg(windows)]
fn inspect_entry(root: &Path, path: &Path) -> std::io::Result<Entry> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE,
    };

    // Keep each parent open without delete sharing until the leaf is open.
    let mut held = Vec::new();
    let mut cursor = root.to_owned();
    let mut components = path.iter();
    let name = components
        .next_back()
        .ok_or_else(|| std::io::Error::other("empty tracked path"))?;
    for part in components {
        cursor.push(part);
        let dir = fs::File::options()
            .access_mode(0)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&cursor)?;
        let meta = dir.metadata()?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(std::io::Error::other("unexpected tracked path parent"));
        }
        held.push(dir);
    }
    cursor.push(name);
    let meta = fs::symlink_metadata(&cursor)?;
    if meta.is_symlink() {
        let target = fs::read_link(&cursor)?;
        return Ok(Entry::Link(target.as_os_str().as_encoded_bytes().to_vec()));
    }
    if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::other("unexpected reparse point"));
    }
    if meta.is_dir() {
        return Ok(Entry::Directory);
    }
    let file = fs::File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(cursor)?;
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(std::io::Error::other("tracked file became a reparse point"));
    }
    require_regular(file)
}

#[cfg(not(any(unix, windows)))]
fn inspect_entry(_root: &Path, _path: &Path) -> std::io::Result<Entry> {
    Err(std::io::Error::other("unsupported host for tracked paths"))
}

fn validate_tracked_path(path: &Path, windows: bool) -> Result<()> {
    // Git emits slash-separated names. A drive prefix inside a larger path
    // can reset PathBuf when that individual component is pushed on Windows.
    let bytes = path.as_os_str().as_encoded_bytes();
    if bytes.is_empty() || windows && (bytes.contains(&b':') || bytes.contains(&b'\\')) {
        bail!("invalid tracked path");
    }
    if !path
        .components()
        .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        bail!("expected a repository-relative tracked path");
    }
    Ok(())
}

fn evaluate_candidate(
    policy: &FixtureBlobPolicy,
    repo_root: &Path,
    rel_path: impl AsRef<Path>,
) -> Result<Option<Violation>> {
    let path = rel_path.as_ref();
    validate_tracked_path(path, cfg!(windows))?;
    let mut rules = policy.applicable(path).peekable();
    if rules.peek().is_none() {
        return Ok(None);
    }

    let entry = match inspect_entry(repo_root, path) {
        Ok(Entry::Directory) => return Ok(None),
        Ok(entry) => entry,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("inspect {}", display_path(path)));
        }
    };
    let mut markers = Vec::new();
    for rule in rules {
        if let Some(ext) = forbidden_extension(rule, path) {
            return Ok(Some(Violation {
                path: display_path(path),
                reason: format!(
                    "committed crypto fixture blob extension .{ext} is forbidden; generate fixtures at runtime or explicitly whitelist the path"
                ),
            }));
        }
        markers.extend(rule.markers.iter().map(String::as_str));
    }
    if markers.is_empty() {
        return Ok(None);
    }

    let marker = match entry {
        Entry::Link(target) => scan_markers(target.as_slice(), &markers),
        Entry::Regular(reader) => scan_markers(reader, &markers),
        Entry::Directory => return Ok(None),
    }
    .with_context(|| format!("scan {}", display_path(path)))?;
    Ok(marker.map(|value| Violation {
        path: display_path(path),
        reason: format!(
            "committed crypto fixture marker '{value}' is forbidden; generate fixtures at runtime or explicitly whitelist the path"
        ),
    }))
}

fn display_path(path: &Path) -> String {
    match path.to_str() {
        Some(value) if !value.chars().any(char::is_control) => value.to_owned(),
        _ => format!("{path:?}"),
    }
}

fn tracked_paths(bytes: &[u8]) -> Result<Vec<PathBuf>> {
    if !bytes.is_empty() && !bytes.ends_with(&[0]) {
        bail!("git ls-files returned an incomplete path");
    }
    let mut paths = Vec::new();
    for entry in bytes.split(|byte| *byte == 0).filter(|s| !s.is_empty()) {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            paths.push(PathBuf::from(std::ffi::OsStr::from_bytes(entry)));
        }
        #[cfg(not(unix))]
        paths.push(PathBuf::from(
            std::str::from_utf8(entry).context("tracked path is not UTF-8")?,
        ));
    }
    Ok(paths)
}

fn tracked_files() -> Result<Vec<PathBuf>> {
    let output = Command::new("git")
        .args(["ls-files", "-z"])
        .output()
        .context("failed to list tracked files with git ls-files")?;

    if !output.status.success() {
        bail!("git ls-files did not succeed");
    }

    tracked_paths(&output.stdout)
}

fn collect_violations(
    policy: &FixtureBlobPolicy,
    repo_root: &Path,
    tracked: &[impl AsRef<Path>],
) -> Result<Vec<Violation>> {
    let mut violations = Vec::new();

    for rel_path in tracked {
        if let Some(violation) = evaluate_candidate(policy, repo_root, rel_path)? {
            violations.push(violation);
        }
    }

    Ok(violations)
}

pub fn run(_args: FixtureBlobsCheckArgs) -> Result<()> {
    let repo_root = std::env::current_dir()?;
    let policy = load_checked_policy(&repo_root.join(PROOF_POLICY_PATH))?;
    let fixture_policy = fixture_blob_policy(&policy)?;
    let tracked = tracked_files()?;
    let violations = collect_violations(&fixture_policy, &repo_root, &tracked)?;

    if violations.is_empty() {
        println!(
            "No committed crypto fixture blobs found ({} policy rule(s))",
            fixture_policy.rules.len()
        );
        return Ok(());
    }

    eprintln!("Committed crypto fixture blobs detected:");
    for violation in &violations {
        eprintln!("  - {} ({})", violation.path, violation.reason);
        eprintln!("::error file={}::{}", violation.path, violation.reason);
    }

    bail!(
        "found {} committed crypto fixture blob(s); use deterministic runtime fixtures instead",
        violations.len()
    );
}

#[cfg(test)]
mod tests {
    use super::{
        collect_violations, evaluate_candidate, fixture_blob_policy, forbidden_extension,
        load_checked_policy,
    };
    use crate::proof::policy::parse_policy_str;
    use anyhow::Context;
    use std::fs;
    use std::path::PathBuf;
    use tempfile::tempdir;

    fn workspace_root() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("workspace root")
            .to_path_buf()
    }

    fn test_policy() -> super::FixtureBlobPolicy {
        let policy = parse_policy_str(
            r#"
schema = "tokmd.proof_policy.v1"

[[forbid.fixture_blob]]
name = "committed_crypto_fixture_blobs"
extensions = ["pem", "pk8"]
markers = ["BEGIN PRIVATE KEY"]
allow = [".claude/**", ".jules/**", "vendor/**", "xtask/src/tasks/fixture_blobs_check.rs"]
reason = "Crypto material should be generated at runtime or explicitly documented."
"#,
        )
        .expect("policy should parse");

        fixture_blob_policy(&policy).expect("fixture policy should build")
    }

    #[test]
    fn detects_forbidden_extension() -> anyhow::Result<()> {
        let policy = test_policy();
        let rule = &policy.rules.first().context("test rule")?.spec;

        assert_eq!(
            forbidden_extension(rule, "fixtures/key.pem"),
            Some("pem".into())
        );
        assert_eq!(
            forbidden_extension(rule, "fixtures/key.PK8"),
            Some("pk8".into())
        );
        assert_eq!(forbidden_extension(rule, "src/lib.rs"), None);
        Ok(())
    }

    #[test]
    fn skips_allowlisted_vendor_paths() {
        let policy = test_policy();
        let dir = tempdir().expect("tempdir");
        let vendor_file = dir.path().join("vendor").join("fixture.pem");
        fs::create_dir_all(vendor_file.parent().unwrap()).expect("vendor dir");
        fs::write(&vendor_file, "BEGIN PRIVATE KEY").expect("write");

        let violation =
            evaluate_candidate(&policy, dir.path(), "vendor/fixture.pem").expect("check");
        assert!(violation.is_none());
    }

    #[test]
    fn skips_allowlisted_jules_and_claude_paths() {
        let policy = test_policy();
        let dir = tempdir().expect("tempdir");

        for rel_path in [".jules/run/fixture.pem", ".claude/context/fixture.pem"] {
            let abs_path = dir.path().join(rel_path);
            fs::create_dir_all(abs_path.parent().unwrap()).expect("allowlist dir");
            fs::write(&abs_path, "BEGIN PRIVATE KEY").expect("write");

            let violation = evaluate_candidate(&policy, dir.path(), rel_path).expect("check");
            assert!(violation.is_none(), "{rel_path} should be allowlisted");
        }
    }

    #[test]
    fn detects_forbidden_marker_in_text_file() {
        let policy = test_policy();
        let dir = tempdir().expect("tempdir");
        let manifest = dir.path().join("docs").join("example.md");
        fs::create_dir_all(manifest.parent().unwrap()).expect("docs dir");
        fs::write(&manifest, "-----BEGIN PRIVATE KEY-----").expect("write");

        let violation = evaluate_candidate(&policy, dir.path(), "docs/example.md")
            .expect("check")
            .expect("violation");

        assert_eq!(violation.path, "docs/example.md");
        assert!(violation.reason.contains("BEGIN PRIVATE KEY"));
    }

    #[test]
    fn allows_checker_source_file() {
        let policy = test_policy();
        let dir = tempdir().expect("tempdir");

        let violation = evaluate_candidate(
            &policy,
            dir.path(),
            "xtask/src/tasks/fixture_blobs_check.rs",
        )
        .expect("check");

        assert!(violation.is_none());
    }

    #[test]
    fn collects_violations_across_multiple_paths() {
        let policy = test_policy();
        let dir = tempdir().expect("tempdir");
        let pem = dir.path().join("fixtures").join("bad.pem");
        let readme = dir.path().join("README.md");
        fs::create_dir_all(pem.parent().unwrap()).expect("fixtures dir");
        fs::write(&pem, "ignored due to extension").expect("write pem");
        fs::write(&readme, "no secrets here").expect("write readme");

        let tracked = vec!["fixtures/bad.pem".to_string(), "README.md".to_string()];
        let violations = collect_violations(&policy, dir.path(), &tracked).expect("collect");

        assert_eq!(violations.len(), 1);
        assert_eq!(violations[0].path, "fixtures/bad.pem");
    }

    #[test]
    fn repo_policy_loads_fixture_blob_rule() {
        let policy = load_checked_policy(&workspace_root().join("ci/proof.toml"))
            .expect("repo proof policy should load");
        let fixture_policy =
            fixture_blob_policy(&policy).expect("repo fixture policy should build");

        assert!(fixture_policy.rules.iter().any(|checked| {
            let rule = &checked.spec;
            rule.name == "committed_crypto_fixture_blobs"
                && rule.extensions.iter().any(|extension| extension == "pem")
                && rule
                    .markers
                    .iter()
                    .any(|marker| marker == "BEGIN PRIVATE KEY")
        }));
    }

    #[test]
    fn missing_policy_is_reported() {
        let dir = tempdir().expect("tempdir");
        let err = load_checked_policy(&dir.path().join("missing.toml"))
            .expect_err("missing policy should fail");

        assert!(err.to_string().contains("failed to read"));
    }

    #[test]
    fn malformed_policy_is_reported() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("proof.toml");
        fs::write(&path, "schema = [").expect("write malformed policy");

        let err = load_checked_policy(&path).expect_err("malformed policy should fail");

        assert!(err.to_string().contains("failed to parse"));
    }

    #[test]
    fn each_exception_applies_only_to_its_own_rule() -> anyhow::Result<()> {
        let parsed = parse_policy_str(
            r#"
schema = "tokmd.proof_policy.v1"

[[forbid.fixture_blob]]
name = "one"
extensions = ["one"]
markers = ["alpha"]
allow = ["first/**", "both/**"]
reason = "Test the first exception."

[[forbid.fixture_blob]]
name = "two"
extensions = ["two"]
markers = ["beta"]
allow = ["second/**", "both/**"]
reason = "Test the second exception."
"#,
        )?;
        let policy = fixture_blob_policy(&parsed)?;
        let dir = tempdir()?;
        for folder in ["first", "second", "both", "neither"] {
            fs::create_dir(dir.path().join(folder))?;
        }
        for (path, contents, expected) in [
            ("first/ok.one", "alpha", None),
            ("second/ok.two", "beta", None),
            ("both/ok.one", "alpha beta", None),
            ("first/bad.TwO", "alpha", Some(".two")),
            ("second/bad.one", "beta", Some(".one")),
            ("first/marker.one", "alpha beta", Some("beta")),
            ("second/marker.two", "alpha beta", Some("alpha")),
            ("neither/bad.one", "beta", Some(".one")),
            ("neither/mixed", "beta alpha", Some("alpha")),
        ] {
            fs::write(dir.path().join(path), contents)?;
            let result = evaluate_candidate(&policy, dir.path(), path)?;
            match expected {
                Some(why) => assert!(
                    result.is_some_and(|v| v.path == path && v.reason.contains(why)),
                    "{path}"
                ),
                None => assert!(result.is_none(), "{path}"),
            }
        }
        Ok(())
    }

    #[test]
    fn checker_source_exemption_is_exact_even_with_a_marker() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let policy = test_policy();
        fs::create_dir_all(dir.path().join("xtask/src/tasks"))?;
        for suffix in ["", ".copy"] {
            let path = format!("xtask/src/tasks/fixture_blobs_check.rs{suffix}");
            fs::write(dir.path().join(&path), "BEGIN PRIVATE KEY")?;
            let result = evaluate_candidate(&policy, dir.path(), &path)?;
            assert_eq!(result.is_none(), suffix.is_empty());
        }
        Ok(())
    }

    #[test]
    fn policy_construction_requires_a_rule_and_a_valid_glob() -> anyhow::Result<()> {
        let empty = parse_policy_str(r#"schema = "tokmd.proof_policy.v1""#)?;
        let error = fixture_blob_policy(&empty).err().context("empty policy")?;
        assert!(error.to_string().contains("at least one"));

        let malformed = parse_policy_str(
            r#"
schema = "tokmd.proof_policy.v1"
[[forbid.fixture_blob]]
name = "bad"
extensions = ["one"]
allow = ["[invalid"]
reason = "A malformed exception must stop the checker."
"#,
        )?;
        let error = fixture_blob_policy(&malformed).err().context("bad glob")?;
        assert!(
            error
                .to_string()
                .contains("invalid fixture blob allow glob")
        );
        Ok(())
    }

    #[test]
    fn tracked_names_keep_control_characters_and_require_complete_records() -> anyhow::Result<()> {
        let paths = super::tracked_paths(b"a\nb\0dir/with space\0")?;
        let [line, spaced] = paths.as_slice() else {
            anyhow::bail!("wrong number of paths");
        };
        assert_eq!(line, &PathBuf::from("a\nb"));
        assert_eq!(spaced, &PathBuf::from("dir/with space"));
        assert!(!super::display_path(line).contains('\n'));
        assert!(super::tracked_paths(b"partial").is_err());
        assert!(super::tracked_paths(b"")?.is_empty());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn tracked_path_parser_preserves_unix_bytes() -> anyhow::Result<()> {
        use std::os::unix::ffi::OsStrExt;

        let paths = super::tracked_paths(b"a-\xff.dat\0")?;
        let [path] = paths.as_slice() else {
            anyhow::bail!("missing native path");
        };
        assert_eq!(path.as_os_str().as_bytes(), b"a-\xff.dat");
        Ok(())
    }

    #[cfg(all(unix, not(target_vendor = "apple")))]
    #[test]
    fn non_utf8_tracked_file_cannot_be_redirected_to_a_namesake() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let policy = test_policy();
        let paths = super::tracked_paths(b"a-\xff.dat\0")?;
        let [path] = paths.as_slice() else {
            anyhow::bail!("missing native path");
        };
        fs::write(dir.path().join(path), b"\xffBEGIN PRIVATE KEY")?;
        fs::write(dir.path().join("a-\u{fffd}.dat"), "plain")?;
        let violations = collect_violations(&policy, dir.path(), &paths)?;
        let [violation] = violations.as_slice() else {
            anyhow::bail!("expected exactly one violation");
        };
        assert_ne!(violation.path, "a-\u{fffd}.dat");
        assert!(violation.reason.contains("BEGIN PRIVATE KEY"));
        Ok(())
    }

    #[test]
    fn streaming_checks_boundaries_priority_and_invalid_bytes() -> anyhow::Result<()> {
        use super::{BLOCK, scan_markers};

        let primary = "δ-first";
        for offset in 1..primary.len() {
            let mut bytes = b"later".to_vec();
            bytes.resize(BLOCK - offset, 0xff);
            bytes.extend_from_slice(primary.as_bytes());
            let result = scan_markers(bytes.as_slice(), &[primary, "later"])?;
            assert_eq!(result, Some(primary), "boundary {offset}");
        }
        let mut data = vec![b'x'; BLOCK * 2];
        data.extend_from_slice(b"later");
        let later = scan_markers(data.as_slice(), &[primary, "later"])?;
        assert_eq!(later, Some("later"));
        assert_eq!(scan_markers(b"\xff".as_slice(), &["\u{fffd}"])?, None);
        assert_eq!(scan_markers(b"x".as_slice(), &[])?, None);
        assert_eq!(scan_markers(std::io::empty(), &[primary])?, None);
        Ok(())
    }

    #[test]
    fn marker_read_failure_is_not_a_clean_result() {
        struct Broken;
        impl std::io::Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("injected read failure"))
            }
        }
        assert!(super::scan_markers(Broken, &["needle"]).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn symlink_checks_link_text_without_reading_the_target() -> anyhow::Result<()> {
        use std::os::unix::fs::symlink;

        let dir = tempdir()?;
        let policy = test_policy();
        fs::write(dir.path().join("source"), "BEGIN PRIVATE KEY")?;
        symlink("source", dir.path().join("link"))?;
        symlink("BEGIN PRIVATE KEY", dir.path().join("dangling"))?;
        assert!(evaluate_candidate(&policy, dir.path(), "link")?.is_none());
        assert!(evaluate_candidate(&policy, dir.path(), "dangling")?.is_some());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn refuses_linked_parents_without_reading_an_external_file() -> anyhow::Result<()> {
        use std::os::unix::fs::symlink;

        let root = tempdir()?;
        let external = tempdir()?;
        fs::write(external.path().join("case.dat"), "plain")?;
        fs::create_dir(root.path().join("nested"))?;
        symlink(external.path(), root.path().join("nested/sub"))?;
        let policy = test_policy();
        let result = evaluate_candidate(&policy, root.path(), "nested/sub/case.dat");
        assert!(result.is_err());
        Ok(())
    }

    #[test]
    fn refuses_paths_outside_the_worktree() -> anyhow::Result<()> {
        let dir = tempdir()?;
        let policy = test_policy();
        for path in ["../foreign", "local/../../foreign", "/foreign"] {
            assert!(evaluate_candidate(&policy, dir.path(), path).is_err());
        }
        Ok(())
    }

    #[test]
    fn windows_tracked_names_reject_embedded_prefixes_before_joining() -> anyhow::Result<()> {
        use super::validate_tracked_path;
        use std::path::Path;

        validate_tracked_path(Path::new("nested/ordinary.txt"), true)?;
        for name in [
            "nested/C:../foreign",
            "nested/D:leaf",
            "nested/file:stream",
            r"nested\file",
        ] {
            assert!(validate_tracked_path(Path::new(name), true).is_err());
            #[cfg(unix)]
            validate_tracked_path(Path::new(name), false)?;
        }
        Ok(())
    }
}
