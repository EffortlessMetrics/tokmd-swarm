//! Read-only historical import and explicit Changie batch previews.

mod release;

use super::{FRAGMENT_DIRECTORY, repository_root, validate_fragment};
use crate::{cli::ChangelogCheckArgs, tasks::dates};
use anyhow::{Context, Result, ensure};
use semver::Version;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::process::Command;

const PIN: &str = "1.25.1";
const BASELINE: &str = "1.15.0.md";
const COMPARE: &str = "https://github.com/EffortlessMetrics/tokmd/compare";
// BLAKE3 identifies the reviewed import and renderer contract after LF normalization.
// Only the Unreleased comparison target advances independently of historical text.
const HISTORY: &str = "ca1fd54ebdee7b9432bb7438b4c4d4979c6206c7f8948e113439fe2a3843eabc";
const CONFIG: &str = "f0f1954a486bfae37aabb4db165497fda74b7e50d003af66875351e7237504af";

/// Render a verified source checkout without invoking Changie or printing the body.
pub(crate) fn release_body(root: &Path, tag: &str) -> Result<String> {
    let staged = tempfile::tempdir().context("prepare disposable changelog copy")?;
    let (_, latest) = prepare(root, staged.path(), None)?;
    release::render(root, &latest, tag)
}

pub(crate) fn run(args: ChangelogCheckArgs) -> Result<()> {
    let root = repository_root()?;
    let staged = tempfile::tempdir().context("prepare disposable changelog copy")?;
    let (expected, latest) = prepare(&root, staged.path(), args.batch.as_deref())?;
    if args.verify_tool || args.batch.is_some() {
        let version = changie(staged.path(), &["--version"])?;
        ensure!(
            version.trim() == format!("changie version v{PIN}"),
            "install Changie {PIN} before verifying or previewing release notes"
        );
        let rendered = changie(staged.path(), &["merge", "--dry-run"])?;
        ensure!(
            rendered == expected,
            "pinned Changie output differs from CHANGELOG.md"
        );
    }
    if let Some(tag) = args.release_tag {
        print!("{}", release::render(&root, &latest, &tag)?);
    } else if let Some(version) = args.batch {
        let notes = changie(
            staged.path(),
            &["batch", &version, "--allow-no-changes=false", "--dry-run"],
        )?;
        let key = version_key(&version)?;
        check_batch(&notes, &key)?;
        ensure!(
            !notes
                .lines()
                .any(|line| line.trim_start().starts_with('[') && line.contains("]:")),
            "batch body introduces a comparison link"
        );
        println!("{notes}\n{}", comparison(&latest, &key));
    } else {
        println!("Changelog matches its version files and all unreleased fragments are valid.");
    }
    Ok(())
}

