import json
import os
import re
import shutil
import textwrap
import subprocess
import tempfile
import unittest
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
from release_consumer_smoke_aggregate import (
    CONSUMER_SCHEMA, JOB_SURFACES, REQUIRED_SURFACES, aggregate_entries, asset_names,
)


def receipts(statuses):
    return [{"kind": surface, "status": status} for surface, status in statuses.items()]


def all_passed():
    return {surface: "passed" for surface in REQUIRED_SURFACES}


def all_jobs_succeeded():
    return {job: {"result": "success"} for job in JOB_SURFACES}


def observed_receipts(repository="fixture/tokmd"):
    entries = []
    assets = {name: f"{i:064x}" for i, name in enumerate(sorted(asset_names("v1.15.1")), 1)}
    for surface in REQUIRED_SURFACES:
        entry = dict(schema=CONSUMER_SCHEMA, kind=surface, status="passed", tag="v1.15.1",
                     source_commit="a" * 40, expected_version="1.15.1", release_kind="stable",
                     run_id="343", run_attempt="2", repository=repository)
        if surface == "release-assets":
            entry.update(assets=assets, checksums="passed", attestations="passed")
        elif surface.startswith("binary-"):
            artifact = "tokmd-" + surface.removeprefix("binary-")
            if surface == "binary-windows-amd64":
                artifact += ".exe"
            entry.update(kind="binary", surface=surface, artifact=artifact, sha256=assets[artifact],
                         observed_version="tokmd 1.15.1")
        elif surface == "nix":
            entry["observed_version"] = "tokmd 1.15.1"
        elif surface == "wasm":
            entry["sha256"] = assets["tokmd-wasm-v1.15.1.tar.gz"]
        elif surface.startswith("action-"):
            entry.update(observed_version="1.15.1", packet_status="complete")
            if surface == "action-binary":
                entry["sha256"] = assets["tokmd-linux-amd64"]
            else:
                entry["digest"] = "sha256:" + "b" * 64
        entries.append(entry)
    return entries


class AggregateContractTests(unittest.TestCase):
    def test_all_required_surfaces_pass(self):
        result = aggregate_entries(receipts(all_passed()), all_jobs_succeeded(), "stable")
        self.assertEqual(result["overall"], "passed")

    def test_explicit_failure_blocks(self):
        statuses = all_passed()
        statuses["wasm"] = "failed"
        result = aggregate_entries(receipts(statuses), all_jobs_succeeded(), "stable")
        self.assertEqual(result["overall"], "failed")

    def test_absent_receipt_blocks(self):
        statuses = all_passed()
        del statuses["nix"]
        result = aggregate_entries(receipts(statuses), all_jobs_succeeded(), "stable")
        self.assertEqual(result["entries"]["nix"]["status"], "failed")
        self.assertEqual(result["overall"], "failed")

    def test_unavailable_required_surface_blocks(self):
        statuses = all_passed()
        statuses["nix"] = "unavailable"
        result = aggregate_entries(receipts(statuses), all_jobs_succeeded(), "stable")
        self.assertEqual(result["overall"], "failed")

    def test_rc_policy_can_explicitly_exclude_not_supported_surface(self):
        statuses = all_passed()
        statuses["nix"] = "not_supported"
        result = aggregate_entries(receipts(statuses), all_jobs_succeeded(), "rc", {"nix"})
        self.assertEqual(result["overall"], "passed")

    def test_stable_cannot_exclude_not_supported_surface(self):
        statuses = all_passed()
        statuses["nix"] = "not_supported"
        result = aggregate_entries(receipts(statuses), all_jobs_succeeded(), "stable", {"nix"})
        self.assertEqual(result["overall"], "failed")


