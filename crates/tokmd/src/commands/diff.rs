use crate::cli;
use crate::progress::Progress;
use anyhow::{Context, Result, bail};
use tokmd_format::{
    DiffColorMode, DiffRenderOptions, compute_diff_rows, compute_diff_totals, create_diff_receipt,
    render_diff_md_with_options,
};
#[cfg(feature = "git")]
use tokmd_model as model;
#[cfg(feature = "git")]
use tokmd_scan as scan;
use tokmd_types::LangReport;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
#[cfg(feature = "git")]
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) fn handle(args: cli::DiffArgs, global: &cli::GlobalArgs) -> Result<()> {
    let (from, to) = resolve_targets(&args)?;

    // Diff can resolve git refs by creating a worktree and scanning it, which is
    // the slow path. The spinner stays on stderr and machine-readable progress
    // events are emitted alongside it when TOKMD_PROGRESS_EVENTS is set; stdout
    // stays reserved for the diff report/receipt.
    let progress = Progress::new(!global.no_progress);

    progress.set_message(format!("Loading diff source '{}'...", from));
    let from_report = resolve_lang_report(&from, global)
        .with_context(|| format!("Failed to load diff source '{}'", from))?;
    progress.set_message(format!("Loading diff source '{}'...", to));
    let to_report = resolve_lang_report(&to, global)
        .with_context(|| format!("Failed to load diff source '{}'", to))?;

    progress.set_message("Computing diff...");
    let diff_rows = compute_diff_rows(&from_report, &to_report);
    let totals = compute_diff_totals(&diff_rows);

    // Clear the stderr spinner before the report is written to stdout.
    progress.finish_and_clear();

    match args.format {
        cli::DiffFormat::Md => {
            let color = resolve_color_mode(args.color);
            let render_options = DiffRenderOptions {
                compact: args.compact,
                color,
            };
            print!(
                "{}",
                render_diff_md_with_options(&from, &to, &diff_rows, &totals, render_options)
            );
        }
        cli::DiffFormat::Json => {
            let receipt = create_diff_receipt(&from, &to, diff_rows, totals);
            println!("{}", serde_json::to_string(&receipt)?);
        }
    }

    Ok(())
}

fn resolve_color_mode(mode: cli::ColorMode) -> DiffColorMode {
    if should_use_color(mode) {
        DiffColorMode::Ansi
    } else {
        DiffColorMode::Off
    }
}

fn should_use_color(mode: cli::ColorMode) -> bool {
    match mode {
        cli::ColorMode::Always => true,
        cli::ColorMode::Never => false,
        cli::ColorMode::Auto => auto_color_enabled(),
    }
}

fn auto_color_enabled() -> bool {
    if std::env::var("NO_COLOR").is_ok() {
        return false;
    }

    if let Ok(force) = std::env::var("CLICOLOR_FORCE")
        && !force.is_empty()
    {
        return force != "0";
    }

    if let Ok(cli_color) = std::env::var("CLICOLOR")
        && cli_color == "0"
    {
        return false;
    }

    std::io::stdout().is_terminal()
}

/// Usage examples appended to `resolve_targets` errors so a misuse points at
/// the two valid invocation shapes instead of only describing the rule.
const DIFF_USAGE_HINT: &str =
    "Examples: `tokmd diff <old> <new>` or `tokmd diff --from <old> --to <new>`";

fn resolve_targets(args: &cli::DiffArgs) -> Result<(String, String)> {
    if !args.refs.is_empty() {
        if args.from.is_some() || args.to.is_some() {
            bail!(
                "Use either two positional refs/paths or --from/--to, not both. {DIFF_USAGE_HINT}"
            );
        }
        // `refs` is constrained to exactly 2 by clap's `num_args = 2`, so any
        // other count is rejected before `handle` runs; the mutually-exclusive
        // arm above and the no-args arm below cover the real misuse paths.
        return Ok((args.refs[0].clone(), args.refs[1].clone()));
    }

    match (&args.from, &args.to) {
        (Some(from), Some(to)) => Ok((from.clone(), to.clone())),
        _ => bail!(
            "Provide either two positional refs/paths or both --from and --to. {DIFF_USAGE_HINT}"
        ),
    }
}

fn resolve_lang_report(input: &str, global: &cli::GlobalArgs) -> Result<LangReport> {
    let path = PathBuf::from(input);
    if path.exists() {
        return load_lang_report_from_path(&path);
    }
    if looks_like_missing_path(input, &path) {
        bail!("invalid reference or path '{}': path does not exist", input);
    }

    lang_report_from_git_ref(input, global)
}

fn looks_like_missing_path(input: &str, path: &Path) -> bool {
    path.is_absolute()
        || path.extension().is_some()
        || input.starts_with("./")
        || input.starts_with("../")
        || input.starts_with(".\\")
        || input.starts_with("..\\")
}

// Probe only the discriminating fields, skipping the row data. Serde ignores
// unknown fields in the concrete receipt types, so trying them in sequence
// would silently accept a document claiming to be both a run and a report.
#[derive(serde::Deserialize)]
struct SourceKind {
    mode: Option<String>,
    lang_file: Option<serde::de::IgnoredAny>,
    artifacts: Option<serde::de::IgnoredAny>,
}

// Compatibility is limited to the historical artifacts-only document. An
// incomplete report with an artifacts list must not redirect to a sibling.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyRun {
    artifacts: Vec<String>,
}

enum DiffSource {
    Language(LangReport),
    Manifest(PathBuf),
}

