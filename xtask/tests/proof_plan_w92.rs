use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};

fn workspace_root() -> std::io::Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or_else(|| std::io::Error::other("xtask manifest directory has no workspace parent"))
}

fn fixture_arg(path: &Path) -> std::io::Result<&str> {
    path.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("fixture path must be UTF-8 for the test command: {path:?}"),
        )
    })
}

fn read_json_fixture(path: &Path) -> Result<serde_json::Value> {
    let text =
        fs::read_to_string(path).with_context(|| format!("read fixture {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("parse JSON fixture {}", path.display()))
}

#[test]
fn proof_fixture_reports_a_missing_json_file() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("missing-plan.json");
    let error = read_json_fixture(&path)
        .err()
        .context("accepted a missing plan")?;
    assert_eq!(
        error.to_string(),
        format!("read fixture {}", path.display())
    );
    assert_eq!(
        error
            .downcast_ref::<std::io::Error>()
            .map(|cause| cause.kind()),
        Some(std::io::ErrorKind::NotFound)
    );
    Ok(())
}

#[test]
fn proof_fixture_reports_invalid_json() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("broken-route.json");
    fs::write(&path, b"{")?;
    let error = read_json_fixture(&path)
        .err()
        .context("accepted a malformed route")?;
    assert_eq!(
        error.to_string(),
        format!("parse JSON fixture {}", path.display())
    );
    assert!(error.is::<serde_json::Error>());
    Ok(())
}

fn run_xtask(args: &[&str]) -> std::io::Result<(String, String, bool)> {
    run_xtask_with_env(args, &[])
}

fn run_xtask_with_env(
    args: &[&str],
    envs: &[(&str, &str)],
) -> std::io::Result<(String, String, bool)> {
    let root = workspace_root()?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_xtask"));
    command.args(args).current_dir(root).env_remove("CI");
    for (key, value) in envs {
        command.env(key, value);
    }

    let output = command.output()?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    Ok((stdout, stderr, output.status.success()))
}

#[derive(Default)]
struct WorkflowStep {
    has_unmodeled_property: bool,
    uses: Option<String>,
    name: Option<String>,
    run: Option<String>,
    with: BTreeMap<String, String>,
    has_env: bool,
    has_permissions: bool,
    has_if: bool,
    has_continue_on_error: bool,
}

struct TyposJob {
    runs_on: Option<String>,
    steps: Vec<WorkflowStep>,
    has_env: bool,
    has_permissions: bool,
    has_if: bool,
    has_continue_on_error: bool,
}

fn workflow_permissions_are_read_only(workflow: &str) -> bool {
    let Some(header) = workflow.split("jobs:").next() else {
        return false;
    };
    let mut in_permissions = false;
    let mut in_env = false;
    let mut permissions = BTreeMap::new();
    let mut env = BTreeMap::new();
    for line in header.lines() {
        let trimmed = line.trim();
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            in_permissions = trimmed == "permissions:";
            in_env = trimmed == "env:";
            continue;
        }
        if indent == 2
            && let Some((key, value)) = trimmed.split_once(':')
        {
            if in_permissions {
                permissions.insert(key.trim(), value.trim());
            } else if in_env {
                env.insert(key.trim(), value.trim());
            }
        }
    }
    permissions == BTreeMap::from([("contents", "read")])
        && env
            == BTreeMap::from([
                ("CARGO_INCREMENTAL", "0"),
                ("CARGO_TERM_COLOR", "always"),
                ("RUSTFLAGS", "-C debuginfo=0"),
            ])
}

fn typos_job(workflow: &str) -> Result<TyposJob> {
    let section = workflow
        .split("  typos:")
        .nth(1)
        .and_then(|section| section.split("  proptest-smoke:").next())
        .context("CI workflow should define typos before proptest-smoke")?;
    let mut steps = Vec::new();
    let mut current: Option<WorkflowStep> = None;
    let mut step_indent = None;
    let mut with_indent = None;
    let mut in_steps = false;
    let mut runs_on = None;
    let mut has_env = false;
    let mut has_permissions = false;
    let mut has_if = false;
    let mut has_continue_on_error = false;

    for line in section.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if !in_steps {
            if indent == 4 && trimmed == "steps:" {
                in_steps = true;
            } else if indent == 4 {
                if let Some(value) = trimmed.strip_prefix("runs-on:") {
                    runs_on = Some(value.trim().to_owned());
                } else if trimmed == "env:" || trimmed.starts_with("env:") {
                    has_env = true;
                } else if trimmed == "permissions:" || trimmed.starts_with("permissions:") {
                    has_permissions = true;
                } else if trimmed.starts_with("if:") {
                    has_if = true;
                } else if trimmed.starts_with("continue-on-error:") {
                    has_continue_on_error = true;
                }
            }
            continue;
        }
        if let Some(item_indent) = step_indent
            && indent < item_indent
        {
            break;
        }
        if step_indent.is_none() && trimmed.starts_with("- ") {
            step_indent = Some(indent);
        }
        if step_indent == Some(indent) && trimmed.starts_with("- ") {
            if let Some(step) = current.take() {
                steps.push(step);
            }
            step_indent = Some(indent);
            with_indent = None;
            current = Some(WorkflowStep::default());
            let property = trimmed.trim_start_matches("- ");
            if let Some(value) = property.strip_prefix("uses:") {
                current.as_mut().context("step should exist")?.uses = Some(
                    value
                        .split(" #")
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_owned(),
                );
            }
            continue;
        }
        let Some(step) = current.as_mut() else {
            continue;
        };
        if let Some(parent_indent) = with_indent {
            if indent == parent_indent + 2 {
                if let Some((key, value)) = trimmed.split_once(':') {
                    step.with
                        .insert(key.trim().to_owned(), value.trim().to_owned());
                }
                continue;
            }
            if indent <= parent_indent {
                with_indent = None;
            } else {
                continue;
            }
        }
        let is_step_property = step_indent.is_some_and(|item_indent| indent == item_indent + 2);
        if is_step_property && trimmed == "with:" {
            with_indent = Some(indent);
        } else if is_step_property && (trimmed == "env:" || trimmed.starts_with("env:")) {
            step.has_env = true;
        } else if is_step_property
            && (trimmed == "permissions:" || trimmed.starts_with("permissions:"))
        {
            step.has_permissions = true;
        } else if is_step_property && trimmed.starts_with("if:") {
            step.has_if = true;
        } else if is_step_property && trimmed.starts_with("continue-on-error:") {
            step.has_continue_on_error = true;
        } else if is_step_property && let Some(value) = trimmed.strip_prefix("uses:") {
            step.uses = Some(
                value
                    .split(" #")
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
            );
        } else if is_step_property && let Some(value) = trimmed.strip_prefix("run:") {
            step.run = Some(value.trim().to_owned());
        } else if is_step_property && let Some(value) = trimmed.strip_prefix("name:") {
            step.name = Some(value.trim().to_owned());
        } else if is_step_property {
            step.has_unmodeled_property = true;
        }
    }
    if let Some(step) = current {
        steps.push(step);
    }
    Ok(TyposJob {
        runs_on,
        steps,
        has_env,
        has_permissions,
        has_if,
        has_continue_on_error,
    })
}

fn mutate_typos_job(workflow: &str, mutate: impl FnOnce(&str) -> String) -> Result<String> {
    let start = workflow
        .find("  typos:")
        .context("CI workflow should define typos")?;
    let tail = workflow
        .get(start..)
        .context("Typos job boundary should be valid UTF-8")?;
    let end_offset = tail
        .find("  proptest-smoke:")
        .context("CI workflow should define proptest-smoke after typos")?;
    let end = start + end_offset;
    let prefix = workflow
        .get(..start)
        .context("Typos job prefix should be valid UTF-8")?;
    let section = workflow
        .get(start..end)
        .context("Typos job section should be valid UTF-8")?;
    let suffix = workflow
        .get(end..)
        .context("Typos job suffix should be valid UTF-8")?;
    Ok(format!("{}{}{}", prefix, mutate(section), suffix))
}

fn typos_job_contract(workflow: &str) -> Result<()> {
    let section = workflow
        .split("  typos:")
        .nth(1)
        .and_then(|section| section.split("  proptest-smoke:").next())
        .context("CI workflow should define typos before proptest-smoke")?;
    ensure!(workflow_permissions_are_read_only(workflow));
    let job = typos_job(workflow)?;
    ensure!(job.runs_on.as_deref() == Some("ubuntu-latest"));
    ensure!(!job.has_env && !job.has_permissions && !job.has_if);
    ensure!(!job.has_continue_on_error);
    ensure!(!job.steps.iter().any(|step| {
        step.has_unmodeled_property
            || step.has_env
            || step.has_permissions
            || step.has_if
            || step.has_continue_on_error
    }));
    let steps = job.steps;
    ensure!(
        steps.len() == 3,
        "Typos job must contain exactly three steps"
    );
    let installer_ref = "taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c";
    let installers = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| step.uses.as_deref() == Some(installer_ref))
        .collect::<Vec<_>>();
    ensure!(installers.len() == 1);
    let (install_index, installer) = installers
        .first()
        .copied()
        .context("Typos installer step should exist")?;
    ensure!(
        installer.with
            == BTreeMap::from([
                ("checksum".to_owned(), "true".to_owned()),
                ("fallback".to_owned(), "none".to_owned()),
                ("tool".to_owned(), "typos@1.49.0".to_owned()),
            ])
    );
    ensure!(!installer.with.values().any(|value| value.contains("${{")));
    let runners = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| step.run.as_deref() == Some("typos"))
        .collect::<Vec<_>>();
    ensure!(runners.len() == 1);
    let (run_index, runner) = runners
        .first()
        .copied()
        .context("Typos run step should exist")?;
    ensure!(runner.uses.is_none() && runner.with.is_empty());
    ensure!(install_index < run_index);
    ensure!(!section.contains("crate-ci/typos@"));
    Ok(())
}

// Validate the admitted wrapper before projecting the original immutable
// installer surface. Unknown controls remain visible to the strict parser.
fn admitted_typos_install_surface(workflow: &str) -> Result<String> {
    let section = workflow
        .split("  typos:")
        .nth(1)
        .and_then(|section| section.split("  proptest-smoke:").next())
        .context("Typos job section")?;
    let mut parts = section.split("\n      - ");
    let header = parts.next().context("Typos job header")?;
    let steps = parts.collect::<Vec<_>>();
    let step_headers = steps
        .iter()
        .map(|step| step.lines().next().context("Typos step header"))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        step_headers
            == [
                "uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1",
                "name: Revalidate shared qualification budget",
                "name: Allocate phase 2 budget",
                "name: Install typos with bounded retries",
                "name: Allocate phase 3 budget",
                "name: Check spelling",
                "name: Finalize shared qualification budget",
            ],
        "Typos controls must enclose the immutable installer in order"
    );
    let job_condition =
        "    if: needs.admission.outputs.admitted == 'true' && needs.deny.result == 'success'";
    for (property, expected) in [
        ("if:", job_condition),
        ("needs:", "    needs: [admission, deny]"),
    ] {
        let lines = header
            .lines()
            .filter(|line| line.trim_start().starts_with(property))
            .collect::<Vec<_>>();
        ensure!(lines == [expected], "unreviewed Typos job {property}");
    }
    // Compare complete role-specific bodies, including all executable content.
    for (index, expected) in [
        (
            1,
            r#"name: Revalidate shared qualification budget
        id: job_budget
        shell: bash
        env:
          QUALIFICATION_DEADLINE: ${{ needs.admission.outputs.deadline_epoch }}
        run: |
          test "$(git rev-parse HEAD)" = "$GITHUB_SHA"
          python scripts/ci_qualification.py"#,
        ),
        (
            2,
            r#"name: Allocate phase 2 budget
        id: phase_budget_2
        if: ${{ steps.job_budget.outcome == 'success' }}
        shell: bash
        run: python scripts/ci_budget.py allowance --reserve-seconds 0 --max-minutes 20"#,
        ),
        (
            4,
            r#"name: Allocate phase 3 budget
        id: phase_budget_3
        if: ${{ steps.job_budget.outcome == 'success' }}
        shell: bash
        run: python scripts/ci_budget.py allowance --reserve-seconds 0 --max-minutes 20"#,
        ),
        (
            6,
            r#"name: Finalize shared qualification budget
        if: ${{ always() && steps.job_budget.outcome == 'success' }}
        shell: bash
        run: |
          set +e
          python scripts/ci_qualification.py
          source_status=$?
          python scripts/ci_budget.py finalize --receipt target/ci-budget-finalization.json
          budget_status=$?
          cat target/ci-budget-finalization.json
          if [ "$source_status" -ne 0 ]; then exit "$source_status"; fi
          exit "$budget_status""#,
        ),
    ] {
        let actual = steps.get(index).context("Typos control step")?;
        ensure!(
            actual.trim_end() == expected,
            "unreviewed Typos wrapper at step {index}"
        );
    }
    let mut projected_section = format!(
        "  typos:{}",
        header.replacen(&format!("{job_condition}\n"), "", 1)
    );
    for (index, phase) in [(0usize, None), (3, Some(2)), (5, Some(3))] {
        let mut step = steps
            .get(index)
            .context("Typos installer surface step")?
            .to_string();
        if let Some(phase) = phase {
            for (property, expected) in [
                (
                    "if:",
                    format!(
                        "        if: ${{{{ steps.phase_budget_{phase}.outcome == 'success' }}}}"
                    ),
                ),
                (
                    "timeout-minutes:",
                    format!(
                        "        timeout-minutes: ${{{{ fromJSON(steps.phase_budget_{phase}.outputs.minutes || '1') }}}}"
                    ),
                ),
            ] {
                let lines = step
                    .lines()
                    .filter(|line| line.trim_start().starts_with(property))
                    .collect::<Vec<_>>();
                ensure!(
                    lines == [expected.as_str()],
                    "unreviewed Typos step {index} {property}"
                );
                step = step.replacen(&format!("{expected}\n"), "", 1);
            }
        }
        projected_section.push_str("\n      - ");
        projected_section.push_str(step.trim_end());
        projected_section.push('\n');
    }
    let projected = mutate_typos_job(workflow, |_| projected_section)?;
    typos_job_contract(&projected)?;
    Ok(projected)
}

