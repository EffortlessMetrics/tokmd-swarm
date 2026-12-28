"""Offline contracts for the actual Bash steps in the tokmd composite Action."""

import os
import re
import shutil
import subprocess
import tempfile
import textwrap
import time
import unittest
from pathlib import Path

ACTION = Path(__file__).resolve().parents[1] / "action.yml"
SOURCE = ACTION.read_text(encoding="utf-8")
STEPS = {
    block.splitlines()[0]: block for block in SOURCE.split("\n    - name: ")[1:]
}


def run_body(step):
    """Require literal Bash blocks so a changed YAML form cannot skip a check."""
    header, marker, script = STEPS[step].partition("\n      run: |\n")
    if not marker or "      shell: bash\n" not in header + "\n":
        raise AssertionError(f"expected a literal Bash script in {step}")
    return textwrap.dedent(script)


def execute(step, root, **values):
    # Pass input bytes in the environment. In particular, real line breaks
    # must survive unchanged until the shell evaluates the production guard.
    return subprocess.run(
        [shutil.which("bash"), "--noprofile", "--norc", "-eo", "pipefail", "-c", run_body(step)],
        cwd=root,
        env={"HOME": str(root), "PATH": str(root), "RUNNER_OS": "Linux", **values},
        capture_output=True, text=True, timeout=10,
    )


