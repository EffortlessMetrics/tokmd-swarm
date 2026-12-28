"""Exercise release preflight observation and terminal decision shells on Linux."""

import json
import os
import re
import subprocess
import tempfile
import textwrap
import unittest
from pathlib import Path


WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/release-preflight.yml"


def step(name):
    [block] = re.findall(
        rf"^      - name: {re.escape(name)}\n(.*?)(?=^      - |\Z)",
        WORKFLOW.read_text(encoding="utf-8"), re.MULTILINE | re.DOTALL,
    )
    return block


# Keep the actual clock reads, timeout, jq and terminal recovery loop. Simulate
# the 240 ms wall-clock rollback observed while recording a version mismatch.
STUBS = r"""
date() {
    if [[ "$1" = +%s ]]; then echo 100; return; fi
    if [[ -f calls ]] && grep -qx 'cargo xtask version-consistency' calls; then
        echo 499760
    else
        echo 500000
    fi
}
git() {
    case "$1" in
        cat-file) echo commit ;;
        fetch|merge-base) return 0 ;;
        rev-parse)
            if [[ "$*" == *"$AFFECTED_BASE_SHA"* ]]; then echo "$AFFECTED_BASE_SHA"
            else echo "$SOURCE_SHA"; fi ;;
        *) return 1 ;;
    esac
}
cargo() {
    echo "cargo $*" >> calls
    case "$1 $2" in
        '--locked xtask')
            [[ "$*" == "--locked xtask changelog-check --release-tag v${EXPECTED_VERSION}" ]] || return 2
            case "$BODY" in
                valid) echo "## v${EXPECTED_VERSION}" ;;
                empty) return 0 ;;
                failed) echo 'partial release notes'; return 1 ;;
                *) return 2 ;;
            esac ;;
        'gate-check '*) sleep 0.03 ;;
        'xtask affected') echo '{"unknown_files":[]}' > "$PREFLIGHT_ROOT/affected.json" ;;
        'xtask proof')
            echo '{}' > "$PREFLIGHT_ROOT/proof-plan.json"
            echo '{}' > "$PREFLIGHT_ROOT/proof-evidence.json" ;;
        'test --locked') echo 'workspace test output' ;;
        'metadata --locked') echo '{"packages":[{"name":"tokmd","version":"1.0.0"}]}' ;;
    esac
}
npm() { echo "npm $*" >> calls; }
export -f cargo npm
"""


