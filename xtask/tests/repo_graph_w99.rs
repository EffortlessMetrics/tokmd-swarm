#[path = "support/git.rs"]
mod fixture_git;

use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::process::{Command, Output};
use std::sync::Mutex;
use tempfile::TempDir;

fn output_in_repo(command: &mut Command, repo: &Path) -> std::io::Result<Output> {
    // Git's repository-local variables can override the working directory for
    // both fixture setup and the Git commands launched by repo-graph.
    fixture_git::scrub_git_repository_env(command);
    command.current_dir(repo).output()
}

fn run_xtask(args: &[&str]) -> Result<(String, String, bool)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask workspace parent")?;
    run_xtask_in_dir(args, root)
}

fn run_xtask_in_dir(args: &[&str], current_dir: &Path) -> Result<(String, String, bool)> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK
        .lock()
        .map_err(|_| anyhow::anyhow!("xtask run lock poisoned"))?;
    let output = output_in_repo(
        Command::new(env!("CARGO_BIN_EXE_xtask")).args(args),
        current_dir,
    )
    .context("run xtask")?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    Ok((stdout, stderr, output.status.success()))
}

fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let output = output_in_repo(Command::new("git").args(args), repo)
        .with_context(|| format!("run git {}", args.join(" ")))?;
    ensure!(
        output.status.success(),
        "git {} failed\nstdout:\n{}\nstderr:\n{}",
        args.join(" "),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn write_file(repo: &Path, path: &str, body: &str) -> Result<()> {
    std::fs::write(repo.join(path), body).with_context(|| format!("write fixture {path}"))
}

fn commit(repo: &Path, message: &str) -> Result<()> {
    git(repo, &["add", "."])?;
    git(repo, &["commit", "-m", message])?;
    Ok(())
}

fn init_repo() -> Result<TempDir> {
    let temp = TempDir::new()?;
    let repo = temp.path();
    git(repo, &["init", "-b", "main"])?;
    git(
        repo,
        &["config", "user.email", "repo-graph@example.invalid"],
    )?;
    git(repo, &["config", "user.name", "Repo Graph Test"])?;
    write_file(repo, "file.txt", "base\n")?;
    commit(repo, "base")?;
    git(repo, &["branch", "publication"])?;
    git(repo, &["branch", "swarm"])?;
    Ok(temp)
}

#[test]
fn repo_graph_fixture_ignores_an_inherited_git_directory() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();
    let output = output_in_repo(
        Command::new("git")
            .env("GIT_DIR", repo.join("absent"))
            .args(["rev-parse", "publication"]),
        repo,
    )?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stdout)?.trim(),
        git(repo, &["rev-parse", "HEAD"])?
    );
    Ok(())
}