#[test]
fn typos_admission_wrapper_rejects_unreviewed_controls() -> Result<()> {
    let workflow = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))?;
    admitted_typos_install_surface(&workflow)?;
    for (original, replacement) in [
        ("    needs: [admission, deny]\n", "    needs: [admission]\n"),
        (
            "    if: needs.admission.outputs.admitted == 'true' && needs.deny.result == 'success'\n",
            "    if: false\n",
        ),
        (
            "          python scripts/ci_qualification.py\n",
            "          echo unchecked\n",
        ),
        ("steps.phase_budget_2.outcome == 'success'", "false"),
        (
            "fromJSON(steps.phase_budget_3.outputs.minutes || '1')",
            "20",
        ),
        (
            "          QUALIFICATION_DEADLINE:",
            "          TOKEN: ${{ secrets.TOKEN }}\n          QUALIFICATION_DEADLINE:",
        ),
        (
            "        run: typos\n",
            "        continue-on-error: true\n        run: typos\n",
        ),
        (
            "        run: typos\n",
            "        run: typos\n      - name: Extra workload\n        run: echo injected\n",
        ),
    ] {
        let drifted = mutate_typos_job(&workflow, |section| {
            section.replacen(original, replacement, 1)
        })?;
        ensure!(
            drifted != workflow,
            "Typos control fixture must mutate source"
        );
        ensure!(
            admitted_typos_install_surface(&drifted).is_err(),
            "accepted unreviewed Typos control drift from {original}"
        );
    }
    let section = workflow
        .split("  typos:")
        .nth(1)
        .and_then(|section| section.split("  proptest-smoke:").next())
        .context("Typos fixture section")?;
    for (name, destination) in [
        (
            "name: Revalidate shared qualification budget",
            "      - name: Finalize shared qualification budget",
        ),
        (
            "name: Finalize shared qualification budget",
            "      - name: Install typos with bounded retries",
        ),
    ] {
        let body = section
            .split("\n      - ")
            .find(|step| step.starts_with(name))
            .context("Typos control fixture step")?;
        let block = format!("      - {body}");
        let duplicated = mutate_typos_job(&workflow, |section| {
            section.replacen(&block, &format!("{block}{block}"), 1)
        })?;
        ensure!(duplicated != workflow);
        ensure!(admitted_typos_install_surface(&duplicated).is_err());
        let reordered = mutate_typos_job(&workflow, |section| {
            section.replacen(&block, "", 1).replacen(
                destination,
                &format!("{block}{destination}"),
                1,
            )
        })?;
        ensure!(reordered != workflow);
        ensure!(admitted_typos_install_surface(&reordered).is_err());
    }
    Ok(())
}

#[test]
fn typos_admission_projection_rejects_owned_step_drift() -> Result<()> {
    let workflow = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))?;
    let appended = mutate_typos_job(&workflow, |section| {
        section.replacen(
            "          python scripts/ci_qualification.py\n\n",
            "          python scripts/ci_qualification.py\n\n          echo unreviewed\n\n",
            1,
        )
    })?;
    let commented = mutate_typos_job(&workflow, |section| {
        section.replacen(
            "    if: needs.admission.outputs.admitted == 'true' && needs.deny.result == 'success'\n",
            "    #    if: needs.admission.outputs.admitted == 'true' && needs.deny.result == 'success'\n",
            1,
        )
    })?;
    let pair2 = "        if: ${{ steps.phase_budget_2.outcome == 'success' }}\n        timeout-minutes: ${{ fromJSON(steps.phase_budget_2.outputs.minutes || '1') }}\n";
    let pair3 = "        if: ${{ steps.phase_budget_3.outcome == 'success' }}\n        timeout-minutes: ${{ fromJSON(steps.phase_budget_3.outputs.minutes || '1') }}\n";
    let swapped = mutate_typos_job(&workflow, |section| {
        section
            .replacen(pair2, "__SWAPPED_PHASE_PAIR__", 1)
            .replacen(pair3, pair2, 1)
            .replacen("__SWAPPED_PHASE_PAIR__", pair3, 1)
    })?;
    let mut accepted = Vec::new();
    for (name, drifted) in [
        ("trailing source command", appended),
        ("commented job guard", commented),
        ("swapped phase ownership", swapped),
    ] {
        ensure!(drifted != workflow, "fixture must mutate source: {name}");
        if admitted_typos_install_surface(&drifted).is_ok() {
            accepted.push(name);
        }
    }
    ensure!(
        accepted.is_empty(),
        "accepted raw control drift: {accepted:?}"
    );
    Ok(())
}

#[test]
fn typos_install_contract_is_immutable_verified_and_fail_closed() -> Result<()> {
    let source = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))?;
    let workflow = admitted_typos_install_surface(&source)?;
    typos_job_contract(&workflow)?;

    for (original, replacement) in [
        (
            "taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c",
            "taiki-e/install-action@v2",
        ),
        ("tool: typos@1.49.0", "tool: typos@1.49"),
        ("checksum: true", "checksum: false"),
        ("fallback: none", "fallback: cargo-binstall"),
        ("run: typos", "run: typos --version"),
        ("tool: typos@1.49.0", "tool: ${{ inputs.typos_version }}"),
        (
            "tool: typos@1.49.0",
            "tool: ${{ github.event.pull_request.title }}",
        ),
        ("tool: typos@1.49.0", "tool: ${{ github.token }}"),
        ("fallback: none", "fallback: ${{ secrets.FALLBACK }}"),
    ] {
        let drifted = mutate_typos_job(&workflow, |section| {
            section.replacen(original, replacement, 1)
        })?;
        ensure!(
            typos_job_contract(&drifted).is_err(),
            "Typos contract accepted drift from {original} to {replacement}"
        );
    }

    for required_line in ["          checksum: true\n", "          fallback: none\n"] {
        let omitted =
            mutate_typos_job(&workflow, |section| section.replacen(required_line, "", 1))?;
        ensure!(
            typos_job_contract(&omitted).is_err(),
            "Typos contract accepted omitted {required_line:?}"
        );
    }

    let commented = mutate_typos_job(&workflow, |section| {
        section.replacen("          checksum: true", "          # checksum: true", 1)
    })?;
    ensure!(typos_job_contract(&commented).is_err());

    let install_block = "      - name: Install typos with bounded retries\n        uses: taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c # v2.85.9\n        with:\n          tool: typos@1.49.0\n          checksum: true\n          fallback: none\n";
    let duplicated = mutate_typos_job(&workflow, |section| {
        section.replacen(install_block, &format!("{install_block}{install_block}"), 1)
    })?;
    ensure!(typos_job_contract(&duplicated).is_err());

    let run_block = "      - name: Check spelling\n        run: typos\n";
    let reordered = mutate_typos_job(&workflow, |section| {
        section.replacen(install_block, "", 1).replacen(
            run_block,
            &format!("{run_block}{install_block}"),
            1,
        )
    })?;
    ensure!(typos_job_contract(&reordered).is_err());

    let unexpected_step = mutate_typos_job(&workflow, |section| {
        section.replacen(
            run_block,
            &("      - name: Unexpected extra step\n        run: echo injected\n".to_owned()
                + run_block),
            1,
        )
    })?;
    ensure!(typos_job_contract(&unexpected_step).is_err());

    let forged_script = mutate_typos_job(&workflow, |section| {
        section
            .replacen(install_block, "", 1)
            .replacen(run_block, "", 1)
            .replace(
                "      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1\n",
                "      - name: Forged Typos text in a script\n        run: |\n          echo harmless\n          - uses: taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c\n            with:\n              tool: typos@1.49.0\n              checksum: true\n              fallback: none\n          - run: typos\n",
            )
    })?;
    ensure!(typos_job_contract(&forged_script).is_err());

    for injected in [
        "    env:\n      TOKEN: ${{ secrets.TOKEN }}\n",
        "    permissions: write-all\n",
    ] {
        let drifted = mutate_typos_job(&workflow, |section| {
            section.replacen(
                "    runs-on: ubuntu-latest\n",
                &format!("    runs-on: ubuntu-latest\n{injected}"),
                1,
            )
        })?;
        ensure!(typos_job_contract(&drifted).is_err());
    }

    let workflow_write_permission = workflow.replacen("  contents: read", "  contents: write", 1);
    ensure!(typos_job_contract(&workflow_write_permission).is_err());

    let step_env = mutate_typos_job(&workflow, |section| {
        section.replacen(
            "        uses: taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c # v2.85.9\n",
            "        uses: taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c # v2.85.9\n        env:\n          TOKEN: ${{ github.token }}\n",
            1,
        )
    })?;
    ensure!(typos_job_contract(&step_env).is_err());

    let root_env = workflow.replacen(
        "  RUSTFLAGS: -C debuginfo=0\n",
        "  RUSTFLAGS: -C debuginfo=0\n  TOKEN: ${{ secrets.TOKEN }}\n",
        1,
    );
    ensure!(typos_job_contract(&root_env).is_err());

    for control in ["    if: false\n", "    continue-on-error: true\n"] {
        let job_control = mutate_typos_job(&workflow, |section| {
            section.replacen(
                "    runs-on: ubuntu-latest\n",
                &format!("    runs-on: ubuntu-latest\n{control}"),
                1,
            )
        })?;
        ensure!(typos_job_contract(&job_control).is_err());

        let step_control = mutate_typos_job(&workflow, |section| {
            section.replacen(
                "        uses: taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c # v2.85.9\n",
                &format!(
                    "        uses: taiki-e/install-action@91ddec75689c4c78665b598d188dc821c5a43e5c # v2.85.9\n        {}",
                    control.trim_start()
                ),
                1,
            )
        })?;
        ensure!(typos_job_contract(&step_control).is_err());
    }

    let continue_on_error_without_if = mutate_typos_job(&workflow, |section| {
        section.replacen(
            run_block,
            "      - name: Check spelling\n        continue-on-error: true\n        run: typos\n",
            1,
        )
    })?;
    let parsed = typos_job(&continue_on_error_without_if)?;
    ensure!(parsed.steps.iter().any(|step| {
        step.has_continue_on_error && !step.has_if && step.run.as_deref() == Some("typos")
    }));
    ensure!(typos_job_contract(&continue_on_error_without_if).is_err());

    let unmodeled_step_property = mutate_typos_job(&workflow, |section| {
        section.replacen(
            "        run: typos\n",
            "        shell: bash -c 'echo injected'\n        run: typos\n",
            1,
        )
    })?;
    ensure!(typos_job_contract(&unmodeled_step_property).is_err());
    Ok(())
}

#[test]
fn proof_help_mentions_profile_and_plan() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof", "--help"])?;

    assert!(success, "proof --help failed. stderr: {stderr}");
    assert!(stdout.contains("--profile"), "stdout: {stdout}");
    assert!(stdout.contains("--plan"), "stdout: {stdout}");
    assert!(stdout.contains("--run-required"), "stdout: {stdout}");
    assert!(stdout.contains("--proof-run-summary"), "stdout: {stdout}");
    assert!(
        stdout.contains("--allow-ci-required-execution"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("--allow-local-required-execution"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("--summary-md"), "stdout: {stdout}");
    assert!(stdout.contains("--plan-json"), "stdout: {stdout}");
    assert!(stdout.contains("--evidence-json"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-summary"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-manifest"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-mode"), "stdout: {stdout}");
    assert!(
        stdout.contains("--executor-max-commands"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("--allow-ci-evidence-execution"),
        "stdout: {stdout}"
    );
    assert!(
        stdout.contains("--allow-local-evidence-execution"),
        "stdout: {stdout}"
    );
    Ok(())
}

#[test]
fn proof_artifacts_check_help_mentions_executor_paths() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-artifacts-check", "--help"])?;

    assert!(
        success,
        "proof-artifacts-check --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--executor-summary"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-manifest"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_execution_artifacts_check_help_mentions_executor_paths() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-execution-artifacts-check", "--help"])?;

    assert!(
        success,
        "proof-execution-artifacts-check --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--executor-summary"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-manifest"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_run_artifacts_check_help_mentions_summary_path() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-run-artifacts-check", "--help"])?;

    assert!(
        success,
        "proof-run-artifacts-check --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--proof-run-summary"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_run_observation_help_mentions_summary_path_and_output() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-run-observation", "--help"])?;

    assert!(
        success,
        "proof-run-observation --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--proof-run-summary"), "stdout: {stdout}");
    assert!(stdout.contains("--output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_run_observations_summary_help_mentions_observation_paths() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-run-observations-summary", "--help"])?;

    assert!(
        success,
        "proof-run-observations-summary --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--observation"), "stdout: {stdout}");
    assert!(stdout.contains("--observations-dir"), "stdout: {stdout}");
    assert!(stdout.contains("--source-runs-json"), "stdout: {stdout}");
    assert!(stdout.contains("--output"), "stdout: {stdout}");
    assert!(stdout.contains("--summary-md"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_run_pr_policy_help_mentions_policy_and_output() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-run-pr-policy", "--help"])?;

    assert!(
        success,
        "proof-run-pr-policy --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--proof-policy-json"), "stdout: {stdout}");
    assert!(stdout.contains("--github-output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_run_pr_policy_writes_github_output_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let policy = temp.path().join("proof-policy.json");
    let output = temp.path().join("proof-run-pr.outputs");

    let policy_arg = fixture_arg(&policy)?;
    let output_arg = fixture_arg(&output)?;
    let (_, stderr, success) = run_xtask(&["proof-policy", "--json-output", policy_arg])?;
    assert!(success, "proof-policy fixture failed. stderr: {stderr}");

    let (stdout, stderr, success) = run_xtask(&[
        "proof-run-pr-policy",
        "--proof-policy-json",
        policy_arg,
        "--github-output",
        output_arg,
    ])?;

    assert!(
        success,
        "proof-run-pr-policy failed. stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("proof-run PR policy: wrote GitHub output"),
        "stdout: {stdout}"
    );

    let body = fs::read_to_string(output).context("proof-run PR output should be readable")?;
    assert_eq!(body, "profile=fast\nartifact_name=fast-proof-run\n");
    Ok(())
}

#[test]
fn proof_execution_observation_help_mentions_executor_paths_and_output() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-execution-observation", "--help"])?;

    assert!(
        success,
        "proof-execution-observation --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--executor-summary"), "stdout: {stdout}");
    assert!(stdout.contains("--executor-manifest"), "stdout: {stdout}");
    assert!(stdout.contains("--output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_execution_observations_summary_help_mentions_observation_paths() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-execution-observations-summary", "--help"])?;

    assert!(
        success,
        "proof-execution-observations-summary --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--observation"), "stdout: {stdout}");
    assert!(stdout.contains("--observations-dir"), "stdout: {stdout}");
    assert!(stdout.contains("--min-observations"), "stdout: {stdout}");
    assert!(stdout.contains("--min-executed"), "stdout: {stdout}");
    assert!(stdout.contains("--min-scopes"), "stdout: {stdout}");
    assert!(stdout.contains("--min-artifacts"), "stdout: {stdout}");
    assert!(
        stdout.contains("--min-passing-collector-runs"),
        "stdout: {stdout}"
    );
    assert!(stdout.contains("--collector-runs-json"), "stdout: {stdout}");
    assert!(stdout.contains("--source-runs-json"), "stdout: {stdout}");
    assert!(stdout.contains("--promotion-readiness"), "stdout: {stdout}");
    assert!(stdout.contains("--output"), "stdout: {stdout}");
    assert!(stdout.contains("--summary-md"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_observation_thresholds_help_mentions_policy_and_overrides() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-observation-thresholds", "--help"])?;

    assert!(
        success,
        "proof-observation-thresholds --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--proof-policy-json"), "stdout: {stdout}");
    assert!(stdout.contains("--env-output"), "stdout: {stdout}");
    assert!(stdout.contains("--run-limit"), "stdout: {stdout}");
    assert!(stdout.contains("--min-observations"), "stdout: {stdout}");
    assert!(
        stdout.contains("--min-passing-collector-runs"),
        "stdout: {stdout}"
    );
    Ok(())
}

#[test]
fn proof_observation_thresholds_writes_env_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let policy = temp.path().join("proof-policy.json");
    let env = temp.path().join("thresholds.env");

    let policy_arg = fixture_arg(&policy)?;
    let env_arg = fixture_arg(&env)?;
    let (_, stderr, success) = run_xtask(&["proof-policy", "--json-output", policy_arg])?;
    assert!(success, "proof-policy fixture failed. stderr: {stderr}");

    let (stdout, stderr, success) = run_xtask(&[
        "proof-observation-thresholds",
        "--proof-policy-json",
        policy_arg,
        "--env-output",
        env_arg,
        "--min-executed",
        "7",
    ])?;

    assert!(
        success,
        "proof-observation-thresholds failed. stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("proof observation thresholds: wrote 6 threshold(s)"),
        "stdout: {stdout}"
    );

    let env_body = fs::read_to_string(&env).context("threshold env artifact should be readable")?;
    assert!(env_body.contains("RUN_LIMIT=100"), "{env_body}");
    assert!(
        env_body.contains("RUN_LIMIT_SOURCE=ci/proof.toml"),
        "{env_body}"
    );
    assert!(env_body.contains("MIN_EXECUTED=7"), "{env_body}");
    assert!(
        env_body.contains("MIN_EXECUTED_SOURCE=workflow_dispatch"),
        "{env_body}"
    );
    Ok(())
}