class ReleasePreflightTests(unittest.TestCase):
    def exercise(self, *, bypass, outcome, version="1.0.0", budget=60, body="valid"):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = {
                "PATH": os.environ["PATH"], "PREFLIGHT_ROOT": "out",
                "GITHUB_ENV": "env", "GITHUB_STEP_SUMMARY": "summary",
                "SOURCE_SHA": "a" * 40, "AFFECTED_BASE_SHA": "b" * 40,
                "RELEASE_KIND": "stable", "EXPECTED_VERSION": version,
                "PROOF_BUDGET_SECONDS": str(budget), "BODY": body,
                "BYPASS_REQUESTED": str(bypass).lower(), "CACHE_OUTCOME": outcome,
            }

            def run(name):
                block = step(name)
                self.assertIn("        if: always()", block.splitlines())
                script = textwrap.dedent(block.split("        run: |\n")[1])
                subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", STUBS + script],
                    cwd=root, env=env, check=True, timeout=20, stdout=subprocess.DEVNULL,
                )

            run("Verify immutable source and affected base")
            env.update(line.split("=", 1) for line in (root / "env").read_text().splitlines())
            self.assertEqual(env["IDENTITY_VERIFIED"], "true")
            cache = step("Cache Rust build artifacts (best effort)")
            self.assertIn("id: rust_cache\n        if: ${{ !inputs.bypass_cache }}\n", cache)
            self.assertIn("        continue-on-error: true", cache.splitlines())
            run("Record cache outcome")
            lines = (root / "out/cache.txt").read_text().splitlines()
            self.assertEqual(lines[:2], [
                f"rust_cache={outcome}", f"bypass_requested={str(bypass).lower()}",
            ])
            self.assertEqual(lines, (root / "summary").read_text().splitlines())
            run("Run required commands and record terminal observations")
            run("Materialize terminal preflight input")
            commands = json.loads((root / "out/input.json").read_text())["commands"]
            self.assertEqual(len(commands), 17)
            self.assertEqual(len({c["id"] for c in commands}), 17)
            for c in commands:
                self.assertTrue((root / "out" / c["log"]).is_file())
                self.assertGreaterEqual(c["duration_ms"], 0, c["id"])
            if budget:
                times = {c["id"]: c["duration_ms"] for c in commands}
                self.assertGreater(times["gate_check"], 0)
                calls = (root / "calls").read_text().splitlines()
                self.assertIn("cargo test --locked --workspace --all-features", calls)
                self.assertIn(
                    f"cargo --locked xtask changelog-check --release-tag v{version}", calls
                )
                if body == "valid":
                    self.assertEqual(
                        (root / "out/release-body.md").read_text(), f"## v{version}\n"
                    )
                self.assertEqual(calls[-1], "npm --prefix web/runner test")
            else:
                self.assertFalse((root / "calls").exists())
            return {c["id"]: c["status"] for c in commands if c["status"] != "passed"}

    def test_cache_skip_and_service_failure_still_run_proof(self):
        for bypass, outcome in [(True, "skipped"), (False, "failure")]:
            with self.subTest(outcome=outcome):
                self.assertEqual(self.exercise(bypass=bypass, outcome=outcome), {})

    def test_missing_or_failed_release_body_fails_doc_artifacts(self):
        for body in ["empty", "failed"]:
            with self.subTest(body=body):
                failed = self.exercise(bypass=False, outcome="success", body=body)
                self.assertEqual(failed, {"doc_artifacts": "failed"})

    def test_version_failure_remains_recordable_across_clock_changes(self):
        failed = self.exercise(bypass=True, outcome="skipped", version="1.0.1")
        self.assertEqual(failed, {"version_consistency": "failed"})

    def test_exhausted_budget_preserves_unrun_observations(self):
        missing = self.exercise(bypass=False, outcome="success", budget=0)
        self.assertEqual(len(missing), 16)
        self.assertEqual(set(missing.values()), {"not_run"})

    def materialize(self, root):
        block = step("Materialize terminal preflight input")
        return subprocess.run(
            ["bash", "-eo", "pipefail", "-c", textwrap.dedent(block.split("        run: |\n")[1])],
            cwd=root, env={"PATH": os.environ["PATH"], "PREFLIGHT_ROOT": str(root)},
            capture_output=True, timeout=20,
        )

    def test_missing_evidence_downgrades_only_successful_observations(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            logs = root / "logs"
            logs.mkdir()
            # Multiple losses in one run, including a positive-sized directory
            # and a silent command whose zero-length log is legitimate.
            (root / "proof-plan.json").write_text("{}")
            (root / "proof-evidence.json").touch()
            (logs / "docs_check.log").mkdir()
            rows = []
            for name, status in [
                ("affected_plan", "passed"), ("proof_plan", "passed"),
                ("doc_artifacts", "passed"), ("workspace_tests", "passed"),
                ("docs_check", "passed"), ("gate_check", "passed"),
                ("fmt_check", "passed"), ("clippy", "failed"),
                ("cargo_deny", "cancelled"), ("no_panic", "unavailable"),
                ("publish_dry_run", "not_run"),
            ]:
                if status == "passed" and name not in ("docs_check", "gate_check"):
                    (logs / f"{name}.log").touch()
                rows.append(dict(id=name, status=status, duration_ms=23,
                                 log=f"logs/{name}.log", detail="recorded"))
            records = root / "commands.jsonl"
            records.write_text("\n".join(json.dumps(row) for row in rows))
            expected = [
                "affected.json", "proof-evidence.json", "release-body.md",
                "logs/workspace_tests.log", "logs/docs_check.log", "logs/gate_check.log",
            ]
            for _ in range(2):
                result = self.materialize(root)
                self.assertEqual(result.returncode, 0, result.stderr)
                commands = json.loads((root / "input.json").read_bytes())["commands"]
                self.assertEqual(len(commands), 17)
                self.assertEqual([json.loads(s) for s in records.read_bytes().splitlines()],
                                 commands)
                for row, original, path in zip(commands, rows, expected):
                    self.assertEqual(row, dict(original, status="unavailable", detail=row["detail"]))
                    self.assertIn(path, row["detail"])
                self.assertEqual(commands[len(expected):len(rows)], rows[len(expected):])
                self.assertTrue(all(c["status"] == "not_run" for c in commands[len(rows):]))
                self.assertFalse((logs / "gate_check.log").exists())
                self.assertTrue((logs / "docs_check.log").is_dir())

    def test_plans_and_release_body_must_be_nonempty_regular_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "logs").mkdir()
            (root / "proof-plan.json").mkdir()
            (root / "proof-evidence.json").write_text("{}")
            (root / "affected.json").symlink_to("proof-evidence.json")
            (root / "release-body.md").touch()
            names = ["proof_plan", "doc_artifacts", "affected_plan"]
            with (root / "commands.jsonl").open("w") as records:
                for name in names:
                    log = f"logs/{name}.log"
                    (root / log).touch()
                    print(json.dumps(dict(id=name, status="passed", duration_ms=15, log=log)),
                          file=records)
            result = self.materialize(root)
            self.assertEqual(result.returncode, 0, result.stderr)
            commands = json.loads((root / "input.json").read_bytes())["commands"]
            self.assertEqual([c["id"] for c in commands[:3]], names)
            for row, path in zip(commands, ["proof-plan.json", "release-body.md", "affected.json"]):
                self.assertEqual(row["status"], "unavailable")
                self.assertIn(path, row["detail"])

    def test_recovery_preserves_recorded_rows_and_interrupted_logs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            logs = root / "logs"
            logs.mkdir()
            rows = [
                dict(id=name, status=status, duration_ms=23, log=f"logs/{name}.log")
                for name, status in [("identity_check", "passed"), ("fmt_check", "failed")]
            ]
            for name in ["identity_check", "fmt_check", "gate_check"]:
                (logs / f"{name}.log").write_text(f"evidence for {name}\n")
            records = root / "commands.jsonl"
            # An interrupted write can leave a valid last row without its newline.
            records.write_text("\n".join(json.dumps(row) for row in rows))
            for _ in range(2):
                result = self.materialize(root)
                self.assertEqual(result.returncode, 0, result.stderr)
                commands = json.loads((root / "input.json").read_bytes())["commands"]
                self.assertEqual(commands[:2], rows)
                self.assertEqual(len(commands), 17)
                self.assertEqual(len({row["id"] for row in commands}), 17)
                archived = records.read_bytes().splitlines()
                self.assertEqual(len(archived), 17)
                self.assertEqual([json.loads(line) for line in archived], commands)
                self.assertTrue(all(row["status"] == "not_run" for row in commands[2:]))
                for name in ["identity_check", "fmt_check", "gate_check"]:
                    self.assertEqual(
                        (logs / f"{name}.log").read_text(), f"evidence for {name}\n"
                    )

    def test_malformed_observation_stops_recovery_before_appending(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            records = root / "commands.jsonl"
            for partial in [
                b'{"id":"identity_check"}\n{"id":',
                b'{"id":"identity_check"}{"id":"fmt_check"}\n',
                b'{"id":"identity_check"}\n\n',
            ]:
                with self.subTest(partial=partial):
                    records.write_bytes(partial)
                    self.assertNotEqual(self.materialize(root).returncode, 0)
                    self.assertEqual(records.read_bytes(), partial)
                    self.assertFalse((root / "input.json").exists())


class TerminalDecisionTests(unittest.TestCase):
    """Run the actual finalization shell with an injected aggregator and upload outcome."""

    def terminal(self, *, stale=False, status="passed", code=0, write=True,
                 upload="success", materialize="success", aggregate="success",
                 mutate=None, missing_input=False, overrides=None, double=False, same_base=False):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            evidence = root / "out"
            evidence.mkdir()
            receipt = evidence / "receipt.json"
            env = {
                "PATH": os.environ["PATH"], "PREFLIGHT_ROOT": "out",
                "GITHUB_OUTPUT": "output", "GITHUB_STEP_SUMMARY": "summary",
                "RUNNER_TEMP": tmp, "SOURCE_SHA": "a" * 40,
                "AFFECTED_BASE_SHA": "b" * 40, "EXPECTED_VERSION": "1.0.0",
                "RELEASE_KIND": "stable", "EXIT_CODE": str(code),
            }
            if same_base:
                env["AFFECTED_BASE_SHA"] = env["SOURCE_SHA"]
            generated = {
                "schema": "tokmd.release_preflight.v2", "schema_version": 2,
                "source_sha": env["SOURCE_SHA"], "resolved_source_sha": env["SOURCE_SHA"],
                "affected_base_sha": env["AFFECTED_BASE_SHA"],
                "resolved_affected_base_sha": env["AFFECTED_BASE_SHA"],
                "source_object_type": "commit", "affected_base_object_type": "commit",
                "expected_version": env["EXPECTED_VERSION"], "release_kind": "stable",
                "artifact_name": "release-preflight-" + env["SOURCE_SHA"], "overall": status,
            }
            if not missing_input:
                (evidence / "input.json").write_text("{}")
            if stale:
                receipt.write_text(json.dumps(dict(generated, overall="passed")))
            if write:
                generated.update(overrides or {})
                (root / "generated").write_text(json.dumps(generated) * (2 if double else 1))

            def run(name, stub=""):
                block = step(name)
                self.assertIn("        if: always()", block.splitlines())
                script = textwrap.dedent(block.split("        run: |\n")[1])
                return subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", stub + script],
                    cwd=root, env=env, timeout=10, capture_output=True, text=True,
                )

            stub = r"""
cargo() {
    [[ "$*" == 'xtask release-preflight --input out/input.json --output out/receipt.json' ]] || return 97
    if [[ -f generated ]]; then cp generated out/receipt.json; fi
    return "$EXIT_CODE"
}
"""
            result = run("Aggregate terminal release-preflight receipt", stub)
            self.assertEqual(result.returncode, 0, result.stderr)
            output = root / "output"
            values = dict(line.split("=", 1) for line in output.read_text().splitlines()) if output.exists() else {}
            env.update(AGGREGATE_OUTCOME=aggregate, AGGREGATE_EXIT=values.get("aggregate_exit", ""),
                       RECEIPT_SHA256=values.get("receipt_sha256", ""),
                       UPLOAD_OUTCOME=upload, INPUT_OUTCOME=materialize)
            result = run("Write preflight summary")
            self.assertEqual(result.returncode, 0, result.stderr)
            if mutate is not None:
                mutate(receipt)
            result = run("Enforce terminal release-preflight decision")
            return (result.returncode, (root / "summary").read_text(),
                    receipt.read_text() if receipt.is_file() else None)

    def test_old_pass_cannot_survive_aggregation_failure(self):
        for case in [dict(stale=True, code=1, write=False),
                     dict(stale=True, missing_input=True, write=False),
                     dict(stale=True, write=False)]:
            with self.subTest(case=case):
                rc, summary, receipt = self.terminal(**case)
                self.assertNotEqual(rc, 0)
                self.assertNotIn("overall: passed", summary)
                self.assertIsNone(receipt)

    def test_nonpassing_receipt_is_retained_for_upload(self):
        rc, summary, receipt = self.terminal(status="failed", code=1)
        self.assertNotEqual(rc, 0)
        self.assertIn("overall: failed", summary)
        self.assertEqual(json.loads(receipt)["overall"], "failed")

    def test_only_the_current_successful_attempt_can_pass(self):
        self.assertEqual(self.terminal()[0], 0)
        for case in [dict(code=1), dict(write=False), dict(status="not_run"), dict(double=True),
                     dict(upload="failure"), dict(upload="skipped"), dict(upload="cancelled"),
                     dict(materialize="failure"), dict(aggregate="cancelled"),
                     dict(mutate=lambda p: p.write_text(p.read_text() + " "))]:
            with self.subTest(case=case):
                self.assertNotEqual(self.terminal(**case)[0], 0)

    def test_matching_receipt_for_a_repeated_sha_cannot_pass(self):
        self.assertNotEqual(self.terminal(same_base=True)[0], 0)

    def test_wrong_identity_cannot_pass_even_with_successful_aggregation(self):
        for key, value in {
            "schema": "tokmd.release_preflight.v1", "schema_version": 1,
            "source_sha": "f" * 40, "resolved_source_sha": "f" * 40,
            "affected_base_sha": "f" * 40, "resolved_affected_base_sha": "f" * 40,
            "source_object_type": "tag", "affected_base_object_type": "tree",
            "expected_version": "2.0.0", "release_kind": "rc",
            "artifact_name": "another-artifact",
        }.items():
            with self.subTest(key=key):
                self.assertNotEqual(self.terminal(overrides={key: value})[0], 0)

    def test_action_outcomes_are_bound_to_the_steps_that_produce_them(self):
        for name, step_id in [
            ("Materialize terminal preflight input", "materialize"),
            ("Aggregate terminal release-preflight receipt", "aggregate"),
            ("Upload terminal release-preflight evidence", "upload"),
        ]:
            self.assertIn(f"        id: {step_id}", step(name).splitlines())
        block = step("Enforce terminal release-preflight decision")
        for key, value in {
            "INPUT_OUTCOME": "materialize.outcome", "UPLOAD_OUTCOME": "upload.outcome",
            "AGGREGATE_OUTCOME": "aggregate.outcome",
            "AGGREGATE_EXIT": "aggregate.outputs.aggregate_exit",
            "RECEIPT_SHA256": "aggregate.outputs.receipt_sha256",
        }.items():
            self.assertIn("          " + key + ": ${{ steps." + value + " }}", block.splitlines())


