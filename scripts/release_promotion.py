"""Verify a finalized tag run, advance GHCR aliases, then advance and read back v1."""
from __future__ import annotations

import hashlib
import json
import os
import re
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
import zipfile
from datetime import datetime, timezone
from pathlib import Path

import release_finalization as gate
from release_consumer_smoke_aggregate import require

IMAGE = "ghcr.io/effortlessmetrics/tokmd"
SOURCE = Path("release-source")
OUTPUT = Path("target/release-receipts/release-alias-promotion.json")
PROMOTION_SCHEMA = "tokmd.release_alias_promotion.v2"
DIGEST = re.compile(r"sha256:[0-9a-f]{64}")


def save(receipt):
    receipt["observed_at"] = datetime.now(timezone.utc).isoformat()
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    temporary = OUTPUT.with_suffix(".tmp")
    temporary.write_text(json.dumps(receipt, indent=2) + "\n", encoding="utf-8")
    temporary.replace(OUTPUT)


def verify_authority():
    env = os.environ
    require(env["GITHUB_REPOSITORY"] == gate.REPO and env["GITHUB_EVENT_NAME"] == "workflow_dispatch"
            and env["GITHUB_REF"] == "refs/heads/main" and env["GITHUB_REF_PROTECTED"] == "true"
            and env["GITHUB_WORKFLOW_REF"] == (
                f"{gate.REPO}/.github/workflows/promote-release-aliases.yml@refs/heads/main"),
            "only the protected publication main dispatch can promote")
    main = gate.api("branches/main")
    require(main["protected"] is True and main["commit"]["sha"] == env["GITHUB_SHA"],
            "publication main is unprotected or has moved")
    environment = gate.api("environments/release-promotion")
    policy = environment.get("deployment_branch_policy") or {}
    protected = policy.get("protected_branches") is True
    if policy.get("custom_branch_policies") is True:
        rules = gate.api("environments/release-promotion/deployment-branch-policies?per_page=100")
        protected = (rules["total_count"] == 1 and len(rules["branch_policies"]) == 1
                     and rules["branch_policies"][0]["name"] == "main"
                     and rules["branch_policies"][0]["type"] == "branch")
    require(environment["name"] == "release-promotion" and protected
            and any(rule["type"] == "branch_policy" for rule in environment["protection_rules"]),
            "release-promotion needs an enforced main deployment boundary")


def inputs():
    env = os.environ
    tag, source, digest = env["RELEASE_TAG"], env["SOURCE_SHA"], env["EXPECTED_DIGEST"]
    major, _, patch = gate.stable_version(tag)
    require(env["CREATE_MINOR"] == "false" or (env["CREATE_MINOR"] == "true" and patch == 0),
            "only a patch-zero release can request a new minor alias")
    require(major == 1 and gate.SHA.fullmatch(source) and DIGEST.fullmatch(digest)
            and all(re.fullmatch(r"[1-9][0-9]*", env[k]) for k in ("RELEASE_RUN", "RELEASE_ATTEMPT")),
            "invalid v1 release identity")
    verify_authority()
    require(gate.resolve_ref(tag) == source, "tag does not identify the expected release source")
    if source != env["GITHUB_SHA"]:
        compare = gate.api(f"compare/{source}...{env['GITHUB_SHA']}")
        require(compare["status"] == "ahead" and compare["merge_base_commit"]["sha"] == source,
                "release source is not on publication main")
    return dict(repository=gate.REPO, tag=tag, source_commit=source,
                run_id=env["RELEASE_RUN"], run_attempt=env["RELEASE_ATTEMPT"])