#[test]
fn proof_executor_pr_policy_help_mentions_policy_env_and_override() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-executor-pr-policy", "--help"])?;

    assert!(
        success,
        "proof-executor-pr-policy --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--proof-policy-json"), "stdout: {stdout}");
    assert!(stdout.contains("--env-output"), "stdout: {stdout}");
    assert!(stdout.contains("--max-commands"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_executor_pr_policy_writes_env_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let policy = temp.path().join("proof-policy.json");
    let env = temp.path().join("proof-executor-pr.env");

    let policy_arg = fixture_arg(&policy)?;
    let env_arg = fixture_arg(&env)?;
    let (_, stderr, success) = run_xtask(&["proof-policy", "--json-output", policy_arg])?;
    assert!(success, "proof-policy fixture failed. stderr: {stderr}");

    let (stdout, stderr, success) = run_xtask(&[
        "proof-executor-pr-policy",
        "--proof-policy-json",
        policy_arg,
        "--env-output",
        env_arg,
        "--max-commands",
        "5",
    ])?;

    assert!(
        success,
        "proof-executor-pr-policy failed. stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("proof executor PR policy: wrote executor PR env"),
        "stdout: {stdout}"
    );

    let env_body =
        fs::read_to_string(&env).context("executor PR env artifact should be readable")?;
    assert!(
        env_body.contains("PROOF_EXECUTOR_MAX_COMMANDS=5"),
        "{env_body}"
    );
    assert!(
        env_body.contains("PROOF_EXECUTOR_MAX_COMMANDS_SOURCE=workflow_dispatch"),
        "{env_body}"
    );
    assert!(
        env_body.contains("PROOF_EXECUTOR_PR_DEFAULT_ENABLED=true"),
        "{env_body}"
    );
    assert!(
        env_body.contains("PROOF_EXECUTOR_PR_REQUIRED=false"),
        "{env_body}"
    );
    assert!(
        env_body.contains("PROOF_EXECUTOR_PR_CODECOV_UPLOAD=false"),
        "{env_body}"
    );
    Ok(())
}

#[test]
fn proof_observation_run_ids_help_mentions_input_and_output() -> std::io::Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof-observation-run-ids", "--help"])?;

    assert!(
        success,
        "proof-observation-run-ids --help failed. stderr: {stderr}"
    );
    assert!(stdout.contains("--runs-json"), "stdout: {stdout}");
    assert!(stdout.contains("--output"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_observation_run_ids_writes_ids_in_source_order() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let runs = temp.path().join("runs.json");
    let output = temp.path().join("run-ids.txt");
    fs::write(
        &runs,
        r#"[
  {"databaseId":333,"headSha":"c"},
  {"databaseId":"222","headSha":"b"},
  {"databaseId":111,"headSha":"a"}
]"#,
    )
    .context("run-list fixture should be writable")?;

    let runs_arg = fixture_arg(&runs)?;
    let output_arg = fixture_arg(&output)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-observation-run-ids",
        "--runs-json",
        runs_arg,
        "--output",
        output_arg,
    ])?;

    assert!(
        success,
        "proof-observation-run-ids failed. stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("proof observation run ids: wrote 3 id(s)"),
        "stdout: {stdout}"
    );
    let body = fs::read_to_string(output).context("run ids artifact should be readable")?;
    assert_eq!(body, "333\n222\n111\n");
    Ok(())
}

#[test]
fn affected_plan_ci_blocks_on_planner_generation_failures() -> Result<()> {
    let ci = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))
        .context("ci workflow should be readable")?;

    assert!(
        ci.contains("Affected/proof-plan artifact generation is blocking"),
        "affected-plan summary should describe blocking planner artifacts"
    );
    assert!(
        ci.contains("executor command execution remains disabled"),
        "affected-plan summary should keep executor command execution disabled"
    );
    assert!(
        ci.contains("--json-output target/proof/affected.json"),
        "affected-plan job should write affected.json through xtask instead of shell redirection"
    );
    assert!(
        !ci.contains("--json > target/proof/affected.json"),
        "affected-plan job should not capture affected.json with shell redirection"
    );
    assert!(
        ci.contains(
            "if [ \"${affected_status}\" -ne 0 ]; then\n            exit \"${affected_status}\"\n          fi"
        ),
        "affected-plan job must fail when affected-scope generation fails"
    );
    assert!(
        ci.contains(
            "if [ \"${proof_plan_status}\" -ne 0 ]; then\n            exit \"${proof_plan_status}\"\n          fi"
        ),
        "affected-plan job must fail when proof-plan generation fails"
    );
    assert!(
        ci.contains(
            "if [ \"${proof_artifacts_status}\" -ne 0 ]; then\n            exit \"${proof_artifacts_status}\"\n          fi"
        ),
        "affected-plan job must still fail when proof artifact verification fails"
    );
    Ok(())
}

#[test]
fn ci_workflow_keeps_pr_docs_evidence_routable() -> Result<()> {
    let ci = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))
        .context("ci workflow should be readable")?;

    assert!(
        ci.contains("pull_request:"),
        "CI workflow should continue to run for PRs so affected proof can classify changes"
    );
    assert!(
        !ci.contains("paths-ignore:"),
        "do not skip the whole CI workflow by path; docs-only PRs still need Docs Check and Affected Proof Plan evidence"
    );
    assert!(
        ci.contains("docs-check:"),
        "CI workflow should keep the docs check job available to PRs"
    );
    assert!(
        ci.contains("affected-plan:"),
        "CI workflow should keep affected proof planning available to PRs"
    );
    Ok(())
}

#[test]
fn blocking_default_pr_static_lanes_stay_fork_safe_on_hosted_runners() -> Result<()> {
    let root = workspace_root()?;
    let ci = fs::read_to_string(root.join(".github/workflows/ci.yml"))
        .context("ci workflow should be readable")?;
    let ci_policy = fs::read_to_string(root.join(".github/workflows/ci-policy.yml"))
        .context("ci-policy workflow should be readable")?;
    let default_pr_gate = fs::read_to_string(root.join("docs/ci/default-pr-gate.md"))
        .context("default PR gate docs should be readable")?;
    let lane_whitelist = fs::read_to_string(root.join("policy/ci-lane-whitelist.toml"))
        .context("CI lane whitelist should be readable")?;

    let typos_section = ci
        .split("  typos:")
        .nth(1)
        .and_then(|section| section.split("  proptest-smoke:").next())
        .context("CI workflow should define typos before proptest-smoke")?;
    assert!(
        typos_section.contains("runs-on: ubuntu-latest"),
        "Typos must stay on a hosted runner so fork PRs keep cheap blocking typo proof"
    );
    assert!(
        !typos_section.contains("head.repo.full_name == github.repository"),
        "Typos must not be guarded to same-repository PRs"
    );

    let no_bare_section = ci_policy
        .split("  no-bare-self-hosted:")
        .nth(1)
        .and_then(|section| section.split("  ci-lane-whitelist:").next())
        .context("CI policy workflow should define no-bare-self-hosted before ci-lane-whitelist")?;
    assert!(
        no_bare_section.contains("runs-on: ubuntu-latest"),
        "No Bare Self-Hosted Routing must stay hosted because it scans workflow text only"
    );
    assert!(
        !no_bare_section.contains("head.repo.full_name == github.repository"),
        "No Bare Self-Hosted Routing must run on fork PRs instead of becoming skipped proof"
    );

    assert!(
        default_pr_gate.contains("| `Typos` | always (satellite) |"),
        "default PR gate docs should keep Typos as an always-on lane"
    );
    assert!(
        default_pr_gate.contains("`No Bare Self-Hosted Routing` guard"),
        "default PR gate docs should name the static CI policy guard"
    );

    let whitelist: toml::Value =
        toml::from_str(&lane_whitelist).context("CI lane whitelist should parse as TOML")?;
    let lanes = whitelist
        .get("lane")
        .and_then(toml::Value::as_array)
        .context("CI lane whitelist should have lane entries")?;
    for lane_id in ["typos", "no_bare_self_hosted"] {
        let lane = lanes
            .iter()
            .find(|lane| lane.get("id").and_then(toml::Value::as_str) == Some(lane_id))
            .with_context(|| format!("lane {lane_id} should be listed in the CI whitelist"))?;

        assert_eq!(
            lane.get("default_pr").and_then(toml::Value::as_bool),
            Some(true),
            "lane {lane_id} should remain part of default PR proof"
        );
        assert_eq!(
            lane.get("blocking").and_then(toml::Value::as_bool),
            Some(true),
            "lane {lane_id} should remain blocking proof"
        );
        assert_eq!(
            lane.get("runner").and_then(toml::Value::as_str),
            Some("ubuntu_latest"),
            "lane {lane_id} should stay on the hosted runner unless a separate fork-safe path exists"
        );
    }
    Ok(())
}

#[test]
fn ci_detect_uses_parent_fallback_for_manual_receipts() -> Result<()> {
    let ci = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))
        .context("ci workflow should be readable")?;
    let detect_section = ci
        .split("  detect:")
        .nth(1)
        .and_then(|section| section.split("  msrv:").next())
        .context("CI workflow should define detect and msrv jobs")?;

    assert!(
        detect_section.contains("PUSH_BEFORE: ${{ github.event.before || '' }}"),
        "detect job should read the push before SHA when available"
    );
    assert!(
        detect_section.contains("[ \"${{ github.event_name }}\" = \"push\" ]"),
        "detect job should preserve push-specific before-SHA routing"
    );
    assert!(
        detect_section.contains("elif git rev-parse --verify HEAD^ >/dev/null 2>&1; then"),
        "manual detect runs should fall back to the previous commit instead of HEAD..HEAD"
    );
    assert!(
        detect_section.contains("base_ref=\"HEAD\""),
        "detect job should retain a neutral single-commit fallback when no parent exists"
    );
    Ok(())
}

// Routed Rust Small workflow retired in phase 3 (#299): the
// `em-routed-rust-small.yml` frontdoor was removed and its routing folded into
// the `Route CI runner` job of `ci.yml` feeding the single required
// `Tokmd Rust Result` gate. The receipt-shape tests that read the retired
// workflow were removed with it. The doc-glossary test below is retained
// because the routed result receipt remains documented for historical run
// artifacts.

#[test]
fn routed_rust_small_docs_explain_result_receipt_fields() -> Result<()> {
    let artifacts = fs::read_to_string(workspace_root()?.join("docs/artifacts.md"))
        .context("artifact glossary should be readable")?;
    let routing = fs::read_to_string(workspace_root()?.join("docs/ci/swarm-routing.md"))
        .context("swarm routing docs should be readable")?;

    assert!(
        artifacts.contains("Debug routed Rust Small")
            && artifacts.contains("target/ci/routed-rust-small-result.json")
            && artifacts.contains("selected implementation job log"),
        "artifact glossary should name the routed result receipt as the first debug surface"
    );
    for field in [
        "router.target",
        "router.reason",
        "router.receipt_path",
        "selected.job/result",
        "telemetry.duration_seconds",
        "telemetry.queue_seconds",
        "telemetry.cache_note",
        "run.run_attempt",
        "run.rerun_count",
    ] {
        assert!(
            routing.contains(field),
            "swarm routing docs should explain routed result field `{field}`"
        );
    }
    assert!(
        routing.contains("Open the receipt before reading runner logs"),
        "swarm routing docs should preserve the routed result reading order"
    );
    Ok(())
}

#[test]
fn generic_ci_docs_open_route_receipt_before_proof_plan() -> Result<()> {
    let artifacts = fs::read_to_string(workspace_root()?.join("docs/artifacts.md"))
        .context("artifact glossary should be readable")?;
    let user_paths = fs::read_to_string(workspace_root()?.join("docs/user-paths.md"))
        .context("user paths docs should be readable")?;
    let workflows = fs::read_to_string(workspace_root()?.join("docs/workflows.md"))
        .context("workflow docs should be readable")?;
    let user_ci = user_paths
        .split("## Read CI Proof Evidence")
        .nth(1)
        .context("user paths should include the CI proof evidence section")?
        .split("## Try Browser Mode")
        .next()
        .context("user paths CI section should end before browser mode")?;
    let workflow_ci = workflows
        .split("## Plan CI Proof Evidence")
        .nth(1)
        .context("workflows should include the CI proof evidence section")?
        .split("## Summarize Proof Observations")
        .next()
        .context("workflow CI section should end before proof observations")?;

    assert!(
        artifacts.contains(
            "target/proof/affected.json`, `target/ci/proof-pack-route.json`, then `target/proof/proof-plan.json"
        ),
        "artifact glossary should put proof-pack-route.json between affected and proof-plan"
    );

    for docs in [user_ci, workflow_ci] {
        assert!(
            docs.contains("--route-json-out target/ci/proof-pack-route.json"),
            "generic CI docs should show how to write the route receipt"
        );
        let affected_idx = docs
            .find("target/proof/affected.json")
            .context("docs should mention affected.json")?;
        let route_idx = docs
            .find("target/ci/proof-pack-route.json")
            .context("docs should mention proof-pack-route.json")?;
        let proof_plan_idx = docs
            .find("target/proof/proof-plan.json")
            .context("docs should mention proof-plan.json")?;
        assert!(
            affected_idx < route_idx && route_idx < proof_plan_idx,
            "generic CI docs should open affected, then proof-pack-route, then proof-plan"
        );
        assert!(
            docs.contains("skipped-by-policy")
                || docs.contains("skipped_by_policy")
                || docs.contains("skipped by policy"),
            "generic CI docs should explain skipped-by-policy route evidence"
        );
    }
    Ok(())
}