class OperatorGuideTests(unittest.TestCase):
    """Run the local checks in the published Bash examples without dispatching."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "workspace"
        self.root.mkdir()
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        self.env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, TMPDIR=temp.name)
        self.git("init", "-q")
        self.base = self.commit("initial")
        self.head = self.commit("candidate")
        # The documented commands may run after the branch has landed.
        self.git("update-ref", "refs/remotes/origin/main", self.head)
        self.env.update(SOURCE_SHA=self.head, AFFECTED_BASE_SHA=self.base, RUN_ID="321",
                        RELEASE_KIND="stable", EXPECTED_VERSION="1.16.0")

    def git(self, *args):
        return subprocess.check_output(
            ["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid", *args],
            cwd=self.root, env=self.env, text=True,
        ).strip()

    def commit(self, name):
        (self.root / "input").write_text(name)
        self.git("add", "input")
        self.git("commit", "-qm", name)
        return self.git("rev-parse", "HEAD")

    def example(self, heading, stubs, *, block_index=0, **values):
        guide = WORKFLOW.parents[2] / "docs/release-readiness.md"
        section = guide.read_text(encoding="utf-8").split(f"### {heading}\n", 1)[1]
        blocks = section.split("\n### ", 1)[0].split("```bash\n")[1:]
        block = blocks[block_index].split("```", 1)[0]
        self.assertNotIn("gh workflow run", block)
        return subprocess.run(
            ["bash", "-c", "gh() { exit 93; }\n" + stubs + block],
            cwd=self.root, env={**self.env, **values}, capture_output=True, text=True, timeout=10,
        )

    def test_producer_requires_changed_tree_and_ancestor(self):
        self.git("remote", "add", "origin", ".")
        self.git("commit", "--allow-empty", "-qm", "same tree")
        source = self.git("rev-parse", "HEAD")
        sibling = self.git("commit-tree", self.base + "^{tree}", "-p", self.base, "-m", "sibling")
        script = textwrap.dedent(
            step("Verify immutable source and affected base").split("        run: |\n")[1]
        )
        for base, valid in [(self.base, True), (source, False), (self.head, False), (sibling, False)]:
            with self.subTest(base=base):
                env = dict(self.env, SOURCE_SHA=source, AFFECTED_BASE_SHA=base,
                           PREFLIGHT_ROOT="evidence", GITHUB_ENV=base)
                subprocess.run(
                    ["bash", "-eo", "pipefail", "-c", script], cwd=self.root, env=env,
                    check=True, timeout=10, stdout=subprocess.DEVNULL,
                )
                self.assertIn(f"IDENTITY_VERIFIED={str(valid).lower()}",
                              (self.root / base).read_text().splitlines())
                row = json.loads((self.root / "evidence/commands.jsonl").read_text())
                self.assertEqual(row["id"], "identity_check")
                self.assertEqual(row["status"], "passed" if valid else "failed")

    def test_dispatch_inputs_keep_the_recorded_range_and_version(self):
        stub = r"""