def verify_evidence(request, receipt):
    """Authenticate the upstream run and replay the exact finalization checks."""
    source = request["source_commit"]
    subject = gate.source_identity(request["tag"], source, request["run_id"], request["run_attempt"], SOURCE)
    started = gate.verify_run(subject, complete=True)
    final_name = gate.FINAL_SCHEMA + ".json"
    ref, contents = gate.artifact(subject, "release-finalization", {final_name})
    require(gate.timestamp(ref["created_at"]) >= started, "stale finalization artifact")
    actual = contents[final_name]
    expected = dict(schema=gate.FINAL_SCHEMA, status="passed", latest=True, **subject)
    gate.collect(subject, os.environ["EXPECTED_DIGEST"], expected, started, SOURCE)
    require(all(started <= gate.timestamp(expected[key]["created_at"]) <= gate.timestamp(ref["created_at"])
                for key in ("publisher", "consumer")), "evidence was not uploaded during the release attempt")
    require(actual == expected and all(actual[key] is True for key in
            ("release_created", "assets_complete", "registry_complete", "consumer_verified", "latest")),
            "finalization artifact is inconsistent with the verified release")
    require(gate.verified_latest(subject, expected), "only the current verified latest can be promoted")
    receipt.update(finalization=ref, release_id=expected["release_id"], source_tree=subject["source_tree"])
    # Recheck registry visibility immediately before a later authorized dispatch.
    path = Path("target") / f"promotion-inventory-{os.environ['GITHUB_RUN_ID']}.json"
    require(not (SOURCE / path).exists(), "inventory output already exists")
    gate.command("target/debug/xtask", "publish", "--registry-inventory", str(path), cwd=SOURCE)
    inventory = gate.read_json((SOURCE / path).read_bytes())
    require(inventory["schema_version"] == "tokmd.publish_registry.v1"
            and inventory["status"] == "passed" and inventory["workspace_version"] == subject["version"]
            and sorted(c["name"] for c in inventory["crates"]) == subject["members"]
            and all(c["state"] == "present" and c["version"] == subject["version"]
                    and c["dependencies_resolvable"] is True and c["error"] is None
                    for c in inventory["crates"]), "current crate inventory incomplete")
    receipt["inventory_observed_at"] = inventory["generated_at"]
    return subject, expected, started


def observe(alias, config):
    """An authenticated pull cannot establish anonymous consumer visibility."""
    ref = f"{IMAGE}:{alias}"
    output = gate.command("docker", "--config", config, "pull", ref).decode()
    matches = re.findall(r"^Digest: (sha256:[0-9a-f]{64})$", output, re.MULTILINE)
    require(len(matches) == 1, f"missing or ambiguous digest for {alias}")
    digest = matches[0]
    version = gate.command("docker", "--config", config, "run", "--rm", "--network=none",
                           f"{IMAGE}@{digest}", "--version").decode().strip()
    require(version.startswith("tokmd "), f"missing version for {alias}")
    return {"digest": digest, "version": version.removeprefix("tokmd ")}


def new_minor_missing(alias, version, expected_digest):
    """Confirm public access to the exact image before interpreting a missing minor."""
    registry = "https://ghcr.io"
    repository = "effortlessmetrics/tokmd"
    endpoint = f"{registry}/token?service=ghcr.io&scope=repository:{repository}:pull"
    limit = 1_048_576
    with urllib.request.urlopen(endpoint, timeout=30) as response:
        data = response.read(limit + 1)
    require(len(data) <= limit, "unexpected registry reply")
    token = gate.read_json(data)["token"]
    require(isinstance(token, str) and token, "anonymous registry lookup unavailable")
    # Accept both lists and single manifests. GHCR can also return 404 for a
    # representation it cannot serve to the requested client.
    headers = {"Authorization": "Bearer " + token,
               "Accept": "application/vnd.oci.image.manifest.v1+json, "
                         "application/vnd.docker.distribution.manifest.v2+json, "
                         "application/vnd.oci.image.index.v1+json, "
                         "application/vnd.docker.distribution.manifest.list.v2+json"}
    for key in (version, alias):
        url = f"{registry}/v2/{repository}/manifests/{key}"
        try:
            request = urllib.request.Request(url, headers=headers)
            with urllib.request.urlopen(request, timeout=30) as response:
                manifest = response.read(limit + 1)
                require(response.status == 200 and 0 < len(manifest) <= limit
                        and response.headers.get("Docker-Content-Digest") == expected_digest
                        and "sha256:" + hashlib.sha256(manifest).hexdigest() == expected_digest,
                        f"unexpected registry state at {key}")
        except urllib.error.HTTPError as error:
            with error:
                data = error.read(limit + 1)
            if key == alias and error.code == 404 and len(data) <= limit and gate.read_json(data) == {
                    "errors": [{"code": "MANIFEST_UNKNOWN", "message": "manifest unknown"}]}:
                return True
            raise ValueError(f"registry lookup unavailable at {key}") from None
    return False


def check_v1(target):
    current = gate.resolve_ref("v1")
    if current != target:
        comparison = gate.api(f"compare/{current}...{target}")
        require(comparison["status"] == "ahead" and comparison["merge_base_commit"]["sha"] == current,
                "v1 would move backwards or to a divergent commit")
    return current