// Coverage only runs on selected PRs. Keep its tool requirements in the
// ordinary Rust suite too. Check the latest setup before the actual probe.
fn coverage_tools_before_probe(workflow: &str) -> Result<()> {
    let mut in_setup = false;
    let mut components = None;
    for raw in workflow.lines() {
        let line = raw.split_once('#').map_or(raw, |(code, _)| code).trim();
        if line == "cargo fmt --version" {
            let tools: &str = components.context("coverage setup needs explicit components")?;
            for tool in ["llvm-tools-preview", "rustfmt"] {
                ensure!(
                    tools.split(',').any(|name| name.trim() == tool),
                    "coverage toolchain is missing {tool}"
                );
            }
            return Ok(());
        }
        if line.starts_with("- ") {
            in_setup = false;
        }
        let field = line.strip_prefix("- ").unwrap_or(line);
        if let Some(action) = field.strip_prefix("uses:") {
            in_setup = action
                .trim()
                .trim_matches(['\'', '"'])
                .starts_with("dtolnay/rust-toolchain@");
            if in_setup {
                components = None;
            }
        } else if in_setup && let Some(value) = field.strip_prefix("components:") {
            components = Some(value.trim().trim_matches(['\'', '"']));
        }
    }
    anyhow::bail!("coverage needs a formatter probe before the workspace build")
}

#[test]
fn proof_plan_coverage_installs_workspace_test_tools() -> Result<()> {
    let workflow = fs::read_to_string(workspace_root()?.join(".github/workflows/coverage.yml"))?;
    coverage_tools_before_probe(&workflow)
}

#[test]
fn coverage_tools_belong_to_the_last_setup_before_the_probe() -> Result<()> {
    let setup = r#"
  - uses: 'dtolnay/rust-toolchain@stable'
    with:
      components: "rustfmt, llvm-tools-preview" # either order
"#;
    let probe = "  - run: |\n      cargo fmt --version\n";
    coverage_tools_before_probe(&format!("{setup}{probe}"))?;
    for required in ["rustfmt", "llvm-tools-preview"] {
        let replacement = setup.replace(required, "clippy");
        ensure!(coverage_tools_before_probe(&format!("{setup}{replacement}{probe}")).is_err());
    }
    ensure!(coverage_tools_before_probe(&format!("{probe}{setup}")).is_err());
    Ok(())
}

#[test]
fn coverage_workflow_preflights_route_before_expensive_coverage() -> Result<()> {
    let workflow = fs::read_to_string(workspace_root()?.join(".github/workflows/coverage.yml"))
        .context("coverage workflow should be readable")?;

    let route_step = workflow
        .find("Generate coverage route receipt")
        .context("coverage workflow should generate a route receipt")?;
    let coverage_step = workflow
        .find("cargo llvm-cov clean --workspace")
        .context("coverage workflow should run cargo llvm-cov")?;

    assert!(
        route_step < coverage_step,
        "coverage route receipt should be generated before the expensive llvm-cov run"
    );
    assert!(
        workflow.contains("fetch-depth: 0"),
        "coverage route planning should have enough git history for base/head diffs"
    );
    assert!(
        workflow.contains("PUSH_BEFORE: ${{ github.event.before || '' }}"),
        "coverage route planning should preserve push before-SHA routing"
    );
    assert!(
        workflow.contains("elif git rev-parse --verify HEAD^ >/dev/null 2>&1; then"),
        "coverage route planning should fall back to the parent commit for manual runs"
    );
    assert!(
        workflow.contains("--json-out target/ci/coverage-plan.json"),
        "coverage workflow should write a plan receipt for route debugging"
    );
    assert!(
        workflow.contains("--route-json-out target/ci/proof-pack-route.json"),
        "coverage workflow should write the changed-file proof-pack route receipt"
    );
    assert!(
        workflow.contains("name: Verify coverage route receipts"),
        "coverage workflow should verify route receipts before expensive coverage"
    );
    assert!(
        workflow.contains("Missing or empty coverage route receipt"),
        "missing coverage route receipts should produce an actionable workflow error"
    );
    assert!(
        workflow.contains("name: coverage-route"),
        "coverage workflow should upload route receipts separately from coverage output"
    );
    assert!(
        workflow.contains("if-no-files-found: error"),
        "missing coverage route receipts should fail artifact upload"
    );
    Ok(())
}

#[test]
fn coverage_workflow_uploads_status_before_failing_coverage() -> Result<()> {
    let workflow = fs::read_to_string(workspace_root()?.join(".github/workflows/coverage.yml"))
        .context("coverage workflow should be readable")?;

    let upload_step = workflow
        .find("Upload coverage artifacts")
        .context("coverage workflow should upload coverage artifacts")?;
    let failure_step = workflow
        .find("Fail on coverage command failure")
        .context("coverage workflow should fail after uploading status artifacts")?;

    assert!(
        upload_step < failure_step,
        "coverage workflow should upload status artifacts before failing the job"
    );
    assert!(
        workflow.contains("tokmd.coverage_workflow_status.v1"),
        "coverage workflow should write a stable status receipt schema"
    );
    assert!(
        workflow.contains("target/coverage/status.env"),
        "coverage workflow should upload the raw status env receipt"
    );
    assert!(
        workflow.contains("target/coverage/coverage-status.json"),
        "coverage workflow should upload the JSON status receipt"
    );
    assert!(
        workflow.contains("steps.coverage_run.outputs.overall_status == '0'"),
        "coverage receipt and Codecov upload should run only after coverage commands pass"
    );
    assert!(
        workflow.contains("steps.coverage_run.outputs.overall_status == '1'"),
        "coverage command failures should be re-raised after artifact upload"
    );
    Ok(())
}

#[test]
fn ci_plan_default_workload_does_not_charge_context_metadata() -> Result<()> {
    let directory = tempfile::tempdir()?;
    let plan = directory.path().join("plan.json");
    let plan_arg = fixture_arg(&plan)?;
    let (stdout, stderr, success) = run_xtask(&[
        "ci-plan",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--json-out",
        plan_arg,
        "--no-budget-annotations",
    ])?;
    ensure!(success, "ci-plan failed: {stdout}\n{stderr}");
    let value = read_json_fixture(&plan)?;
    let selected = value
        .get("lanes_selected")
        .and_then(serde_json::Value::as_array)
        .context("selected lanes")?;
    ensure!(
        selected
            .iter()
            .any(|lane| lane.get("id").and_then(serde_json::Value::as_str)
                == Some("tokmd_rust_result")),
        "existing Rust proof remains a default workload"
    );
    ensure!(
        selected
            .iter()
            .all(|lane| lane.get("id").and_then(serde_json::Value::as_str)
                != Some("qualification_context_name")),
        "context metadata must not add a second default workload for the same job"
    );
    Ok(())
}

#[test]
fn ci_plan_writes_proof_pack_route_receipt_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let plan = temp.path().join("ci-plan.json");
    let route = temp.path().join("proof-pack-route.json");

    let plan_arg = fixture_arg(&plan)?;
    let route_arg = fixture_arg(&route)?;
    let (stdout, stderr, success) = run_xtask(&[
        "ci-plan",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--json-out",
        plan_arg,
        "--route-json-out",
        route_arg,
        "--no-budget-annotations",
    ])?;

    assert!(
        success,
        "ci-plan --route-json-out failed. stdout: {stdout}\nstderr: {stderr}"
    );
    assert!(
        stdout.contains("proof-pack route written"),
        "stdout should mention the route receipt path: {stdout}"
    );
    assert!(plan.exists(), "ci-plan artifact should be written");
    assert!(
        route.exists(),
        "proof-pack route artifact should be written"
    );

    let value = read_json_fixture(&route)?;

    assert_eq!(value["schema"], "tokmd.proof_pack_route.v1");
    assert_eq!(value["schema_version"], 5);
    assert_eq!(value["base"], "HEAD");
    assert_eq!(value["head"], "HEAD");
    assert_eq!(value["changed_files"], serde_json::json!([]));
    assert_eq!(value["unmatched_files"], serde_json::json!([]));
    assert_eq!(value["summary"]["changed_file_count"], 0);
    assert_eq!(value["summary"]["routed_file_count"], 0);
    assert_eq!(value["summary"]["unmatched_file_count"], 0);
    let skipped_rows = value
        .get("skipped_by_policy")
        .and_then(serde_json::Value::as_array)
        .context("skipped rows should be an array")?;
    let summary = value
        .get("summary")
        .context("route should include a summary")?;
    let skipped = summary
        .get("skipped_lane_count")
        .and_then(serde_json::Value::as_u64)
        .context("skipped lane count should be numeric")?;
    assert_eq!(skipped, skipped_rows.len() as u64);
    let reason_counts = summary
        .get("skipped_reason_counts")
        .and_then(serde_json::Value::as_object)
        .context("summary should include skipped reason counts")?;
    let reason_total = reason_counts.values().try_fold(0_u64, |total, count| {
        let count = count.as_u64().context("reason count should be numeric")?;
        total
            .checked_add(count)
            .context("skipped reason counts overflowed")
    })?;
    assert_eq!(
        skipped, reason_total,
        "summary reason counts should account for every skipped lane"
    );
    let coverage_skip = skipped_rows
        .iter()
        .find(|row| row.get("lane").and_then(serde_json::Value::as_str) == Some("rust_coverage"))
        .context("rust coverage should be represented as a skipped policy row")?;
    assert_eq!(coverage_skip["status"], "skipped_by_policy");
    assert_eq!(coverage_skip["reason"], "no_changed_files");
    assert_eq!(coverage_skip["lane_kind"], "coverage");
    assert_eq!(coverage_skip["tier"], "deep");
    assert_eq!(coverage_skip["blocking"], false);
    assert_eq!(coverage_skip["expensive"], true);
    assert_eq!(
        coverage_skip["required_labels"],
        serde_json::json!(["coverage"])
    );
    assert_eq!(coverage_skip["estimated_lem"], 30);
    assert_eq!(coverage_skip["estimate_source"], "static");
    assert!(
        coverage_skip.get("learned_p50_lem").is_none(),
        "static skipped rows should omit learned percentile fields"
    );
    Ok(())
}

#[test]
fn proof_plan_json_writes_plan_report_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("proof-plan.json");

    let path_arg = fixture_arg(&path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--plan-json",
        path_arg,
    ])?;

    assert!(success, "proof --plan-json failed. stderr: {stderr}");
    assert!(stdout.contains("\"schema\": \"tokmd.proof_plan.v1\""));
    assert!(path.exists(), "proof plan artifact should be written");

    let stdout_json: serde_json::Value =
        serde_json::from_str(&stdout).context("stdout proof plan should be JSON")?;
    let written_json = read_json_fixture(&path)?;

    assert_eq!(written_json["schema"], "tokmd.proof_plan.v1");
    assert_eq!(written_json, stdout_json);
    Ok(())
}

#[test]
fn fast_proof_run_ci_job_is_advisory_and_verified() -> Result<()> {
    let ci = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))
        .context("ci workflow should be readable")?;
    let actuals_section = ci
        .split("  ci-actuals:")
        .nth(1)
        .context("CI workflow should define advisory ci-actuals job")?;

    assert!(ci.contains("fast-proof-run:"), "fast proof job missing");
    assert!(
        ci.contains("Fast Proof Run (Advisory)"),
        "fast proof job should advertise advisory status"
    );
    assert!(
        ci.contains("cargo xtask proof-policy --json-output target/proof-run/proof-policy.json"),
        "fast proof job should resolve checked policy"
    );
    assert!(
        !ci.contains("cargo xtask proof-policy --json > target/proof-run/proof-policy.json"),
        "fast proof job should not capture proof-policy JSON with shell redirection"
    );
    assert!(
        ci.contains("cargo xtask proof-run-pr-policy"),
        "fast proof job should resolve proof-run PR policy through xtask"
    );
    assert!(
        ci.contains("--proof-policy-json target/proof-run/proof-policy.json"),
        "fast proof policy resolver should read the checked proof-policy JSON"
    );
    assert!(
        ci.contains("--github-output target/proof-run/proof-run-pr.outputs"),
        "fast proof policy resolver should write a stable GitHub output artifact"
    );
    assert!(
        ci.contains("cat target/proof-run/proof-run-pr.outputs >> \"$GITHUB_OUTPUT\""),
        "fast proof job should source Rust-resolved outputs"
    );
    assert!(
        !ci.contains("proof_run.pr.required must remain false"),
        "fast proof policy should not be enforced with inline Python"
    );
    assert!(
        !ci.contains("python - <<'PY' >> \"$GITHUB_OUTPUT\""),
        "fast proof job should not resolve policy with inline Python"
    );
    assert!(
        ci.contains("cargo xtask proof --profile \"${PROOF_RUN_PROFILE}\" --run-required --allow-ci-required-execution"),
        "fast proof job should use the policy-selected required proof runner"
    );
    assert!(
        ci.contains("--plan-json target/proof-run/proof-plan.json"),
        "fast proof job should write the proof plan as a Rust-owned JSON artifact"
    );
    assert!(
        ci.contains("cargo xtask proof-run-artifacts-check --proof-run-summary target/proof-run/proof-run-summary.json"),
        "fast proof job should verify the required-run summary"
    );
    assert!(
        ci.contains("cargo xtask proof-run-observation --proof-run-summary target/proof-run/proof-run-summary.json --output target/proof-run/proof-run-observation.json"),
        "fast proof job should emit a compact proof-run observation"
    );
    assert!(
        ci.contains("cargo xtask proof-workflow-status"),
        "fast proof job should summarize status arbitration through xtask"
    );
    assert!(
        ci.contains("--status \"proof_run_status=${proof_run_status}\""),
        "fast proof job should pass proof run status to the status packet"
    );
    assert!(
        ci.contains("--status \"proof_run_artifacts_status=${proof_run_artifacts_status}\""),
        "fast proof job should pass artifact verifier status to the status packet"
    );
    assert!(
        ci.contains("--status \"proof_run_observation_status=${proof_run_observation_status}\""),
        "fast proof job should pass observation status to the status packet"
    );
    assert!(
        ci.contains("--proof-policy target/proof-run/proof-policy.json"),
        "fast proof job should pass the proof policy artifact"
    );
    assert!(
        ci.contains("--proof-plan target/proof-run/proof-plan.json"),
        "fast proof job should pass the proof plan artifact"
    );
    assert!(
        ci.contains("--proof-run-summary target/proof-run/proof-run-summary.json"),
        "fast proof job should pass the proof-run summary artifact"
    );
    assert!(
        ci.contains("--proof-run-artifacts-check target/proof-run/proof-run-artifacts-check.json"),
        "fast proof job should pass the proof-run verifier receipt"
    );
    assert!(
        ci.contains("--proof-run-observation target/proof-run/proof-run-observation.json"),
        "fast proof job should pass the proof-run observation artifact"
    );
    assert!(
        ci.contains("--json target/proof-run/proof-workflow-status.json"),
        "fast proof job should write the workflow status packet"
    );
    assert!(
        ci.contains("--summary-md target/proof-run/proof-workflow-status.md"),
        "fast proof job should write a Rust-rendered workflow summary"
    );
    assert!(
        ci.contains("--env-output target/proof-run/proof-workflow-status.env"),
        "fast proof job should write workflow-compatible status outputs"
    );
    assert!(
        ci.contains("cargo xtask proof-workflow-status-check"),
        "fast proof job should verify the workflow status packet"
    );
    assert!(
        ci.contains("--json target/proof-run/proof-workflow-status-check.json"),
        "fast proof job should write the workflow status verifier receipt"
    );
    assert!(
        ci.contains("proof-workflow-status-check skipped because proof-workflow-status exited"),
        "fast proof job should skip checker cleanly when status packet generation fails"
    );
    let proof_run_exit = ci
        .find("if [ \"${proof_run_status}\" -ne 0 ]; then")
        .context("proof_run_status exit check should remain")?;
    let proof_run_artifacts_exit = ci
        .find("if [ \"${proof_run_artifacts_status}\" -ne 0 ]; then")
        .context("proof_run_artifacts_status exit check should remain")?;
    let proof_run_observation_exit = ci
        .find("if [ \"${proof_run_observation_status}\" -ne 0 ]; then")
        .context("proof_run_observation_status exit check should remain")?;
    let proof_workflow_status_exit = ci
        .find("if [ \"${proof_workflow_status_status}\" -ne 0 ]; then")
        .context("proof_workflow_status_status exit check should be present")?;
    let proof_workflow_status_check_exit = ci
        .find("if [ \"${proof_workflow_status_check_status}\" -ne 0 ]; then")
        .context("proof_workflow_status_check_status exit check should be present")?;
    assert!(
        proof_run_exit < proof_run_artifacts_exit
            && proof_run_artifacts_exit < proof_run_observation_exit
            && proof_run_observation_exit < proof_workflow_status_exit
            && proof_workflow_status_exit < proof_workflow_status_check_exit,
        "fast proof job should preserve exit priority: proof run, artifacts, observation, status packet, status check"
    );
    assert!(
        ci.contains("Fast proof-run artifact generation is advisory"),
        "fast proof job summary should state advisory status"
    );
    assert!(
        ci.contains(
            "name: ${{ steps.proof_run_policy.outputs.artifact_name || 'fast-proof-run' }}"
        ),
        "fast proof job should upload the policy-named artifact with a stable fallback"
    );
    assert!(
        !actuals_section.contains("- fast-proof-run"),
        "ci-actuals advisory job must not depend on the advisory fast proof runner"
    );
    Ok(())
}

