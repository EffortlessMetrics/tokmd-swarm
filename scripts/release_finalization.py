"""Authorize stable latest only from the tag run's verified publication and consumer evidence."""

from __future__ import annotations

import hashlib
import io
import json
import os
import re
import subprocess
import sys
import zipfile
from datetime import datetime, timedelta
from pathlib import Path

from release_consumer_smoke_aggregate import (
    CONSUMER_SCHEMA, SHA256, asset_names, require, unique_object, verify_consumers,
)

REPO = "EffortlessMetrics/tokmd"
STABLE = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
SHA = re.compile("[0-9a-f]{40}")
FINAL_SCHEMA = "tokmd.release_finalization.v1"
PUBLICATION_FILES = {"workflow-identity.json", "publish-receipt.json", "registry-inventory.json"}
CONSUMER_FILES = {CONSUMER_SCHEMA + ".json", "release-consumer-smoke.md"}


def read_json(content):
    return json.loads(content, object_pairs_hook=unique_object)


def command(*args, cwd=None, data=None):
    # Only the GitHub client receives the credential, never Cargo or Git.
    env = os.environ.copy()
    if args[0] != "gh":
        env.pop("GH_TOKEN", None)
        env.pop("GITHUB_TOKEN", None)
    return subprocess.run(args, check=True, input=data, stdout=subprocess.PIPE, cwd=cwd,
                          env=env, timeout=90).stdout


def api(path):
    return read_json(command("gh", "api", f"repos/{REPO}/{path}"))


def resolve_ref(tag):
    ref = api(f"git/ref/tags/{tag}")
    require(ref["ref"] == f"refs/tags/{tag}", "wrong tag reference")
    obj = ref["object"]
    if obj["type"] == "tag":
        require(SHA.fullmatch(obj["sha"]), "invalid annotated tag")
        annotated = api("git/tags/" + obj["sha"])
        require(annotated["sha"] == obj["sha"], "annotated tag changed")
        obj = annotated["object"]
    require(obj["type"] == "commit" and SHA.fullmatch(obj["sha"]), "invalid tag commit")
    return obj["sha"]


def stable_version(tag):
    match = STABLE.fullmatch(tag)
    require(match, "a canonical stable release tag is required")
    return tuple(map(int, match.groups()))


def source_identity(tag, sha, run_id, attempt, root=Path(".")):
    stable_version(tag)
    require(SHA.fullmatch(sha) and all(re.fullmatch(r"[1-9][0-9]*", v) for v in (run_id, attempt)),
            "invalid source or run")
    require(resolve_ref(tag) == sha, "release tag moved")
    commit = command("git", "rev-parse", "--verify", "HEAD^{commit}", cwd=root).decode().strip()
    tree = command("git", "rev-parse", "--verify", "HEAD^{tree}", cwd=root).decode().strip()
    require(commit == sha and SHA.fullmatch(tree), "wrong source checkout")
    metadata = read_json(command("cargo", "metadata", "--locked", "--no-deps",
                                 "--format-version", "1", cwd=root))
    packages = [p for p in metadata["packages"]
                if p["publish"] is None or "crates-io" in p["publish"]]
    names = sorted(p["name"] for p in packages)
    require("tokmd" in names and len(names) == len(set(names))
            and all(p["version"] == tag[1:] for p in packages), "invalid publication members")
    return dict(tag=tag, version=tag[1:], source_commit=commit, source_tree=tree,
                repository=REPO, run_id=run_id, run_attempt=attempt, members=names)


def timestamp(value):
    require(re.fullmatch(r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:[.][0-9]+)?Z", value),
            "expected a UTC timestamp")
    return datetime.fromisoformat(value.removesuffix("Z") + "+00:00")


def verify_run(subject, *, complete):
    run = api("actions/runs/" + subject["run_id"])
    require(run["id"] == int(subject["run_id"]) and run["repository"]["full_name"] == REPO
            and run["event"] == "push" and run["path"] == ".github/workflows/release.yml"
            and run["head_sha"] == subject["source_commit"] and run["head_branch"] == subject["tag"]
            and run["run_attempt"] == int(subject["run_attempt"]), "wrong release workflow run")
    if complete:
        require(run["status"] == "completed" and run["conclusion"] == "success",
                "release run has no successful conclusion")
    else:
        require(run["status"] == "in_progress" and run["conclusion"] is None, "release run stopped")
    return timestamp(run["run_started_at"])