class ActionInputTests(unittest.TestCase):
    def test_all_run_blocks_keep_expressions_out_of_the_shell(self):
        scripts = [step for step, body in STEPS.items() if "\n      run:" in body]
        self.assertEqual(len(scripts), len(re.findall(r"^\s*run:", SOURCE, re.MULTILINE)))
        for step in scripts:
            with self.subTest(step=step):
                self.assertNotIn("${{", run_body(step))
                parsed = subprocess.run(
                    ["bash", "-n"], input=run_body(step), capture_output=True, text=True, timeout=10
                )
                self.assertEqual(parsed.returncode, 0, parsed.stderr)
        self.assertIn("TOKMD_ACTION_VERSION: ${{ inputs.version }}", STEPS["Install tokmd"])
        self.assertIn("ARTIFACT_ENABLED: ${{ inputs.artifact == 'true' }}", STEPS["Publish workflow summary"])
        self.assertIn("COMMENT_ENABLED: ${{ inputs.comment == 'true' }}", STEPS["Publish workflow summary"])
        self.assertIn("COMMAND_STATUS: ${{ steps.generate.outputs['command-status'] }}", STEPS["Fail on gate verdict"])

    def install(self, value):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            # An invalid version must fail even with an existing installation.
            # No external commands or credentials are available to the step.
            binary = root / "tokmd"
            binary.write_text('#!/bin/sh\nprintf "%s" "$1"\n', encoding="utf-8")
            binary.chmod(0o755)
            return execute("Install tokmd", root, TOKMD_ACTION_VERSION=value)

    def test_default_and_release_tags(self):
        match = re.search(r"^  version:\n    description:[^\n]*\n    default: '([^']+)'", SOURCE, re.M)
        self.assertIsNotNone(match)
        default = match.group(1)
        self.assertNotIn(default, ("", "latest"))
        for tag in (default, "latest", "v1.15.0", "1.15.0", "v1.15.0-rc.3", "1.15.0-rc.3",
                    "v1.15.0-alpha.1", "v2.0.0", "v0.0.1", "v10.20.30", "1.2.3-beta-build.1"):
            with self.subTest(tag=tag):
                result = self.install(tag)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, "--version")

    def test_invalid_versions_fail_before_use(self):
        for value in (
            "", " ", "v", "1.2", "1.2.3-", "1.2.3-rc..1", "1.2.3/other", "../release",
            '1.15.0"', "1.15.0'", "1.15.0 extra", "1.15.0\nnext", "v1.15.0\n",
            "\n1.15.0", "1.15.0\r", "1.15.0\n1.14.0", "v1.15.0\r\n", "latest\n",
            "1.2.3$HOME", "1.2.3|other", "1.2.3;other", "1.2.3&", "1.2.3\\path",
        ):
            with self.subTest(value=value):
                result = self.install(value)
                self.assertEqual(result.returncode, 1, result)
                self.assertEqual(len(result.stdout.splitlines()), 1, result.stdout)
                self.assertTrue(result.stdout.startswith("::error::version must be"), result.stdout)

    def test_binary_download_uses_the_selected_tag(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            # Capture only the first download request, then stop the step.
            curl = root / "curl"
            curl.write_text('#!/bin/sh\nprintf "%s" "$2" >request\nexit 1\n', encoding="utf-8")
            curl.chmod(0o755)
            for tag, path in [
                ("latest", "latest/download"), ("v1.2.3", "download/v1.2.3"),
                ("1.2.3-rc.1", "download/v1.2.3-rc.1"),
            ]:
                with self.subTest(tag=tag):
                    result = execute("Install tokmd", root, TOKMD_ACTION_VERSION=tag)
                    self.assertEqual(result.returncode, 1, result)
                    self.assertEqual(
                        (root / "request").read_text(encoding="utf-8"),
                        f"https://github.com/EffortlessMetrics/tokmd/releases/{path}/tokmd-linux-amd64",
                    )

    def test_summary_records_boolean_values(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            summary = root / "summary.md"
            values = dict.fromkeys(
                ["SUMMARY_FILE", "RECEIPT_FILE", "GATE_VERDICT_FILE", "COCKPIT_REPORT_FILE",
                 "REVIEW_PACKET_DIR", "SENSOR_REPORT_FILE", "BASELINE_REPORT_FILE"], ""
            )
            result = execute(
                "Publish workflow summary", root, GITHUB_STEP_SUMMARY=str(summary),
                COMMAND_STATUS="2", ARTIFACT_ENABLED="true", COMMENT_ENABLED="false", **values,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            content = summary.read_text(encoding="utf-8")
            self.assertIn("Artifact upload enabled: `true`", content)
            self.assertIn("PR comment enabled: `false`", content)
            self.assertIn("Command exit status: `2`", content)

    def packet(self, stale, tokmd, *, future=False):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            manifest = root / "sensors/tokmd/manifest.json"
            manifest.parent.mkdir(parents=True)
            if stale:
                manifest.write_text(f'{{"status": "{stale}"}}', encoding="utf-8")
                if future:
                    ahead = time.time() + 3600
                    os.utime(manifest, (ahead, ahead))
            for name, script in (
                ("tokmd", f'[ "$1" = packet ] || exit 0\n{tokmd}'),
                ("git", "exit 0"),
            ):
                command = root / name
                command.write_text(f"#!/bin/sh\n{script}\n", encoding="utf-8")
                command.chmod(0o755)
            output = root / "output"
            result = execute(
                "Generate Receipts", root, PATH=f"{root}:{os.environ['PATH']}", TMPDIR=str(root),
                GITHUB_OUTPUT=str(output), TOKMD_ACTION_MODE="packet", TOKMD_ACTION_PATHS=".",
                TOKMD_ACTION_FORMAT="json", TOKMD_ACTION_REVIEW_PACKET="false",
                TOKMD_ACTION_BASE="main", TOKMD_ACTION_HEAD="HEAD", TOKMD_ACTION_PRESET="bun-ub",
                TOKMD_ACTION_CONTEXT_BUDGET="64000", TOKMD_ACTION_SYNTAX="true",
                TOKMD_ACTION_FAIL_ON="never",
            )
            return result, output.read_text(encoding="utf-8") if output.exists() else ""

    def test_failed_packet_command_never_reports_another_run(self):
        write = 'printf \'{"status": "%s"}\' >sensors/tokmd/manifest.json; exit 3'
        for stale, tokmd in [
            (None, "exit 3"), ("complete", "exit 3"), ("partial", "exit 3"), ("failed", "exit 3"),
            (None, write.replace("%s", "complete")),
        ]:
            with self.subTest(stale=stale, tokmd=tokmd):
                result, output = self.packet(stale, tokmd)
                self.assertEqual(result.returncode, 3, result)
                self.assertIn("::error::tokmd packet generate failed", result.stdout)
                self.assertEqual(output, "")

    def test_packet_requires_a_matching_current_manifest(self):
        for stale, tokmd, code in [
            ("failed", "exit 3", 3),
            ("complete", "exit 0", 1),
            (None, "exit 0", 1),
            ("failed", """echo '{"status":"failed","errors":["new"]}'; exit 1""", 1),
            ("complete", """echo '{"status":"partial"}'; exit 0""", 1),
            (None, """echo '{}' | tee sensors/tokmd/manifest.json""", 1),
            (None, """echo '{"status":"other"}' | tee sensors/tokmd/manifest.json; exit 3""", 3),
            (None, """echo '{"status":"partial now"}' | tee sensors/tokmd/manifest.json""", 1),
            (None, """echo '{"status":"failed","status":"complete"}' | tee sensors/tokmd/manifest.json""", 1),
            (None, """echo '{"status":"complete","warnings":[NaN]}' | tee sensors/tokmd/manifest.json""", 1),
            (None, """echo 'invalid' | tee sensors/tokmd/manifest.json""", 1),
            (None, """echo '{"status":"complete","errors":"oops"}' | tee sensors/tokmd/manifest.json""", 1),
            (None, """echo '{"status":"complete"}' | tee sensors/tokmd/manifest.json; exit 3""", 3),
        ]:
            with self.subTest(stale=stale, tokmd=tokmd):
                result, output = self.packet(stale, tokmd, future=True)
                self.assertEqual(result.returncode, code, result)
                self.assertIn("::error::tokmd packet generate failed", result.stdout)
                self.assertEqual(output, "")

    def test_current_unfamiliar_packet_status_keeps_the_documented_warning(self):
        command = """echo '{"status":"future-state"}' | tee sensors/tokmd/manifest.json"""
        result, output = self.packet("failed", command)
        self.assertEqual(result.returncode, 0, result)
        self.assertIn("packet-status=future-state\n", output)
        with tempfile.TemporaryDirectory() as directory:
            for policy in ["failed", "partial", "never"]:
                with self.subTest(policy=policy):
                    checked = execute(
                        "Enforce packet failure policy", Path(directory),
                        PACKET_STATUS="future-state", FAIL_ON=policy,
                    )
                    self.assertEqual(checked.returncode, 0, checked)
                    self.assertIn("::warning::Unexpected evidence packet status", checked.stdout)

    def test_matching_packet_counts_survive_different_line_endings(self):
        command = r"""cat >sensors/tokmd/manifest.json <<'JSON'
{
  "status": "partial",
  "warnings": ["one", "two"],
  "review_priority": ["item"]
}
JSON
awk '{printf "%s\r\n", $0}' sensors/tokmd/manifest.json"""
        result, output = self.packet("failed", command)
        self.assertEqual(result.returncode, 0, result)
        self.assertIn("packet-status=partial\n", output)
        self.assertIn("review-priority-count=1\n", output)
        self.assertIn("warnings-count=2\n", output)
        self.assertIn("errors-count=0\n", output)

    def test_current_packet_status_is_left_to_the_failure_policy(self):
        # Both supported CLI generations print the manifest after writing it.
        # Preserve that contract even when the file clock runs behind the runner.
        write = """echo '{"status": "%s"}' | tee sensors/tokmd/manifest.json
touch -t 200101010000 sensors/tokmd/manifest.json
exit %s"""
        for stale, status, code in [
            (None, "failed", 1), ("complete", "failed", 1), ("failed", "complete", 0),
            ("failed", "partial", 0),
        ]:
            with self.subTest(stale=stale, status=status):
                result, output = self.packet(stale, write.replace("%s", status, 1).replace("%s", str(code)))
                self.assertEqual(result.returncode, 0, result)
                self.assertIn(f"packet-status={status}\n", output)

    def test_failure_step_preserves_only_valid_nonzero_exit_statuses(self):
        with tempfile.TemporaryDirectory() as directory:
            for value, expected in [
                ("1", 1), ("2", 2), ("127", 127), ("255", 255), ("256", 1),
                ("0", 1), ("", 1), ("-1", 1), ("08", 1), ("2\n", 1), ("1+1", 1),
            ]:
                with self.subTest(value=value):
                    result = execute("Fail on gate verdict", Path(directory), COMMAND_STATUS=value)
                    self.assertEqual(result.returncode, expected, result)


if __name__ == "__main__":
    unittest.main()