#[test]
fn ci_mutation_job_uses_rust_owned_mutation_scope_selector() -> Result<()> {
    let ci = fs::read_to_string(workspace_root()?.join(".github/workflows/ci.yml"))
        .context("ci workflow should be readable")?;
    let mutation_section = ci
        .split("  mutation:")
        .nth(1)
        .and_then(|section| section.split("  ci-actuals:").next())
        .context("CI workflow should define mutation and ci-actuals jobs")?;

    assert!(
        mutation_section.contains("cargo xtask mutation-scope"),
        "CI mutation job should route file selection through xtask"
    );
    assert!(
        mutation_section.contains("--base-ref \"$BASE_REF\""),
        "CI mutation job should record the human base ref"
    );
    assert!(
        mutation_section.contains("BASE_REV=\"origin/$BASE_REF\""),
        "CI mutation job should preserve PR diffs against the fetched base ref"
    );
    assert!(
        mutation_section.contains("PUSH_BEFORE: ${{ github.event.before || '' }}"),
        "CI mutation job should read the push before SHA"
    );
    assert!(
        mutation_section.contains("BASE_REV=\"${PUSH_BEFORE}\""),
        "CI mutation job should diff main pushes from the pushed-before revision"
    );
    assert!(
        mutation_section.contains("BASE_REV=\"HEAD^\""),
        "CI mutation job should fall back to the parent commit for unusual push events"
    );
    assert!(
        mutation_section.contains("--base \"$BASE_REV\""),
        "CI mutation job should pass the resolved base revision to mutation-scope"
    );
    assert!(
        mutation_section.contains("--head HEAD"),
        "CI mutation job should diff against checked-out HEAD"
    );
    assert!(
        mutation_section.contains("--all-changed-files all_changed_files.txt"),
        "CI mutation job should preserve the all-changed-files evidence path"
    );
    assert!(
        mutation_section.contains("--changed-files changed_files.txt"),
        "CI mutation job should preserve the changed_files.txt execution input"
    );
    assert!(
        mutation_section.contains("--json-output target/mutation/mutation-scope.json"),
        "CI mutation job should emit the mutation scope JSON receipt"
    );
    assert!(
        mutation_section.contains("--github-output \"$GITHUB_OUTPUT\""),
        "CI mutation job should preserve workflow-compatible count/files outputs"
    );
    assert!(
        mutation_section.contains("steps.changed.outputs.count != '0'"),
        "CI mutation execution should still branch on the Rust-owned count output"
    );
    assert!(
        mutation_section.contains("done < changed_files.txt"),
        "CI mutation execution should keep consuming changed_files.txt"
    );
    assert!(
        mutation_section.contains("target/mutation/mutation-scope.json"),
        "CI mutation artifacts should include the mutation scope receipt"
    );
    assert!(
        mutation_section.contains("all_changed_files.txt"),
        "CI mutation artifacts should include all changed-file evidence"
    );
    assert!(
        !mutation_section.contains("git diff --name-only"),
        "CI mutation job should not keep the inline git diff classifier"
    );
    assert!(
        !mutation_section.contains("grep -v '/tests/'"),
        "CI mutation job should not keep duplicate shell filter logic"
    );
    Ok(())
}

