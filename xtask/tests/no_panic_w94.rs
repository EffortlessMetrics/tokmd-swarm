#[path = "support/xtask.rs"]
mod xtask_cli;
use xtask_cli::run_xtask;

use anyhow::Context;
use std::fs;
use std::path::PathBuf;

fn workspace_root() -> PathBuf {
    // Cargo can reuse this test executable across worktrees. Its runtime
    // manifest directory identifies the package being tested in this run.
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")), PathBuf::from);
    manifest.join("..")
}

#[test]
fn no_panic_workflow_follows_the_running_cargo_checkout() -> anyhow::Result<()> {
    use std::process::Command;

    // Keep the child's working directory separate from both checkouts. Only
    // the workflow in the runtime checkout changes between the two runs.
    let temp = tempfile::tempdir()?;
    let manifest = temp.path().join("other checkout/xtask");
    let workflows = temp.path().join("other checkout/.github/workflows");
    fs::create_dir_all(&manifest)?;
    fs::create_dir_all(&workflows)?;
    let workflow = workflows.join("no-panic-policy.yml");
    fs::write(&workflow, "run: cargo xtask no-panic-propose\n")?;

    let mut check = Command::new(std::env::current_exe()?);
    check
        .args([
            "--exact",
            "no_panic_workflow_uses_strict_json_output_artifact",
            "--nocapture",
        ])
        .current_dir(temp.path())
        .env("CARGO_MANIFEST_DIR", &manifest);
    let rejected = check.output().context("check the incomplete workflow")?;
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    anyhow::ensure!(
        !rejected.status.success()
            && stderr.contains("workflow should run the no-panic checker in strict mode"),
        "W94 did not reject the selected workflow: {rejected:?}"
    );

    fs::copy(
        workspace_root().join(".github/workflows/no-panic-policy.yml"),
        &workflow,
    )?;
    let accepted = check.output().context("check the restored workflow")?;
    anyhow::ensure!(
        accepted.status.success(),
        "W94 did not accept the restored workflow: {accepted:?}"
    );
    Ok(())
}

#[test]
fn check_no_panic_family_advisory_mode_passes() -> std::io::Result<()> {
    // Advisory mode (the default) reports findings without failing on
    // unallowlisted ones; only schema/shape, expired, and stale entries block.
    let (stdout, stderr, success) = run_xtask(&["check-no-panic-family"])?;

    assert!(
        success,
        "advisory check-no-panic-family failed.\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("no-panic policy:"),
        "stdout missing summary line: {stdout}"
    );
    assert!(
        stdout.contains("finding(s)"),
        "stdout missing finding count: {stdout}"
    );
    Ok(())
}

#[test]
fn check_no_panic_family_emits_json_report() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("reports").join("no-panic-report.json");
    let path_arg = path.to_str().context("report path is not UTF-8")?;
    let (stdout, stderr, success) =
        run_xtask(&["check-no-panic-family", "--json", "--json-output", path_arg])?;

    assert!(
        success,
        "json check-no-panic-family failed.\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.trim_start().starts_with('{'),
        "stdout is not JSON: {stdout}"
    );
    assert!(
        stdout.contains("\"finding_count\""),
        "json report missing finding_count: {stdout}"
    );
    assert!(
        stdout.contains("\"unallowlisted_findings\""),
        "json report missing unallowlisted_findings: {stdout}"
    );
    assert!(path.exists(), "json-output report should be written");

    let written = fs::read(&path)?;
    let stdout_json: serde_json::Value =
        serde_json::from_str(&stdout).context("parse no-panic stdout")?;
    let written_json: serde_json::Value =
        serde_json::from_slice(&written).context("parse no-panic report")?;
    assert_eq!(written_json, stdout_json);
    Ok(())
}

#[test]
fn check_no_panic_family_help_mentions_json_output() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["check-no-panic-family", "--help"])?;

    assert!(
        success,
        "check-no-panic-family --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--json"), "stdout: {stdout}");
    assert!(stdout.contains("--json-output"), "stdout: {stdout}");
    assert!(stdout.contains("--strict"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn check_no_panic_family_strict_mode_passes() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["check-no-panic-family", "--strict"])?;

    assert!(
        success,
        "strict check-no-panic-family failed.\nstdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("0 unallowlisted"),
        "strict gate should have zero unallowlisted findings: {stdout}"
    );
    Ok(())
}