#[test]
fn repo_graph_help_mentions_refs_expectation_and_json() -> Result<()> {
    let (stdout, stderr, success) = run_xtask(&["repo-graph", "--help"])?;

    assert!(success, "repo-graph --help failed. stderr: {stderr}");
    assert!(stdout.contains("--publication"), "stdout: {stdout}");
    assert!(stdout.contains("--swarm"), "stdout: {stdout}");
    assert!(stdout.contains("--expect"), "stdout: {stdout}");
    assert!(stdout.contains("--json"), "stdout: {stdout}");
    assert!(stdout.contains("swarm-ahead"), "stdout: {stdout}");
    assert!(stdout.contains("publication-ahead"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn repo_graph_head_to_head_is_aligned() -> Result<()> {
    let dir = TempDir::new()?;
    let path = dir.path().join("reports").join("aligned.json");
    let path_arg = path.to_str().context("report path is not UTF-8")?;
    let (stdout, stderr, success) = run_xtask(&[
        "repo-graph",
        "--publication",
        "HEAD",
        "--swarm",
        "HEAD",
        "--json",
        path_arg,
    ])?;

    assert!(success, "repo-graph HEAD HEAD failed. stderr: {stderr}");
    assert!(stdout.contains("Aligned"), "stdout: {stdout}");
    assert!(stdout.contains("ok=true"), "stdout: {stdout}");
    assert!(path.exists(), "repo-graph JSON receipt should be written");

    let value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path)?).context("parse repo-graph receipt")?;

    assert_eq!(value["schema"], "tokmd.repo_graph.v1");
    assert_eq!(value["ok"], true);
    assert_eq!(value["relation"], "aligned");
    assert_eq!(
        value["next_action"],
        "graph is aligned; no publication or swarm fast-forward action is needed"
    );
    assert_eq!(value["ahead_behind"]["publication_ahead"], 0);
    assert_eq!(value["ahead_behind"]["swarm_ahead"], 0);
    Ok(())
}

#[test]
fn repo_graph_reports_swarm_ahead_in_real_git_repo() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["switch", "swarm"])?;
    write_file(repo, "file.txt", "base\nswarm\n")?;
    commit(repo, "swarm")?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "swarm",
            "--expect",
            "swarm-ahead",
        ],
        repo,
    )?;

    assert!(success, "repo-graph swarm-ahead failed. stderr: {stderr}");
    assert!(stdout.contains("SwarmAhead"), "stdout: {stdout}");
    assert!(stdout.contains("publication_ahead=0"), "stdout: {stdout}");
    assert!(stdout.contains("swarm_ahead=1"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn repo_graph_reports_publication_ahead_in_real_git_repo() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["switch", "publication"])?;
    write_file(repo, "file.txt", "base\npublication\n")?;
    commit(repo, "publication")?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "swarm",
            "--expect",
            "publication-ahead",
        ],
        repo,
    )?;

    assert!(
        success,
        "repo-graph publication-ahead failed. stderr: {stderr}"
    );
    assert!(stdout.contains("PublicationAhead"), "stdout: {stdout}");
    assert!(stdout.contains("publication_ahead=1"), "stdout: {stdout}");
    assert!(stdout.contains("swarm_ahead=0"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn repo_graph_accepts_publication_merge_commit_import() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["switch", "swarm"])?;
    write_file(repo, "file.txt", "base\nswarm\n")?;
    commit(repo, "swarm")?;
    git(repo, &["switch", "publication"])?;
    git(
        repo,
        &[
            "merge",
            "--no-ff",
            "swarm",
            "-m",
            "merge(swarm): import proof slice",
        ],
    )?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "swarm",
            "--expect",
            "publication-descends-swarm",
        ],
        repo,
    )?;

    assert!(
        success,
        "repo-graph publication import failed. stderr: {stderr}"
    );
    assert!(stdout.contains("PublicationAhead"), "stdout: {stdout}");
    assert!(stdout.contains("publication_ahead=1"), "stdout: {stdout}");
    assert!(stdout.contains("swarm_ahead=0"), "stdout: {stdout}");
    assert!(
        stdout.contains("fast-forward tokmd-swarm/main"),
        "stdout: {stdout}"
    );
    Ok(())
}

#[test]
fn repo_graph_no_divergence_accepts_swarm_ahead_in_real_git_repo() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["switch", "swarm"])?;
    write_file(repo, "file.txt", "base\nswarm\n")?;
    commit(repo, "swarm")?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "swarm",
            "--expect",
            "no-divergence",
        ],
        repo,
    )?;

    assert!(
        success,
        "repo-graph no-divergence swarm-ahead failed. stderr: {stderr}"
    );
    assert!(stdout.contains("SwarmAhead"), "stdout: {stdout}");
    assert!(stdout.contains("ok=true"), "stdout: {stdout}");
    assert!(
        stdout.contains("open a tokmd publication PR"),
        "stdout: {stdout}"
    );
    Ok(())
}

#[test]
fn repo_graph_no_divergence_accepts_publication_ahead_in_real_git_repo() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["switch", "publication"])?;
    write_file(repo, "file.txt", "base\npublication\n")?;
    commit(repo, "publication")?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "swarm",
            "--expect",
            "no-divergence",
        ],
        repo,
    )?;

    assert!(
        success,
        "repo-graph no-divergence publication-ahead failed. stderr: {stderr}"
    );
    assert!(stdout.contains("PublicationAhead"), "stdout: {stdout}");
    assert!(stdout.contains("ok=true"), "stdout: {stdout}");
    assert!(
        stdout.contains("fast-forward tokmd-swarm/main"),
        "stdout: {stdout}"
    );
    Ok(())
}