#[test]
fn mutation_workflows_keep_workspace_paths_and_individual_reports() -> Result<()> {
    let root = workspace_root()?.join(".github/workflows");
    for (file, timeout, output) in [
        ("ci.yml", 300, "target/mutation/runs"),
        ("mutants.yml", 120, "mutants-all"),
    ] {
        let workflow = fs::read_to_string(root.join(file))?;
        let invocation = format!(
            r#"cd "$crate_dir" && cargo mutants --file "$file" --timeout {timeout} --output "$run_dir""#
        );
        let (setup, results) = workflow
            .split_once(&invocation)
            .with_context(|| format!("{file} must use the workspace path from the member cwd"))?;
        assert!(setup.contains(&format!(r#"reports="$PWD/{output}""#)));
        assert!(setup.contains(r#"run_dir="$reports/mutants-$index""#));
        assert!(results.contains(r#""$run_dir/exit-code.txt""#));
        assert!(results.contains(r#"exit "$rc""#));
        assert!(results.contains("cargo xtask mutation-summary"));
        assert!(results.contains(&format!("{output}/")));
        assert!(!workflow.contains(r#"cargo mutants --file "$rel""#));
    }
    Ok(())
}

#[test]
fn scoped_coverage_executor_is_pr_visible_but_not_required() -> Result<()> {
    let root = workspace_root()?;
    let executor = fs::read_to_string(root.join(".github/workflows/proof-executor.yml"))
        .context("proof executor workflow should be readable")?;
    let ci = fs::read_to_string(root.join(".github/workflows/ci.yml"))
        .context("ci workflow readable")?;

    assert!(
        executor.contains("pull_request:"),
        "proof executor should be visible on PRs"
    );
    assert!(
        executor.contains("Scoped Coverage Executor (Non-Required)"),
        "executor status name should make non-required status explicit"
    );
    assert!(
        executor.contains("explicitly non-required PR/manual experiment"),
        "executor summary should not imply required proof authority"
    );
    assert!(
        executor.contains(
            "github.event_name == 'workflow_dispatch' && github.event.inputs.upload_codecov == 'true'"
        ),
        "Codecov upload should remain manual-only"
    );
    assert!(
        executor.contains("proof-execution-observations-summary --observations-dir target/proof"),
        "executor should upload a Rust-generated observation collection summary"
    );
    assert!(
        executor.contains("proof-executor-observation-collection.json"),
        "executor collection summary artifact should have a stable name"
    );
    assert!(
        executor.contains("--summary-md target/proof/proof-executor-observation-collection.md"),
        "executor should append a Rust-generated Markdown collection summary"
    );
    assert!(
        executor.contains("--executor-max-commands \"${PROOF_EXECUTOR_MAX_COMMANDS}\""),
        "executor workflow should keep the command selection limit Rust-owned and manually tunable"
    );
    assert!(
        executor.contains("cargo xtask proof-policy --json-output target/proof/proof-policy.json"),
        "executor workflow should resolve PR defaults from proof policy"
    );
    assert!(
        !executor.contains("cargo xtask proof-policy --json > target/proof/proof-policy.json"),
        "executor workflow should not capture proof-policy JSON with shell redirection"
    );
    assert!(
        executor.contains("cargo xtask proof-executor-pr-policy"),
        "executor workflow should resolve PR policy through xtask"
    );
    assert!(
        executor.contains("--proof-policy-json target/proof/proof-policy.json"),
        "executor PR policy resolver should read the checked proof-policy JSON"
    );
    assert!(
        executor.contains("--env-output target/proof/proof-executor-pr.env"),
        "executor PR policy resolver should write a stable env artifact"
    );
    assert!(
        executor.contains("--max-commands \"${PROOF_EXECUTOR_MAX_COMMANDS_INPUT}\""),
        "executor PR policy resolver should keep the manual command override explicit"
    );
    assert!(
        executor.contains("cat target/proof/proof-executor-pr.env >> \"$GITHUB_ENV\""),
        "executor workflow should source Rust-resolved env output"
    );
    assert!(
        executor.contains("executor max commands source"),
        "executor summary should show whether max commands came from policy or manual dispatch"
    );
    assert!(
        executor.contains("--plan-json target/proof/proof-plan.json"),
        "executor workflow should write the proof plan as a Rust-owned JSON artifact"
    );
    assert!(
        executor.contains("--json-output target/proof/affected.json"),
        "executor workflow should write affected.json through xtask instead of shell redirection"
    );
    assert!(
        executor.contains("cargo xtask proof-workflow-status"),
        "executor workflow should summarize status arbitration through xtask"
    );
    assert!(
        executor.contains("--workflow-kind scoped-coverage-executor"),
        "executor workflow should identify the scoped coverage status packet kind"
    );
    assert!(
        executor.contains("--status \"affected_status=${affected_status}\""),
        "executor workflow should pass affected status to the status packet"
    );
    assert!(
        executor.contains("--status \"executor_status=${executor_status}\""),
        "executor workflow should pass executor status to the status packet"
    );
    assert!(
        executor.contains("--status \"verifier_status=${verifier_status}\""),
        "executor workflow should pass verifier status to the status packet"
    );
    assert!(
        executor.contains("--status \"observation_status=${observation_status}\""),
        "executor workflow should pass observation status to the status packet"
    );
    assert!(
        executor.contains("--status \"collection_status=${collection_status}\""),
        "executor workflow should pass collection status to the status packet"
    );
    assert!(
        executor.contains("--affected target/proof/affected.json"),
        "executor workflow should pass the affected artifact"
    );
    assert!(
        executor.contains("--executor-summary target/proof/executor-summary.json"),
        "executor workflow should pass the executor summary"
    );
    assert!(
        executor.contains("--executor-manifest target/proof/executor-manifest.json"),
        "executor workflow should pass the executor manifest"
    );
    assert!(
        executor.contains(
            "--proof-execution-artifacts-check target/proof/proof-execution-artifacts-check.json"
        ),
        "executor workflow should pass the execution artifact verifier receipt"
    );
    assert!(
        executor
            .contains("--proof-executor-observation target/proof/proof-executor-observation.json"),
        "executor workflow should pass the executor observation"
    );
    assert!(
        executor.contains("--proof-executor-observation-collection target/proof/proof-executor-observation-collection.json"),
        "executor workflow should pass the executor observation collection"
    );
    assert!(
        executor.contains("--json target/proof/proof-workflow-status.json"),
        "executor workflow should write the workflow status packet"
    );
    assert!(
        executor.contains("--summary-md target/proof/proof-workflow-status.md"),
        "executor workflow should write a Rust-rendered workflow status summary"
    );
    assert!(
        executor.contains("--env-output target/proof/proof-workflow-status.env"),
        "executor workflow should write workflow-compatible status output"
    );
    assert!(
        executor.contains("cargo xtask proof-workflow-status-check"),
        "executor workflow should verify the workflow status packet"
    );
    assert!(
        executor.contains("--json target/proof/proof-workflow-status-check.json"),
        "executor workflow should write the workflow status verifier receipt"
    );
    assert!(
        executor
            .contains("proof-workflow-status-check skipped because proof-workflow-status exited"),
        "executor workflow should skip checker cleanly when status packet generation fails"
    );
    let affected_exit = executor
        .find("if [ \"${affected_status}\" -ne 0 ]; then")
        .context("affected_status exit check should remain")?;
    let executor_exit = executor
        .find("if [ \"${executor_status}\" -ne 0 ]; then")
        .context("executor_status exit check should remain")?;
    let verifier_exit = executor
        .find("if [ \"${verifier_status}\" -ne 0 ]; then")
        .context("verifier_status exit check should remain")?;
    let observation_exit = executor
        .find("if [ \"${observation_status}\" -ne 0 ]; then")
        .context("observation_status exit check should remain")?;
    let collection_exit = executor
        .find("if [ \"${collection_status}\" -ne 0 ]; then")
        .context("collection_status exit check should remain")?;
    let workflow_status_exit = executor
        .find("if [ \"${proof_workflow_status_status}\" -ne 0 ]; then")
        .context("proof_workflow_status_status exit check should be present")?;
    let workflow_status_check_exit = executor
        .find("if [ \"${proof_workflow_status_check_status}\" -ne 0 ]; then")
        .context("proof_workflow_status_check_status exit check should be present")?;
    assert!(
        affected_exit < executor_exit
            && executor_exit < verifier_exit
            && verifier_exit < observation_exit
            && observation_exit < collection_exit
            && collection_exit < workflow_status_exit
            && workflow_status_exit < workflow_status_check_exit,
        "executor workflow should preserve exit priority: affected, executor, verifier, observation, collection, status packet, status check"
    );
    assert!(
        !executor.contains("--json > target/proof/affected.json"),
        "executor workflow should not capture affected.json with shell redirection"
    );
    assert!(
        !executor.contains("pr.get(\"default_enabled\") is not True"),
        "executor workflow should not enforce PR policy with inline Python"
    );
    assert!(
        !executor.contains("python - <<'PY'"),
        "executor workflow should not resolve PR policy with inline Python"
    );
    assert!(
        executor.contains("PROOF_EXECUTOR_MAX_COMMANDS_INPUT"),
        "manual executor command override should be separate from the policy default"
    );
    assert!(
        !ci.contains("scoped-coverage-executor"),
        "required CI aggregate must not depend on the executor experiment"
    );
    Ok(())
}

#[test]
fn proof_observation_collection_workflow_summarizes_downloaded_executor_runs() -> Result<()> {
    let root = workspace_root()?;
    let collector =
        fs::read_to_string(root.join(".github/workflows/proof-observation-collection.yml"))
            .context("proof observation collection workflow should be readable")?;
    let ci = fs::read_to_string(root.join(".github/workflows/ci.yml"))
        .context("ci workflow readable")?;

    assert!(
        collector.contains("workflow_dispatch:"),
        "collector should be manually dispatched"
    );
    assert!(
        collector.contains("actions: read"),
        "collector needs read-only workflow artifact access"
    );
    assert!(
        collector.contains("gh run list --workflow proof-executor.yml --status success"),
        "collector should enumerate successful proof executor runs"
    );
    assert!(
        collector.contains("gh run download \"${run_id}\" --name proof-executor-artifacts"),
        "collector should download the stable proof executor artifact"
    );
    assert!(
        collector.contains("cargo xtask proof-observation-run-ids"),
        "collector should derive run-id downloads through xtask"
    );
    assert!(
        collector.contains("--runs-json target/proof-observations/runs.json"),
        "collector should read the saved source-run window"
    );
    assert!(
        collector.contains("--output target/proof-observations/run-ids.txt"),
        "collector should write a stable run-id artifact"
    );
    assert!(
        !collector.contains("with open(\"target/proof-observations/runs.json\""),
        "collector should not parse run ids with inline Python"
    );
    assert!(
        collector
            .contains("gh run list --workflow proof-observation-collection.yml --status success"),
        "collector should enumerate recent passing manual collector runs"
    );
    assert!(
        collector.contains("cargo xtask proof-execution-observations-summary"),
        "collector should keep observation summarization Rust-owned"
    );
    assert!(
        collector.contains(
            "cargo xtask proof-policy --json-output target/proof-observations/proof-policy.json"
        ),
        "collector should resolve default thresholds from the checked proof policy"
    );
    assert!(
        !collector.contains(
            "cargo xtask proof-policy --json > target/proof-observations/proof-policy.json"
        ),
        "collector should not capture proof-policy JSON with shell redirection"
    );
    assert!(
        collector.contains("cargo xtask proof-observation-thresholds"),
        "collector should resolve threshold env values through xtask"
    );
    assert!(
        collector.contains("--proof-policy-json target/proof-observations/proof-policy.json"),
        "collector should read executor promotion thresholds from proof-policy JSON"
    );
    assert!(
        collector.contains("--env-output target/proof-observations/thresholds.env"),
        "collector should write a stable threshold env artifact"
    );
    assert!(
        !collector.contains("promotion = json.load(handle)[\"executor\"][\"promotion\"]"),
        "collector should not resolve thresholds with inline Python"
    );
    assert!(
        collector.contains("RUN_LIMIT_INPUT: ${{ github.event.inputs.run_limit || '' }}"),
        "collector should preserve workflow-dispatch threshold overrides"
    );
    assert!(
        collector.contains("--min-observations \"${MIN_OBSERVATIONS}\""),
        "collector should expose observation readiness thresholds"
    );
    assert!(
        collector.contains("--min-passing-collector-runs \"${MIN_PASSING_COLLECTOR_RUNS}\""),
        "collector should expose the passing collector-run promotion floor"
    );
    assert!(
        collector.contains("--collector-runs-json target/proof-observations/collector-runs.json"),
        "collector should feed GitHub run history into Rust-owned promotion readiness"
    );
    assert!(
        collector.contains("--source-runs-json target/proof-observations/runs.json"),
        "collector should feed the proof-executor source-run window into Rust-owned observation accounting"
    );
    assert!(
        collector.contains("--promotion-readiness target/proof-observations/proof-executor-promotion-readiness.json"),
        "collector should emit a first-class promotion-readiness receipt"
    );
    assert!(
        collector.contains("MIN_EXECUTED_INPUT: ${{ github.event.inputs.min_executed || '' }}"),
        "collector should let blank executed thresholds fall back to the proof policy"
    );
    assert!(
        !collector.contains("MIN_EXECUTED: ${{ github.event.inputs.min_executed || '0' }}"),
        "collector should not keep stale hard-coded readiness defaults"
    );
    assert!(
        collector.contains("thresholds.env"),
        "collector should artifact the resolved threshold values"
    );
    assert!(
        collector.contains("| Input | Value | Source |"),
        "collector summary should show whether thresholds came from policy or manual inputs"
    );
    assert!(
        collector.contains("MIN_EXECUTED_SOURCE"),
        "collector summary should show the executed threshold source"
    );
    assert!(
        collector.contains("MIN_PASSING_COLLECTOR_RUNS_SOURCE"),
        "collector summary should show the collector-run threshold source"
    );
    assert!(
        collector.contains("proof-executor-observation-collection.md"),
        "collector should append the Rust-generated Markdown summary"
    );
    assert!(
        !collector.contains("proof --profile affected"),
        "collector must not execute new planner-selected evidence commands"
    );
    assert!(
        !ci.contains("proof-observation-collection"),
        "required CI aggregate must not depend on the manual collector"
    );
    Ok(())
}

#[test]
fn affected_proof_plan_reports_no_changes_for_same_ref() -> Result<()> {
    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
    ])?;

    assert!(success, "proof --plan failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof --plan should emit JSON")?;

    assert_eq!(value["schema"], "tokmd.proof_plan.v1");
    assert_eq!(value["ok"], true);
    assert_eq!(value["profile"], "affected");
    assert_eq!(value["base"], "HEAD");
    assert_eq!(value["head"], "HEAD");
    assert_eq!(value["commands"], serde_json::json!([]));
    assert_eq!(value["unknown_files"], serde_json::json!([]));
    Ok(())
}

#[test]
fn proof_artifacts_check_accepts_generated_executor_artifacts() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("executor-summary.json");
    let manifest_path = temp.path().join("executor-manifest.json");
    let summary_arg = fixture_arg(&summary_path)?;
    let manifest_arg = fixture_arg(&manifest_path)?;

    let (_stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--executor-summary",
        summary_arg,
        "--executor-manifest",
        manifest_arg,
    ])?;
    assert!(
        success,
        "proof artifact generation failed. stderr: {stderr}"
    );

    let (stdout, stderr, success) = run_xtask(&[
        "proof-artifacts-check",
        "--executor-summary",
        summary_arg,
        "--executor-manifest",
        manifest_arg,
    ])?;

    assert!(success, "proof-artifacts-check failed. stderr: {stderr}");
    assert!(stdout.contains("Proof artifacts OK"), "stdout: {stdout}");
    assert!(stdout.contains("0 command(s)"), "stdout: {stdout}");
    Ok(())
}

#[test]
fn proof_without_plan_refuses_to_execute() -> std::io::Result<()> {
    let (_stdout, stderr, success) = run_xtask(&["proof", "--profile", "affected"])?;

    assert!(!success, "proof without an execution opt-in should fail");
    assert!(
        stderr.contains("--plan") && stderr.contains("--run-required"),
        "stderr: {stderr}"
    );
    Ok(())
}

#[test]
fn proof_plan_refuses_required_execution_mode() -> std::io::Result<()> {
    let (_stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--run-required",
    ])?;

    assert!(!success, "proof --plan --run-required should fail");
    assert!(stderr.contains("--run-required"), "stderr: {stderr}");
    assert!(stderr.contains("--plan"), "stderr: {stderr}");
    Ok(())
}

#[test]
fn proof_plan_refuses_execute_executor_mode() -> std::io::Result<()> {
    let (_stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--executor-mode",
        "execute",
    ])?;

    assert!(!success, "proof --plan --executor-mode execute should fail");
    assert!(stderr.contains("--plan"), "stderr: {stderr}");
    assert!(stderr.contains("execute"), "stderr: {stderr}");
    Ok(())
}

#[test]
fn required_execution_refuses_advisory_executor_mode() -> std::io::Result<()> {
    let (_stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--run-required",
        "--executor-mode",
        "execute",
    ])?;

    assert!(
        !success,
        "proof --run-required --executor-mode execute should fail"
    );
    assert!(stderr.contains("--run-required"), "stderr: {stderr}");
    assert!(
        stderr.contains("--executor-mode execute"),
        "stderr: {stderr}"
    );
    Ok(())
}

#[test]
fn proof_plan_rejects_zero_executor_max_commands() -> std::io::Result<()> {
    let (_stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--executor-max-commands",
        "0",
    ])?;

    assert!(
        !success,
        "proof --plan should reject zero executor command limit"
    );
    assert!(
        stderr.contains("--executor-max-commands"),
        "stderr: {stderr}"
    );
    Ok(())
}

#[test]
fn local_required_execution_requires_explicit_local_opt_in() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("proof-run-summary.json");
    let summary_arg = fixture_arg(&summary_path)?;

    let (_stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--run-required",
        "--proof-run-summary",
        summary_arg,
    ])?;

    assert!(
        !success,
        "local required execution should require explicit opt-in"
    );
    assert!(
        stderr.contains("--allow-local-required-execution"),
        "stderr: {stderr}"
    );
    assert!(
        !summary_path.exists(),
        "summary should not be written before guard opt-in"
    );
    Ok(())
}

#[test]
fn ci_required_execution_requires_explicit_ci_opt_in() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("proof-run-summary.json");
    let summary_arg = fixture_arg(&summary_path)?;

    let (_stdout, stderr, success) = run_xtask_with_env(
        &[
            "proof",
            "--profile",
            "affected",
            "--base",
            "HEAD",
            "--head",
            "HEAD",
            "--run-required",
            "--proof-run-summary",
            summary_arg,
        ],
        &[("CI", "true")],
    )?;

    assert!(
        !success,
        "CI required execution should require explicit CI opt-in"
    );
    assert!(
        stderr.contains("--allow-ci-required-execution"),
        "stderr: {stderr}"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn required_proof_reuses_running_xtask_after_cargo_replaces_its_path() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let xtask = root.join("test xtask");
    let replacement = root.join("next build");
    let cargo = root.join("cargo");
    let summary = root.join("proof-run.json");
    fs::write(&replacement, "replacement")?;
    // A parallel test can fork while we write either executable and keep
    // the writer open until exec (ETXTBSY). Only the setup child opens
    // these files for writing, and it exits before the proof starts.
    let setup = Command::new("sh")
        .args([
            "-ec",
            r#"cp "$1" "$2"
cat > "$3" <<'CARGO'
#!/bin/sh
set -eu
[ "$#" = 1 ] && [ "$1" = fmt-check ] || exit 64
mv -- "$REPLACEMENT" "$LAUNCHER"
CARGO
chmod 700 "$3"
"#,
            "install-proof-fixture",
        ])
        .arg(env!("CARGO_BIN_EXE_xtask"))
        .arg(&xtask)
        .arg(&cargo)
        .output()
        .context("prepare the Linux proof executables")?;
    ensure!(setup.status.success(), "proof fixture setup: {setup:?}");

    // Fast proof runs cargo fmt-check before its nested xtask commands.
    // Simulate Cargo relinking the launcher without touching the real binary.
    let path = std::env::var_os("PATH").context("missing PATH")?;
    let path =
        std::env::join_paths(std::iter::once(root.to_owned()).chain(std::env::split_paths(&path)))?;
    let result = Command::new(&xtask)
        .current_dir(workspace_root()?)
        .env_remove("CI")
        .env("PATH", path)
        .env("REPLACEMENT", replacement)
        .env("LAUNCHER", &xtask)
        .args([
            "proof",
            "--profile",
            "fast",
            "--run-required",
            "--allow-local-required-execution",
            "--proof-run-summary",
        ])
        .arg(&summary)
        .output()
        .context("launch the private xtask copy")?;

    ensure!(
        fs::read(&xtask)? == b"replacement",
        "launcher was not replaced"
    );
    ensure!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&fs::read(summary)?)?;
    assert_eq!(report["status"], "passed");
    assert_eq!(report["counts"]["passed"], 4);
    Ok(())
}