#[test]
fn no_panic_workflow_uses_strict_json_output_artifact() -> anyhow::Result<()> {
    let root = workspace_root();
    let workflow = fs::read_to_string(root.join(".github/workflows/no-panic-policy.yml"))
        .context("read no-panic workflow")?;

    assert!(
        workflow.contains("no-panic-propose") && !workflow.contains("no-panic-baseline"),
        "workflow should guide reviewers to scoped proposals"
    );
    assert!(
        workflow.contains("--strict"),
        "workflow should run the no-panic checker in strict mode"
    );
    assert!(
        workflow.contains("--json-output target/tokmd/reports/no-panic-report.json"),
        "workflow should write the no-panic JSON artifact through xtask"
    );
    assert!(
        !workflow.contains("--json \\\n            > target/tokmd/reports/no-panic-report.json"),
        "workflow should not capture no-panic JSON with shell redirection"
    );
    Ok(())
}

#[test]
fn no_panic_workflow_uses_json_output_artifact() -> anyhow::Result<()> {
    no_panic_workflow_uses_strict_json_output_artifact()
}

#[test]
fn xtask_help_mentions_no_panic_gate() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["--help"])?;

    assert!(success, "xtask --help failed. stderr: {stderr}");
    assert!(stdout.contains("check-no-panic-family"), "stdout: {stdout}");
    assert!(stdout.contains("no-panic-propose"), "stdout: {stdout}");
    assert!(stdout.contains("no-panic-baseline"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn no_panic_baseline_validates_expiry_before_writing_any_output() -> anyhow::Result<()> {
    use std::process::Command;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::create_dir(root.join("src"))?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='expiry_fixture'\nversion='0.0.0'\nedition='2024'\n[workspace]\n",
    )?;
    fs::write(
        root.join("src/lib.rs"),
        "fn f(x: Option<u8>) { x.unwrap(); }",
    )?;
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(root)
            .args([
                "no-panic-baseline",
                "--write",
                "out/page.toml",
                "--receipt-output",
                "out/receipt.json",
            ])
            .args(args)
            .output()
    };
    let today = time::OffsetDateTime::now_utc().date();
    let date = today.to_string();
    let expires = (today + time::Duration::days(7)).to_string();
    let signed = format!("+{expires}");
    let invalid: [&[&str]; 5] = [
        &[],
        &["--expires", "2000-01-01"],
        &["--expires", &date],
        &["--expires", "2027-02-29"],
        &["--expires", &signed],
    ];
    for args in invalid {
        let output = run(args)?;
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && err.contains("--expires"),
            "{args:?} gave {output:?}"
        );
        assert!(!root.join("out").exists(), "{args:?} created output");
    }

    let output = run(&["--expires", &expires])?;
    assert!(output.status.success(), "{output:?}");
    let page = fs::read_to_string(root.join("out/page.toml"))?;
    let receipt = fs::read_to_string(root.join("out/receipt.json"))?;
    let data: serde_json::Value = serde_json::from_str(&receipt)?;
    assert_eq!(data.get("entry_count"), Some(&serde_json::json!(1)));
    assert_eq!(
        data.get("expires").and_then(serde_json::Value::as_str),
        Some(expires.as_str())
    );
    assert!(page.contains(&format!("expires = \"{expires}\"")));

    assert!(!run(&["--expires", "2000-01-01"])?.status.success());
    assert_eq!(fs::read_to_string(root.join("out/page.toml"))?, page);
    assert_eq!(fs::read_to_string(root.join("out/receipt.json"))?, receipt);
    assert!(!root.join("policy").exists());
    Ok(())
}