cargo() {
    [[ "$*" == "metadata --locked --format-version 1" ]] || exit 91
    printf '{"workspace_members":["cli"],"packages":[{"name":"tokmd","id":"cli","version":"%s"}]}\n' "$VERSION"
}
"""
        for version, kind in [("1.16.0", "stable"), ("1.16.0-rc.2", "rc")]:
            result = self.example("Check the four inputs", stub, VERSION=version,
                                  EXPECTED_VERSION=version, RELEASE_KIND=kind)
            self.assertEqual(result.returncode, 0, result.stderr)
        tree = self.git("rev-parse", "HEAD^{tree}")
        self.git("commit", "--allow-empty", "-qm", "same tree")
        newer = self.git("rev-parse", "HEAD")
        self.git("checkout", "--detach", "-q", self.head)
        for changes in [
            {"AFFECTED_BASE_SHA": self.head}, {"AFFECTED_BASE_SHA": "origin/main"},
            {"AFFECTED_BASE_SHA": tree}, {"AFFECTED_BASE_SHA": newer},
            {"SOURCE_SHA": self.base}, {"RELEASE_KIND": "rc"}, {"EXPECTED_VERSION": "1.16.1"},
        ]:
            with self.subTest(changes=changes):
                result = self.example("Check the four inputs", stub, VERSION="1.16.0", **changes)
                self.assertNotEqual(result.returncode, 0)
        self.git("checkout", "--detach", "-q", newer)
        result = self.example("Check the four inputs", stub, VERSION="1.16.0",
                              SOURCE_SHA=newer, AFFECTED_BASE_SHA=self.head)
        self.assertNotEqual(result.returncode, 0)

    def test_both_local_plans_use_the_selected_commits(self):
        for name in ["release-readiness.md", "releases/release-checklist.md"]:
            guide = (WORKFLOW.parents[2] / "docs" / name).read_text(encoding="utf-8")
            for task in ["affected", "proof"]:
                with self.subTest(guide=name, task=task):
                    command = guide.split(f"cargo xtask {task} ", 1)[1].split("\n\n", 1)[0]
                    self.assertIn('--base "$AFFECTED_BASE_SHA"', command)
                    self.assertIn('--head "$SOURCE_SHA"', command)

    def test_public_import_needs_ordered_parents_and_the_reviewed_tree(self):
        tree = self.git("rev-parse", self.base + "^{tree}")
        sibling = self.git("commit-tree", tree, "-p", self.base, "-m", "other public work")
        for first, second, content, expected in [
            (self.base, self.head, self.head, True),
            (self.head, self.base, self.head, False),
            (self.base, self.head, self.base, False),
            (sibling, self.head, self.head, False),
        ]:
            with self.subTest(first=first, second=second, content=content):
                tree = self.git("rev-parse", content + "^{tree}")
                merge = self.git("commit-tree", tree, "-p", first, "-p", second, "-m", "import")
                self.git("checkout", "--detach", "-q", merge)
                result = self.example("Public import preflight", "", SOURCE_SHA=merge,
                                      REVIEWED_SWARM_SHA=self.head,
                                      AFFECTED_BASE_SHA=sibling if first == sibling else self.base)
                self.assertEqual(result.returncode == 0, expected, result.stderr)

    def test_dispatch_poll_requires_one_fresh_main_run(self):
        # Exercise the actual jq filter even when a listing is delayed.
        stub = r"""
