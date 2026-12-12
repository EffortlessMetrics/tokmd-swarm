"""Run the release preflight shell against a backward wall clock on Linux."""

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
        'gate-check '*) sleep 0.03 ;;
        'xtask affected') echo '{"unknown_files":[]}' > "$PREFLIGHT_ROOT/affected.json" ;;
        'metadata --locked') echo '{"packages":[{"name":"tokmd","version":"1.0.0"}]}' ;;
    esac
}
npm() { echo "npm $*" >> calls; }
export -f cargo npm
"""


class ReleasePreflightTests(unittest.TestCase):
    def exercise(self, *, bypass, outcome, version="1.0.0", budget=60):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            env = {
                "PATH": os.environ["PATH"], "PREFLIGHT_ROOT": "out",
                "GITHUB_ENV": "env", "GITHUB_STEP_SUMMARY": "summary",
                "SOURCE_SHA": "a" * 40, "AFFECTED_BASE_SHA": "a" * 40,
                "RELEASE_KIND": "stable", "EXPECTED_VERSION": version,
                "PROOF_BUDGET_SECONDS": str(budget),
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
                self.assertEqual(calls[-1], "npm --prefix web/runner test")
            else:
                self.assertFalse((root / "calls").exists())
            return {c["id"]: c["status"] for c in commands if c["status"] != "passed"}

    def test_cache_skip_and_service_failure_still_run_proof(self):
        for bypass, outcome in [(True, "skipped"), (False, "failure")]:
            with self.subTest(outcome=outcome):
                self.assertEqual(self.exercise(bypass=bypass, outcome=outcome), {})

    def test_version_failure_remains_recordable_across_clock_changes(self):
        failed = self.exercise(bypass=True, outcome="skipped", version="1.0.1")
        self.assertEqual(failed, {"version_consistency": "failed"})

    def test_exhausted_budget_preserves_unrun_observations(self):
        missing = self.exercise(bypass=False, outcome="success", budget=0)
        self.assertEqual(len(missing), 16)
        self.assertEqual(set(missing.values()), {"not_run"})