#[test]
fn no_panic_generators_recognise_test_only_modules() -> anyhow::Result<()> {
    use std::collections::BTreeMap;
    use std::process::Command;

    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let unwrap = "fn f(x: Option<u8>) { x.unwrap(); }\n";
    // Path, source, and whether every panic site in it is test-only.
    let files = [
        (
            "src/lib.rs",
            "#[cfg(test)]\nmod fixtures;\n\
             #[cfg(all(test, feature = \"extra\"))]\nmod gated_all;\n\
             #[cfg(any(test, feature = \"extra\"))]\nmod gated_any;\n\
             #[cfg(not(test))]\nmod gated_not;\n\
             #[cfg(test)]\n#[path = \"shared.rs\"]\nmod shared_in_tests;\nmod shared;\n\
             #[cfg(test)]\n#[path = \"other/../moved.rs\"]\nmod renamed;\n\
             mod area;\nmod inner_gate;\nmod inline;\n\
             mod outer { #[cfg(test)] mod checks; mod live; }\n"
                .to_owned(),
            false,
        ),
        ("src/fixtures.rs", format!("mod child;\n{unwrap}"), true),
        ("src/fixtures/child.rs", unwrap.to_owned(), true),
        ("src/gated_all/mod.rs", unwrap.to_owned(), true),
        ("src/gated_any.rs", unwrap.to_owned(), false),
        ("src/gated_not.rs", unwrap.to_owned(), false),
        ("src/shared.rs", unwrap.to_owned(), false),
        ("src/moved.rs", unwrap.to_owned(), true),
        ("src/area/mod.rs", "mod tests;\n".to_owned(), false),
        ("src/area/tests.rs", unwrap.to_owned(), true),
        (
            "src/inner_gate.rs",
            format!("#![cfg(test)]\n{unwrap}"),
            true,
        ),
        (
            "src/inline.rs",
            format!("#[cfg(test)]\nmod unit_tests {{ {unwrap} }}\n"),
            true,
        ),
        ("src/outer/checks.rs", unwrap.to_owned(), true),
        ("src/outer/live.rs", unwrap.to_owned(), false),
        // One identity covers both modules, so it is still production debt.
        (
            "src/bin/tool.rs",
            format!(
                "#[cfg(test)]\nmod x {{ {unwrap} }}\n#[cfg(not(test))]\nmod x {{ {unwrap} }}\nfn main() {{}}\n"
            ),
            false,
        ),
    ];
    fs::create_dir(root.join("src"))?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='surface_fixture'\nversion='0.0.0'\nedition='2024'\n[features]\nextra=[]\n[workspace]\n",
    )?;
    let mut expected = BTreeMap::new();
    for (path, source, test_only) in &files {
        let file = root.join(path);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(file, source)?;
        if source.contains("unwrap()") {
            expected.insert((*path).to_owned(), *test_only);
        }
    }

    let expires = time::OffsetDateTime::now_utc().date() + time::Duration::days(7);
    let expires = expires.to_string();
    let baseline = [
        "no-panic-baseline",
        "--write",
        "out/baseline.toml",
        "--expires",
        &expires,
    ];
    let propose = ["no-panic-propose", "--output", "out/proposed.toml"];
    for (args, page, other) in [
        (baseline.as_slice(), "out/baseline.toml", "production"),
        (propose.as_slice(), "out/proposed.toml", "TODO"),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(root)
            .args(args)
            .output()?;
        assert!(output.status.success(), "{output:?}");
        let page: toml::Value = toml::from_str(&fs::read_to_string(root.join(page))?)?;
        let mut actual = BTreeMap::new();
        for entry in page
            .get("allow")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            let field = |name| entry.get(name).and_then(toml::Value::as_str);
            let path = field("path").unwrap_or_default().to_owned();
            let class = field("classification").unwrap_or_default().to_owned();
            assert_eq!(
                actual.insert(path.clone(), class),
                None,
                "{path} is repeated"
            );
        }
        let expected: BTreeMap<_, _> = expected
            .iter()
            .map(|(path, test_only)| {
                let class = if *test_only { "test_helper" } else { other };
                (path.clone(), class.to_owned())
            })
            .collect();
        assert_eq!(actual, expected, "{args:?}");
    }
    Ok(())
}