set -euo pipefail
trap 'printf "%s\n" "$RUN_ID"' EXIT
gh() {
    [[ "$1 $2" == "run list" && "$*" == *"--jq "* ]] || exit 95
    jq -r "${!#}" <<<"$RUNS"
}
sleep() { RUNS="$NEXT"; }
"""
        start = "2026-01-02T03:04:05Z"
        title = f"Release preflight {self.head} (stable)"
        main = dict(databaseId=456, displayTitle=title, createdAt=start, headBranch="main")
        other = dict(main, databaseId=789, headBranch="other")
        stale = dict(main, databaseId=101, createdAt="2026-01-02T03:04:04Z")
        wrong_title = dict(main, databaseId=102, displayTitle=title + " extra")
        for first, later, expected in [
            ([other], [other], "no matching"),
            ([other], [main, other], "456"),
            ([stale, wrong_title], [stale, wrong_title], "no matching"),
            ([main, dict(main, databaseId=457)], [], "multiple matching"),
            ([main, stale, wrong_title], [], "456"),
        ]:
            with self.subTest(first=first, later=later):
                result = self.example(
                    "Dispatch the preparation check", stub, block_index=1,
                    DISPATCHED_AFTER=start, RUNS=json.dumps(first), NEXT=json.dumps(later),
                )
                if expected == "456":
                    self.assertEqual(result.returncode, 0, result.stderr)
                    self.assertEqual(result.stdout.strip(), expected)
                else:
                    self.assertNotEqual(result.returncode, 0, result.stdout)
                    self.assertIn(expected, result.stderr)

    def test_failed_watch_still_downloads_evidence_and_remains_failed(self):
        stub = r"""
