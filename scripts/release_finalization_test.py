"""Execute the release finalizer with only the external service and CLI boundary replaced."""
import contextlib
import hashlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).parent))
import release_finalization as gate
from release_consumer_smoke_aggregate_test import observed_receipts

ROOT = Path(__file__).resolve().parents[1]
WORKFLOW = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
SMOKE = (ROOT / ".github/workflows/release-consumer-smoke.yml").read_text(encoding="utf-8")
TAG, SHA, TREE = "v1.15.1", "a" * 40, "c" * 40
DIGEST = "sha256:" + "b" * 64


class Services:
    """A run with two publishable crates, one non-member and ten verified consumer results."""
    def __init__(self):
        self.edits = []
        self.subject = dict(tag=TAG, repository=gate.REPO, version=TAG[1:], run_id="343",
                            run_attempt="2", source_commit=SHA, source_tree=TREE,
                            members=["tokmd", "tokmd-types"])
        self.tag = {"ref": "refs/tags/" + TAG, "object": {"type": "commit", "sha": SHA}}
        self.run = dict(id=343, repository={"full_name": gate.REPO}, event="push",
                        path=".github/workflows/release.yml", head_sha=SHA, head_branch=TAG,
                        run_attempt=2, status="in_progress", conclusion=None, run_started_at="2026-12-11T12:00:00Z")
        self.jobs = {k: {"result": "success"} for k in ("publish-crates", "verify-container", "verify-action")}
        self.jobs["verify-container"]["outputs"] = {"digest": DIGEST}
        self.entries = observed_receipts(gate.REPO)
        self.release = dict(id=120, tag_name=TAG, draft=False, prerelease=False, assets=[
            dict(name=k, state="uploaded", digest="sha256:" + v, size=500)
            for k, v in self.entries[0]["assets"].items()])
        self.latest = dict(id=119, tag_name="v1.15.0", draft=False, prerelease=False)
        self.consumer = dict(schema=gate.CONSUMER_SCHEMA, source_commit=SHA, tag=TAG,
                             expected_version=TAG[1:], run_id="343", run_attempt="2",
                             release_kind="stable", repository=gate.REPO, overall="passed", entries=self.entries)
        order = ["tokmd-types", "tokmd"]
        self.identity = dict(self.subject)
        self.publisher = dict(schema="tokmd.publish_receipt.v3", schema_version=3, generation=6,
                              state="complete", workspace_version=TAG[1:], publish_order=order,
                              identity=dict(source_commit=SHA, source_tree=TREE, workspace_version=TAG[1:],
                                            registry_id="crates.io:https://crates.io", plan_digest="c" * 64,
                                            options_digest="d" * 64,
                                            manifest_digests={f"{n}:crates/{n}/Cargo.toml": "e" * 64 for n in order}),
                              crates=[dict(name=n, version=TAG[1:], registry_visible=True,
                                           dependency_closure=True, state="already_present",
                                           attempts=0, bootstrap=False, reason=None, updated_at="2026-12-11T12:03:00Z") for n in order])
        self.inventory = dict(generated_at="2026-12-11T12:03:09.678901234Z",
                              schema_version="tokmd.publish_registry.v1", workspace_version=TAG[1:],
                              dependency_check_scope="workspace_internal_publish_edges", status="passed",
                              crates=[dict(name=n, version=TAG[1:], state="present", dependencies_resolvable=True,
                                           error=None) for n in order])
        self.files = {
            "release-publish": {"publish-receipt.json": self.publisher,
                                "registry-inventory.json": self.inventory,
                                "workflow-identity.json": self.identity},
            "consumer-smoke-final": {gate.CONSUMER_SCHEMA + ".json": self.consumer,
                                     "release-consumer-smoke.md": "passed"},
        }
        self.blobs = {}
        self.run_checks = 0
        self.rust_checks = 0
        self.fault = ""
        self.readbacks = 0

    def metadata(self, name):
        prefix = name.removesuffix(f"-{SHA}-2")
        artifact_id = list(self.files).index(prefix) + 101
        stream = io.BytesIO()
        with zipfile.ZipFile(stream, "w") as archive:
            for filename, content in self.files[prefix].items():
                archive.writestr(zipfile.ZipInfo(filename), json.dumps(content))
        blob = stream.getvalue()
        self.blobs[artifact_id] = blob
        item = dict(id=artifact_id, name=name, expired=False, size_in_bytes=len(blob),
                    created_at="2026-12-11T12:03:09Z",
                    digest="sha256:" + hashlib.sha256(blob).hexdigest(),
                    workflow_run=dict(id=343, head_sha=SHA))
        if self.fault == "expired":
            item["expired"] = True
        if self.fault == "wrong-run":
            item["workflow_run"]["id"] += 1
        if self.fault == "wrong-digest":
            item["digest"] = DIGEST
        count = {"missing": 0, "ambiguous": 2}.get(self.fault, 1)
        return {"total_count": count, "artifacts": [item] * count}

    def command(self, *args, cwd=None, data=None):
        if args == ("target/debug/xtask", "publish", "--verify-release-receipt"):
            if json.loads(data) != self.publisher:
                raise AssertionError("publisher input mismatch")
            self.rust_checks += 1
            if self.fault == "rust-verifier":
                raise subprocess.CalledProcessError(1, args)
            return b""
        if args[:3] == ("git", "rev-parse", "--verify"):
            return {"HEAD^{commit}": SHA, "HEAD^{tree}": TREE}[args[-1]].encode()
        if args == ("cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"):
            packages = [dict(name=name, version=TAG[1:], publish=None) for name in self.subject["members"]]
            packages.append({"name": "xtask", "publish": [], "version": "0.0.0"})
            return json.dumps({"packages": packages}).encode()
        if args == ("gh", "release", "edit", TAG, "--repo", gate.REPO, "--latest"):
            self.edits.append(TAG)
            if self.fault != "readback":
                self.latest = dict(self.release)
            return b""
        if args[:2] != ("gh", "api") or not args[2].startswith(f"repos/{gate.REPO}/"):
            raise AssertionError(f"unexpected invocation {args}")
        route = args[2].removeprefix(f"repos/{gate.REPO}/")
        if route == "actions/runs/343":
            self.run_checks += 1
            if self.fault == "cancelled" and self.run_checks > 1:
                self.run.update(status="completed", conclusion="cancelled")
        if route.startswith("actions/runs/343/artifacts?name="):
            response = self.metadata(route.split("=")[1].split("&")[0])
        elif route.startswith("actions/artifacts/") and route.endswith("/zip"):
            if self.fault == "unavailable":
                raise subprocess.CalledProcessError(1, args)
            return self.blobs[int(route.split("/")[2])]
        elif route == "releases/tags/" + TAG:
            self.readbacks += 1
            if self.fault == "asset-race" and self.readbacks == 2:
                self.release["assets"][0]["digest"] = DIGEST
            response = self.release
        else:
            response = {"git/ref/tags/" + TAG: self.tag, "actions/runs/343": self.run,
                        "releases/latest": self.latest}[route]
        return json.dumps(response).encode()

    def execute(self, **extra):
        for prefix, job in (("release-publish", "publish-crates"), ("consumer-smoke-final", "verify-action")):
            rows = self.metadata(f"{prefix}-{SHA}-2")["artifacts"]
            if rows:
                self.jobs[job]["outputs"] = {
                    "artifact_id": str(rows[0]["id"]),
                    "artifact_digest": rows[0]["digest"].removeprefix("sha256:"),
                }
        if self.fault == "wrong-upload":
            self.jobs["verify-action"]["outputs"]["artifact_digest"] = "f" * 64
        env = dict(GITHUB_REF_NAME=TAG, GITHUB_SHA=SHA, GITHUB_REPOSITORY=gate.REPO,
                   GITHUB_EVENT_NAME="push", GITHUB_REF="refs/tags/" + TAG, GITHUB_RUN_ID="343",
                   GITHUB_RUN_ATTEMPT="2", NEEDS_RESULTS=json.dumps(self.jobs))
        env.update(extra)
        with tempfile.TemporaryDirectory() as d, contextlib.chdir(d), patch.dict(os.environ, env, clear=True), \
                patch.object(gate, "command", self.command), contextlib.redirect_stderr(io.StringIO()):
            code = gate.main()
            result = json.loads(Path(gate.FINAL_SCHEMA + ".json").read_text(encoding="utf-8"))
        return code, result