#[test]
fn repo_graph_rejects_swarm_ahead_when_publication_must_descend_from_swarm() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["switch", "swarm"])?;
    write_file(repo, "file.txt", "base\nswarm\n")?;
    commit(repo, "swarm")?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "swarm",
            "--expect",
            "publication-descends-swarm",
        ],
        repo,
    )?;

    assert!(
        !success,
        "swarm-ahead refs should fail publication-descends-swarm"
    );
    assert!(stdout.contains("SwarmAhead"), "stdout: {stdout}");
    assert!(
        stderr.contains("repo graph expectation publication-descends-swarm was not met"),
        "stderr: {stderr}"
    );
    assert!(
        stderr.contains("publication has not imported the swarm head"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("merge commit"), "stderr: {stderr}");
    Ok(())
}

#[test]
fn repo_graph_rejects_diverged_refs_in_real_git_repo() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["switch", "publication"])?;
    write_file(repo, "publication.txt", "publication\n")?;
    commit(repo, "publication")?;
    git(repo, &["switch", "swarm"])?;
    write_file(repo, "swarm.txt", "swarm\n")?;
    commit(repo, "swarm")?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "swarm",
            "--expect",
            "no-divergence",
        ],
        repo,
    )?;

    assert!(!success, "diverged refs should fail");
    assert!(stdout.contains("Diverged"), "stdout: {stdout}");
    assert!(
        stderr.contains("repo graph expectation no-divergence was not met"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("explicit sync merge"), "stderr: {stderr}");
    Ok(())
}

#[test]
fn repo_graph_rejects_unrelated_refs_in_real_git_repo() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    git(repo, &["checkout", "--orphan", "orphan"])?;
    git(repo, &["rm", "-rf", "."])?;
    write_file(repo, "orphan.txt", "orphan\n")?;
    commit(repo, "orphan")?;

    let (stdout, stderr, success) = run_xtask_in_dir(
        &[
            "repo-graph",
            "--publication",
            "publication",
            "--swarm",
            "orphan",
            "--expect",
            "no-divergence",
        ],
        repo,
    )?;

    assert!(!success, "unrelated refs should fail");
    assert!(stdout.contains("Unrelated"), "stdout: {stdout}");
    assert!(
        stderr.contains("repo graph expectation no-divergence was not met"),
        "stderr: {stderr}"
    );
    assert!(stderr.contains("admin realignment"), "stderr: {stderr}");
    Ok(())
}

#[test]
fn repo_graph_default_publication_falls_back_to_publication_remote_name() -> Result<()> {
    let temp = init_repo()?;
    let repo = temp.path();

    // Simulate a publication remote-tracking ref named `publication/main`
    // (remote named `publication`, not `public`), with no `public/main` ref.
    let head = git(repo, &["rev-parse", "main"])?;
    git(
        repo,
        &["update-ref", "refs/remotes/publication/main", &head],
    )?;

    // Omit --publication so the default `public/main` is used and the fallback
    // to `publication/main` is exercised.
    let (stdout, stderr, success) = run_xtask_in_dir(
        &["repo-graph", "--swarm", "main", "--expect", "aligned"],
        repo,
    )?;

    assert!(
        success,
        "default publication should fall back to publication/main. stderr: {stderr}"
    );
    assert!(stdout.contains("Aligned"), "stdout: {stdout}");
    assert!(stdout.contains("ok=true"), "stdout: {stdout}");
    assert!(
        stdout.contains("publication publication/main"),
        "stdout should report the resolved publication ref: {stdout}"
    );
    Ok(())
}

#[test]
fn repo_graph_invalid_ref_fails_with_git_error() -> Result<()> {
    let (_stdout, stderr, success) = run_xtask(&[
        "repo-graph",
        "--publication",
        "definitely-not-a-real-ref",
        "--swarm",
        "HEAD",
    ])?;

    assert!(!success, "invalid publication ref should fail");
    assert!(
        stderr.contains("git rev-parse") || stderr.contains("unknown revision"),
        "stderr: {stderr}"
    );
    Ok(())
}