gh() {
    case "$1 $2" in
        'run watch') return "$WATCH" ;;
        'run download')
            [[ "$3" == "$RUN_ID" && -d "${!#}" ]] || exit 94
            echo "${!#}" >>"$TMPDIR/downloads"
            return "$DOWNLOAD" ;;
        *) exit 95 ;;
    esac
}
"""
        for watch, download in [(0, 0), (1, 0), (0, 1)]:
            result = self.example("Retain the preparation evidence", stub,
                                  WATCH=str(watch), DOWNLOAD=str(download))
            self.assertEqual(result.returncode == 0, not (watch or download), result.stderr)
        paths = (self.root.parent / "downloads").read_text().splitlines()
        self.assertEqual(len(paths), 3)
        self.assertEqual(len(set(paths)), 3)

    def test_pre_tag_readback_checks_the_component_even_on_exit_zero(self):
        stub = r"""
cargo() {
    [[ "$*" == "--locked xtask release-status --tag v1.16.0 --preflight-source $SOURCE_SHA --preflight-manifest $status_dir/input.json --json $status_dir/status.json" ]] || exit 92
    cp "$status_dir/input.json" "$TMPDIR/received.json"
    printf '%s\n' "$STATUS" >"$status_dir/status.json"
}
"""
        value = dict(schema="tokmd.release_status.v2", tag="v1.16.0", complete=False,
                     git_tag={"state": "missing"}, source={"state": "missing"},
                     preflight_source_sha=self.head, preflight={"state": "passed"})
        digest = "sha256:" + "a" * 64
        for repo in ["EffortlessMetrics/tokmd-swarm", "EffortlessMetrics/tokmd"]:
            for delta in [{}, {"preflight": {"state": "unavailable"}},
                          {"preflight_source_sha": self.base},
                          {"preflight": {"state": "failed"}}, {"complete": True}]:
                with self.subTest(repository=repo, status=delta):
                    captured = self.root.parent / "received.json"
                    captured.unlink(missing_ok=True)
                    result = self.example(
                        "Verify a pre-tag component on protected main", stub, PREFLIGHT_REPO=repo,
                        RUN_ATTEMPT="2", JOB_ID="456", ARTIFACT_ID="789", ARTIFACT_DIGEST=digest,
                        STATUS=json.dumps({**value, **delta}),
                    )
                    self.assertEqual(result.returncode == 0, not delta, result.stderr)
                    self.assertEqual(json.loads(captured.read_text()), dict(
                        repository=repo, tag="v1.16.0", source_sha=self.head,
                        affected_base_sha=self.base, release_kind="stable", run_id=321,
                        run_attempt=2, job_id=456, artifact_id=789, artifact_digest=digest,
                    ))