class AggregateFailClosedTests(unittest.TestCase):
    def test_failed_receipt_cannot_be_overwritten_by_a_pass(self):
        failed = {"kind": "wasm", "status": "failed"}
        passed = {"kind": "wasm", "status": "passed"}
        for duplicate_pair in ([failed, passed], [passed, failed]):
            with self.subTest(order=duplicate_pair):
                items = [item for item in receipts(all_passed()) if item["kind"] != "wasm"]
                result = aggregate_entries(items + duplicate_pair, all_jobs_succeeded(), "stable")
                self.assertEqual(result["overall"], "failed")
                self.assertEqual(result["entries"]["wasm"]["status"], "failed")
                self.assertIn("multiple receipts", result["entries"]["wasm"]["reason"])

    def test_duplicate_success_receipts_are_ambiguous(self):
        items = receipts(all_passed()) + [{"kind": "wasm", "status": "passed"}]
        self.assertEqual(aggregate_entries(items, all_jobs_succeeded(), "stable")["overall"], "failed")

    def test_third_duplicate_cannot_restore_success(self):
        items = receipts(all_passed()) + [{"kind": "wasm", "status": "passed"}] * 2
        self.assertEqual(aggregate_entries(items, all_jobs_succeeded(), "stable")["overall"], "failed")

    def test_binary_and_artifact_aliases_cannot_hide_duplicate_surfaces(self):
        for duplicate in (
            {"kind": "binary", "surface": "binary-linux-amd64", "status": "passed"},
            {"kind": "asset", "artifact": "wasm", "status": "passed"},
        ):
            with self.subTest(duplicate=duplicate):
                result = aggregate_entries(receipts(all_passed()) + [duplicate], all_jobs_succeeded(), "stable")
                self.assertEqual(result["overall"], "failed")

    def test_each_non_success_job_denies_its_passed_receipts(self):
        for job, surfaces in JOB_SURFACES.items():
            for status in ("failure", "cancelled", "skipped", "timed_out", "neutral", "pending", None):
                with self.subTest(job=job, status=status):
                    jobs = all_jobs_succeeded()
                    jobs[job]["result"] = status
                    result = aggregate_entries(receipts(all_passed()), jobs, "stable")
                    self.assertEqual(result["overall"], "failed")
                    for surface in surfaces:
                        self.assertEqual(result["entries"][surface]["status"], "failed")

    def test_absent_job_result_denies_existing_success_receipt(self):
        for job in JOB_SURFACES:
            with self.subTest(job=job):
                jobs = all_jobs_succeeded()
                del jobs[job]
                self.assertEqual(aggregate_entries(receipts(all_passed()), jobs, "stable")["overall"], "failed")

    def test_empty_job_results_cannot_authorize_release(self):
        self.assertEqual(aggregate_entries(receipts(all_passed()), {}, "stable")["overall"], "failed")

    def test_malformed_job_result_shapes_fail_closed(self):
        for bad in (None, [], "success", 1, True):
            with self.subTest(value=bad):
                jobs = all_jobs_succeeded()
                jobs["wasm-smoke"] = bad
                self.assertEqual(aggregate_entries(receipts(all_passed()), jobs, "stable")["overall"], "failed")
                self.assertEqual(aggregate_entries(receipts(all_passed()), bad, "stable")["overall"], "failed")

    def test_non_object_receipts_produce_failed_aggregate(self):
        for invalid in (None, [], "passed", 1, True):
            with self.subTest(value=invalid):
                result = aggregate_entries(receipts(all_passed()) + [invalid], all_jobs_succeeded(), "stable")
                self.assertEqual(result["overall"], "failed")

    def test_non_string_or_missing_surface_keys_fail_closed(self):
        for key in ([], {}, 1, True, None, ""):
            with self.subTest(key=key):
                invalid = {"kind": key, "status": "passed"}
                result = aggregate_entries(receipts(all_passed()) + [invalid], all_jobs_succeeded(), "stable")
                self.assertEqual(result["overall"], "failed")

    def test_successful_jobs_cannot_replace_missing_receipts(self):
        result = aggregate_entries([], all_jobs_succeeded(), "stable")
        self.assertEqual(result["overall"], "failed")
        self.assertTrue(all(result["entries"][surface]["status"] == "failed" for surface in REQUIRED_SURFACES))

    def test_input_receipts_are_not_mutated_by_job_failure(self):
        items = receipts(all_passed())
        original = [dict(item) for item in items]
        aggregate_entries(items, {}, "stable")
        self.assertEqual(items, original)

    def test_rc_exclusion_cannot_waive_failed_producer(self):
        statuses = all_passed()
        statuses["nix"] = "not_supported"
        jobs = all_jobs_succeeded()
        jobs["nix-smoke"]["result"] = "cancelled"
        result = aggregate_entries(receipts(statuses), jobs, "rc", {"nix"})
        self.assertEqual(result["overall"], "failed")

    def test_rc_exclusion_cannot_waive_duplicate_evidence(self):
        items = receipts(all_passed()) + [{"kind": "nix", "status": "not_supported"}]
        result = aggregate_entries(items, all_jobs_succeeded(), "rc", {"nix"})
        self.assertEqual(result["overall"], "failed")


class AggregateEntrypointTests(unittest.TestCase):
    def run_aggregate(self, items, jobs, download="success", digest="sha256:" + "b" * 64):
        script = Path(__file__).with_name("release_consumer_smoke_aggregate.py")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "receipts").mkdir()
            for index, item in enumerate(items):
                (root / "receipts" / f"{index:02d}.json").write_text(
                    json.dumps(item), encoding="utf-8"
                )
            env = dict(os.environ)
            env.update(
                NEEDS_RESULTS=json.dumps(jobs),
                TAG_SHA="a" * 40,
                GITHUB_RUN_ID="343",
                GITHUB_RUN_ATTEMPT="2",
                DOWNLOAD_RESULT=download,
                GITHUB_EVENT_NAME="push",
                EXPECTED_DIGEST=digest,
                RELEASE_KIND="stable",
                RELEASE_REPOSITORY="fixture/tokmd",
                TAG="v1.15.1",
                EXPECTED_VERSION="1.15.1",
                ALLOWED_NOT_SUPPORTED="",
            )
            process = subprocess.run(
                [sys.executable, str(script.resolve())], cwd=root, env=env,
                capture_output=True, text=True, timeout=15,
            )
            # Receipt construction succeeds even when the observed result is
            # failed; the workflow separately enforces the receipt verdict.
            self.assertEqual(process.returncode, 0, process.stderr)
            result = json.loads(
                (root / "tokmd.release_consumer_smoke.v2.json").read_text(encoding="utf-8")
            )
            report = (root / "release-consumer-smoke.md").read_text(encoding="utf-8")
            self.assertIn(f"Overall: `{result['overall']}`", report)
            self.assertEqual(result["repository"], "fixture/tokmd")
            self.assertEqual(result["tag"], "v1.15.1")
            self.assertEqual(result["expected_version"], "1.15.1")
            return result

    def test_passed_jobs_and_matching_files_cannot_mask_retrieval_failure(self):
        self.assertEqual(self.run_aggregate(observed_receipts(), all_jobs_succeeded(), "failure")["overall"],
                         "failed")

    def test_producer_digest_and_canonical_kind_are_mandatory(self):
        for digest in ("", "sha256:" + "d" * 64):
            result = self.run_aggregate(observed_receipts(), all_jobs_succeeded(), digest=digest)
            self.assertEqual(result["overall"], "failed")
        items = observed_receipts()
        items[-1].update(kind="binary", surface="action-container")
        self.assertEqual(self.run_aggregate(items, all_jobs_succeeded())["overall"], "failed")

    def test_mismatched_observation_blocks_success(self):
        for key, value in (("tag", "v1.14.0"), ("expected_version", "1.14.0"),
                           ("run_attempt", "1"), ("run_id", "344"), ("source_commit", "b" * 40),
                           ("schema", "tokmd.release_consumer_smoke.v1"), ("repository", "other/repo")):
            with self.subTest(key=key):
                items = observed_receipts()
                items[-1][key] = value
                self.assertEqual(self.run_aggregate(items, all_jobs_succeeded())["overall"], "failed")

    def test_valid_files_generate_passing_receipt_and_report(self):
        result = self.run_aggregate(observed_receipts(), all_jobs_succeeded())
        self.assertEqual(result["overall"], "passed")
        self.assertEqual(len(result["entries"]), len(REQUIRED_SURFACES))

    def test_failed_then_passed_duplicate_files_remain_failed(self):
        items = observed_receipts()
        items.extend([{"kind": "wasm", "status": "failed"},
                      {"kind": "wasm", "status": "passed"}])
        self.assertEqual(self.run_aggregate(items, all_jobs_succeeded())["overall"], "failed")

    def test_passed_then_failed_duplicate_files_remain_failed(self):
        items = observed_receipts() + [{"kind": "wasm", "status": "failed"}]
        self.assertEqual(self.run_aggregate(items, all_jobs_succeeded())["overall"], "failed")

    def test_failed_job_cannot_be_masked_by_passing_files(self):
        jobs = all_jobs_succeeded()
        jobs["binary-smoke"]["result"] = "failure"
        result = self.run_aggregate(observed_receipts(), jobs)
        self.assertEqual(result["overall"], "failed")
        for entry in result["entries"]:
            if entry["kind"] in JOB_SURFACES["binary-smoke"]:
                self.assertEqual(entry["status"], "failed")

    def test_non_object_json_retains_a_failed_receipt(self):
        result = self.run_aggregate(observed_receipts() + [None], all_jobs_succeeded())
        self.assertEqual(result["overall"], "failed")