def advance(subject, final, receipt, started):
    target = subject["source_commit"]
    version = subject["version"]
    major, minor, _ = gate.stable_version(subject["tag"])
    minor_alias = f"{major}.{minor}"
    aliases = [str(major), minor_alias, "latest"]
    create_minor = os.environ["CREATE_MINOR"] == "true"
    receipt["create_minor"] = create_minor
    expected = {"digest": final["container_digest"], "version": version}

    def check_release():
        verify_authority()
        require(gate.verify_run(subject, complete=True) == started, "release attempt changed")
        require(gate.verified_latest(subject, final), "latest changed during promotion")
        return check_v1(target)

    def read_before(alias):
        if create_minor and alias == minor_alias and new_minor_missing(alias, version, expected["digest"]):
            return None
        return observe(alias, config)

    with tempfile.TemporaryDirectory() as config:
        require(observe(version, config) == expected, "exact image does not match finalization")
        previous = check_release()
        receipt["v1_before"] = previous
        before = {key: read_before(key) for key in aliases}
        for key, state in before.items():
            if state == expected or state is None:
                continue
            old = gate.stable_version("v" + state["version"])
            require(old < gate.stable_version(subject["tag"]) and old[0] == major
                    and (key != minor_alias or (not create_minor and old[1] == minor)),
                    f"conflicting or newer image at {key}")
        receipt.update(before=before, stage="verified")
        save(receipt)
        for alias in aliases:
            observed = read_before(alias)
            # A delayed earlier write can become visible after the snapshot.
            # Retry from that state so every skipped alias has a matching read.
            require(observed == before[alias], "promotion precondition changed")
            if observed != expected:
                require(observe(version, config) == expected and check_release() == previous
                        and read_before(alias) == observed,
                        "promotion precondition changed")
                receipt["attempted"].append(alias)
                receipt.update(stage="writing", overall="partial")
                save(receipt)
                gate.command("docker", "buildx", "imagetools", "create", "--tag", f"{IMAGE}:{alias}",
                             f"{IMAGE}@{expected['digest']}")
                require(observe(alias, config) == expected, f"unconfirmed GHCR alias {alias}")
            receipt["verified"][alias] = expected
            save(receipt)
        require(all(observe(k, config) == expected for k in [version, *aliases]),
                "anonymous container readback differs")
        require(check_release() == previous, "Action alias changed concurrently")
        if previous != target:
            receipt["attempted"].append("v1")
            receipt.update(stage="writing", overall="partial")
            save(receipt)
            gate.command("gh", "api", "--method", "PATCH", f"repos/{gate.REPO}/git/refs/tags/v1",
                         "-f", f"sha={target}", "-F", "force=false")
        require(check_release() == target, "Action v1 readback differs")
        receipt["verified"]["v1"] = target
        require(all(observe(k, config) == expected for k in [version, *aliases]),
                "final GHCR readback differs")
        require(check_release() == target, "release changed during final readback")
    receipt.update(stage="complete", overall="passed", recovery="none")


def main(check_only=False):
    receipt = dict(schema=PROMOTION_SCHEMA, overall="failed", stage="admission", attempted=[], verified={},
                   promotion_run=os.environ.get("GITHUB_RUN_ID"), promotion_attempt=os.environ.get("GITHUB_RUN_ATTEMPT"),
                   workflow_source=os.environ.get("GITHUB_SHA"), image=IMAGE,
                   recovery="Reconcile the release and retained evidence before dispatching again.")
    try:
        request = inputs()
        receipt.update(**request, expected_digest=os.environ["EXPECTED_DIGEST"])
        if check_only:
            receipt["stage"] = "admitted"
            return 0
        subject, final, started = verify_evidence(request, receipt)
        advance(subject, final, receipt, started)
    except (OSError, KeyError, TypeError, ValueError, AttributeError, subprocess.SubprocessError,
            zipfile.BadZipFile) as error:
        receipt["reason"] = str(error)
        if receipt["attempted"]:
            receipt.update(overall="partial", recovery="Read back every alias. Retry this exact release "
                           "only if it is still latest. Never roll back a newer target.")
        print(f"Promotion incomplete: {error}", file=sys.stderr)
    finally:
        save(receipt)
    return 0 if receipt["overall"] == "passed" else 1


if __name__ == "__main__":
    if sys.argv[1:] not in ([], ["--check-source"]):
        sys.exit("Usage: release_promotion.py [--check-source]")
    sys.exit(main(check_only=bool(sys.argv[1:])))
