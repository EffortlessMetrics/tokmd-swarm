"""Offline replay of the shipping promotion command, with a finalized tag run as its input."""
import contextlib
import hashlib
import io
import json
import os
import re
import subprocess
import sys
import tempfile
import unittest
import urllib.error
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent))
import release_finalization as gate
import release_promotion as promote
from release_finalization_test import DIGEST, ROOT, SHA, TAG, Services

MAIN = "f" * 40
PREVIOUS = "e" * 40
OLD_DIGEST = "sha256:" + "1" * 64
WORKFLOWS = ROOT / ".github/workflows"
ROUTE = (WORKFLOWS / "promote-release-aliases.yml").read_text(encoding="utf-8")


class Promotion:
    def __init__(self):
        self.services = Services()
        code, self.final = self.services.execute()
        if code:
            raise AssertionError(self.final)
        self.services.files["release-finalization"] = {gate.FINAL_SCHEMA + ".json": self.final}
        self.services.run.update(status="completed", conclusion="success")
        self.current = PREVIOUS
        self.aliases = {"1": OLD_DIGEST, "1.15": OLD_DIGEST, "latest": OLD_DIGEST, "1.15.1": DIGEST}
        self.actions = []
        self.exact_reads = 0
        self.latest_reads = 0
        self.fault = None
        self.environment = dict(name="release-promotion", deployment_branch_policy={
            "protected_branches": True, "custom_branch_policies": False},
            protection_rules=[{"type": "branch_policy"}])
        self.registry = dict(self.services.inventory)
        self.versions = {DIGEST: "1.15.1", OLD_DIGEST: "1.15.0"}
        self.env = dict(GITHUB_REPOSITORY=gate.REPO, GITHUB_EVENT_NAME="workflow_dispatch",
                        GITHUB_REF="refs/heads/main", GITHUB_REF_PROTECTED="true", GITHUB_SHA=MAIN,
                        GITHUB_WORKFLOW_REF=f"{gate.REPO}/.github/workflows/promote-release-aliases.yml@refs/heads/main",
                        CREATE_MINOR="false", RELEASE_TAG=TAG, SOURCE_SHA=SHA, EXPECTED_DIGEST=DIGEST, RELEASE_RUN="343",
                        RELEASE_ATTEMPT="2", GITHUB_RUN_ID="888", GITHUB_RUN_ATTEMPT="1")

    def command(self, *args, cwd=None, data=None):
        if args[:3] == ("target/debug/xtask", "publish", "--registry-inventory"):
            if cwd != promote.SOURCE:
                raise AssertionError("inventory read outside the tag checkout")
            if self.fault == "attempt-start":
                self.services.run.update(run_started_at="2099-01-01T00:00:00Z")
            path = cwd / args[3]
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(json.dumps(self.registry), encoding="utf-8")
            return b""
        if args[:4] == ("gh", "api", "--method", "PATCH"):
            if args[4:] != (f"repos/{gate.REPO}/git/refs/tags/v1", "-f", f"sha={SHA}", "-F", "force=false"):
                raise AssertionError(f"unexpected ref update {args}")
            self.actions.append("v1")
            if self.fault != "wrong-ref":
                self.current = SHA
            return b""
        if args[:2] == ("gh", "api"):
            route = args[2].removeprefix(f"repos/{gate.REPO}/")
            responses = {
                "branches/main": dict(protected=True, commit={"sha": MAIN}),
                "environments/release-promotion": self.environment,
                "git/ref/tags/v1": {"ref": "refs/tags/v1", "object": dict(type="commit", sha=self.current)},
                f"compare/{SHA}...{MAIN}": dict(status="ahead", merge_base_commit={"sha": SHA}),
                f"compare/{PREVIOUS}...{SHA}": dict(status="diverged" if self.fault == "backward" else "ahead",
                                                 merge_base_commit={"sha": PREVIOUS}),
            }
            if route in responses:
                return json.dumps(responses[route]).encode()
        if args[:2] == ("docker", "--config") and args[3] == "pull":
            alias = args[4].removeprefix(promote.IMAGE + ":")
            if alias == "1.15.1":
                self.exact_reads += 1
            if alias == "latest":
                self.latest_reads += 1
            if ((self.fault == "move-before-write" and self.exact_reads == 2)
                    or (self.fault == "move-before-ref" and self.latest_reads == 5)
                    or (self.fault == "move-before-verdict" and self.latest_reads == 6)):
                self.services.latest.update(tag_name="v1.15.2")
            if self.fault == "unavailable":
                raise subprocess.CalledProcessError(1, args)
            return ("Digest: " + self.aliases[alias] + "\n").encode()
        if args[:2] == ("docker", "--config") and args[3:6] == ("run", "--rm", "--network=none"):
            version = self.versions[args[6].removeprefix(promote.IMAGE + "@")]
            return ("tokmd " + version + "\n").encode()
        if args[:5] == ("docker", "buildx", "imagetools", "create", "--tag"):
            alias = args[5].removeprefix(promote.IMAGE + ":")
            if alias not in ("1", "1.15", "latest") or args[6] != promote.IMAGE + "@" + DIGEST:
                raise AssertionError("attempted a non-alias or mutable source")
            self.actions.append(alias)
            if self.fault == f"interrupt-{alias}":
                raise subprocess.CalledProcessError(1, args)
            if self.fault != f"stale-{alias}":
                self.aliases[alias] = DIGEST
            return b""
        output = self.services.command(*args, cwd=cwd, data=data)
        if self.fault == "early-final" and "artifacts?name=release-finalization-" in args[-1]:
            metadata = json.loads(output)
            metadata["artifacts"][0]["created_at"] = "2026-12-11T12:01:00Z"
            return json.dumps(metadata).encode()
        return output

    def execute(self, check_only=False):
        with tempfile.TemporaryDirectory() as d, contextlib.chdir(d), patch.dict(os.environ, self.env, clear=True), \
                patch.object(gate, "command", self.command), contextlib.redirect_stderr(io.StringIO()):
            code = promote.main(check_only)
            record = json.loads(promote.OUTPUT.read_text(encoding="utf-8"))
        return code, record