def artifact(subject, prefix, files):
    run = subject["run_id"]
    name = f"{prefix}-{subject['source_commit']}-{subject['run_attempt']}"
    response = api(f"actions/runs/{run}/artifacts?name={name}&per_page=100")
    require(response["total_count"] == 1 and len(response["artifacts"]) == 1,
            f"missing or ambiguous {prefix} artifact")
    item = response["artifacts"][0]
    require(item["name"] == name and item["expired"] is False and type(item["id"]) is int
            and item["id"] > 0 and item["workflow_run"]["id"] == int(run)
            and item["workflow_run"]["head_sha"] == subject["source_commit"]
            and 0 < item["size_in_bytes"] <= 8_000_000, f"wrong {prefix} producer or size")
    blob = command("gh", "api", f"repos/{REPO}/actions/artifacts/{item['id']}/zip")
    require(len(blob) == item["size_in_bytes"]
            and "sha256:" + hashlib.sha256(blob).hexdigest() == item["digest"],
            f"{prefix} download digest mismatch")
    with zipfile.ZipFile(io.BytesIO(blob)) as archive:
        require(len(archive.namelist()) == len(files) and set(archive.namelist()) == files
                and all(0 < member.file_size <= 4_000_000 for member in archive.infolist()),
                f"unexpected {prefix} artifact contents")
        evidence = {f: read_json(archive.read(f)) for f in files if f.endswith(".json")}
    return {k: item[k] for k in ("id", "name", "digest", "created_at")}, evidence


def release_assets(subject):
    tag = subject["tag"]
    release = api(f"releases/tags/{tag}")
    require(release["tag_name"] == tag and release["draft"] is False and release["prerelease"] is False
            and type(release["id"]) is int and release["id"] > 0, "not a published stable release")
    assets = {}
    for asset in release["assets"]:
        name, digest = asset["name"], asset["digest"]
        require(name not in assets and asset["state"] == "uploaded" and asset["size"] > 0
                and re.fullmatch(r"sha256:[0-9a-f]{64}", digest), "invalid release asset")
        assets[name] = digest.removeprefix("sha256:")
    require(set(assets) == asset_names(tag), "release assets incomplete")
    return release["id"], assets


def verify_registry(subject, evidence, started, uploaded, root):
    require(evidence["workflow-identity.json"] == subject, "publication job identity mismatch")
    receipt, inventory = evidence["publish-receipt.json"], evidence["registry-inventory.json"]
    identity, order = receipt["identity"], receipt["publish_order"]
    version = subject["version"]
    require(receipt["schema"] == "tokmd.publish_receipt.v3" and receipt["schema_version"] == 3
            and type(receipt["generation"]) is int and receipt["generation"] > 0
            and receipt["state"] == "complete" and sorted(order) == subject["members"]
            and receipt["workspace_version"] == identity["workspace_version"] == version
            and identity["source_commit"] == subject["source_commit"]
            and identity["source_tree"] == subject["source_tree"]
            and identity["registry_id"] == "crates.io:https://crates.io", "invalid publication receipt")
    manifests = identity["manifest_digests"]
    require(sorted(k.split(":", 1)[0] for k in manifests) == subject["members"]
            and all(SHA256.fullmatch(d) for d in
                    (identity["plan_digest"], identity["options_digest"], *manifests.values())),
            "incomplete publication identity")
    require([c["name"] for c in receipt["crates"]] == order and
            all(c["version"] == version and c["registry_visible"] is True
                and c["dependency_closure"] is True and c["state"] in ("published", "already_present")
                for c in receipt["crates"]), "publication incomplete")
    # GitHub timestamps have whole seconds. The publisher emits fractional UTC seconds.
    observed = timestamp(inventory["generated_at"])
    require(started <= observed < timestamp(uploaded) + timedelta(seconds=1),
            "registry observation outside this attempt")
    require(all(started <= timestamp(c["updated_at"]) <= observed for c in receipt["crates"]),
            "stale crate observation")
    require(inventory["schema_version"] == "tokmd.publish_registry.v1"
            and inventory["workspace_version"] == version and inventory["status"] == "passed"
            and inventory["dependency_check_scope"] == "workspace_internal_publish_edges"
            and [c["name"] for c in inventory["crates"]] == order
            and all(c["version"] == version and c["state"] == "present" and c["error"] is None
                    and c["dependencies_resolvable"] is True for c in inventory["crates"]),
            "registry visibility or dependency closure incomplete")
    # Use the publisher's canonical digests, dependency order and state machine.
    # This exclusive mode never recovers or publishes a receipt.
    command("target/debug/xtask", "publish", "--verify-release-receipt", cwd=root,
            data=json.dumps(receipt).encode())