fn changie(root: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("changie")
        .current_dir(root)
        .args(args)
        .output()
        .with_context(|| format!("run installed Changie {PIN}"))?;
    ensure!(
        output.status.success(),
        "Changie failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(String::from_utf8(output.stdout)?.replace("\r\n", "\n"))
}

fn read(path: &Path) -> Result<String> {
    ensure!(
        fs::symlink_metadata(path)?.is_file(),
        "{} must be a regular file",
        path.display()
    );
    let bytes = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(bytes.replace("\r\n", "\n"))
}

fn version_key(value: &str) -> Result<Version> {
    let version =
        Version::parse(value).with_context(|| format!("invalid release version {value}"))?;
    ensure!(
        version.to_string() == value && version.build.is_empty() && version.pre.is_empty(),
        "use an explicit stable version such as 1.15.1"
    );
    Ok(version)
}

fn check_headings(text: &str) -> Result<()> {
    let mut seen = BTreeSet::new();
    for title in text.lines().filter_map(|s| s.strip_prefix("## [")) {
        let (key, suffix) = title
            .split_once(']')
            .context("malformed changelog heading")?;
        ensure!(seen.insert(key), "duplicate changelog heading {key}");
        if key != "Unreleased" {
            version_key(key)?;
            dates::parse_date(
                suffix
                    .strip_prefix(" - ")
                    .context("missing changelog date")?,
            )?;
        }
    }
    Ok(())
}

fn comparison(previous: &Version, version: &Version) -> String {
    format!("[{version}]: {COMPARE}/v{previous}...v{version}")
}

fn is_release_heading(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("##")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
}

// A definition in a new version appears before the historical links. Catch
// duplicate labels across the entire document before comparing destinations.
fn references(text: &str) -> Result<BTreeMap<String, &str>> {
    let mut links = BTreeMap::new();
    for line in text.lines() {
        if let Some((label, _)) = line
            .trim_start()
            .strip_prefix('[')
            .and_then(|rest| rest.split_once("]:"))
        {
            let normalized = label
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase();
            ensure!(
                links.insert(normalized, line).is_none(),
                "duplicate changelog reference [{label}]"
            );
        }
    }
    Ok(links)
}

// Match the same nested list and quote markers in fragment validation
// and release copy. Allow an ordered marker by itself to be empty.
fn note_body(line: &str) -> &str {
    let mut body = line.trim();
    while !body.is_empty() {
        if let Some(rest) = body.strip_prefix('>') {
            body = rest.trim_start();
            continue;
        }
        let digits = body.trim_start_matches(|c: char| c.is_ascii_digit());
        let rest = if digits.len() < body.len() {
            digits.strip_prefix(['.', ')'])
        } else {
            body.strip_prefix(['-', '+', '*'])
        };
        if let Some(rest) = rest.filter(|rest| {
            rest.starts_with([' ', '\t']) || (rest.is_empty() && digits.len() < body.len())
        }) {
            body = rest.trim_start();
        } else {
            break;
        }
    }
    body
}

// Changie inserts the decoded body after "- " without Markdown escaping.
// Keep inline links, code and wrapped prose. Look through list and quote
// markers because a nested definition can shadow a historical heading.
pub(super) fn validate_note(text: &str) -> Result<()> {
    for line in text.split(['\r', '\n']) {
        let body = note_body(line);
        if body.is_empty() {
            continue;
        }
        let heading = body.trim_start_matches('#');
        let underline = body.bytes().all(|c| c == b'-') || body.bytes().all(|c| c == b'=');
        let atx =
            heading.len() != body.len() && (heading.is_empty() || heading.starts_with([' ', '\t']));
        ensure!(
            !body.contains("]:")
                && !underline
                && !atx
                && !body.starts_with("```")
                && !body.starts_with("~~~")
                && !body.starts_with('<')
                && !body.contains("<!--"),
            "use inline text and links in release notes; headings, definitions, code fences and HTML blocks can change the release history"
        );
    }
    Ok(())
}

fn check_batch(notes: &str, version: &Version) -> Result<()> {
    ensure!(
        notes.starts_with(&format!("## [{version}] - "))
            && notes
                .lines()
                .filter(|line| is_release_heading(line))
                .count()
                == 1
            && notes
                .lines()
                .filter_map(|line| line.strip_prefix("- "))
                .any(|body| !body.trim().is_empty()),
        "empty, combined or misidentified batch {version}"
    );
    let definition = format!("[{version}]: ");
    for line in notes.lines().skip(1) {
        // Only the version's own standalone comparison link is allowed.
        // Its exact target is checked once the preceding version is known.
        if !line.starts_with(&definition) && !line.starts_with("### ") && !line.starts_with("#### ")
        {
            validate_note(line)?;
        }
    }
    check_headings(notes)
}

fn prepare(root: &Path, dest: &Path, batch: Option<&str>) -> Result<(String, Version)> {
    let config = read(&root.join(".changie.yaml"))?;
    ensure!(
        read(&root.join(".changie-version"))?.trim() == PIN
            && blake3::hash(config.as_bytes()).to_hex().as_str() == CONFIG,
        "Changie pin or renderer configuration differs from the reviewed contract"
    );
    fs::write(dest.join(".changie.yaml"), config)?;
    let canonical = root.canonicalize()?;
    for dir in [".changes", FRAGMENT_DIRECTORY] {
        let path = root.join(dir);
        ensure!(
            fs::symlink_metadata(&path)?.is_dir() && path.canonicalize()? == canonical.join(dir),
            "{dir} must be a real directory"
        );
        fs::create_dir(dest.join(dir))?;
    }
    let mut fragments = 0;
    for entry in fs::read_dir(root.join(FRAGMENT_DIRECTORY))? {
        let entry = entry?;
        let filename = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("non-UTF-8 fragment name"))?;
        ensure!(!filename.contains('\\'), "invalid fragment name {filename}");
        let content = read(&entry.path())?;
        if filename == ".gitkeep" {
            ensure!(content.is_empty(), "unexpected text in .gitkeep");
            continue;
        }
        let relative = format!("{FRAGMENT_DIRECTORY}/{filename}");
        validate_fragment(&relative, &content)?;
        fs::write(dest.join(relative), content)?;
        fragments += 1;
    }
    let mut versions = BTreeMap::new();
    let mut baseline = false;
    for entry in fs::read_dir(root.join(".changes"))? {
        let entry = entry?;
        let filename = entry
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("non-UTF-8 version filename"))?;
        if matches!(filename.as_str(), "header.tpl.md" | "unreleased") {
            continue;
        }
        let key = filename
            .strip_suffix(".md")
            .context("unexpected file in .changes")?;
        let version = version_key(key)?;
        let text = read(&entry.path())?;
        ensure!(
            text.starts_with(&format!("## [{key}] - ")) && text.ends_with('\n'),
            "version heading or line ending differs in {filename}"
        );
        if filename == BASELINE {
            let immutable = text
                .split_inclusive('\n')
                .filter(|line| !line.starts_with("[Unreleased]:"))
                .collect::<String>();
            ensure!(
                blake3::hash(immutable.as_bytes()).to_hex().as_str() == HISTORY,
                "historical changelog import changed"
            );
            baseline = true;
        } else {
            ensure!(
                version > Version::new(1, 15, 0),
                "version {version} must follow the historical import"
            );
            check_batch(&text, &version)?;
        }
        fs::write(dest.join(".changes").join(filename), &text)?;
        ensure!(
            versions.insert(version, text).is_none(),
            "duplicate changelog version"
        );
    }
    ensure!(baseline, "missing historical changelog import");
    let latest = versions.keys().next_back().context("no versions")?;
    if let Some(version) = batch {
        ensure!(fragments > 0, "cannot batch without unreleased fragments");
        ensure!(
            version_key(version)? > *latest,
            "new version must follow {latest}"
        );
    }
    let header = read(&root.join(".changes/header.tpl.md"))?;
    ensure!(
        header
            .lines()
            .filter(|line| is_release_heading(line))
            .eq(["## [Unreleased]"]),
        "missing or duplicate Unreleased section"
    );
    for line in header.lines() {
        if !matches!(line, "# Changelog" | "## [Unreleased]") {
            validate_note(line)?;
        }
    }
    fs::write(dest.join(".changes/header.tpl.md"), &header)?;
    let mut expected = header;
    for text in versions.values().rev() {
        expected.push('\n');
        expected.push_str(text);
    }
    check_headings(&expected)?;
    let links = references(&expected)?;
    let link = format!("[Unreleased]: {COMPARE}/v{latest}...main");
    ensure!(
        links.get("unreleased").copied() == Some(link.as_str()),
        "stale Unreleased comparison link"
    );
    ensure!(
        read(&root.join("CHANGELOG.md"))? == expected,
        "CHANGELOG.md differs from the reviewed header and version files"
    );
    for (previous, version) in versions.keys().zip(versions.keys().skip(1)) {
        let key = version.to_string();
        let target = comparison(previous, version);
        ensure!(
            links.get(&key).copied() == Some(target.as_str()),
            "missing, duplicate or stale comparison link for {version}"
        );
    }
    Ok((expected, latest.clone()))
}

