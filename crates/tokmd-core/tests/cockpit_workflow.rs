#![cfg(feature = "cockpit")]

use anyhow::Context as _;
use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

#[path = "support/git.rs"]
mod git_setup;

use tokmd_core::{cockpit_workflow, settings::CockpitSettings};
use tokmd_types::cockpit::GateStatus;

fn cwd_lock() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

struct CurrentDirGuard {
    original: PathBuf,
}

impl CurrentDirGuard {
    fn enter(path: &Path) -> anyhow::Result<Self> {
        let original = env::current_dir().context("current dir")?;
        env::set_current_dir(path).context("set test current dir")?;
        Ok(Self { original })
    }
}

impl Drop for CurrentDirGuard {
    fn drop(&mut self) {
        let _ = env::set_current_dir(&self.original);
    }
}

fn write(path: &Path, contents: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("create parent dirs")?;
    }
    fs::write(path, contents).context("write fixture file")?;
    Ok(())
}

#[test]
fn cockpit_workflow_computes_receipt_from_settings() -> anyhow::Result<()> {
    if !tokmd_git::git_available() {
        eprintln!("skipping cockpit workflow contract test because git is unavailable");
        return Ok(());
    }

    let repo = tempfile::tempdir().context("temp repo")?;
    let git = |args: &[&str]| git_setup::run(repo.path(), args);
    git(&["init", "-b", "main"])?;

    write(&repo.path().join("README.md"), "# Demo\n")?;
    git(&["add", "README.md"])?;
    git(&["commit", "-m", "base"])?;

    write(
        &repo.path().join("README.md"),
        "# Demo\n\nThis change gives cockpit a reviewable file.\n",
    )?;
    git(&["add", "README.md"])?;
    git(&["commit", "-m", "head"])?;

    let _lock = cwd_lock()
        .lock()
        .map_err(|_| anyhow::anyhow!("current directory lock poisoned"))?;
    let _cwd = CurrentDirGuard::enter(repo.path())?;
    let receipt = cockpit_workflow(&CockpitSettings {
        base: "HEAD~1".to_string(),
        head: "HEAD".to_string(),
        range_mode: "2dot".to_string(),
        baseline: None,
    })
    .context("cockpit workflow should compute from settings")?;

    assert_eq!(receipt.mode, "cockpit");
    assert_eq!(receipt.base_ref, "HEAD~1");
    assert_eq!(receipt.head_ref, "HEAD");
    assert_eq!(receipt.change_surface.files_changed, 1);
    assert_eq!(receipt.review_plan.len(), 1);
    assert_eq!(receipt.review_plan[0].path, "README.md");
    assert_eq!(receipt.evidence.mutation.meta.status, GateStatus::Skipped);
    assert!(receipt.evidence.mutation.meta.scope.relevant.is_empty());
    Ok(())
}