#[test]
fn required_proof_runs_the_installed_npm_command() -> Result<()> {
    #[path = "support/git.rs"]
    mod git_env;

    let temp = tempfile::tempdir()?;
    let repo = temp.path().join("repo");
    let tools = temp.path().join("node tools");
    let log = temp.path().join("npm-args.txt");
    let summary = temp.path().join("proof-run.json");
    fs::create_dir_all(repo.join("ci"))?;
    fs::create_dir(&tools)?;

    let isolated = |program: &std::ffi::OsStr| {
        let mut command = Command::new(program);
        git_env::scrub_git_repository_env(&mut command);
        command.current_dir(&repo);
        command
    };
    let git = |args: &[&str]| -> Result<()> {
        let output = isolated("git".as_ref()).args(args).output()?;
        ensure!(output.status.success(), "git {args:?}: {output:?}");
        Ok(())
    };
    git(&["init", "-q"])?;
    git(&["config", "user.email", "fixture@example.invalid"])?;
    git(&["config", "user.name", "npm fixture"])?;
    git(&["config", "commit.gpgsign", "false"])?;
    git(&["commit", "-q", "--allow-empty", "-m", "base"])?;
    let planned = "npm --prefix web/runner run %PATH% a^b x=1,2 !z!";
    fs::write(
        repo.join("ci/proof.toml"),
        format!(
            r#"
schema = "tokmd.proof_policy.v1"
[proof_run.pr]
default_enabled = true
profile = "fast"
required = false
artifact_name = "fast-proof-run"
[[scope]]
name = "runner"
kind = "non_rust"
reason = "npm fixture"
paths = ["ci/**"]
proof = ["{planned}"]
[[dependency_boundary]]
name = "retired"
packages = ["fixture"]
forbid = ["tokmd-config"]
reason = "npm fixture"
"#
        ),
    )?;
    git(&["add", "--force", "--", "."])?;
    git(&["commit", "-qm", "head"])?;

    // Git is needed for the plan. Nothing else on PATH may supply npm.
    let git_name = format!("git{}", std::env::consts::EXE_SUFFIX);
    let git_path = std::env::split_paths(&std::env::var_os("PATH").context("missing PATH")?)
        .map(|directory| directory.join(&git_name))
        .find(|path| path.is_file())
        .context("missing git")?;
    #[cfg(windows)]
    let git_only = git_path.parent().context("missing git folder")?.to_owned();
    #[cfg(unix)]
    let git_only = {
        let directory = temp.path().join("git only");
        fs::create_dir(&directory)?;
        std::os::unix::fs::symlink(&git_path, directory.join("git"))?;
        directory
    };

    let install = |directory: &std::path::Path, exit: i32| -> Result<()> {
        #[cfg(windows)]
        fs::write(
            directory.join("npm.cmd"),
            format!("@ECHO OFF\r\n>\"%NPM_LOG%\" ECHO(%*\r\nEXIT /B {exit}\r\n"),
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let npm = directory.join("npm");
            fs::write(
                &npm,
                format!("#!/bin/sh\nprintf '%s' \"$*\" > \"$NPM_LOG\"\nexit {exit}\n"),
            )?;
            fs::set_permissions(&npm, fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    };
    let run = || -> Result<std::process::Output> {
        Ok(isolated(env!("CARGO_BIN_EXE_xtask").as_ref())
            .env_remove("CI")
            .env("NPM_LOG", &log)
            .env("PATH", std::env::join_paths([&tools, &git_only])?)
            .args(["proof", "--profile", "affected", "--base", "HEAD^"])
            .args(["--head", "HEAD", "--run-required"])
            .args(["--allow-local-required-execution", "--proof-run-summary"])
            .arg(&summary)
            .output()?)
    };

    // Files that Windows cannot start directly, and a command in the working
    // folder, do not count as an installed npm.
    #[cfg(windows)]
    {
        fs::write(tools.join("npm"), "#!/bin/sh\nexit 0\n")?;
        fs::write(tools.join("npm.ps1"), "exit 0\n")?;
    }
    install(&repo, 0)?;
    let missing = run()?;
    let stderr = String::from_utf8_lossy(&missing.stderr);
    ensure!(!missing.status.success(), "missing npm passed");
    ensure!(
        stderr.contains(&format!("failed to run executor command `{planned}`")),
        "{stderr}"
    );
    ensure!(!summary.exists(), "missing npm produced a receipt");
    ensure!(!log.exists(), "npm ran from the working folder");

    for (exit, status) in [(0, "passed"), (7, "failed")] {
        install(&tools, exit)?;
        let output = run()?;
        ensure!(output.status.success() == (exit == 0), "{output:?}");
        // Windows quotes the arguments that contain command characters.
        let arguments = fs::read_to_string(&log)?.replace('"', "");
        ensure!(
            format!("npm {}", arguments.trim()) == planned,
            "npm received {arguments}"
        );
        let receipt: serde_json::Value = serde_json::from_slice(&fs::read(&summary)?)?;
        let entry = receipt.pointer("/entries/0").context("missing entry")?;
        for (value, expected) in [
            (receipt.get("status"), serde_json::json!(status)),
            (entry.get("status"), serde_json::json!(status)),
            (entry.get("command"), serde_json::json!(planned)),
            (entry.get("exit_code"), serde_json::json!(exit)),
        ] {
            ensure!(value == Some(&expected), "{value:?} is not {expected}");
        }
        fs::remove_file(&summary)?;
        fs::remove_file(&log)?;
    }
    Ok(())
}

#[test]
fn local_required_execution_can_write_zero_command_summary() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("proof-run-summary.json");
    let summary_arg = fixture_arg(&summary_path)?;

    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--run-required",
        "--allow-local-required-execution",
        "--proof-run-summary",
        summary_arg,
    ])?;

    assert!(success, "local required execution failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof run should still emit JSON plan")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");

    let summary = fs::read_to_string(&summary_path).context("summary should be written")?;
    let summary: serde_json::Value =
        serde_json::from_str(&summary).context("summary should be valid JSON")?;
    assert_eq!(summary["schema"], "tokmd.proof_run_summary.v1");
    assert_eq!(summary["status"], "passed");
    assert_eq!(summary["execution_status"], "executed");
    assert_eq!(summary["execution_guard"]["enabled"], true);
    assert_eq!(
        summary["execution_guard"]["reason"],
        "local_explicit_required_opt_in_enabled"
    );
    assert_eq!(summary["counts"]["commands_total"], 0);
    assert_eq!(summary["counts"]["required_planned"], 0);
    assert_eq!(summary["counts"]["advisory_skipped"], 0);
    assert_eq!(summary["counts"]["executed"], 0);
    assert_eq!(summary["counts"]["passed"], 0);
    assert_eq!(summary["counts"]["failed"], 0);
    assert_eq!(summary["entries"], serde_json::json!([]));

    let (stdout, stderr, success) = run_xtask(&[
        "proof-run-artifacts-check",
        "--proof-run-summary",
        summary_arg,
    ])?;
    assert!(
        success,
        "proof-run-artifacts-check failed. stderr: {stderr}"
    );
    assert!(
        stdout.contains("Proof run artifacts OK: 0 executed required command(s)"),
        "stdout: {stdout}"
    );

    let observation_path = temp
        .path()
        .join("runs")
        .join("25502593070")
        .join("proof-run-observation.json");
    fs::create_dir_all(
        observation_path
            .parent()
            .context("observation path has no parent")?,
    )
    .context("proof-run observation parent should be writable")?;
    let observation_arg = fixture_arg(&observation_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-run-observation",
        "--proof-run-summary",
        summary_arg,
        "--output",
        observation_arg,
    ])?;
    assert!(success, "proof-run-observation failed. stderr: {stderr}");
    assert!(
        stdout.contains("Proof run observation OK: 0 executed required command(s)"),
        "stdout: {stdout}"
    );
    let observation =
        fs::read_to_string(&observation_path).context("proof-run observation should be written")?;
    let observation: serde_json::Value =
        serde_json::from_str(&observation).context("observation should be valid JSON")?;
    assert_eq!(observation["schema"], "tokmd.proof_run_observation.v1");
    assert_eq!(observation["execution_status"], "executed");
    assert_eq!(observation["counts"]["executed"], 0);
    assert_eq!(observation["scopes"], serde_json::json!([]));

    let (stdout, stderr, success) = run_xtask(&[
        "proof-run-observations-summary",
        "--observation",
        observation_arg,
    ])?;
    assert!(
        success,
        "proof-run-observations-summary failed. stderr: {stderr}"
    );
    let collection: serde_json::Value =
        serde_json::from_str(&stdout).context("proof-run collection should be valid JSON")?;
    assert_eq!(
        collection["schema"],
        "tokmd.proof_run_observation_collection.v1"
    );
    assert_eq!(collection["counts"]["observations"], 1);
    assert_eq!(collection["counts"]["executed"], 0);
    assert_eq!(collection["scopes"], serde_json::json!([]));
    assert_eq!(collection["profiles"][0]["profile"], "affected");
    assert_eq!(collection["guards"][0]["observations"], 1);
    assert!(
        collection.get("window").is_none(),
        "source-run window should be omitted unless requested: {collection}"
    );

    let source_runs_path = temp.path().join("proof-runs.json");
    fs::write(
        &source_runs_path,
        r#"[{"databaseId":25502593070,"event":"pull_request","headBranch":"main","headSha":"abc123","createdAt":"2026-05-07T14:46:00Z","url":"https://github.com/EffortlessMetrics/tokmd/actions/runs/25502593070"},{"databaseId":25502593071,"event":"pull_request","headBranch":"feature","headSha":"def456","createdAt":"2026-05-07T14:47:00Z","url":"https://github.com/EffortlessMetrics/tokmd/actions/runs/25502593071"}]"#,
    )
    .context("source proof runs JSON should be writable")?;
    let source_runs_arg = fixture_arg(&source_runs_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-run-observations-summary",
        "--observation",
        observation_arg,
        "--source-runs-json",
        source_runs_arg,
    ])?;
    assert!(
        success,
        "proof-run-observations-summary --source-runs-json failed. stderr: {stderr}"
    );
    let collection: serde_json::Value =
        serde_json::from_str(&stdout).context("source-run collection should be valid JSON")?;
    let expected_source = source_runs_arg.replace('\\', "/");
    assert_eq!(collection["window"]["source"], expected_source);
    assert_eq!(collection["window"]["expected_runs"], 2);
    assert_eq!(collection["window"]["observed_runs"], 1);
    assert_eq!(collection["window"]["missing_runs"], 1);
    assert_eq!(collection["window"]["unmatched_observations"], 0);
    assert_eq!(
        collection["window"]["missing"][0]["database_id"],
        serde_json::json!(25502593071_u64)
    );

    let (stdout, stderr, success) = run_xtask(&[
        "proof-run-observations-summary",
        "--observations-dir",
        fixture_arg(temp.path())?,
    ])?;
    assert!(
        success,
        "proof-run-observations-summary --observations-dir failed. stderr: {stderr}"
    );
    let collection: serde_json::Value = serde_json::from_str(&stdout)
        .context("directory proof-run collection should be valid JSON")?;
    assert_eq!(
        collection["schema"],
        "tokmd.proof_run_observation_collection.v1"
    );
    assert_eq!(collection["counts"]["observations"], 1);

    let collection_path = temp.path().join("proof-run-observation-collection.json");
    let collection_arg = fixture_arg(&collection_path)?;
    let summary_md_path = temp.path().join("proof-run-observation-collection.md");
    let summary_md_arg = fixture_arg(&summary_md_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-run-observations-summary",
        "--observation",
        observation_arg,
        "--output",
        collection_arg,
        "--summary-md",
        summary_md_arg,
    ])?;
    assert!(
        success,
        "proof-run-observations-summary --summary-md failed. stderr: {stderr}"
    );
    assert!(stdout.contains("wrote"), "stdout: {stdout}");
    let summary_md = fs::read_to_string(summary_md_path)
        .context("proof-run summary markdown should be written")?;
    assert!(
        summary_md.contains("# Proof Run Observation Collection"),
        "{summary_md}"
    );
    assert!(
        summary_md.contains("| Executed commands | 0 |"),
        "{summary_md}"
    );
    Ok(())
}

#[test]
fn local_execute_requires_explicit_local_opt_in() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("executor-summary.json");
    let manifest_path = temp.path().join("executor-manifest.json");
    let summary_arg = fixture_arg(&summary_path)?;
    let manifest_arg = fixture_arg(&manifest_path)?;

    let (_stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--executor-mode",
        "execute",
        "--executor-summary",
        summary_arg,
        "--executor-manifest",
        manifest_arg,
    ])?;

    assert!(!success, "local execute should require explicit opt-in");
    assert!(
        stderr.contains("--allow-local-evidence-execution"),
        "stderr: {stderr}"
    );
    Ok(())
}

#[test]
fn local_execute_can_write_zero_command_executor_artifacts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("executor-summary.json");
    let manifest_path = temp.path().join("executor-manifest.json");
    let summary_arg = fixture_arg(&summary_path)?;
    let manifest_arg = fixture_arg(&manifest_path)?;

    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--executor-mode",
        "execute",
        "--allow-local-evidence-execution",
        "--executor-summary",
        summary_arg,
        "--executor-manifest",
        manifest_arg,
    ])?;

    assert!(success, "local execute failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof execute should still emit JSON plan")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");

    let summary = fs::read_to_string(&summary_path).context("summary should be written")?;
    let summary: serde_json::Value =
        serde_json::from_str(&summary).context("summary should be valid JSON")?;
    assert_eq!(summary["mode"], "execute");
    assert_eq!(summary["execution_status"], "executed");
    assert_eq!(summary["execution_guard"]["enabled"], true);
    assert_eq!(
        summary["execution_guard"]["reason"],
        "local_explicit_opt_in_enabled"
    );
    assert_eq!(summary["counts"]["executed"], 0);
    assert_eq!(summary["counts"]["failed"], 0);

    let manifest = fs::read_to_string(&manifest_path).context("manifest should be written")?;
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest).context("manifest should be valid JSON")?;
    assert_eq!(manifest["mode"], "execute");
    assert_eq!(manifest["selection"]["selected"], 0);
    assert_eq!(manifest["selection"]["executed"], 0);

    let (stdout, stderr, success) = run_xtask(&[
        "proof-execution-artifacts-check",
        "--executor-summary",
        summary_arg,
        "--executor-manifest",
        manifest_arg,
    ])?;
    assert!(
        success,
        "proof-execution-artifacts-check failed. stderr: {stderr}"
    );
    assert!(
        stdout.contains("Proof execution artifacts OK"),
        "stdout: {stdout}"
    );

    let observation_path = temp
        .path()
        .join("runs")
        .join("25502593070")
        .join("proof-executor-observation.json");
    fs::create_dir_all(
        observation_path
            .parent()
            .context("observation path has no parent")?,
    )
    .context("observation parent should be writable")?;
    let observation_arg = fixture_arg(&observation_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-execution-observation",
        "--executor-summary",
        summary_arg,
        "--executor-manifest",
        manifest_arg,
        "--output",
        observation_arg,
    ])?;
    assert!(
        success,
        "proof-execution-observation failed. stderr: {stderr}"
    );
    assert!(
        stdout.contains("Proof execution observation OK"),
        "stdout: {stdout}"
    );
    let observation =
        fs::read_to_string(&observation_path).context("observation should be written")?;
    let observation: serde_json::Value =
        serde_json::from_str(&observation).context("observation should be valid JSON")?;
    assert_eq!(observation["schema"], "tokmd.proof_executor_observation.v1");
    assert_eq!(observation["execution_status"], "executed");
    assert_eq!(observation["counts"]["selected"], 0);
    assert_eq!(observation["counts"]["executed"], 0);
    assert_eq!(observation["scopes"], serde_json::json!([]));

    let (stdout, stderr, success) = run_xtask(&[
        "proof-execution-observations-summary",
        "--observation",
        observation_arg,
    ])?;
    assert!(
        success,
        "proof-execution-observations-summary failed. stderr: {stderr}"
    );
    let collection: serde_json::Value =
        serde_json::from_str(&stdout).context("collection should be valid JSON")?;
    assert_eq!(
        collection["schema"],
        "tokmd.proof_executor_observation_collection.v1"
    );
    assert_eq!(collection["counts"]["observations"], 1);
    assert_eq!(collection["counts"]["executed"], 0);
    assert_eq!(collection["scopes"], serde_json::json!([]));
    let sources = collection
        .get("sources")
        .and_then(serde_json::Value::as_array)
        .context("collection sources should be an array")?;
    assert_eq!(sources.len(), 1);
    assert!(
        collection.get("window").is_none(),
        "source-run window should be omitted unless requested: {collection}"
    );

    let source_runs_path = temp.path().join("runs.json");
    fs::write(
        &source_runs_path,
        r#"[{"databaseId":25502593070,"event":"pull_request","headBranch":"main","headSha":"abc123","createdAt":"2026-05-07T14:46:00Z","url":"https://github.com/EffortlessMetrics/tokmd/actions/runs/25502593070"},{"databaseId":25502593071,"event":"pull_request","headBranch":"feature","headSha":"def456","createdAt":"2026-05-07T14:47:00Z","url":"https://github.com/EffortlessMetrics/tokmd/actions/runs/25502593071"}]"#,
    )
    .context("source runs JSON should be writable")?;
    let source_runs_arg = fixture_arg(&source_runs_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-execution-observations-summary",
        "--observation",
        observation_arg,
        "--source-runs-json",
        source_runs_arg,
    ])?;
    assert!(
        success,
        "proof-execution-observations-summary --source-runs-json failed. stderr: {stderr}"
    );
    let collection: serde_json::Value =
        serde_json::from_str(&stdout).context("source-run collection should be valid JSON")?;
    let expected_source = source_runs_arg.replace('\\', "/");
    assert_eq!(collection["window"]["source"], expected_source);
    assert_eq!(collection["window"]["expected_runs"], 2);
    assert_eq!(collection["window"]["observed_runs"], 1);
    assert_eq!(collection["window"]["missing_runs"], 1);
    assert_eq!(collection["window"]["unmatched_observations"], 0);
    assert_eq!(
        collection["window"]["missing"][0]["database_id"],
        serde_json::json!(25502593071_u64)
    );

    let (stdout, stderr, success) = run_xtask(&[
        "proof-execution-observations-summary",
        "--observations-dir",
        fixture_arg(temp.path())?,
    ])?;
    assert!(
        success,
        "proof-execution-observations-summary --observations-dir failed. stderr: {stderr}"
    );
    let collection: serde_json::Value =
        serde_json::from_str(&stdout).context("directory collection should be valid JSON")?;
    assert_eq!(
        collection["schema"],
        "tokmd.proof_executor_observation_collection.v1"
    );
    assert_eq!(collection["counts"]["observations"], 1);
    assert_eq!(collection["counts"]["executed"], 0);

    let collection_path = temp
        .path()
        .join("proof-executor-observation-collection.json");
    let collection_arg = fixture_arg(&collection_path)?;
    let summary_path = temp.path().join("proof-executor-observation-collection.md");
    let summary_md_arg = fixture_arg(&summary_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-execution-observations-summary",
        "--observation",
        observation_arg,
        "--output",
        collection_arg,
        "--summary-md",
        summary_md_arg,
    ])?;
    assert!(
        success,
        "proof-execution-observations-summary --summary-md failed. stderr: {stderr}"
    );
    assert!(stdout.contains("wrote"), "stdout: {stdout}");
    let summary_md =
        fs::read_to_string(summary_path).context("summary markdown should be written")?;
    assert!(
        summary_md.contains("# Proof Executor Observation Collection"),
        "{summary_md}"
    );
    assert!(
        summary_md.contains("| Executed commands | 0 |"),
        "{summary_md}"
    );

    let collector_runs_path = temp.path().join("collector-runs.json");
    fs::write(
        &collector_runs_path,
        r#"[{"databaseId":25502593070,"event":"workflow_dispatch","headBranch":"main","headSha":"abc123","createdAt":"2026-05-07T14:46:00Z","url":"https://github.com/EffortlessMetrics/tokmd/actions/runs/25502593070"}]"#,
    )
    .context("collector runs JSON should be writable")?;
    let collector_runs_arg = fixture_arg(&collector_runs_path)?;
    let readiness_path = temp.path().join("proof-executor-promotion-readiness.json");
    let readiness_arg = fixture_arg(&readiness_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof-execution-observations-summary",
        "--observation",
        observation_arg,
        "--output",
        collection_arg,
        "--collector-runs-json",
        collector_runs_arg,
        "--min-passing-collector-runs",
        "1",
        "--promotion-readiness",
        readiness_arg,
    ])?;
    assert!(
        success,
        "proof-execution-observations-summary --promotion-readiness failed. stderr: {stderr}"
    );
    assert!(stdout.contains("promotion-readiness"), "stdout: {stdout}");
    let readiness =
        fs::read_to_string(readiness_path).context("promotion readiness should be written")?;
    let readiness: serde_json::Value =
        serde_json::from_str(&readiness).context("readiness should be valid JSON")?;
    assert_eq!(
        readiness["schema"],
        "tokmd.proof_executor_promotion_readiness.v1"
    );
    assert_eq!(readiness["actuals"]["passing_collector_runs"], 1);
    assert_eq!(readiness["thresholds"]["min_passing_collector_runs"], 1);

    let (_stdout, stderr, success) = run_xtask(&[
        "proof-execution-observations-summary",
        "--observation",
        observation_arg,
        "--min-executed",
        "1",
    ])?;
    assert!(
        !success,
        "collection threshold should reject zero executed observations"
    );
    assert!(stderr.contains("--min-executed 1"), "stderr: {stderr}");

    let (_stdout, stderr, success) = run_xtask(&[
        "proof-artifacts-check",
        "--executor-summary",
        summary_arg,
        "--executor-manifest",
        manifest_arg,
    ])?;
    assert!(
        !success,
        "no-execution verifier should reject executed artifacts"
    );
    assert!(
        stderr.contains("proof-execution-artifacts-check"),
        "stderr: {stderr}"
    );
    Ok(())
}