def collect(subject, digest, result, started, root=Path(".")):
    """Called before changing latest and again by consumers of the retained evidence."""
    release_id, assets = release_assets(subject)
    result.update(release_created=True, release_id=release_id, assets=assets, assets_complete=True)
    result["publisher"], publication = artifact(subject, "release-publish", PUBLICATION_FILES)
    verify_registry(subject, publication, started, result["publisher"]["created_at"], root)
    result["registry_complete"] = True
    result["consumer"], consumer = artifact(subject, "consumer-smoke-final", CONSUMER_FILES)
    expected = {k: subject[k] for k in ("source_commit", "repository", "tag", "run_id", "run_attempt")}
    expected.update(release_kind="stable", expected_version=subject["version"])
    require(re.fullmatch(r"sha256:[0-9a-f]{64}", digest), "missing verified container digest")
    verify_consumers(consumer[CONSUMER_SCHEMA + ".json"], expected, assets=assets, digest=digest)
    result.update(consumer_verified=True, container_digest=digest)


def verified_latest(subject, result):
    latest = api("releases/latest")
    require(latest["draft"] is False and latest["prerelease"] is False, "ineligible latest release")
    require(stable_version(latest["tag_name"]) <= stable_version(subject["tag"]),
            "latest must not move backwards")
    require(resolve_ref(subject["tag"]) == subject["source_commit"]
            and release_assets(subject) == (result["release_id"], result["assets"]),
            "release changed while checking evidence")
    if latest["tag_name"] != subject["tag"]:
        return False
    require(latest["id"] == result["release_id"], "wrong latest release id")
    return True


def finalize(result):
    env = os.environ
    tag, sha = env["GITHUB_REF_NAME"], env["GITHUB_SHA"]
    require(env["GITHUB_REPOSITORY"] == REPO and env["GITHUB_EVENT_NAME"] == "push"
            and env["GITHUB_REF"] == f"refs/tags/{tag}", "only a publication tag push can finalize")
    needs = read_json(env["NEEDS_RESULTS"])
    for job in ("publish-crates", "verify-container", "verify-action"):
        require(needs[job]["result"] == "success", f"{job} did not succeed")
    subject = source_identity(tag, sha, env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"])
    result.update(subject)
    started = verify_run(subject, complete=False)
    collect(subject, needs["verify-container"]["outputs"]["digest"], result, started)
    for key, job in (("publisher", "publish-crates"), ("consumer", "verify-action")):
        output = needs[job]["outputs"]
        require(str(result[key]["id"]) == output["artifact_id"]
                and result[key]["digest"] == "sha256:" + output["artifact_digest"].removeprefix("sha256:"),
                f"{key} upload does not match the producer")
    current = verified_latest(subject, result)
    require(verify_run(subject, complete=False) == started, "release attempt changed")
    if not current:
        command("gh", "release", "edit", tag, "--repo", REPO, "--latest")
        require(verified_latest(subject, result), "latest readback failed")
        require(verify_run(subject, complete=False) == started, "release attempt changed")
    result.update(latest=True, status="passed")


def main():
    result = dict(schema=FINAL_SCHEMA, status="failed", release_created=False, assets_complete=False,
                  registry_complete=False, consumer_verified=False, latest=False)
    try:
        finalize(result)
    except (OSError, ValueError, KeyError, TypeError, AttributeError, subprocess.SubprocessError,
            zipfile.BadZipFile) as error:
        result["reason"] = str(error)
        print(f"Stable finalization refused: {error}", file=sys.stderr)
    finally:
        Path(FINAL_SCHEMA + ".json").write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")
    return 0 if result["status"] == "passed" else 1


if __name__ == "__main__":
    sys.exit(main())
