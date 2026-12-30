use crate::cli::MutationSummaryArgs;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const SUMMARY_SCHEMA_VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct MutationSummary {
    schema_version: u8,
    commit: String,
    base_ref: String,
    status: String,
    scope: Vec<String>,
    survivors: Vec<Survivor>,
    killed: usize,
    timeout: usize,
    unviable: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Survivor {
    file: String,
    line: u64,
    mutation: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct MutationCounts {
    killed: usize,
    timeout: usize,
    unviable: usize,
    survivors: Vec<Survivor>,
    incomplete: bool,
    empty: bool,
}

impl MutationCounts {
    fn total(&self) -> usize {
        self.killed + self.timeout + self.unviable + self.survivors.len()
    }
}

pub fn run(args: MutationSummaryArgs) -> Result<()> {
    let root = workspace_root()?;
    let all_changed_files = read_lines(&root.join(&args.all_changed_files))?;
    let changed_files = read_lines(&root.join(&args.changed_files))?;
    let summary = mutation_summary(
        args.commit,
        args.base_ref,
        args.scope_exceeded,
        args.mutants_ran,
        all_changed_files,
        changed_files,
        &root.join(&args.mutants_dir),
    )?;

    write_json(&root.join(&args.json_output), &summary)?;

    if let Some(path) = &args.github_output {
        write_text(&root.join(path), &render_github_outputs(&summary))?;
    }

    println!(
        "mutation-summary: status={}, scope={}, survivors={}, killed={}, timeout={}, unviable={}",
        summary.status,
        summary.scope.len(),
        summary.survivors.len(),
        summary.killed,
        summary.timeout,
        summary.unviable
    );

    Ok(())
}

fn workspace_root() -> Result<PathBuf> {
    let output = Command::new("cargo")
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .output()
        .context("cargo metadata")?;
    if !output.status.success() {
        bail!(
            "cargo metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let value: Value = serde_json::from_slice(&output.stdout).context("parse cargo metadata")?;
    let root = value
        .get("workspace_root")
        .and_then(Value::as_str)
        .context("workspace_root missing from cargo metadata")?;
    Ok(PathBuf::from(root))
}

fn mutation_summary(
    commit: String,
    base_ref: String,
    scope_exceeded: bool,
    mutants_ran: bool,
    all_changed_files: Vec<String>,
    changed_files: Vec<String>,
    mutants_dir: &Path,
) -> Result<MutationSummary> {
    if scope_exceeded {
        return Ok(MutationSummary {
            schema_version: SUMMARY_SCHEMA_VERSION,
            commit,
            base_ref,
            status: "fail".to_string(),
            scope: all_changed_files,
            survivors: Vec::new(),
            killed: 0,
            timeout: 0,
            unviable: 0,
        });
    }

    if all_changed_files.is_empty() && changed_files.is_empty() {
        return Ok(MutationSummary {
            schema_version: SUMMARY_SCHEMA_VERSION,
            commit,
            base_ref,
            status: "skipped".to_string(),
            scope: Vec::new(),
            survivors: Vec::new(),
            killed: 0,
            timeout: 0,
            unviable: 0,
        });
    }

    if !mutants_ran {
        return Ok(MutationSummary {
            schema_version: SUMMARY_SCHEMA_VERSION,
            commit,
            base_ref,
            status: "skipped".to_string(),
            scope: Vec::new(),
            survivors: Vec::new(),
            killed: 0,
            timeout: 0,
            unviable: 0,
        });
    }

    let counts = collect_mutation_counts(mutants_dir, &changed_files)?;
    let status = if !counts.survivors.is_empty()
        || counts.timeout != 0
        || counts.incomplete
        || all_changed_files != changed_files
    {
        "fail"
    } else if counts.empty {
        "skipped"
    } else {
        "pass"
    };

    Ok(MutationSummary {
        schema_version: SUMMARY_SCHEMA_VERSION,
        commit,
        base_ref,
        status: status.to_string(),
        scope: changed_files,
        survivors: counts.survivors,
        killed: counts.killed,
        timeout: counts.timeout,
        unviable: counts.unviable,
    })
}

fn collect_mutation_counts(mutants_dir: &Path, selected: &[String]) -> Result<MutationCounts> {
    let dirs = mutants_output_dirs(mutants_dir)?;
    let mut counts = MutationCounts {
        incomplete: dirs.len() != selected.len() || dirs.is_empty(),
        ..MutationCounts::default()
    };
    let mut seen = BTreeSet::new();
    for dir in dirs {
        let report = read_report(&dir, selected, &mut seen)
            .with_context(|| format!("read mutation report {}", dir.display()))?;
        if dir.join("mutants.out").is_dir() {
            let exit = fs::read_to_string(dir.join("exit-code.txt"))
                .with_context(|| format!("missing tool exit status in {}", dir.display()))?;
            counts.incomplete |= exit.trim().parse::<u8>()? != 0;
        }
        counts.empty |= report.empty;
        counts.killed += report.killed;
        counts.timeout += report.timeout;
        counts.unviable += report.unviable;
        counts.survivors.extend(report.survivors);
    }
    Ok(counts)
}

// Each workflow invocation has a fresh --output parent. Keep reading the
// previously copied, flat mutants.out directories as well.
fn read_report(
    parent: &Path,
    selected: &[String],
    seen: &mut BTreeSet<String>,
) -> Result<MutationCounts> {
    let nested = parent.join("mutants.out");
    let dir = if nested.exists() || parent.join("exit-code.txt").exists() {
        // Native reports cannot downgrade to text or legacy JSON after
        // losing the inventory. Only the older flat layout may lack it.
        ensure!(
            nested.join("mutants.json").is_file() && !parent.join("deleted.txt").exists(),
            "missing or contradictory native inventory"
        );
        &nested
    } else {
        parent
    };
    let outcomes = dir.join("outcomes.json");
    let inventory = dir.join("mutants.json");
    if outcomes.is_file() {
        let report: Value = read_json(&outcomes)?;
        if report.get("cargo_mutants_version").is_some() || inventory.is_file() {
            return native_counts(serde_json::from_value(report)?, &inventory, selected, seen);
        }
        return legacy_counts(&report);
    }

    // cargo-mutants 26.1.2 creates an empty inventory and no outcomes when
    // there are no matching mutants. A nonempty inventory requires results.
    let mut counts = MutationCounts {
        killed: count_lines_if_exists(&dir.join("caught.txt"))?,
        timeout: count_lines_if_exists(&dir.join("timeout.txt"))?,
        unviable: count_lines_if_exists(&dir.join("unviable.txt"))?,
        survivors: parse_missed_txt(&dir.join("missed.txt"))?,
        ..MutationCounts::default()
    };
    if inventory.is_file() {
        let mutations: Vec<Value> = read_json(&inventory)?;
        ensure!(
            mutations.is_empty() && counts.total() == 0,
            "missing outcomes.json"
        );
        counts.empty = true;
    } else if parent.join("deleted.txt").is_file() {
        let file = fs::read_to_string(parent.join("deleted.txt"))?;
        ensure!(
            counts.total() == 0 && !nested.exists(),
            "ambiguous deleted file report"
        );
        check_file(file.trim_end(), selected, seen)?;
        counts.empty = true;
    } else {
        ensure!(counts.total() != 0, "missing mutation evidence");
    }
    Ok(counts)
}

fn check_file(file: &str, selected: &[String], seen: &mut BTreeSet<String>) -> Result<()> {
    ensure!(
        selected.iter().any(|s| s == file),
        "unexpected mutation file {file}"
    );
    ensure!(
        seen.insert(file.to_owned()),
        "duplicate mutation file {file}"
    );
    Ok(())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let file = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    serde_json::from_reader(std::io::BufReader::new(file))
        .with_context(|| format!("parse {}", path.display()))
}

fn mutants_output_dirs(mutants_dir: &Path) -> Result<Vec<PathBuf>> {
    if !mutants_dir.is_dir() {
        return Ok(Vec::new());
    }

    let mut dirs = Vec::new();
    for entry in
        fs::read_dir(mutants_dir).with_context(|| format!("read {}", mutants_dir.display()))?
    {
        let entry = entry.with_context(|| format!("read entry in {}", mutants_dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort_by_key(|path| path.to_string_lossy().to_string());
    Ok(dirs)
}

#[derive(Deserialize)]
struct NativeReport {
    outcomes: Vec<NativeOutcome>,
    total_mutants: usize,
    caught: usize,
    missed: usize,
    timeout: usize,
    unviable: usize,
    success: usize,
}

#[derive(Deserialize)]
struct NativeOutcome {
    scenario: Scenario,
    summary: String,
}

#[derive(Deserialize)]
enum Scenario {
    Baseline,
    Mutant(Mutant),
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Mutant {
    name: String,
    file: String,
    span: Span,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Span {
    start: Position,
}

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord)]
struct Position {
    line: u64,
    column: u64,
}

fn native_counts(
    report: NativeReport,
    inventory: &Path,
    selected: &[String],
    seen: &mut BTreeSet<String>,
) -> Result<MutationCounts> {
    let mut expected: Vec<Mutant> = read_json(inventory)?;
    let file = &expected
        .first()
        .context("outcomes for empty inventory")?
        .file;
    check_file(&normalize_line(file), selected, seen)?;
    let mut counts = MutationCounts::default();
    let mut actual = Vec::new();
    let mut baseline = false;
    for result in report.outcomes {
        let Scenario::Mutant(mutant) = result.scenario else {
            ensure!(
                !baseline && result.summary == "Success",
                "invalid mutation baseline"
            );
            baseline = true;
            continue;
        };
        ensure!(&mutant.file == file, "mixed files in mutation report");
        match result.summary.as_str() {
            "CaughtMutant" => counts.killed += 1,
            "Timeout" => counts.timeout += 1,
            "Unviable" => counts.unviable += 1,
            "MissedMutant" => {
                let Position { line, column } = mutant.span.start;
                let prefix = format!("{file}:{line}:{column}: ");
                let mutation = mutant
                    .name
                    .strip_prefix(&prefix)
                    .filter(|text| !text.is_empty())
                    .context("invalid missed mutant name")?;
                counts.survivors.push(Survivor {
                    file: normalize_line(file),
                    line,
                    mutation: mutation.to_owned(),
                });
            }
            other => bail!("unknown mutant outcome {other}"),
        }
        actual.push(mutant);
    }
    // Parallel workers can finish in any order. Counts alone would accept
    // duplicated results in place of untested mutations.
    expected.sort_unstable();
    actual.sort_unstable();
    ensure!(
        baseline && actual == expected,
        "mutation inventory differs from outcomes"
    );
    ensure!(
        report.total_mutants == counts.total()
            && report.caught == counts.killed
            && report.missed == counts.survivors.len()
            && report.timeout == counts.timeout
            && report.unviable == counts.unviable
            && report.success == 0,
        "inconsistent mutation totals"
    );
    Ok(counts)
}

fn legacy_counts(value: &Value) -> Result<MutationCounts> {
    let outcomes = value
        .get("outcomes")
        .and_then(Value::as_array)
        .context("missing mutation outcomes")?;
    let mut counts = MutationCounts::default();
    for outcome in outcomes {
        match outcome.get("outcome").and_then(Value::as_str) {
            Some("Killed") => counts.killed += 1,
            Some("Timeout") => counts.timeout += 1,
            Some("Unviable") => counts.unviable += 1,
            Some("Missed") => counts
                .survivors
                .push(survivor_from_outcome(outcome).context("invalid legacy survivor")?),
            _ => bail!("unrecognized legacy mutation outcome"),
        }
    }
    ensure!(counts.total() != 0, "empty legacy mutation report");
    Ok(counts)
}

fn survivor_from_outcome(outcome: &Value) -> Option<Survivor> {
    let scenario = outcome.get("scenario")?;
    Some(Survivor {
        file: scenario.get("source_file")?.as_str()?.replace('\\', "/"),
        line: scenario.get("line")?.as_u64()?,
        mutation: scenario.get("genre")?.as_str()?.to_string(),
    })
}

fn parse_missed_txt(path: &Path) -> Result<Vec<Survivor>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }

    let body = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let mut survivors = Vec::new();
    for line in body.lines().filter(|line| !line.trim().is_empty()) {
        survivors.push(parse_missed_line(line)?);
    }
    Ok(survivors)
}

fn parse_missed_line(line: &str) -> Result<Survivor> {
    let mut parts = line.splitn(3, ':');
    let file = parts
        .next()
        .filter(|part| !part.is_empty())
        .with_context(|| format!("missed mutation line is missing file: {line}"))?;
    let line_number = parts
        .next()
        .with_context(|| format!("missed mutation line is missing line number: {line}"))?
        .parse::<u64>()
        .with_context(|| format!("missed mutation line has invalid line number: {line}"))?;
    let mutation = parts
        .next()
        .with_context(|| format!("missed mutation line is missing mutation: {line}"))?;
    let mutation = mutation.strip_prefix(' ').unwrap_or(mutation);

    Ok(Survivor {
        file: file.replace('\\', "/"),
        line: line_number,
        mutation: mutation.to_string(),
    })
}

fn read_lines(path: &Path) -> Result<Vec<String>> {
    if !path.is_file() {
        return Ok(Vec::new());
    }

    let body = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    let mut lines = body
        .lines()
        .map(normalize_line)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>();
    lines.sort();
    lines.dedup();
    Ok(lines)
}

fn count_lines_if_exists(path: &Path) -> Result<usize> {
    if !path.is_file() {
        return Ok(0);
    }
    let body = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    Ok(body.lines().filter(|line| !line.trim().is_empty()).count())
}

fn normalize_line(line: &str) -> String {
    line.trim().replace('\\', "/")
}

fn write_json(path: &Path, summary: &MutationSummary) -> Result<()> {
    let body = format!("{}\n", serde_json::to_string_pretty(summary)?);
    write_text(path, &body)
}

fn write_text(path: &Path, body: &str) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    fs::write(path, body).with_context(|| format!("write {}", path.display()))
}

fn render_github_outputs(summary: &MutationSummary) -> String {
    format!(
        "status={}\nsurvivor_count={}\n",
        summary.status,
        summary.survivors.len()
    )
}

#[cfg(test)]
mod tests {
    use super::{
        collect_mutation_counts, mutation_summary, parse_missed_line, render_github_outputs,
    };
    use anyhow::{Context, Result, bail};
    use serde_json::json;
    use std::fs;
    use std::path::{Path, PathBuf};
    use tempfile::tempdir;

    #[test]
    fn mutation_summary_reports_scope_exceeded_as_failure() -> Result<()> {
        let dir = tempdir()?;
        let summary = mutation_summary(
            "abc123".to_string(),
            "main".to_string(),
            true,
            false,
            vec!["crates/tokmd/src/main.rs".to_string()],
            Vec::new(),
            dir.path(),
        )?;

        assert_eq!(summary.schema_version, 1);
        assert_eq!(summary.status, "fail");
        assert_eq!(summary.scope, vec!["crates/tokmd/src/main.rs"]);
        assert_eq!(summary.survivors, Vec::new());
        Ok(())
    }

    #[test]
    fn mutation_summary_reports_no_candidate_files_as_skipped() -> Result<()> {
        let dir = tempdir()?;
        let summary = mutation_summary(
            "abc123".to_string(),
            "main".to_string(),
            false,
            false,
            Vec::new(),
            Vec::new(),
            dir.path(),
        )?;

        assert_eq!(summary.status, "skipped");
        assert_eq!(summary.scope, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn mutation_summary_parses_outcomes_json() -> Result<()> {
        let dir = tempdir()?;
        let mutants_all = dir.path().join("mutants-all");
        let out_dir = mutants_all.join("mutants-0");
        fs::create_dir_all(&out_dir)?;
        fs::write(
            out_dir.join("outcomes.json"),
            r#"{
  "outcomes": [
    { "outcome": "Killed", "scenario": { "source_file": "src/lib.rs", "line": 1, "genre": "replace +" } },
    { "outcome": "Timeout", "scenario": { "source_file": "src/lib.rs", "line": 2, "genre": "loop" } },
    { "outcome": "Unviable", "scenario": { "source_file": "src/lib.rs", "line": 3, "genre": "delete" } },
    { "outcome": "Missed", "scenario": { "source_file": "src\\lib.rs", "line": 4, "genre": "replace ==" } }
  ]
}"#,
        )?;

        let summary = mutation_summary(
            "abc123".to_string(),
            "main".to_string(),
            false,
            true,
            vec!["src/lib.rs".to_string()],
            vec!["src/lib.rs".to_string()],
            &mutants_all,
        )?;

        assert_eq!(summary.status, "fail");
        assert_eq!(summary.killed, 1);
        assert_eq!(summary.timeout, 1);
        assert_eq!(summary.unviable, 1);
        let survivor = summary
            .survivors
            .first()
            .ok_or_else(|| anyhow::anyhow!("expected survivor"))?;
        assert_eq!(survivor.file, "src/lib.rs");
        assert_eq!(survivor.line, 4);
        assert_eq!(survivor.mutation, "replace ==");
        Ok(())
    }

    #[test]
    fn mutation_summary_uses_text_fallbacks_without_outcomes_json() -> Result<()> {
        let dir = tempdir()?;
        let mutants_all = dir.path().join("mutants-all");
        let out_dir = mutants_all.join("mutants-0");
        fs::create_dir_all(&out_dir)?;
        fs::write(out_dir.join("caught.txt"), "a\nb\n")?;
        fs::write(out_dir.join("timeout.txt"), "a\n")?;
        fs::write(out_dir.join("unviable.txt"), "a\n")?;
        fs::write(
            out_dir.join("missed.txt"),
            "src/lib.rs:12: replaced == with !=\n",
        )?;

        let counts = collect_mutation_counts(&mutants_all, &["src/lib.rs".to_string()])?;
        assert_eq!(counts.killed, 2);
        assert_eq!(counts.timeout, 1);
        assert_eq!(counts.unviable, 1);
        let survivor = counts
            .survivors
            .first()
            .ok_or_else(|| anyhow::anyhow!("expected fallback survivor"))?;
        assert_eq!(survivor.file, "src/lib.rs");
        assert_eq!(survivor.line, 12);
        assert_eq!(survivor.mutation, "replaced == with !=");
        Ok(())
    }

    fn ran(root: &Path, files: &[&str]) -> Result<super::MutationSummary> {
        let paths: Vec<String> = files.iter().map(|p| p.to_string()).collect();
        mutation_summary(
            "abc123".to_string(),
            "main".to_string(),
            false,
            true,
            paths.clone(),
            paths,
            root,
        )
    }

    fn native_report(root: &Path, result: &str) -> Result<PathBuf> {
        let out = root.join("mutants-0/mutants.out");
        fs::create_dir_all(&out)?;
        let mutant = json!({
            "file": "src/lib.rs",
            "name": "src/lib.rs:7:19: replace negate -> bool with false",
            "span": { "start": { "line": 7, "column": 19 } },
            "genre": "FnValue"
        });
        let other = json!({
            "file": "src/lib.rs",
            "name": "src/lib.rs:7:19: replace negate -> bool with true",
            "span": { "start": { "line": 7, "column": 19 } },
            "genre": "FnValue"
        });
        let report = json!({
            "cargo_mutants_version": "26.1.2",
            "outcomes": [
                { "scenario": "Baseline", "summary": "Success" },
                { "scenario": { "Mutant": other }, "summary": "CaughtMutant" },
                { "scenario": { "Mutant": mutant }, "summary": result }
            ],
            "total_mutants": 2, "success": 0,
            "caught": 1 + usize::from(result == "CaughtMutant"),
            "missed": usize::from(result == "MissedMutant"),
            "timeout": usize::from(result == "Timeout"),
            "unviable": usize::from(result == "Unviable")
        });
        fs::write(root.join("mutants-0/exit-code.txt"), "0\n")?;
        fs::write(out.join("mutants.json"), json!([mutant, other]).to_string())?;
        fs::write(out.join("outcomes.json"), report.to_string())?;
        fs::write(out.join("caught.txt"), "already counted\n")?;
        Ok(out)
    }

    #[test]
    fn mutation_summary_reads_native_outcomes_once_and_preserves_the_replacement() -> Result<()> {
        let dir = tempdir()?;
        let out = native_report(dir.path(), "MissedMutant")?;
        fs::write(out.join("missed.txt"), "src/lib.rs:7: already counted\n")?;
        fs::write(dir.path().join("mutants-0/exit-code.txt"), "2\n")?;
        let summary = ran(dir.path(), &["src/lib.rs"])?;
        assert_eq!(
            render_github_outputs(&summary),
            "status=fail\nsurvivor_count=1\n"
        );
        assert_eq!(summary.killed, 1);
        let survivor = summary
            .survivors
            .first()
            .context("missing native survivor")?;
        assert_eq!(survivor.file, "src/lib.rs");
        assert_eq!(survivor.line, 7);
        assert_eq!(survivor.mutation, "replace negate -> bool with false");
        Ok(())
    }

    #[test]
    fn mutation_summary_checks_timeout_and_tool_failure_without_survivors() -> Result<()> {
        let dir = tempdir()?;
        for (kind, status, killed, timeout, unviable) in [
            ("CaughtMutant", "pass", 2, 0, 0),
            ("Unviable", "pass", 1, 0, 1),
            ("Timeout", "fail", 1, 1, 0),
        ] {
            native_report(dir.path(), kind)?;
            let summary = ran(dir.path(), &["src/lib.rs"])?;
            assert_eq!(summary.status, status);
            assert_eq!(
                (summary.killed, summary.timeout, summary.unviable),
                (killed, timeout, unviable)
            );
        }
        native_report(dir.path(), "CaughtMutant")?;
        fs::write(dir.path().join("mutants-0/exit-code.txt"), "101\n")?;
        assert_eq!(ran(dir.path(), &["src/lib.rs"])?.status, "fail");
        Ok(())
    }

    #[test]
    fn mutation_summary_rejects_invalid_native_evidence_instead_of_using_text() -> Result<()> {
        let dir = tempdir()?;
        let out = native_report(dir.path(), "CaughtMutant")?;
        let path = out.join("outcomes.json");
        let report: serde_json::Value = super::read_json(&path)?;
        for (pointer, replacement) in [
            ("/outcomes/0/summary", json!("Failure")),
            ("/outcomes/1/summary", json!("Unknown")),
            (
                "/outcomes/1/scenario",
                report
                    .pointer("/outcomes/2/scenario")
                    .context("second mutant")?
                    .clone(),
            ),
            ("/total_mutants", json!(1)),
            ("/missed", json!(1)),
        ] {
            let mut changed = report.clone();
            *changed
                .pointer_mut(pointer)
                .context("missing fixture field")? = replacement;
            fs::write(&path, changed.to_string())?;
            assert!(ran(dir.path(), &["src/lib.rs"]).is_err(), "{pointer}");
        }
        fs::write(&path, report.to_string())?;
        assert!(ran(dir.path(), &["other.rs"]).is_err());
        fs::write(&path, "{")?;
        assert!(ran(dir.path(), &["src/lib.rs"]).is_err());
        fs::remove_file(path)?;
        assert!(ran(dir.path(), &["src/lib.rs"]).is_err());
        Ok(())
    }

    #[test]
    fn mutation_summary_rejects_loss_of_both_native_json_files() -> Result<()> {
        let dir = tempdir()?;
        let out = native_report(dir.path(), "CaughtMutant")?;
        fs::remove_file(out.join("outcomes.json"))?;
        fs::remove_file(out.join("mutants.json"))?;
        assert!(ran(dir.path(), &["other.rs"]).is_err());
        assert!(ran(dir.path(), &["src/lib.rs"]).is_err());

        let legacy = json!({"outcomes": [{"outcome": "Killed"}]});
        fs::write(out.join("outcomes.json"), legacy.to_string())?;
        assert!(ran(dir.path(), &["src/lib.rs"]).is_err());
        fs::rename(
            out.join("caught.txt"),
            dir.path().join("mutants-0/caught.txt"),
        )?;
        fs::remove_file(out.join("outcomes.json"))?;
        fs::remove_dir(out)?;
        assert!(ran(dir.path(), &["src/lib.rs"]).is_err());
        Ok(())
    }

    #[test]
    fn mutation_summary_distinguishes_empty_inventories_from_missing_reports() -> Result<()> {
        let dir = tempdir()?;
        assert_eq!(ran(dir.path(), &["src/lib.rs"])?.status, "fail");
        let parent = dir.path().join("mutants-1");
        let empty = parent.join("mutants.out");
        fs::create_dir_all(&empty)?;
        fs::write(parent.join("exit-code.txt"), "0\n")?;
        fs::write(empty.join("mutants.json"), "[]")?;
        assert_eq!(ran(dir.path(), &["extra.rs"])?.status, "skipped");
        native_report(dir.path(), "CaughtMutant")?;
        let selected = ["src/lib.rs", "extra.rs"];
        let mixed = ran(dir.path(), &selected)?;
        assert_eq!(mixed.status, "skipped");
        assert_eq!(mixed.killed, 2);
        assert_eq!(
            ran(dir.path(), &["src/lib.rs", "extra.rs", "missing.rs"])?.status,
            "fail"
        );
        native_report(dir.path(), "MissedMutant")?;
        assert_eq!(ran(dir.path(), &selected)?.status, "fail");
        Ok(())
    }

    #[test]
    fn mutation_summary_keeps_text_survivors_from_each_file() -> Result<()> {
        let dir = tempdir()?;
        let paths = ["src/a.rs", "src/b.rs"];
        for (index, file) in paths.iter().enumerate() {
            let out = dir.path().join(format!("mutants-{index}"));
            fs::create_dir(&out)?;
            fs::write(out.join("missed.txt"), format!("{file}:2: remove !\n"))?;
        }
        let summary = ran(dir.path(), &paths)?;
        assert_eq!(summary.status, "fail");
        assert_eq!(
            summary
                .survivors
                .iter()
                .map(|s| s.file.as_str())
                .collect::<Vec<_>>(),
            paths
        );
        Ok(())
    }

    #[test]
    fn mutation_summary_renders_workflow_outputs() -> Result<()> {
        let dir = tempdir()?;
        let out = dir.path().join("mutants-0");
        fs::create_dir(&out)?;
        fs::write(out.join("caught.txt"), "src/lib.rs:1: caught\n")?;
        let summary = mutation_summary(
            "abc123".to_string(),
            "main".to_string(),
            false,
            true,
            vec!["src/lib.rs".to_string()],
            vec!["src/lib.rs".to_string()],
            dir.path(),
        )?;

        assert_eq!(
            render_github_outputs(&summary),
            "status=pass\nsurvivor_count=0\n"
        );
        Ok(())
    }

    #[test]
    fn missed_line_requires_three_fields() {
        let error = parse_missed_line("src/lib.rs:not-a-number: mutant")
            .err()
            .map(|error| error.to_string());
        assert!(
            error
                .as_deref()
                .is_some_and(|message| message.contains("invalid line number"))
        );
    }

    #[test]
    fn mutation_summary_reports_unrun_mutants_as_skipped() -> Result<()> {
        let dir = tempdir()?;
        let summary = mutation_summary(
            "abc123".to_string(),
            "main".to_string(),
            false,
            false,
            vec!["src/lib.rs".to_string()],
            vec!["src/lib.rs".to_string()],
            dir.path(),
        )?;

        if summary.status != "skipped" {
            bail!("expected skipped, got {}", summary.status);
        }
        assert_eq!(summary.scope, Vec::<String>::new());
        Ok(())
    }
}