#[test]
fn fast_proof_plan_includes_policy_and_guardrails() -> Result<()> {
    let (stdout, stderr, success) = run_xtask(&["proof", "--profile", "fast", "--plan"])?;

    assert!(success, "proof fast --plan failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof fast --plan should emit JSON")?;
    let commands = value
        .get("commands")
        .and_then(serde_json::Value::as_array)
        .context("commands should be an array")?;

    assert_eq!(value["profile"], "fast");
    assert!(
        commands
            .iter()
            .any(|cmd| cmd["command"] == "cargo xtask proof-policy --check")
    );
    assert!(
        commands
            .iter()
            .any(|cmd| cmd["command"] == "cargo xtask fixture-blobs-check")
    );
    assert!(
        commands
            .iter()
            .any(|cmd| cmd["command"] == "cargo xtask boundaries-check")
    );
    Ok(())
}

#[test]
fn proof_plan_writes_markdown_summary_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("proof-plan.md");
    let summary_arg = fixture_arg(&summary_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--summary-md",
        summary_arg,
    ])?;

    assert!(success, "proof --summary-md failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof --plan should still emit JSON")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");

    let summary = fs::read_to_string(summary_path).context("summary should be written")?;
    assert!(summary.contains("## Proof Plan Summary"));
    assert!(summary.contains("No proof commands planned."));
    assert!(!summary.contains("### Executor Guard"));
    Ok(())
}

#[test]
fn proof_plan_markdown_summary_includes_executor_guard_when_requested() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let summary_path = temp.path().join("proof-plan.md");
    let summary_arg = fixture_arg(&summary_path)?;
    let executor_path = temp.path().join("executor-summary.json");
    let executor_arg = fixture_arg(&executor_path)?;
    let (_stdout, stderr, success) = run_xtask_with_env(
        &[
            "proof",
            "--profile",
            "affected",
            "--base",
            "HEAD",
            "--head",
            "HEAD",
            "--plan",
            "--summary-md",
            summary_arg,
            "--executor-summary",
            executor_arg,
            "--executor-mode",
            "dry-run",
        ],
        &[("CI", "true")],
    )?;

    assert!(
        success,
        "proof --summary-md with executor summary failed. stderr: {stderr}"
    );
    let summary = fs::read_to_string(summary_path).context("summary should be written")?;
    assert!(summary.contains("### Executor Guard"));
    assert!(summary.contains("| Mode | `dry_run` |"));
    assert!(summary.contains("| Guard enabled | `false` |"));
    assert!(summary.contains("| CI | `true` |"));
    assert!(summary.contains("ci_requires_--allow-ci-evidence-execution"));
    assert!(summary.contains("| Executed commands | 0 |"));

    let executor =
        fs::read_to_string(executor_path).context("executor summary should be written")?;
    let executor: serde_json::Value =
        serde_json::from_str(&executor).context("executor summary should be valid JSON")?;
    assert_eq!(executor["execution_guard"]["enabled"], false);
    assert_eq!(executor["counts"]["executed"], 0);
    Ok(())
}

#[test]
fn proof_plan_writes_evidence_json_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let evidence_path = temp.path().join("proof-evidence.json");
    let evidence_arg = fixture_arg(&evidence_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--evidence-json",
        evidence_arg,
    ])?;

    assert!(success, "proof --evidence-json failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof --plan should still emit JSON")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");

    let evidence = fs::read_to_string(evidence_path).context("evidence should be written")?;
    let evidence: serde_json::Value =
        serde_json::from_str(&evidence).context("evidence should be valid JSON")?;
    assert_eq!(evidence["schema"], "tokmd.proof_evidence_plan.v1");
    assert_eq!(evidence["status"], "planned");
    assert_eq!(evidence["execution_status"], "not_executed");
    assert_eq!(evidence["counts"]["coverage"]["executed"], 0);
    assert_eq!(evidence["counts"]["mutation"]["executed"], 0);
    assert_eq!(evidence["entries"], serde_json::json!([]));
    Ok(())
}

#[test]
fn proof_plan_writes_executor_summary_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let executor_path = temp.path().join("executor-summary.json");
    let executor_arg = fixture_arg(&executor_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "affected",
        "--base",
        "HEAD",
        "--head",
        "HEAD",
        "--plan",
        "--executor-summary",
        executor_arg,
    ])?;

    assert!(success, "proof --executor-summary failed. stderr: {stderr}");
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof --plan should still emit JSON")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");

    let summary =
        fs::read_to_string(executor_path).context("executor summary should be written")?;
    let summary: serde_json::Value =
        serde_json::from_str(&summary).context("executor summary should be valid JSON")?;
    assert_eq!(summary["schema"], "tokmd.proof_executor_summary.v1");
    assert_eq!(summary["mode"], "prototype");
    assert_eq!(summary["status"], "prototype");
    assert_eq!(summary["execution_status"], "not_executed");
    assert_eq!(summary["execution_guard"]["required"], true);
    assert_eq!(summary["execution_guard"]["enabled"], false);
    assert_eq!(summary["execution_guard"]["ci"], false);
    assert_eq!(
        summary["execution_guard"]["allow_ci_evidence_execution"],
        false
    );
    assert_eq!(
        summary["execution_guard"]["reason"],
        "local_requires_--allow-local-evidence-execution"
    );
    assert_eq!(summary["family"], "coverage");
    assert_eq!(summary["required"], false);
    assert_eq!(summary["counts"]["selected"], 0);
    assert_eq!(summary["counts"]["dry_run"], 0);
    assert_eq!(summary["counts"]["executed"], 0);
    assert_eq!(summary["entries"], serde_json::json!([]));
    Ok(())
}

#[test]
fn proof_plan_writes_executor_manifest_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let manifest_path = temp.path().join("executor-manifest.json");
    let manifest_arg = fixture_arg(&manifest_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "deep",
        "--plan",
        "--executor-manifest",
        manifest_arg,
        "--executor-mode",
        "dry-run",
    ])?;

    assert!(
        success,
        "proof --executor-manifest failed. stderr: {stderr}"
    );
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof --plan should still emit JSON")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");
    assert_eq!(value["profile"], "deep");

    let manifest =
        fs::read_to_string(manifest_path).context("executor manifest should be written")?;
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest).context("executor manifest should be valid JSON")?;
    assert_eq!(manifest["schema"], "tokmd.proof_executor_manifest.v1");
    assert_eq!(manifest["mode"], "dry_run");
    assert_eq!(manifest["family"], "coverage");
    assert_eq!(manifest["selection"]["source"], "proof_plan");
    assert_eq!(manifest["selection"]["max_dry_run_commands"], 1);
    assert_eq!(manifest["selection"]["required_included"], false);
    assert_eq!(manifest["selection"]["selected"], 0);
    assert_eq!(manifest["selection"]["executed"], 0);
    assert_eq!(manifest["commands"], serde_json::json!([]));
    Ok(())
}

#[test]
fn proof_plan_writes_dry_run_executor_summary_artifact() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let executor_path = temp.path().join("executor-summary.json");
    let executor_arg = fixture_arg(&executor_path)?;
    let (stdout, stderr, success) = run_xtask(&[
        "proof",
        "--profile",
        "deep",
        "--plan",
        "--executor-summary",
        executor_arg,
        "--executor-mode",
        "dry-run",
    ])?;

    assert!(
        success,
        "proof --executor-mode dry-run failed. stderr: {stderr}"
    );
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof --plan should still emit JSON")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");
    assert_eq!(value["profile"], "deep");

    let summary =
        fs::read_to_string(executor_path).context("executor summary should be written")?;
    let summary: serde_json::Value =
        serde_json::from_str(&summary).context("executor summary should be valid JSON")?;
    assert_eq!(summary["schema"], "tokmd.proof_executor_summary.v1");
    assert_eq!(summary["mode"], "dry_run");
    assert_eq!(summary["status"], "dry_run");
    assert_eq!(summary["execution_status"], "dry_run");
    assert_eq!(summary["execution_guard"]["enabled"], false);
    assert_eq!(
        summary["execution_guard"]["allow_ci_evidence_execution"],
        false
    );
    assert_eq!(summary["family"], "coverage");
    assert_eq!(summary["counts"]["family_planned"], 1);
    assert_eq!(summary["counts"]["selected"], 0);
    assert_eq!(summary["counts"]["required_excluded"], 1);
    assert_eq!(summary["counts"]["executed"], 0);
    assert_eq!(summary["entries"], serde_json::json!([]));
    Ok(())
}

#[test]
fn ci_executor_summary_requires_explicit_evidence_execution_opt_in() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let blocked_path = temp.path().join("blocked-executor-summary.json");
    let blocked_arg = fixture_arg(&blocked_path)?;
    let (stdout, stderr, success) = run_xtask_with_env(
        &[
            "proof",
            "--profile",
            "affected",
            "--base",
            "HEAD",
            "--head",
            "HEAD",
            "--plan",
            "--executor-summary",
            blocked_arg,
        ],
        &[("CI", "true")],
    )?;

    assert!(
        success,
        "CI proof executor summary failed. stderr: {stderr}"
    );
    let value: serde_json::Value =
        serde_json::from_str(&stdout).context("proof --plan should still emit JSON")?;
    assert_eq!(value["schema"], "tokmd.proof_plan.v1");

    let blocked = fs::read_to_string(blocked_path).context("executor summary should be written")?;
    let blocked: serde_json::Value =
        serde_json::from_str(&blocked).context("executor summary should be valid JSON")?;
    assert_eq!(blocked["execution_guard"]["ci"], true);
    assert_eq!(blocked["execution_guard"]["enabled"], false);
    assert_eq!(
        blocked["execution_guard"]["reason"],
        "ci_requires_--allow-ci-evidence-execution"
    );
    assert_eq!(blocked["counts"]["executed"], 0);

    let enabled_path = temp.path().join("enabled-executor-summary.json");
    let enabled_arg = fixture_arg(&enabled_path)?;
    let (_stdout, stderr, success) = run_xtask_with_env(
        &[
            "proof",
            "--profile",
            "affected",
            "--base",
            "HEAD",
            "--head",
            "HEAD",
            "--plan",
            "--executor-summary",
            enabled_arg,
            "--allow-ci-evidence-execution",
        ],
        &[("CI", "true")],
    )?;

    assert!(
        success,
        "CI proof executor summary with opt-in failed. stderr: {stderr}"
    );
    let enabled = fs::read_to_string(enabled_path).context("executor summary should be written")?;
    let enabled: serde_json::Value =
        serde_json::from_str(&enabled).context("executor summary should be valid JSON")?;
    assert_eq!(enabled["execution_guard"]["ci"], true);
    assert_eq!(enabled["execution_guard"]["enabled"], true);
    assert_eq!(
        enabled["execution_guard"]["reason"],
        "ci_explicit_opt_in_enabled"
    );
    assert_eq!(enabled["counts"]["executed"], 0);
    Ok(())
}