fn read_diff_source(path: &Path) -> Result<DiffSource> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read {}", path.display()))?;
    let kind: SourceKind = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse lang receipt from {}", path.display()))?;
    let name = match (kind.mode.as_deref(), kind.lang_file, kind.artifacts) {
        (Some("lang"), None, None) => {
            let receipt: tokmd_types::LangReceipt = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse lang receipt from {}", path.display()))?;
            return Ok(DiffSource::Language(receipt.report));
        }
        (None, Some(_), None) => {
            let run: tokmd_types::RunReceipt = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse run receipt from {}", path.display()))?;
            run.lang_file
        }
        (None, None, Some(_)) => {
            let legacy: LegacyRun = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse run receipt from {}", path.display()))?;
            legacy
                .artifacts
                .into_iter()
                .find(|file| file == "lang.json")
                .with_context(|| {
                    format!(
                        "Failed to parse run receipt from {}: no lang.json artifact",
                        path.display()
                    )
                })?
        }
        _ => bail!(
            "Failed to parse lang receipt from {}: expected a language receipt or an unambiguous run manifest",
            path.display()
        ),
    };
    Ok(DiffSource::Manifest(path.with_file_name(name)))
}

fn load_lang_report_from_path(path: &Path) -> Result<LangReport> {
    let selected = if path.is_dir() {
        let manifest = path.join("receipt.json");
        if manifest
            .try_exists()
            .with_context(|| format!("Failed to read {}", manifest.display()))?
        {
            manifest
        } else {
            path.join("lang.json")
        }
    } else {
        path.to_path_buf()
    };
    match read_diff_source(&selected)? {
        DiffSource::Language(report) => Ok(report),
        DiffSource::Manifest(lang_path) => match read_diff_source(&lang_path)? {
            DiffSource::Language(report) => Ok(report),
            DiffSource::Manifest(_) => bail!(
                "Failed to parse lang receipt from {}: expected language data, found another run manifest",
                lang_path.display()
            ),
        },
    }
}

#[cfg(not(feature = "git"))]
fn lang_report_from_git_ref(_revision: &str, _global: &cli::GlobalArgs) -> Result<LangReport> {
    bail!("Git support is disabled in this build. Cannot diff git refs.");
}

#[cfg(feature = "git")]
fn lang_report_from_git_ref(revision: &str, global: &cli::GlobalArgs) -> Result<LangReport> {
    if !tokmd_git::git_available() {
        bail!("git is not available on PATH");
    }
    let cwd = std::env::current_dir().context("Failed to resolve current directory")?;
    let repo_root =
        tokmd_git::repo_root(&cwd).ok_or_else(|| anyhow::anyhow!("not inside a git repository"))?;

    let worktree = GitWorktree::new(&repo_root, revision)
        .with_context(|| format!("Failed to create worktree for '{}'", revision))?;
    let _cwd = ScopedCwd::new(&worktree.path)
        .with_context(|| format!("Failed to enter worktree for '{}'", revision))?;

    let scan_opts = tokmd_settings::ScanOptions::from(global);
    let languages = scan::scan(std::slice::from_ref(&worktree.path), &scan_opts)?;
    Ok(model::create_lang_report(
        &languages,
        0,
        false,
        tokmd_types::ChildrenMode::Collapse,
    ))
}

#[cfg(feature = "git")]
struct ScopedCwd {
    previous: PathBuf,
}

#[cfg(feature = "git")]
impl ScopedCwd {
    fn new(path: &Path) -> Result<Self> {
        let previous = std::env::current_dir().context("Failed to capture current directory")?;
        std::env::set_current_dir(path)
            .with_context(|| format!("Failed to set current directory to {}", path.display()))?;
        Ok(Self { previous })
    }
}

#[cfg(feature = "git")]
impl Drop for ScopedCwd {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.previous);
    }
}

#[cfg(feature = "git")]
struct GitWorktree {
    repo_root: PathBuf,
    path: PathBuf,
}

#[cfg(feature = "git")]
impl GitWorktree {
    fn new(repo_root: &Path, revision: &str) -> Result<Self> {
        let path = make_temp_dir("diff-worktree")?;

        let status = tokmd_git::git_cmd()
            .arg("-C")
            .arg(repo_root)
            .arg("worktree")
            .arg("add")
            .arg("--detach")
            .arg(&path)
            .arg(revision)
            .stdout(std::process::Stdio::null())
            .status()
            .with_context(|| format!("Failed to spawn git worktree for {}", revision))?;

        if !status.success() {
            let _ = std::fs::remove_dir_all(&path);
            bail!("git worktree add failed for '{}'", revision);
        }

        Ok(Self {
            repo_root: repo_root.to_path_buf(),
            path,
        })
    }
}

#[cfg(feature = "git")]
impl Drop for GitWorktree {
    fn drop(&mut self) {
        let _ = tokmd_git::git_cmd()
            .arg("-C")
            .arg(&self.repo_root)
            .arg("worktree")
            .arg("remove")
            .arg("--force")
            .arg(&self.path)
            .stdout(std::process::Stdio::null())
            .status();
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[cfg(feature = "git")]
fn make_temp_dir(prefix: &str) -> Result<PathBuf> {
    let base = std::env::temp_dir();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let pid = std::process::id();

    for attempt in 0..1000 {
        let path = base.join(format!("tokmd-{}-{}-{}-{}", prefix, now, pid, attempt));
        if !path.exists() {
            std::fs::create_dir_all(&path)
                .with_context(|| format!("Failed to create temp dir {}", path.display()))?;
            return Ok(path);
        }
    }

    bail!("Failed to create a unique temp directory for diff")
}