/// Permit a release-only commit to consume its final notes. Build the input
/// from the selected index so an unstaged repair cannot mask staged drift.
pub(super) fn verify_consumed(root: &Path, paths: &[String]) -> Result<()> {
    use super::{fragment_fields, is_fragment, read_index_file, run_git};

    let added = run_git(
        root,
        [
            "diff",
            "--cached",
            "--no-renames",
            "--diff-filter=A",
            "--name-only",
            "-z",
            "--",
            ".changes",
        ],
    )?;
    ensure!(added.status.success(), "cannot inspect staged batch");
    let batch = std::str::from_utf8(&added.stdout)?
        .strip_suffix('\0')
        .context("expected one new changelog version file")?;
    let key = batch
        .strip_prefix(".changes/")
        .and_then(|name| name.strip_suffix(".md"))
        .context("expected a new .changes/VERSION.md")?;
    let version = version_key(key)?;
    ensure!(
        paths.iter().all(|path| matches!(
            path.as_str(),
            "CHANGELOG.md" | ".changes/header.tpl.md" | ".changes/1.15.0.md"
        ) || path == batch
            || is_fragment(path)),
        "stage only the reviewed changelog batch when consuming fragments"
    );

    let snapshot = tempfile::tempdir()?;
    let input = snapshot.path();
    fs::create_dir_all(input.join(FRAGMENT_DIRECTORY))?;
    let files = run_git(
        root,
        [
            "ls-files",
            "--cached",
            "-z",
            "--",
            ".changes",
            ".changie.yaml",
            ".changie-version",
            "CHANGELOG.md",
        ],
    )?;
    ensure!(files.status.success(), "cannot list staged changelog files");
    for path in std::str::from_utf8(&files.stdout)?.split_terminator('\0') {
        if !matches!(
            path,
            ".changie.yaml"
                | ".changie-version"
                | "CHANGELOG.md"
                | ".changes/header.tpl.md"
                | ".changes/unreleased/.gitkeep"
        ) {
            let key = path
                .strip_prefix(".changes/")
                .and_then(|name| name.strip_suffix(".md"))
                .context("batch must consume all pending fragments")?;
            version_key(key)?;
        }
        fs::write(
            input.join(path),
            read_index_file(root, path)?.context("missing staged input")?,
        )?;
    }
    let rendered = tempfile::tempdir()?;
    let (_, latest) = prepare(input, rendered.path(), None)?;
    ensure!(version == latest, "staged batch must be the newest release");
    let notes = read(&input.join(batch))?;
    let mut bullets = Vec::new();
    for path in paths.iter().filter(|path| is_fragment(path)) {
        let previous = run_git(root, ["cat-file", "blob", &format!("HEAD:{path}")])?;
        ensure!(
            previous.status.success(),
            "cannot read consumed fragment {path}"
        );
        let content = std::str::from_utf8(&previous.stdout)?;
        validate_fragment(path, content)?;
        let fields = fragment_fields(content)?;
        let body = fields.get("body").context("missing body")?;
        let bullet = format!("\n- {}\n", body.replace("\r\n", "\n"));
        bullets.push((path.as_str(), bullet));
    }
    check_bullets(&notes, bullets)
}