# Execute the real workflow run blocks with isolated fake child executables.
# These prove orchestration, not Cargo publishing or live registry authenticity.
@unittest.skipUnless(os.name == "posix" and shutil.which("bash") and shutil.which("jq"),
                     "release publisher shell contract requires Bash and jq")
class PublicationWorkflowTests(unittest.TestCase):
    def setUp(self):
        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/release.yml"
        source = workflow.read_text(encoding="utf-8")
        match = re.search(r"(?ms)^  publish-crates:\n.*?(?=^  [a-z][a-z-]*:\n|\Z)", source)
        self.assertIsNotNone(match, "actual release workflow lost publish-crates")
        self.job = match.group(0)
        self.temp = tempfile.TemporaryDirectory(prefix="tokmd-publish-contract-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "target/publishing").mkdir(parents=True)
        tools = self.root / "tools"
        tools.mkdir()
        mock = textwrap.dedent('''\
            #!/usr/bin/env python3
            import json, os, sys
            from pathlib import Path
            tool = Path(sys.argv[0]).name
            args = sys.argv[1:]
            with Path("calls.jsonl").open("a", encoding="utf-8") as out:
                out.write(json.dumps([tool, args]) + "\\n")
            if tool == "timeout":
                if "MOCK_TIMEOUT_EXIT" in os.environ:
                    sys.exit(int(os.environ["MOCK_TIMEOUT_EXIT"]))
                os.execvp(args[2], args[2:])
            elif tool == "sleep":
                sys.exit(0)
            elif tool == "git":
                print(os.environ.get("MOCK_SOURCE", os.environ["GITHUB_SHA"]))
                sys.exit(int(os.environ.get("MOCK_GIT_EXIT", "0")))
            elif tool == "gh":
                if args[0] == "api":
                    if any("/jobs?" in arg for arg in args):
                        print(os.environ["MOCK_JOBS"])
                    else:
                        print(os.environ.get("MOCK_ARTIFACTS", '[{"artifacts":[]}]'))
                    sys.exit(int(os.environ.get("MOCK_API_EXIT", "0")))
                else:
                    dest = Path(args[args.index("--dir") + 1])
                    dest.mkdir(parents=True)
                    name = args[args.index("--name") + 1]
                    identity = {
                        "source_commit": os.environ["GITHUB_SHA"], "tag": os.environ["GITHUB_REF_NAME"],
                        "run_id": os.environ.get("MOCK_RUN_ID", os.environ["GITHUB_RUN_ID"]),
                        "run_attempt": name.rsplit("-", 1)[1], "repository": os.environ["GITHUB_REPOSITORY"],
                        "version": os.environ["GITHUB_REF_NAME"][1:],
                    }
                    (dest / "workflow-identity.json").write_text(json.dumps(identity))
                    receipt = dest / "publish-receipt.json"
                    mode = os.environ.get("MOCK_RESTORE", "valid")
                    if mode == "empty":
                        receipt.touch()
                    elif mode == "link":
                        receipt.symlink_to("workflow-identity.json")
                    elif mode == "directory":
                        receipt.mkdir()
                    elif mode == "valid":
                        receipt.write_text('{"restored":true,"generation":5}')
            elif args == ["build", "--locked", "-p", "xtask"]:
                sys.exit(0)
            elif tool == "xtask" and args == ["publish", "--plan", "--json"]:
                print(os.environ.get("MOCK_PLAN", json.dumps({
                    "schema":"tokmd.publish_plan.v1",
                    "workspace_version":os.environ.get("MOCK_VERSION", "1.15.1"),
                    "publish_order":["tokmd"],
                })))
                sys.exit(int(os.environ.get("MOCK_PLAN_EXIT", "0")))
            elif "metadata" in args:
                if os.environ.get("MOCK_METADATA_EXIT"):
                    sys.exit(int(os.environ["MOCK_METADATA_EXIT"]))
                print(json.dumps({"packages":[{"name":"tokmd", "version":os.environ.get("MOCK_VERSION", "1.15.1")}]}))
            elif "--registry-inventory" in args:
                path = Path(args[args.index("--registry-inventory") + 1])
                counter = Path("inventory-attempt")
                attempt = int(counter.read_text()) + 1 if counter.exists() else 1
                counter.write_text(str(attempt))
                sequence = os.environ.get("MOCK_INVENTORY_SEQUENCE", "").split(",")
                code = (int(sequence[min(attempt - 1, len(sequence) - 1)]) if sequence[0]
                        else int(os.environ.get("MOCK_INVENTORY_EXIT", "0")))
                if os.environ.get("MOCK_NO_INVENTORY") != str(attempt):
                    inventory = {
                        "schema_version": "tokmd.publish_registry.v1", "attempt":attempt,
                        "workspace_version":"1.15.1", "code":code,
                        "status": "failed" if code else os.environ.get("MOCK_STATUS", "passed"),
                        "crates":[{"name":"tokmd", "state":"present", "version":"1.15.1",
                                   "dependencies_resolvable": True}],
                    }
                    mode = os.environ.get("MOCK_INVENTORY_NAMES")
                    if mode:
                        inventory["crates"] = [dict(inventory["crates"][0], name=n) for n in json.loads(mode)]
                    path.write_text(os.environ.get("MOCK_RAW_INVENTORY", json.dumps(inventory)))
                sys.exit(code)
            elif "--receipt" in args:
                path = Path(args[args.index("--receipt") + 1])
                if "MOCK_NO_RECEIPT" not in os.environ:
                    generation = json.loads(path.read_text())["generation"] if path.exists() else 0
                    receipt = {
                        "schema":"tokmd.publish_receipt.v3", "schema_version":3,
                        "state":os.environ.get("MOCK_STATE", "complete"), "workspace_version":"1.15.1",
                        "generation":generation+1, "publish_order":["tokmd"],
                        "identity":{"source_commit":os.environ["GITHUB_SHA"],
                                    "source_tree":os.environ.get("MOCK_TREE", os.environ["GITHUB_SHA"]),
                                    "registry_id":"crates.io:https://crates.io"},
                        "crates":[{"name":"tokmd", "registry_visible":True, "version":"1.15.1",
                                   "dependency_closure":True, "state":"published"}],
                    }
                    path.write_text(json.dumps(receipt))
                sys.exit(int(os.environ.get("MOCK_PUBLISH_EXIT", "0")))
            else:
                sys.exit("unexpected mock command")
        ''')
        for name in ("cargo", "git", "gh", "timeout", "sleep"):
            executable = tools / name
            executable.write_text(mock, encoding="utf-8")
            executable.chmod(0o755)
        binary = self.root / "target/debug/xtask"
        binary.parent.mkdir()
        binary.write_text(mock, encoding="utf-8")
        binary.chmod(0o755)
        self.env = {
            "PATH": str(tools) + os.pathsep + str(Path(sys.executable).parent) + os.pathsep + os.defpath,
            "GITHUB_SHA": "a" * 40,
            "GITHUB_REF_NAME": "v1.15.1",
            "GITHUB_REPOSITORY": "EffortlessMetrics/tokmd",
            "GITHUB_RUN_ID": "123",
            "GITHUB_RUN_ATTEMPT": "1",
        }

        self.env["MOCK_JOBS"] = self.jobs_for(1, "Build Release")
        (self.root / "target/publishing/expected-plan.json").write_text(json.dumps({
            "schema":"tokmd.publish_plan.v1", "workspace_version":"1.15.1", "publish_order":["tokmd"],
        }))
        (self.root / "target/publishing/workflow-identity.json").write_text(json.dumps({
            "source_tree":self.env["GITHUB_SHA"], "members":["tokmd"], "version":"1.15.1",
        }))

    def jobs_for(self, attempt, name, **overrides):
        job = dict(id=12, name=name, status="completed", run_id=123, run_attempt=attempt,
                   head_sha=self.env["GITHUB_SHA"], conclusion="failure")
        job.update(overrides)
        return json.dumps([{"jobs":[job]}])

    def block(self, name):
        marker = "      - name: " + name + "\n"
        self.assertIn(marker, self.job)
        return self.job.split(marker, 1)[1].split("\n      - ", 1)[0]

    def run_step(self, name):
        block = self.block(name)
        self.assertIn("        run: |\n", block)
        script = textwrap.dedent(block.split("        run: |\n", 1)[1])
        env = self.env.copy()
        if name == "Publish crates with identity-bound receipts":
            env["CARGO_REGISTRY_TOKEN"] = "offline-fixture"
        return subprocess.run(["bash", "-c", script], cwd=self.root, env=env,
                              text=True, capture_output=True, timeout=10)

    def calls(self):
        path = self.root / "calls.jsonl"
        return [json.loads(line) for line in path.read_text().splitlines()] if path.exists() else []

    def test_real_job_is_guarded_bounded_and_does_not_use_legacy_publisher(self):
        self.assertIn("github.repository == 'EffortlessMetrics/tokmd'", self.job)
        self.assertIn("!contains(github.ref_name, '-')", self.job)
        self.assertNotIn("publish-release-crates.sh", self.job)
        self.assertIn("ref: ${{ github.sha }}", self.job)
        self.assertIn("group: tokmd-stable-registry-publication", self.job)
        self.assertIn("cancel-in-progress: false", self.job)
        self.assertIn("contents: read", self.job)
        self.assertIn("actions: read", self.job)
        self.assertEqual(len(re.findall(r"(?m)^ +CARGO_REGISTRY_TOKEN:", self.job)), 1)
        self.assertIn("CARGO_REGISTRY_TOKEN:", self.block("Publish crates with identity-bound receipts"))
        caps = [int(value) for value in re.findall(r"timeout-minutes: (\d+)", self.job)]
        self.assertLess(sum(caps[1:]), caps[0], "step ceilings leave no job finalization margin")

    def test_recovery_has_no_alternate_publication_path(self):
        root = Path(__file__).resolve().parents[1]
        workflow = (root / ".github/workflows/recover-stable-crates.yml").read_text()
        self.assertFalse((root / "scripts/publish-release-crates.sh").exists())
        self.assertNotIn("CARGO_REGISTRY_TOKEN", workflow)
        self.assertNotIn("--yes", workflow)
        self.assertNotIn("--no-verify", workflow)
        self.assertNotIn("git archive", workflow)
        self.assertIn("contents: read", workflow)
        self.assertIn("ref: refs/tags/", workflow)
        self.assertIn("git rev-parse --verify 'HEAD^{commit}'", workflow)
        self.assertIn("xtask publish --registry-inventory", workflow)

    def recovery(self, **overrides):
        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/recover-stable-crates.yml"
        self.job = workflow.read_text()
        self.env.update(SOURCE_SHA=self.env["GITHUB_SHA"], RELEASE_TAG="v1.15.1",
                        RUNNER_TEMP=str(self.root / "runner"))
        self.env.update(overrides)
        self.env["GITHUB_SHA"] = "b" * 40  # the operator and inspected tag differ
        self.env.setdefault("MOCK_SOURCE", self.env["SOURCE_SHA"])
        # Use the real validation and observation scripts in the checkout layout.
        release = self.root / "release"
        release.mkdir()
        (self.root / "operator").mkdir()
        (self.root / "target").rename(self.root / "operator/target")
        self.root = release
        upload = self.block("Retain the inventory, including partial outcomes")
        self.assertIn("if: always()", upload)
        self.assertIn("path: ${{ runner.temp }}/inventory/", upload)
        self.assertIn("if-no-files-found: error", upload)
        result = self.run_step("Validate the requested tag and commit")
        inventory = Path(self.env["RUNNER_TEMP"]) / "inventory"
        if not result.returncode:
            result = self.run_step("Observe registry state only")
        request = json.loads((inventory / "request.json").read_text())
        self.assertEqual(request, dict(tag=self.env["RELEASE_TAG"],
                                       source_commit=self.env["SOURCE_SHA"],
                                       operator=self.env["GITHUB_SHA"],
                                       run_id="123", run_attempt="1"))
        self.assertFalse(any("--receipt" in args for _, args in self.calls()))
        return result, inventory

    def test_recovery_rejects_bad_request_but_retains_inputs(self):
        result, inventory = self.recovery(RELEASE_TAG="invalid\nrequest")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(self.calls())
        self.assertFalse((inventory / "identity.txt").exists())

    def test_recovery_records_source_failure_before_metadata(self):
        result, inventory = self.recovery(MOCK_SOURCE="c" * 40)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("phase=source", (inventory / "observation.txt").read_text())
        self.assertEqual([tool for tool, _ in self.calls()], ["git"])

    def test_recovery_rejects_git_failure_even_with_matching_stdout(self):
        result, inventory = self.recovery(MOCK_GIT_EXIT="7")
        self.assertEqual(result.returncode, 7)
        self.assertIn("phase=source\nexit=7", (inventory / "observation.txt").read_text())
        self.assertEqual([tool for tool, _ in self.calls()], ["git"])

    def test_recovery_records_failed_metadata_without_inventing_an_inventory(self):
        result, inventory = self.recovery(MOCK_METADATA_EXIT="9")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("phase=metadata", (inventory / "observation.txt").read_text())
        self.assertFalse((inventory / "registry-inventory.json").exists())
        self.assertFalse((inventory / "identity.txt").exists())

    def test_recovery_rejects_wrong_version_before_observation(self):
        result, inventory = self.recovery(MOCK_VERSION="1.15.0")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("phase=version", (inventory / "observation.txt").read_text())
        self.assertFalse((inventory / "identity.txt").exists())
        self.assertFalse(any(tool == "xtask" for tool, _ in self.calls()))

    def test_recovery_preserves_partial_registry_file_and_exit(self):
        result, inventory = self.recovery(MOCK_INVENTORY_EXIT="8")
        self.assertEqual(result.returncode, 8, result.stderr)
        self.assertIn("phase=registry\nexit=8", (inventory / "observation.txt").read_text())
        data = json.loads((inventory / "registry-inventory.json").read_text())
        self.assertEqual(data["status"], "failed")
        self.assertIn("source_commit=" + "a" * 40, (inventory / "identity.txt").read_text())

    def test_recovery_requires_actual_inventory_on_success(self):
        result, inventory = self.recovery(MOCK_NO_INVENTORY="1")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("phase=output", (inventory / "observation.txt").read_text())
        self.assertFalse((inventory / "registry-inventory.json").exists())

    def test_recovery_rejects_invalid_output_even_with_zero_exit(self):
        result, inventory = self.recovery()
        self.assertEqual(result.returncode, 0, result.stderr)
        path = inventory / "registry-inventory.json"
        valid = json.loads(path.read_text())
        crate = valid["crates"][0]
        invalid = [
            dict(valid, status="failed"), dict(valid, workspace_version="1.15.2"),
            dict(valid, schema_version="unknown"), dict(valid, crates=[]),
            dict(valid, crates=[crate, crate]), dict(valid, crates=[dict(crate, name="other")]),
            dict(valid, crates=[dict(crate, version="1.15.0")]),
            dict(valid, crates=[dict(crate, state="yanked")]),
            dict(valid, crates=[dict(crate, dependencies_resolvable=False)]),
            dict(valid, crates=[dict(crate, error="inspection failed")]),
        ]
        for raw in ["{", "", json.dumps(valid) * 2, *map(json.dumps, invalid)]:
            with self.subTest(raw=raw):
                self.env["MOCK_RAW_INVENTORY"] = raw
                result = self.run_step("Observe registry state only")
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("phase=output", (inventory / "observation.txt").read_text())
                self.assertEqual(path.read_text(), raw)

    def test_recovery_records_successful_observation(self):
        result, inventory = self.recovery()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((inventory / "observation.txt").read_text(), "phase=complete\nexit=0\n")
        self.assertTrue((inventory / "registry-inventory.json").is_file())

    def test_release_download_excludes_publisher_receipts_on_rerun(self):
        workflow = Path(__file__).resolve().parents[1] / ".github/workflows/release.yml"
        source = workflow.read_text(encoding="utf-8")
        job = source.split("  create-release:\n", 1)[1].split("  publish-crates:\n", 1)[0]
        download = job.split("      - name: Download Artifacts\n", 1)[1].split("      - name:", 1)[0]
        self.assertIn("pattern: tokmd-*", download)
        self.assertIn("path: artifacts", download)
        from fnmatch import fnmatchcase
        for artifact in ("release-publish-" + "a" * 40 + "-1", "consumer-smoke-final"):
            self.assertFalse(fnmatchcase(artifact, "tokmd-*"))
        for artifact in ("tokmd-linux-amd64", "tokmd-windows-amd64.exe", "tokmd-wasm-v1.15.1"):
            self.assertTrue(fnmatchcase(artifact, "tokmd-*"))

    def test_identity_uses_the_rust_plan_and_writes_observation(self):
        result = self.run_step("Verify committed publication identity")
        self.assertEqual(result.returncode, 0, result.stderr)
        observation = json.loads((self.root / "target/publishing/workflow-identity.json").read_text())
        self.assertEqual(observation["source_commit"], self.env["GITHUB_SHA"])
        self.assertEqual(observation["version"], "1.15.1")
        self.assertIn(["xtask", ["publish", "--plan", "--json"]], self.calls())
        self.assertFalse(any("metadata" in args for _, args in self.calls()))
        self.assertIn(["cargo", ["build", "--locked", "-p", "xtask"]], self.calls())
        self.assertEqual(observation["source_tree"], self.env["GITHUB_SHA"])
        self.assertEqual(observation["members"], ["tokmd"])

    def test_identity_rejects_rc_malformed_version_and_source_mismatch(self):
        for overrides in ({"GITHUB_REF_NAME":"v1.15.1-rc.1"},
                          {"GITHUB_REF_NAME":"v01.15.1"},
                          {"MOCK_VERSION":"1.15.0"}, {"MOCK_SOURCE":"b" * 40}):
            with self.subTest(overrides=overrides):
                self.env.update(overrides)
                result = self.run_step("Verify committed publication identity")
                self.assertNotEqual(result.returncode, 0)
                for key in overrides:
                    if key == "GITHUB_REF_NAME":
                        self.env[key] = "v1.15.1"
                    else:
                        del self.env[key]
        self.assertFalse(any("--receipt" in args for _, args in self.calls()))

    def test_fresh_publish_delegates_exact_locked_receipt_and_bootstrap_args(self):
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls(), [["xtask", ["publish", "--receipt",
            "target/publishing/publish-receipt.json", "--expected-plan",
            "target/publishing/expected-plan.json", "--bootstrap", "tokmd-types,tokmd-envelope", "--yes"]]])

    def test_workflow_uses_canonical_order_and_retains_sorted_identity(self):
        order = ["tokmd-types", "tokmd-core", "tokmd"]
        plan = dict(schema="tokmd.publish_plan.v1", workspace_version="1.15.1", publish_order=order)
        self.env["MOCK_PLAN"] = json.dumps(plan)
        result = self.run_step("Verify committed publication identity")
        self.assertEqual(result.returncode, 0, result.stderr)
        root = self.root / "target/publishing"
        self.assertEqual(json.loads((root / "expected-plan.json").read_text()), plan)
        identity = json.loads((root / "workflow-identity.json").read_text())
        self.assertEqual(identity["members"], sorted(order))
        self.assertNotIn("publish_order", identity)

    def test_identity_rejects_invalid_plan_before_publication(self):
        valid = dict(schema="tokmd.publish_plan.v1", workspace_version="1.15.1", publish_order=["tokmd"])
        for raw in ["", "not json", json.dumps(valid) * 2, json.dumps({}),
                    json.dumps(dict(valid, schema="wrong")), json.dumps(dict(valid, workspace_version="0.1.2")),
                    *(json.dumps(dict(valid, publish_order=order)) for order in (
                        [], [None], [""], ["tokmd", "tokmd"], "tokmd", ["tokmd-types"]))]:
            with self.subTest(raw=raw):
                self.env["MOCK_PLAN"] = raw
                result = self.run_step("Verify committed publication identity")
                self.assertNotEqual(result.returncode, 0)
        self.env.update(MOCK_PLAN=json.dumps(valid), MOCK_PLAN_EXIT="17")
        self.assertEqual(self.run_step("Verify committed publication identity").returncode, 17)
        self.assertFalse(any("--receipt" in args for _, args in self.calls()))

    def test_publish_rejects_drift_between_identity_and_plan_before_invocation(self):
        plan = self.root / "target/publishing/expected-plan.json"
        for overrides in ({"publish_order":["foreign"]}, {"workspace_version":"9.9.9"}):
            with self.subTest(overrides=overrides):
                data = dict(schema="tokmd.publish_plan.v1", workspace_version="1.15.1", publish_order=["tokmd"])
                plan.write_text(json.dumps(dict(data, **overrides)))
                result = self.run_step("Publish crates with identity-bound receipts")
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(any("--receipt" in args for _, args in self.calls()))

    def test_restored_receipt_selects_resume(self):
        (self.root / "target/publishing/publish-receipt.json").write_text('{"generation":1}')
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls()[0][1][-1], "--resume")

    def test_publish_failure_preserves_partial_receipt_and_nonzero_exit(self):
        self.env["MOCK_PUBLISH_EXIT"] = "7"
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertEqual(result.returncode, 7, result.stderr)
        self.assertTrue((self.root / "target/publishing/publish-receipt.json").is_file())

    def test_inventory_failure_is_not_hidden_and_upload_is_always_selected(self):
        self.env["MOCK_INVENTORY_EXIT"] = "9"
        result = self.run_step("Observe complete registry inventory")
        self.assertEqual(result.returncode, 9, result.stderr)
        self.assertTrue((self.root / "target/publishing/registry-inventory.json").is_file())
        self.assertIn("always() && steps.identity.outcome == 'success'",
                      self.block("Observe complete registry inventory"))
        upload = self.block("Upload publication evidence even after failure")
        self.assertIn("if: always()", upload)
        self.assertIn("publish-receipt.json", upload)
        self.assertIn("registry-inventory.json", upload)
        self.assertIn("${{ github.sha }}-${{ github.run_attempt }}", upload)
        self.assertNotIn("continue-on-error", self.job)

    def test_inventory_eventual_visibility_is_observed_without_republishing(self):
        """A failed observation followed by visibility must not replay the upload."""
        self.env["MOCK_INVENTORY_SEQUENCE"] = "9,0"
        result = self.run_step("Observe complete registry inventory")
        self.assertEqual(result.returncode, 0, result.stderr)
        inventory = json.loads((self.root / "target/publishing/registry-inventory.json").read_text())
        self.assertEqual((inventory["status"], inventory["attempt"], inventory["code"]), ("passed", 2, 0))
        cargos = [args for tool, args in self.calls() if tool == "cargo"]
        self.assertEqual(len(cargos), 2)
        self.assertTrue(all("--registry-inventory" in args and "--yes" not in args for args in cargos))
        self.assertEqual([args for tool, args in self.calls() if tool == "sleep"], [["5"]])

    def test_inventory_persistent_failure_is_bounded_and_preserves_last_observation(self):
        """Three failures remain a failure and retain the last genuine observation."""
        self.env["MOCK_INVENTORY_EXIT"] = "9"
        result = self.run_step("Observe complete registry inventory")
        self.assertEqual(result.returncode, 9, result.stderr)
        inventory = json.loads((self.root / "target/publishing/registry-inventory.json").read_text())
        self.assertEqual(inventory["attempt"], 3)
        self.assertEqual(inventory["code"], 9)
        limits = [args for tool, args in self.calls() if tool == "timeout"]
        self.assertEqual(len(limits), 3)
        for args in limits:
            self.assertEqual(args[0], "--kill-after=5s")
            self.assertGreater(int(args[1][:-1]), 0)
            self.assertLessEqual(int(args[1][:-1]), 480)
        self.assertIn("deadline=$((SECONDS + 480))", self.block("Observe complete registry inventory"))
        self.assertEqual([args for tool, args in self.calls() if tool == "sleep"], [["5"], ["10"]])

    def test_inventory_timeout_is_terminal_without_fabricating_evidence(self):
        """Timeout or forced kill consumes the budget rather than starting another retry."""
        for code in (124, 137):
            with self.subTest(code=code):
                (self.root / "calls.jsonl").unlink(missing_ok=True)
                self.env["MOCK_TIMEOUT_EXIT"] = str(code)
                result = self.run_step("Observe complete registry inventory")
                self.assertEqual(result.returncode, code, result.stderr)
                self.assertEqual([tool for tool, _ in self.calls()], ["timeout"])
                self.assertFalse((self.root / "target/publishing/registry-inventory.json").exists())

    def test_first_attempt_does_not_download_old_state(self):
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.calls(), [])

    def test_retry_with_no_prior_artifact_uses_live_reinspection(self):
        self.env["GITHUB_RUN_ATTEMPT"] = "2"
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([args[0] for tool, args in self.calls() if tool == "gh"], ["api", "api"])
        self.assertFalse((self.root / "target/publishing/publish-receipt.json").exists())

    def test_retry_restores_only_latest_prior_attempt_of_same_sha(self):
        self.env["GITHUB_RUN_ATTEMPT"] = "3"
        prefix = "release-publish-" + self.env["GITHUB_SHA"] + "-"
        self.env["MOCK_ARTIFACTS"] = json.dumps([{"artifacts":[
            {"name": prefix + "1", "expired":False},
            {"name": prefix + "2", "expired":False},
            {"name": prefix + "3", "expired":False},
            {"name": "release-publish-" + "b" * 40 + "-2", "expired":False}]}])
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertEqual(result.returncode, 0, result.stderr)
        downloads = [args for tool, args in self.calls() if tool == "gh" and args[0] == "run"]
        self.assertEqual(len(downloads), 1)
        self.assertEqual(downloads[0][downloads[0].index("--name") + 1], prefix + "2")
        self.assertEqual(json.loads((self.root / "target/publishing/publish-receipt.json").read_text()),
                         {"restored":True, "generation":5})

    def test_incomplete_attempt_cannot_mask_expired_receipt(self):
        self.env["GITHUB_RUN_ATTEMPT"] = "3"
        prefix = "release-publish-" + self.env["GITHUB_SHA"] + "-"
        self.env["MOCK_ARTIFACTS"] = json.dumps([{"artifacts":[
            {"name": prefix + "1", "expired":True},
            {"name": prefix + "2", "expired":False}]}])
        for mode in ["absent", "empty", "directory", "link"]:
            with self.subTest(mode=mode):
                self.env["MOCK_RESTORE"] = mode
                result = self.run_step("Restore prior attempt publication receipt")
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse((self.root / "target/publishing/publish-receipt.json").exists())
                shutil.rmtree(self.root / "target/publishing/previous")

    def test_retry_rejects_identity_from_another_workflow_run(self):
        self.env.update(GITHUB_RUN_ATTEMPT="2", MOCK_RUN_ID="456")
        name = "release-publish-" + self.env["GITHUB_SHA"] + "-1"
        self.env["MOCK_ARTIFACTS"] = json.dumps([{"artifacts":[{"name":name, "expired":False}]}])
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertNotEqual(result.returncode, 0)

    def test_retry_rejects_missing_upload_after_publisher_started(self):
        self.env["GITHUB_RUN_ATTEMPT"] = "2"
        self.env["MOCK_JOBS"] = self.jobs_for(1, "Publish to crates.io",
            steps=[{"name":"Publish crates with identity-bound receipts", "conclusion":"failure"}])
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertNotEqual(result.returncode, 0)

    def test_skipped_publisher_diagnostics_preserve_previous_checkpoint(self):
        upload = self.block("Upload publication evidence even after failure")
        self.assertIn("steps.publisher.outcome == 'skipped' && 'release-diagnostics' || 'release-publish'", upload)
        self.env["GITHUB_RUN_ATTEMPT"] = "3"
        source = self.env["GITHUB_SHA"]
        self.env["MOCK_ARTIFACTS"] = json.dumps([{"artifacts":[
            {"name":f"release-publish-{source}-1", "expired":False},
            {"name":f"release-diagnostics-{source}-2", "expired":False}]}])
        self.env["MOCK_JOBS"] = self.jobs_for(2, "Publish to crates.io",
            steps=[{"name":"Publish crates with identity-bound receipts", "conclusion":"skipped"}])
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertEqual(result.returncode, 0, result.stderr)
        receipt = json.loads((self.root / "target/publishing/publish-receipt.json").read_text())
        self.assertEqual(receipt["generation"], 5)

    def test_publication_and_inventory_bind_the_same_tree_and_members(self):
        self.env["MOCK_TREE"] = "b" * 40
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertNotEqual(result.returncode, 0)
        del self.env["MOCK_TREE"]
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertEqual(result.returncode, 0, result.stderr)
        result = self.run_step("Observe complete registry inventory")
        self.assertEqual(result.returncode, 0, result.stderr)
        for names in [["tokmd", "tokmd"], ["foreign"], [], [None], ["tokmd", "foreign"]]:
            with self.subTest(names=names):
                self.env["MOCK_INVENTORY_NAMES"] = json.dumps(names)
                result = self.run_step("Observe complete registry inventory")
                self.assertNotEqual(result.returncode, 0)
        del self.env["MOCK_INVENTORY_NAMES"]
        (self.root / "target/publishing/workflow-identity.json").write_text(json.dumps({
            "source_tree":self.env["GITHUB_SHA"], "members":["tokmd", "tokmd-types"],
        }))
        self.assertNotEqual(self.run_step("Observe complete registry inventory").returncode, 0)
        self.assertNotEqual(self.run_step("Publish crates with identity-bound receipts").returncode, 0)

    def test_gaps_need_valid_attempt_bound_job_records(self):
        self.env["GITHUB_RUN_ATTEMPT"] = "2"
        for jobs in ['[{"jobs":[{}]}]', '[{"jobs":[]}]',
                     self.jobs_for(2, "Build Release"),
                     self.jobs_for(1, "Build Release", run_id=456),
                     self.jobs_for(1, "Build Release", head_sha="b" * 40),
                     self.jobs_for(1, "Publish to crates.io", steps=[])]:
            with self.subTest(jobs=jobs):
                self.env["MOCK_JOBS"] = jobs
                result = self.run_step("Restore prior attempt publication receipt")
                self.assertNotEqual(result.returncode, 0)

    def test_success_without_a_complete_new_receipt_fails(self):
        self.env["MOCK_NO_RECEIPT"] = "1"
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertNotEqual(result.returncode, 0)
        del self.env["MOCK_NO_RECEIPT"]
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.env["MOCK_NO_RECEIPT"] = "1"
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertNotEqual(result.returncode, 0, "stale complete generation")
        del self.env["MOCK_NO_RECEIPT"]
        self.env["MOCK_STATE"] = "incomplete"
        result = self.run_step("Publish crates with identity-bound receipts")
        self.assertNotEqual(result.returncode, 0)

    def test_success_without_current_inventory_fails(self):
        self.env.update(MOCK_INVENTORY_SEQUENCE="9,0", MOCK_NO_INVENTORY="2")
        result = self.run_step("Observe complete registry inventory")
        self.assertNotEqual(result.returncode, 0)
        inventory = json.loads((self.root / "target/publishing/registry-inventory.json").read_text())
        self.assertEqual(inventory["status"], "failed")
        self.assertEqual(inventory["attempt"], 1)

    def test_inventory_receipt_cannot_disagree_with_exit(self):
        self.env["MOCK_STATUS"] = "failed"
        result = self.run_step("Observe complete registry inventory")
        self.assertNotEqual(result.returncode, 0)

    def test_expired_prior_receipt_and_failed_artifact_query_fail_closed(self):
        self.env["GITHUB_RUN_ATTEMPT"] = "2"
        self.env["MOCK_ARTIFACTS"] = json.dumps([{"artifacts":[{
            "name":"release-publish-" + self.env["GITHUB_SHA"] + "-1", "expired":True}]}])
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertNotEqual(result.returncode, 0)
        self.env["MOCK_API_EXIT"] = "11"
        result = self.run_step("Restore prior attempt publication receipt")
        self.assertEqual(result.returncode, 11)
        self.assertFalse(any(args[0] == "run" for tool, args in self.calls() if tool == "gh"))


if __name__ == "__main__":
    unittest.main()