class PromotionTests(unittest.TestCase):
    def test_check_only_and_exact_idempotent_success(self):
        fixture = Promotion()
        self.assertEqual(fixture.execute(True)[0], 0)
        self.assertFalse(fixture.actions)
        for _ in range(2):
            code, record = fixture.execute()
            self.assertEqual(code, 0, record)
            self.assertEqual(record["overall"], "passed")
            self.assertEqual(record["verified"]["v1"], SHA)
            for key in ("1", "1.15", "latest"):
                self.assertEqual(record["verified"][key], {"digest": DIGEST, "version": "1.15.1"})
        self.assertEqual(fixture.actions, ["1", "1.15", "latest", "v1"])

    def test_target_appears_between_observation_and_write(self):
        for alias, attempted in [("1", []), ("1.15", ["1"]), ("latest", ["1", "1.15"])]:
            with self.subTest(alias=alias):
                fixture = Promotion()
                command = fixture.command
                reads = 0

                def visibility(*args, **kwargs):
                    nonlocal reads
                    if (args[:2] == ("docker", "--config") and args[3] == "pull"
                            and args[4] == promote.IMAGE + ":" + alias):
                        reads += 1
                        if reads == 2:
                            fixture.aliases[alias] = DIGEST
                    return command(*args, **kwargs)

                with patch.object(fixture, "command", visibility):
                    code, record = fixture.execute()
                self.assertEqual(code, 1, record)
                self.assertEqual(record["overall"], "partial" if attempted else "failed")
                self.assertEqual(fixture.actions, attempted)
                self.assertNotIn(alias, record["verified"])
                self.assertIn("precondition changed", record["reason"])
                fixture.env["GITHUB_RUN_ATTEMPT"] = "2"
                code, record = fixture.execute()
                self.assertEqual(code, 0, record)
                self.assertEqual(record["before"][alias]["digest"], DIGEST)
                self.assertNotIn(alias, record["attempted"])
                self.assertEqual(fixture.actions, [k for k in ("1", "1.15", "latest", "v1") if k != alias])

    def test_admission_and_evidence_deny_before_write(self):
        cases = [
            lambda x: x.env.update(CREATE_MINOR="true"),
            lambda x: x.env.update(CREATE_MINOR="unknown"),
            lambda x: x.env.update(RELEASE_TAG="v1.15.1-rc.1"),
            lambda x: x.env.update(RELEASE_TAG="v01.15.1"),
            lambda x: x.env.update(RELEASE_TAG="v2.0.0"),
            lambda x: x.env.update(SOURCE_SHA="d" * 40),
            lambda x: x.env.update(EXPECTED_DIGEST=OLD_DIGEST),
            lambda x: x.env.update(EXPECTED_DIGEST="sha256:"),
            lambda x: x.env.update(GITHUB_EVENT_NAME="push"),
            lambda x: x.env.update(GITHUB_REPOSITORY=gate.REPO + "-swarm"),
            lambda x: x.env.update(GITHUB_REF_PROTECTED="false"),
            lambda x: x.env.update(GITHUB_REF="refs/heads/candidate"),
            lambda x: x.env.update(GITHUB_WORKFLOW_REF="ordinary"),
            lambda x: x.env.update(GITHUB_SHA="c" * 40),
            lambda x: x.environment.update(protection_rules=[]),
            lambda x: x.environment.update(deployment_branch_policy=None),
            lambda x: x.services.run.update(conclusion="cancelled"),
            lambda x: x.services.run.update(run_attempt=3),
            lambda x: x.services.latest.update(tag_name="v1.15.2"),
            lambda x: x.services.release.update(draft=True),
            lambda x: x.services.release.update(prerelease=True),
            lambda x: x.final.update(registry_complete=False),
            lambda x: x.final.update(consumer_verified=False),
            lambda x: x.final.update(latest=False),
            lambda x: x.final.update(status="failed"),
            lambda x: x.services.inventory["crates"][0].update(state="missing"),
            lambda x: x.services.entries.pop(),
            lambda x: x.registry.update(status="failed"),
            lambda x: x.aliases.update({"1.15.1": OLD_DIGEST}),
            lambda x: x.versions.update({OLD_DIGEST: "1.16.0"}),
            lambda x: x.versions.update({OLD_DIGEST: "1.15.1"}),
            lambda x: setattr(x, "fault", "unavailable"),
            lambda x: setattr(x, "fault", "backward"),
            lambda x: setattr(x, "fault", "attempt-start"),
            lambda x: setattr(x, "fault", "early-final"),
        ]
        for change in cases:
            with self.subTest(line=change.__code__.co_firstlineno):
                fixture = Promotion()
                change(fixture)
                code, record = fixture.execute()
                self.assertEqual(code, 1, record)
                self.assertEqual(record["overall"], "failed")
                self.assertFalse(fixture.actions)

    def test_newer_latest_during_slow_image_read_disallows_a_stale_write_or_verdict(self):
        for fault, expected in [("move-before-write", []),
                                ("move-before-ref", ["1", "1.15", "latest"]),
                                ("move-before-verdict", ["1", "1.15", "latest", "v1"])]:
            with self.subTest(fault=fault):
                fixture = Promotion()
                fixture.fault = fault
                code, record = fixture.execute()
                self.assertEqual(code, 1)
                self.assertNotEqual(record["overall"], "passed")
                self.assertEqual(fixture.actions, expected)

    def test_partial_progress_and_repair_from_observed_state(self):
        for fault in ("interrupt-1.15", "stale-latest", "wrong-ref"):
            with self.subTest(fault=fault):
                fixture = Promotion()
                fixture.fault = fault
                code, record = fixture.execute()
                self.assertEqual(code, 1)
                self.assertEqual(record["overall"], "partial")
                self.assertIn("1", record["verified"])
                self.assertNotIn("v1", record["verified"])
                self.assertIn("Read back", record["recovery"])
                fixture.fault = None
                fixture.env["GITHUB_RUN_ATTEMPT"] = "2"
                code, record = fixture.execute()
                self.assertEqual(code, 0, record)
                self.assertEqual(record["overall"], "passed")
                self.assertEqual(fixture.actions.count("1"), 1)
                self.assertEqual(fixture.actions[-1], "v1")

    def test_new_minor_requires_positive_public_registry_evidence(self):
        manifest = b'{"schemaVersion":2}'
        digest = "sha256:" + hashlib.sha256(manifest).hexdigest()
        absent = b'{"errors":[{"code":"MANIFEST_UNKNOWN","message":"manifest unknown"}]}'

        def response(data):
            stream = io.BytesIO(data)
            stream.status = 200
            stream.headers = {"Docker-Content-Digest": digest}
            return stream

        def call(replies):
            with patch.object(promote.urllib.request, "urlopen", side_effect=replies) as request:
                missing = promote.new_minor_missing("1.16", "1.16.0", digest)
            self.assertEqual(request.call_count, 3)
            self.assertEqual(request.call_args_list[0].args[0],
                             "https://ghcr.io/token?service=ghcr.io&scope=repository:effortlessmetrics/tokmd:pull")
            for item, ref in zip(request.call_args_list[1:], ["1.16.0", "1.16"]):
                self.assertEqual(item.args[0].full_url, f"https://ghcr.io/v2/effortlessmetrics/tokmd/manifests/{ref}")
                self.assertIn("oci.image.index", item.args[0].get_header("Accept"))
                self.assertIn("manifest.list", item.args[0].get_header("Accept"))
            return missing

        def error(code=404, data=absent):
            return urllib.error.HTTPError("https://ghcr.io", code, "not available", {}, io.BytesIO(data))

        def anonymous():
            return response(b'{"token":"public"}')

        self.assertTrue(call([anonymous(), response(manifest), error()]))
        self.assertFalse(call([anonymous(), response(manifest), response(manifest)]))
        for problem in [error(401), error(403), error(429), error(500), error(404, b"{}"),
                        error(404, absent.replace(b"manifest unknown", b"unsupported media type")),
                        response(b"different"), TimeoutError()]:
            with self.subTest(problem=problem), self.assertRaises((ValueError, OSError)):
                call([anonymous(), response(manifest), problem])
        for missing_exact in (error(), response(b"wrong")):
            with self.assertRaises(ValueError):
                call([anonymous(), missing_exact, error()])

    def test_minor_creation_partial_failure_and_repair(self):
        fixture = Promotion()
        fixture.env.update(CREATE_MINOR="true", RELEASE_TAG="v1.16.0")
        fixture.aliases["1.16.0"] = DIGEST
        fixture.versions[DIGEST] = "1.16.0"
        fixture.versions[OLD_DIGEST] = "1.15.1"
        subject = dict(fixture.services.subject, tag="v1.16.0", version="1.16.0")
        record = dict(attempted=[], verified={})
        prior = fixture.command

        def docker(*args, **kwargs):
            if args[:5] == ("docker", "buildx", "imagetools", "create", "--tag") and args[5].endswith(":1.16"):
                self.assertEqual(args[6], promote.IMAGE + "@" + DIGEST)
                fixture.actions.append("1.16")
                fixture.aliases["1.16"] = DIGEST
                return b""
            return prior(*args, **kwargs)

        with tempfile.TemporaryDirectory() as tmp, contextlib.chdir(tmp), patch.dict(os.environ, fixture.env, clear=True), \
                patch.object(gate, "command", docker), patch.object(gate, "verify_run", return_value=123), \
                patch.object(gate, "verified_latest", return_value=True), \
                patch.object(promote, "new_minor_missing", side_effect=[True, True, ValueError("lost visibility")]):
            with self.assertRaisesRegex(ValueError, "lost visibility"):
                promote.advance(subject, fixture.final, record, 123)
            self.assertEqual(fixture.actions, ["1"])
            self.assertEqual(record["overall"], "partial")
            self.assertIsNone(record["before"]["1.16"])
            # Visibility can return after an interrupted registry response. A
            # new attempt must record the already visible target from the start.
            fixture.aliases["1.16"] = DIGEST
            with patch.object(promote, "new_minor_missing", side_effect=[True, False]), \
                    self.assertRaisesRegex(ValueError, "precondition changed"):
                promote.advance(subject, fixture.final, dict(attempted=[], verified={}), 123)
            self.assertEqual(fixture.actions, ["1"])
            del fixture.aliases["1.16"]
            with patch.object(promote, "new_minor_missing",
                              side_effect=lambda *args: "1.16" not in fixture.aliases):
                for _ in range(2):
                    record = dict(attempted=[], verified={})
                    promote.advance(subject, fixture.final, record, 123)
                    self.assertEqual(record["overall"], "passed")
                    self.assertEqual(record["verified"]["1.16"], {"version": "1.16.0", "digest": DIGEST})
            self.assertEqual(fixture.actions, ["1", "1.16", "latest", "v1"])

    def test_exact_protected_workflow_is_the_only_writer(self):
        self.assertEqual(re.findall(r"^  (\S+):", ROUTE.split("permissions:", 1)[0], re.M), ["workflow_dispatch"])
        self.assertIn("permissions: {}", ROUTE)
        self.assertIn("        default: false\n        type: boolean", ROUTE)
        self.assertIn("      CREATE_MINOR: ${{ inputs.create_minor }}", ROUTE)
        finalizer = (WORKFLOWS / "release.yml").read_text(encoding="utf-8").split("\n  finalize-release:", 1)[1]
        self.assertIn("group: promote-release-aliases\n      cancel-in-progress: false", finalizer)
        self.assertIn("concurrency:\n  group: promote-release-aliases\n  cancel-in-progress: false", ROUTE)
        self.assertIn("    environment: release-promotion", ROUTE)
        self.assertIn("github.ref == 'refs/heads/main' && github.ref_protected", ROUTE)
        self.assertIn("github.repository == 'EffortlessMetrics/tokmd'", ROUTE)
        self.assertIn("      contents: write\n      packages: write", ROUTE)
        self.assertIn("    timeout-minutes: 30", ROUTE)
        self.assertIn("if-no-files-found: error", ROUTE)
        self.assertEqual(ROUTE.count("run: python3 -B scripts/release_promotion.py\n"), 1)
        self.assertLess(ROUTE.index("--check-source"), ROUTE.index("docker/login-action"))
        for path in sorted(WORKFLOWS.glob("*.y*ml")):
            if path.name == "promote-release-aliases.yml":
                continue
            text = path.read_text(encoding="utf-8")
            self.assertNotRegex(text, r"(?m)^\s*permissions:\s*write-all")
            if re.search(r"(?m)^\s*(?:packages|contents):\s*write", text):
                self.assertIn(path.name, {"release.yml", "release-candidate.yml", "swarm-ghcr-publish.yml",
                                          "badge-endpoints.yml", "droid-review.yml", "droid-security-scan.yml"})
            self.assertNotRegex(text, r"promote-aliases:|release_promotion[.]py|git[.](?:createRef|updateRef)|"
                                      r"(?:refs/)?tags/v1(?:\s|['\"/])|git push .*v1|"
                                      r"imagetools create .*:(?:latest|1|\$\{alias\})[\s'\"]",
                                str(path))


if __name__ == "__main__":
    unittest.main()
