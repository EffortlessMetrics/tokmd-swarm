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
        rev-parse) echo "$SOURCE_SHA" ;;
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
                "SOURCE_SHA": "a" * 40, "AFFECTED_BASE_SHA": "a" * 40,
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


class TerminalDecisionTests(unittest.TestCase):
    """Run the actual finalization shell with an injected aggregator and upload outcome."""

    def terminal(self, *, stale=False, status="passed", code=0, write=True,
                 upload="success", materialize="success", aggregate="success",
                 mutate=None, missing_input=False, overrides=None, double=False):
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
