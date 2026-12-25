//! Published reports must be as accessible as any other file in their directory.
#![cfg(all(windows, feature = "analysis"))]

use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

fn icacls(path: &Path, args: &[&str]) -> anyhow::Result<String> {
    let output = Command::new("icacls").arg(path).args(args).output()?;
    anyhow::ensure!(
        output.status.success(),
        "icacls {args:?} failed: {output:?}"
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Access entries reported by icacls, without the leading path.
/// On a hosted runner, an ordinary file's entries were not marked inherited, so
/// drop that marker and compare only who has which access.
fn access(path: &Path) -> anyhow::Result<Vec<String>> {
    Ok(icacls(path, &[])?
        .replace(&path.display().to_string(), "")
        .lines()
        .map(str::trim)
        .take_while(|line| !line.is_empty())
        .map(|line| line.replace("(I)", ""))
        .collect())
}

fn run(source: &Path, out: &Path) -> anyhow::Result<()> {
    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .arg("run")
        .arg("--output-dir")
        .arg(out)
        .arg(source)
        .output()?;
    anyhow::ensure!(output.status.success(), "{output:?}");
    Ok(())
}

fn source() -> anyhow::Result<TempDir> {
    let source = TempDir::new()?;
    std::fs::write(source.path().join("lib.rs"), "fn a() {}\n")?;
    Ok(source)
}

#[test]
fn new_run_artifacts_inherit_directory_access_and_replacements_keep_theirs() -> anyhow::Result<()> {
    let source = source()?;
    let out = TempDir::new()?;
    let ordinary = out.path().join("ordinary.txt");
    let receipt = out.path().join("receipt.json");
    std::fs::write(&ordinary, "x")?;

    run(source.path(), out.path())?;
    let inherited = access(&ordinary)?;
    assert!(!inherited.is_empty());
    for name in ["lang.json", "module.json", "export.jsonl", "receipt.json"] {
        let report = out.path().join(name);
        assert_eq!(access(&report)?, inherited, "{name}");
        // A copy of the same access would not follow later directory changes.
        let marked = icacls(&report, &[])?.matches("(I)").count();
        assert_eq!(marked, inherited.len(), "{name}");
    }

    // Everyone: read. A user-managed entry must survive replacement.
    icacls(&receipt, &["/grant", "*S-1-1-0:R"])?;
    let customized = access(&receipt)?;
    assert_ne!(customized, inherited);
    run(source.path(), out.path())?;
    assert_eq!(access(&receipt)?, customized);
    Ok(())
}

#[test]
fn artifacts_stay_usable_when_the_directory_grants_nothing_inheritable() -> anyhow::Result<()> {
    let source = source()?;
    let parent = TempDir::new()?;
    let out = parent.path().join("out");
    std::fs::create_dir(&out)?;
    // OWNER RIGHTS on the directory only, with no entry for its children.
    icacls(&out, &["/inheritance:r", "/grant:r", "*S-1-3-4:F"])?;

    run(source.path(), &out)?;
    assert!(!std::fs::read(out.join("receipt.json"))?.is_empty());
    run(source.path(), &out)
}

#[test]
fn a_rooted_forward_slash_path_is_not_an_icacls_switch() -> anyhow::Result<()> {
    let source = source()?;
    let parent = TempDir::new()?;
    // Drop the drive prefix. Windows adds that of the current directory.
    let mut out = String::new();
    for part in parent.path().join("out").components() {
        if let std::path::Component::Normal(name) = part {
            out.push('/');
            out.push_str(&name.to_string_lossy());
        }
    }
    let output = Command::new(env!("CARGO_BIN_EXE_tokmd"))
        .current_dir(parent.path())
        .args(["run", "--output-dir", &out])
        .arg(source.path())
        .output()?;
    anyhow::ensure!(output.status.success(), "{out}: {output:?}");
    assert!(parent.path().join("out/receipt.json").is_file());
    Ok(())
}