fn check_bullets(notes: &str, mut bullets: Vec<(&str, String)>) -> Result<()> {
    // A shorter body can also be the first line of a longer one. Match longer
    // bodies first, without introducing new matches by editing the document.
    bullets.sort_by_key(|(_, bullet)| std::cmp::Reverse(bullet.len()));
    let mut used: Vec<std::ops::Range<usize>> = Vec::new();
    for (path, bullet) in bullets {
        let matched = notes
            .match_indices("\n- ")
            .filter_map(|(offset, _)| {
                let tail = notes.get(offset..)?;
                if !tail.starts_with(&bullet) {
                    return None;
                }
                // Adjacent bullets share a single line ending.
                Some(offset + 1..offset + bullet.len())
            })
            .find(|range| {
                used.iter()
                    .all(|prior| prior.end <= range.start || range.end <= prior.start)
            })
            .with_context(|| format!("batch does not include the body of {path}"))?;
        used.push(matched);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn sample() -> Result<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        let here = root.path();
        fs::create_dir_all(here.join(FRAGMENT_DIRECTORY))?;
        for relative in [
            ".changie.yaml",
            ".changie-version",
            ".changes/header.tpl.md",
            ".changes/1.15.0.md",
        ] {
            fs::copy(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join(relative),
                here.join(relative),
            )?;
        }
        // Keep this fixture at the import boundary after future batches.
        let file = here.join(".changes/1.15.0.md");
        let original = read(&file)?;
        let reference = original
            .lines()
            .find(|l| l.starts_with("[Unreleased]:"))
            .context("missing comparison link")?;
        let history = original.replace(
            reference,
            "[Unreleased]: https://github.com/EffortlessMetrics/tokmd/compare/v1.15.0...main",
        );
        fs::write(file, &history)?;
        fs::write(
            here.join("CHANGELOG.md"),
            format!("{}\n{history}", read(&here.join(".changes/header.tpl.md"))?),
        )?;
        Ok(root)
    }

    #[test]
    fn checked_in_release_history_is_current() -> Result<()> {
        preview(&Path::new(env!("CARGO_MANIFEST_DIR")).join(".."), None)?;
        Ok(())
    }

    fn retained_release_notes(root: &Path) -> Result<String> {
        let changelog = preview(root, None)?;
        let header = read(&root.join(".changes/header.tpl.md"))?;
        // Batching clears Unreleased. Only version files and decoded fragment
        // bodies can carry schema assignments into the next changelog.
        let mut retained = changelog
            .strip_prefix(&header)
            .context("missing changelog header")?
            .to_owned();
        for entry in fs::read_dir(root.join(FRAGMENT_DIRECTORY))? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "yaml") {
                let content = read(&path)?;
                let fields = super::super::fragment_fields(&content)?;
                retained.push('\n');
                retained.push_str(fields.get("body").context("missing body")?);
            }
        }
        Ok(retained)
    }

    fn has_assignment(notes: &str, assignment: &str) -> bool {
        let identifier = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
        notes.match_indices(assignment).any(|(pos, text)| {
            notes
                .get(..pos)
                .is_some_and(|before| !before.ends_with(identifier))
                && notes
                    .get(pos + text.len()..)
                    .is_some_and(|after| !after.starts_with(identifier))
        })
    }

    #[test]
    fn extended_schema_versions_survive_batching() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let retained = retained_release_notes(&root)?;
        // Mirror docs_schema_w72 without relying on how Unreleased is worded.
        for name in [
            "COCKPIT_SCHEMA_VERSION",
            "CONTEXT_SCHEMA_VERSION",
            "CONTEXT_BUNDLE_SCHEMA_VERSION",
            "HANDOFF_SCHEMA_VERSION",
            "TOOL_SCHEMA_VERSION",
        ] {
            let version = crate::tasks::bump::current_schema_version(&root, name)?;
            let assignment = format!("{name} = {version}");
            ensure!(
                has_assignment(&retained, &assignment),
                "the next changelog would omit {assignment}, add it to a release fragment"
            );
        }
        Ok(())
    }

    #[test]
    fn schema_retention_uses_bodies_and_ignores_header_formatting() -> Result<()> {
        let source = sample()?;
        let root = source.path();
        let header = root.join(".changes/header.tpl.md");
        let history = read(&root.join(".changes/1.15.0.md"))?;
        let text = "## [Unreleased]\n\n- DEMO_SCHEMA_VERSION = 2\n- `FUTURE_SCHEMA_VERSION = 3`\n";
        fs::write(header, text)?;
        fs::write(root.join("CHANGELOG.md"), format!("{text}\n{history}"))?;

        let note = root.join(FRAGMENT_DIRECTORY).join("client.yaml");
        let assignment = "DEMO_SCHEMA_VERSION = 2";
        for (body, expected) in [
            ("DEMO_SCHEMA_VERSION = 20", false),
            ("OTHER_DEMO_SCHEMA_VERSION = 2", false),
            (assignment, true),
        ] {
            fs::write(
                &note,
                format!("component: CLI\nkind: documentation\nbody: {body}\n"),
            )?;
            let retained = retained_release_notes(root)?;
            ensure!(has_assignment(&retained, assignment) == expected);
            ensure!(!retained.contains("FUTURE_SCHEMA_VERSION"));
        }
        Ok(())
    }

    fn preview(root: &Path, version: Option<&str>) -> Result<String> {
        let temp = tempfile::tempdir()?;
        prepare(root, temp.path(), version).map(|(text, _)| text)
    }

    #[test]
    fn history_round_trips_and_drift_fails() -> Result<()> {
        let source = sample()?;
        let root = source.path();
        let first = preview(root, None)?;
        for relative in [
            ".changie.yaml",
            ".changes/header.tpl.md",
            ".changes/1.15.0.md",
            "CHANGELOG.md",
        ] {
            let path = root.join(relative);
            fs::write(&path, read(&path)?.replace('\n', "\r\n"))?;
        }
        ensure!(preview(root, None)? == first);
        ensure!(check_headings(&format!("{first}\n## [1.15.0] - 2026-08-04\n")).is_err());
        let history = root.join(".changes/1.15.0.md");
        fs::write(
            &history,
            read(&history)?.replace("Initial prototype release.", "Altered."),
        )?;
        fs::write(
            root.join("CHANGELOG.md"),
            first.replace("Initial prototype release.", "Altered."),
        )?;
        ensure!(preview(root, None).is_err());
        Ok(())
    }

    #[test]
    fn batch_is_read_only_and_requires_a_new_version_and_valid_fragments() -> Result<()> {
        let sample = sample()?;
        let root = sample.path();
        ensure!(preview(root, Some("1.15.1")).is_err());
        for component in super::super::COMPONENTS {
            for kind in super::super::KINDS {
                let path = root
                    .join(FRAGMENT_DIRECTORY)
                    .join(format!("{}-{kind}.yaml", component.replace('/', "-")));
                fs::write(
                    &path,
                    format!("component: {component}\r\nkind: {kind}\r\nbody: Example\r\n"),
                )?;
            }
        }
        for version in ["1.15.0", "1.14.0", "auto", "1.15.1-rc.1", "1.15.1+test"] {
            ensure!(preview(root, Some(version)).is_err());
        }
        preview(root, Some("1.15.1"))?;
        ensure!(fs::read_dir(root.join(FRAGMENT_DIRECTORY))?.count() == 48);
        ensure!(!root.join(".changes/1.15.1.md").exists());
        let bad = root.join(FRAGMENT_DIRECTORY).join("bad.yaml");
        fs::write(bad, "invalid")?;
        ensure!(preview(root, Some("1.15.1")).is_err());
        Ok(())
    }
    pub(super) fn install(root: &Path, version: &str, contents: &str) -> Result<()> {
        let file = root.join(".changes/1.15.0.md");
        let history = read(&file)?.replace("v1.15.0...main", &format!("v{version}...main"));
        fs::write(file, &history)?;
        fs::write(root.join(format!(".changes/{version}.md")), contents)?;
        fs::write(
            root.join("CHANGELOG.md"),
            format!(
                "{}\n{contents}\n{history}",
                read(&root.join(".changes/header.tpl.md"))?
            ),
        )?;
        Ok(())
    }

    #[test]
    fn reject_extra_headings_empty_notes_and_bad_links() -> Result<()> {
        let version = Version::new(1, 15, 1);
        let link = comparison(&Version::new(1, 15, 0), &version);
        let notes = "## [1.15.1] - 2026-08-05\n\n- Example\n";
        check_batch(notes, &version)?;
        for line in [
            "## [Unreleased]",
            "## [1.15.0] - 2026-08-04",
            "  ## Extras",
            "##\t[1.15.0] - 2026-08-04",
        ] {
            ensure!(check_batch(&format!("{notes}{line}\n"), &version).is_err());
        }
        ensure!(check_batch(&notes.replace("Example", "   "), &version).is_err());
        for wrong in [
            String::new(),
            link.replace("v1.15.0", "v1.14.0"),
            format!("{link}\n{link}"),
        ] {
            let source = sample()?;
            install(source.path(), "1.15.1", &format!("{notes}\n{wrong}\n"))?;
            ensure!(preview(source.path(), None).is_err());
        }
        let source = sample()?;
        install(
            source.path(),
            "1.14.1",
            &format!("{notes}\n{link}\n").replace("1.15.1", "1.14.1"),
        )?;
        let err = preview(source.path(), None).expect_err("historical additions must fail");
        ensure!(err.to_string().contains("historical import"));
        Ok(())
    }

    #[test]
    fn header_cannot_hide_a_second_release_heading() -> Result<()> {
        for heading in [
            "  ## [Unreleased]",
            "##\t[1.15.0] - 2026-08-04",
            "##   [Unreleased]",
        ] {
            let source = sample()?;
            let root = source.path();
            let header = root.join(".changes/header.tpl.md");
            let contents = format!("{}\n{heading}\n", read(&header)?);
            fs::write(header, &contents)?;
            let history = read(&root.join(".changes/1.15.0.md"))?;
            fs::write(root.join("CHANGELOG.md"), format!("{contents}\n{history}"))?;
            ensure!(preview(root, None).is_err(), "accepted header {heading:?}");
        }
        Ok(())
    }

    #[test]
    fn notes_cannot_redefine_or_hide_earlier_releases() -> Result<()> {
        let version = Version::new(1, 15, 1);
        for body in [
            "[1.15.0]: https://example.invalid",
            "> [UNRELEASED]: unsafe",
            "1. [1.14.0]: unsafe",
            "## [1.15.0] - 2026-08-04",
            "Example\n\n[1.15.0]\n-----",
            "Nested\n> 2) ~~~",
            "Open\n\n```rust",
            "Open\n\n<!-- hidden",
            "Open\n\n<pre>",
        ] {
            ensure!(validate_note(body).is_err(), "accepted body {body:?}");
            let text = format!("## [1.15.1] - 2026-08-05\n\n- {body}\n");
            ensure!(
                check_batch(&text, &version).is_err(),
                "accepted batch {body:?}"
            );
        }
        validate_note("Use [the guide](https://example.invalid/) with `cargo test`.\nSee #123.")?;
        validate_note("[1.15.0] shows the currently shipped behavior.")?;
        Ok(())
    }

    #[test]
    fn batches_cannot_shadow_historical_references() -> Result<()> {
        let notes = format!(
            "## [1.16.0] - 2026-08-05\n\n- Example\n\n[1.16.0]: {COMPARE}/v1.15.0...v1.16.0\n"
        );
        for label in ["[1.15.0]", "  [1.12.0]", "[ 1.15.0 ]", "[UNRELEASED]"] {
            let source = sample()?;
            let root = source.path();
            install(root, "1.16.0", &notes)?;
            preview(root, None)?;
            let shadowed = format!("{notes}{label}: {COMPARE}/v1.13.0...v1.15.0\n");
            install(root, "1.16.0", &shadowed)?;
            ensure!(preview(root, None).is_err(), "accepted duplicate {label}");
        }
        Ok(())
    }

    #[test]
    fn consumed_bodies_need_distinct_bullets_regardless_of_order() -> Result<()> {
        let notes = "## [1.15.1] - 2026-08-05\n- Summary\nMore details\n- Summary\n";
        let short = ("a", "\n- Summary\n".to_string());
        let long = ("b", "\n- Summary\nMore details\n".to_string());
        check_bullets(notes, vec![short.clone(), long.clone()])?;
        ensure!(check_bullets(notes, vec![long, short.clone(), short.clone()]).is_err());
        ensure!(check_bullets("\n- Summary\n", vec![short.clone(), short]).is_err());
        ensure!(references("  [Unreleased]: old")?.contains_key("unreleased"));
        Ok(())
    }

    #[test]
    fn consumed_notes_require_an_index_only_release_commit() -> Result<()> {
        use super::super::{run_git_checked as git, staged_paths, validate_staged};

        let source = sample()?;
        let root = source.path();
        let note = ".changes/unreleased/example.yaml";
        fs::write(
            root.join(note),
            "component: CLI\nkind: fixed\nbody: Example\n",
        )?;
        git(root, ["init", "--quiet"])?;
        git(root, ["config", "core.autocrlf", "false"])?;
        git(root, ["add", "."])?;
        git(
            root,
            [
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=.git/no-hooks",
                "commit",
                "-qm",
                "fixture",
            ],
        )?;
        fs::remove_file(root.join(note))?;
        let notes = format!(
            "## [1.15.1] - 2026-08-05\n\n- Example\n\n[1.15.1]: {COMPARE}/v1.15.0...v1.15.1\n"
        );
        install(root, "1.15.1", &notes.replace("Example", "Lost"))?;
        git(root, ["add", "-A"])?;
        install(root, "1.15.1", &notes)?;
        ensure!(validate_staged(root, &staged_paths(root)?).is_err());
        let sibling = ".changes/unreleased/other.yaml";
        fs::write(
            root.join(sibling),
            "component: CLI\nkind: fixed\nbody: Other\n",
        )?;
        git(root, ["add", sibling])?;
        ensure!(
            validate_staged(root, &staged_paths(root)?).is_err(),
            "a new sibling cannot conceal missing consumed notes"
        );
        fs::remove_file(root.join(sibling))?;
        git(root, ["add", "-A"])?;
        fs::write(root.join("CHANGELOG.md"), "unstaged drift")?;
        validate_staged(root, &staged_paths(root)?)?;
        fs::write(root.join("source.rs"), "fn main() {}")?;
        git(root, ["add", "source.rs"])?;
        ensure!(validate_staged(root, &staged_paths(root)?).is_err());
        Ok(())
    }
}
