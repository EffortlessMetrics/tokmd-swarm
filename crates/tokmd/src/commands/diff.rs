mod input;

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
use std::path::Path;
#[cfg(feature = "git")]
use std::path::PathBuf;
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

    let output = match args.format {
        cli::DiffFormat::Md => {
            let color = resolve_color_mode(args.color);
            let render_options = DiffRenderOptions {
                compact: args.compact,
                color,
            };
            render_diff_md_with_options(&from, &to, &diff_rows, &totals, render_options)
        }
        cli::DiffFormat::Json => {
            let receipt = create_diff_receipt(&from, &to, diff_rows, totals);
            let mut json = serde_json::to_string(&receipt)?;
            json.push('\n');
            json
        }
    };

    crate::stdout::bytes("diff", output)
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
        let [from, to] = args.refs.as_slice() else {
            bail!("Provide exactly two positional refs/paths. {DIFF_USAGE_HINT}");
        };
        return Ok((from.clone(), to.clone()));
    }

    match (&args.from, &args.to) {
        (Some(from), Some(to)) => Ok((from.clone(), to.clone())),
        _ => bail!(
            "Provide either two positional refs/paths or both --from and --to. {DIFF_USAGE_HINT}"
        ),
    }
}

fn resolve_lang_report(input: &str, global: &cli::GlobalArgs) -> Result<LangReport> {
    use std::io::ErrorKind;

    let path = Path::new(input);
    // Inspect the directory entry itself. A dangling link still selects a receipt.
    let missing = match crate::receipt_input::operand_entry(path) {
        Ok(_) => return input::load_lang_report(path),
        // Text that is not a legal filename here, such as `HEAD@{10:00}` on
        // Windows, cannot name a receipt either. Git may still accept it.
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidFilename
            ) =>
        {
            error.kind()
        }
        Err(error) => {
            return Err(error)
                .context(crate::receipt_input::InputProblem::Inspect(path.to_owned()));
        }
    };
    // An extension alone is ambiguous: `old.json` is a file, `v1.0.0` is a tag.
    let dotted = path.extension().is_some();
    if is_explicit_path(input, path) || (dotted && !resolves_to_commit(input)) {
        bail!("invalid reference or path '{}': path does not exist", input);
    }

    // A bundle writer can withdraw a receipt during the Git lookup. Reuse
    // the reader's reservation and replacement checks before selecting Git.
    if dotted
        && missing == ErrorKind::NotFound
        && let Some(name) = path.file_name().and_then(|s| s.to_str())
    {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if crate::receipt_input::first_artifact(parent, &[name])?.is_some() {
            return input::load_lang_report(path);
        }
    }

    lang_report_from_git_ref(input, global)
}

fn is_explicit_path(input: &str, path: &Path) -> bool {
    path.is_absolute()
        || input.starts_with("./")
        || input.starts_with("../")
        || input.starts_with(".\\")
        || input.starts_with("..\\")
}

#[cfg(not(feature = "git"))]
fn resolves_to_commit(_revision: &str) -> bool {
    false
}

#[cfg(feature = "git")]
fn resolves_to_commit(revision: &str) -> bool {
    tokmd_git::repo_root(Path::new(".")).is_some_and(|root| tokmd_git::rev_exists(&root, revision))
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
    Ok(model::try_create_lang_report(
        &languages,
        0,
        false,
        tokmd_types::ChildrenMode::Collapse,
    )?)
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
        drop(std::env::set_current_dir(&self.previous));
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
            // A ref name may start with a dash; never parse it as an option.
            .arg("--")
            .arg(&path)
            .arg(revision)
            .stdout(std::process::Stdio::null())
            .status()
            .with_context(|| format!("Failed to spawn git worktree for {}", revision))?;

        if !status.success() {
            drop(std::fs::remove_dir_all(&path));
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
        drop(
            tokmd_git::git_cmd()
                .arg("-C")
                .arg(&self.repo_root)
                .arg("worktree")
                .arg("remove")
                .arg("--force")
                .arg(&self.path)
                .stdout(std::process::Stdio::null())
                .status(),
        );
        drop(std::fs::remove_dir_all(&self.path));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_target_resolution_rejects_malformed_programmatic_counts() -> Result<()> {
        let mut args = cli::DiffArgs {
            from: None,
            to: None,
            refs: Vec::new(),
            format: Default::default(),
            compact: false,
            color: Default::default(),
        };
        for name in ["first", "second", "third"] {
            args.refs.push(name.to_owned());
            let result = resolve_targets(&args);
            if args.refs.len() == 2 {
                assert_eq!(result?, ("first".to_owned(), "second".to_owned()));
            } else {
                assert!(result.is_err_and(|e| e.to_string().contains(DIFF_USAGE_HINT)));
            }
        }
        Ok(())
    }
}