class FinalizationContract(unittest.TestCase):
    def assert_blocked(self, service, **env):
        code, result = service.execute(**env)
        self.assertEqual(code, 1, result)
        self.assertEqual(result["status"], "failed")
        self.assertFalse(result["latest"])
        self.assertEqual(service.edits, [])
        self.assertTrue(result["reason"])

    def test_positive_and_complete_retry(self):
        service = Services()
        for _ in range(2):
            code, result = service.execute()
            self.assertEqual(code, 0, result)
            self.assertEqual(result["status"], "passed")
            for flag in ("release_created", "assets_complete", "registry_complete", "consumer_verified", "latest"):
                self.assertIs(result[flag], True)
            self.assertEqual(result["members"], ["tokmd", "tokmd-types"])
            self.assertEqual(result["container_digest"], DIGEST)
            self.assertEqual(result["release_id"], 120)
            self.assertNotEqual(result["publisher"]["digest"], result["consumer"]["digest"])
        self.assertEqual(service.edits, [TAG])
        self.assertEqual(service.rust_checks, 2)
        service.publisher["state"] = "incomplete"
        self.assertEqual(service.execute()[0], 1)
        self.assertEqual(service.edits, [TAG])

    def test_cancelled_failed_or_skipped_job(self):
        for job in Services().jobs:
            for status in ("failure", "cancelled", "skipped", "unavailable"):
                with self.subTest(job=job, status=status):
                    service = Services()
                    service.jobs[job]["result"] = status
                    self.assert_blocked(service)

    def test_failed_or_untrusted_upload(self):
        for fault in ("expired", "wrong-run", "wrong-digest", "missing", "ambiguous",
                      "unavailable", "asset-race", "rust-verifier", "cancelled", "wrong-upload"):
            with self.subTest(fault=fault):
                service = Services()
                service.fault = fault
                self.assert_blocked(service)
        for prefix, files in Services().files.items():
            for name in files:
                with self.subTest(prefix=prefix, missing=name):
                    service = Services()
                    del service.files[prefix][name]
                    self.assert_blocked(service)

    def test_cross_identity_and_incomplete_evidence(self):
        cases = (
            lambda s: s.publisher.update(state="incomplete"),
            lambda s: s.publisher.update(schema_version=2),
            lambda s: s.publisher.update(workspace_version="1.14.0"),
            lambda s: s.publisher["crates"][0].update(state="failed"),
            lambda s: s.publisher["crates"][0].update(dependency_closure=False),
            lambda s: s.publisher["identity"].update(source_commit="d" * 40),
            lambda s: s.publisher["identity"].update(source_tree="d" * 40),
            lambda s: s.publisher["identity"].update(registry_id="other"),
            lambda s: s.publisher["identity"].update(manifest_digests={}),
            lambda s: s.publisher["publish_order"].pop(),
            lambda s: s.identity.update(run_attempt="1"),
            lambda s: s.inventory["crates"][0].update(state="yanked"),
            lambda s: s.inventory["crates"][0].update(state="missing"),
            lambda s: s.inventory["crates"][0].update(state="unavailable"),
            lambda s: s.inventory["crates"][0].update(dependencies_resolvable=False),
            lambda s: s.inventory["crates"].pop(),
            lambda s: s.inventory["crates"].reverse(),
            lambda s: s.inventory.update(workspace_version="1.15.0"),
            lambda s: s.inventory.update(generated_at="2001-01-01T00:00:00Z"),
            lambda s: s.inventory.update(generated_at="2026-12-11T12:03:10Z"),
            lambda s: s.inventory.pop("generated_at"),
            lambda s: s.publisher["crates"][0].update(updated_at="2001-01-01T00:00:00Z"),
            lambda s: s.consumer.update(source_commit="d" * 40),
            lambda s: s.consumer.update(tag="v1.14.0"),
            lambda s: s.consumer.update(run_attempt="1"),
            lambda s: s.consumer.update(overall="failed"),
            lambda s: s.entries.pop(),
            lambda s: s.entries.append(dict(s.entries[0])),
            lambda s: s.entries[0].update(attestations="failed"),
            lambda s: s.entries[0].update(checksums="failed"),
            lambda s: s.entries[1].update(observed_version="tokmd 1.15.0"),
            lambda s: s.entries[1].update(artifact="tokmd-linux-arm64"),
            lambda s: s.entries[1].update(sha256="e" * 64),
            lambda s: s.entries[2].update(status="unavailable"),
            lambda s: s.entries[-3].update(sha256="f" * 64),
            lambda s: s.entries[-2].update(sha256="f" * 64),
            lambda s: s.entries[-1].update(digest="sha256:" + "d" * 64),
            lambda s: s.release.update(draft=True),
            lambda s: s.release.update(prerelease=True),
            lambda s: s.release["assets"][0].update(digest=DIGEST),
            lambda s: s.release["assets"][0].update(state="starter"),
            lambda s: s.release["assets"].pop(),
            lambda s: s.latest.update(tag_name="v1.15.2"),
            lambda s: s.tag["object"].update(sha="9" * 40),
            lambda s: s.run.update(event="workflow_dispatch"),
            lambda s: s.run.update(status="completed", conclusion="cancelled"),
            lambda s: s.run.update(path=".github/workflows/ci.yml"),
        )
        for change in cases:
            with self.subTest(line=change.__code__.co_firstlineno):
                service = Services()
                change(service)
                self.assert_blocked(service)

    def test_rc_and_non_tag_contexts_denied(self):
        self.assert_blocked(Services(), GITHUB_REF_NAME=TAG + "-rc.1", GITHUB_REF="refs/tags/" + TAG + "-rc.1")
        self.assert_blocked(Services(), GITHUB_REPOSITORY=gate.REPO + "-swarm")
        self.assert_blocked(Services(), GITHUB_EVENT_NAME="workflow_dispatch")
        self.assert_blocked(Services(), GITHUB_REF="refs/heads/main")

    def test_unconfirmed_write_is_not_a_success(self):
        service = Services()
        service.fault = "readback"
        code, result = service.execute()
        self.assertEqual(service.edits, [TAG])
        self.assertEqual(code, 1)
        self.assertFalse(result["latest"])

    def test_real_workflow_uses_exact_gate_and_attempt_scoped_receipts(self):
        job = WORKFLOW.split("\n  finalize-release:\n", 1)[1].split("\n  promote-aliases:", 1)[0]
        self.assertIn('needs: [publish-crates, verify-container, verify-action]', job)
        self.assertIn("!contains(github.ref_name, '-')", job)
        self.assertIn("ref: ${{ github.sha }}", job)
        self.assertIn("NEEDS_RESULTS: ${{ toJSON(needs) }}", job)
        self.assertEqual(job.count("run: python3 -B scripts/release_finalization.py"), 1)
        self.assertNotIn("gh release edit", WORKFLOW)
        self.assertIn("make_latest: false", WORKFLOW)
        self.assertIn("overwrite_files: false", WORKFLOW)
        self.assertIn("steps.release-context.outputs.existing == 'false'", WORKFLOW)
        self.assertIn("actions: read", job)
        self.assertIn("if: always()", job)
        self.assertIn("if-no-files-found: error", job)
        self.assertIn("name: release-finalization-${{ github.sha }}-${{ github.run_attempt }}", job)
        self.assertIn("name: consumer-smoke-final-${{ github.sha }}-${{ github.run_attempt }}", SMOKE)
        self.assertIn("pattern: consumer-smoke-${{ github.run_attempt }}-*", SMOKE)
        self.assertIn("merge-multiple: false", SMOKE)
        self.assertIn("DOWNLOAD_RESULT: ${{ steps.download.outcome }}", SMOKE)
        self.assertIn("--source-digest \"$tag_sha\"", SMOKE)
        self.assertIn("runner: macos-15\n            architecture: arm64", SMOKE)
        self.assertIn("TOKMD_RELEASE_DIGEST: ${{ inputs.container_digest }}", SMOKE)
        self.assertIn("container_digest: ${{ needs.verify-container.outputs.digest }}", WORKFLOW)
        self.assertIn("if command -v tokmd", SMOKE)
        self.assertIn("gh release download", SMOKE)
        self.assertNotIn("tokmd.release_consumer_smoke.v1.json", SMOKE)


if __name__ == "__main__":
    unittest.main()
