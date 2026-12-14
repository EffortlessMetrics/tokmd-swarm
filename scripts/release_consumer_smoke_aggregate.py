"""Build the fail-closed receipt for release consumer smoke jobs."""

from __future__ import annotations

import json
import os
import re
from pathlib import Path
from typing import Any

REQUIRED_SURFACES = (
    "release-assets",
    "binary-linux-amd64",
    "binary-linux-arm64",
    "binary-macos-amd64",
    "binary-macos-arm64",
    "binary-windows-amd64",
    "nix",
    "wasm",
    "action-binary",
    "action-container",
)

JOB_SURFACES = {
    "release-assets": ("release-assets",),
    "binary-smoke": (
        "binary-linux-amd64",
        "binary-linux-arm64",
        "binary-macos-amd64",
        "binary-macos-arm64",
        "binary-windows-amd64",
    ),
    "nix-smoke": ("nix",),
    "wasm-smoke": ("wasm",),
    "action-binary-smoke": ("action-binary",),
    "action-container-smoke": ("action-container",),
}


CONSUMER_SCHEMA = "tokmd.release_consumer_smoke.v2"
SHA256 = re.compile(r"[a-f0-9]{64}")


def unique_object(pairs):
    result = {}
    for name, value in pairs:
        if name in result:
            raise ValueError(f"duplicate JSON key {name}")
        result[name] = value
    return result


def asset_names(tag):
    return {
        "tokmd-linux-amd64", "tokmd-linux-arm64", "tokmd-macos-amd64",
        "tokmd-macos-arm64", "tokmd-windows-amd64.exe", "checksums.txt",
        "completions.tar.gz", "tokmd-wasm-bundle-size.txt",
        f"tokmd-wasm-{tag}.tar.gz", f"tokmd-wasm-{tag}.sha256",
    }


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def verify_consumers(receipt, subject, *, assets=None, digest=None):
    """Recheck the exact consumer evidence both before upload and at use."""
    tag = subject["tag"]
    version = subject["expected_version"]
    require(tag == "v" + version and subject["release_kind"] in ("stable", "rc")
            and ("-" in version) == (subject["release_kind"] == "rc"), "wrong release kind or version")
    require(re.fullmatch(r"[0-9a-f]{40}", subject["source_commit"])
            and all(re.fullmatch(r"[1-9][0-9]*", subject[key]) for key in ("run_id", "run_attempt")),
            "missing consumer source or run identity")
    require(receipt.get("schema") == CONSUMER_SCHEMA and receipt.get("overall") == "passed"
            and all(receipt.get(k) == v for k, v in subject.items()), "consumer aggregate identity or verdict")
    entries = receipt["entries"]
    require(isinstance(entries, list) and len(entries) == len(REQUIRED_SURFACES),
            "unexpected number of consumer receipts")
    by_surface = {}
    for entry in entries:
        key = entry["surface"] if entry["kind"] == "binary" else entry["kind"]
        require(key in REQUIRED_SURFACES and key not in by_surface, "duplicate or unknown consumer")
        require((entry["kind"] == "binary") == key.startswith("binary-")
                and (key.startswith("binary-") or ("surface" not in entry and "artifact" not in entry)),
                f"noncanonical {key} receipt")
        require(entry.get("schema") == CONSUMER_SCHEMA and entry.get("status") == "passed"
                and all(entry.get(k) == v for k, v in subject.items()), f"invalid {key} receipt")
        by_surface[key] = entry
    inventory = by_surface["release-assets"]
    observed = inventory["assets"]
    require(inventory["checksums"] == inventory["attestations"] == "passed"
            and isinstance(observed, dict) and set(observed) == asset_names(tag)
            and all(SHA256.fullmatch(value) for value in observed.values())
            and (assets is None or observed == assets), "release assets or provenance changed")
    for key, entry in by_surface.items():
        if key.startswith("binary-"):
            artifact = "tokmd-" + key.removeprefix("binary-")
            if key == "binary-windows-amd64":
                artifact += ".exe"
            require(entry["kind"] == "binary" and entry["artifact"] == artifact
                    and entry["observed_version"] == "tokmd " + version
                    and entry["sha256"] == observed[artifact], f"wrong {key} binary")
        if key.startswith("action-"):
            require(entry["observed_version"] == version
                    and entry["packet_status"] in ("complete", "partial"), f"wrong {key} packet")
    require(by_surface["action-binary"]["sha256"] == observed["tokmd-linux-amd64"],
            "wrong Action download")
    require(by_surface["wasm"]["sha256"] == observed[f"tokmd-wasm-{tag}.tar.gz"],
            "wrong WASM bundle")
    image = by_surface["action-container"]["digest"]
    require(re.fullmatch(r"sha256:[0-9a-f]{64}", image) and (digest is None or digest == image),
            "wrong container digest")
    require(by_surface["nix"]["observed_version"] == "tokmd " + version, "wrong Nix version")


def aggregate_entries(
    receipts: list[dict[str, Any]],
    job_results: dict[str, dict[str, str]],
    release_kind: str,
    allowed_not_supported: set[str] | None = None,
) -> dict[str, Any]:
    entries: dict[str, dict[str, Any]] = {}
    for index, entry in enumerate(receipts):
        # Valid JSON is not necessarily a receipt object. Preserve a failed
        # observation instead of aborting aggregate generation on .get().
        if isinstance(entry, dict):
            kind = entry.get("kind")
            key = entry.get("surface") if kind == "binary" else entry.get("artifact") or kind
        else:
            key = None
        if not isinstance(key, str) or not key:
            key = f"invalid-receipt-{index}"
            entry = {
                "schema": "tokmd.release_consumer_smoke.v2",
                "kind": "invalid-receipt",
                "status": "failed",
                "reason": "receipt must be an object with a canonical string surface key",
            }
        if key in entries:
            # A duplicate cannot select its own winning verdict by filesystem
            # enumeration order, even when the last receipt reports success.
            entries[key] = {
                "schema": "tokmd.release_consumer_smoke.v2",
                "kind": key,
                "status": "failed",
                "reason": f"multiple receipts claim surface {key}",
            }
        else:
            entries[key] = dict(entry)

    for job, surfaces in JOB_SURFACES.items():
        result = job_results.get(job) if isinstance(job_results, dict) else None
        if isinstance(result, dict) and result.get("result") == "success":
            continue
        for surface in surfaces:
            # Uploads can survive a later job failure or cancellation. A passed
            # receipt alone cannot overrule the producer's terminal outcome.
            entry = entries.get(surface, {
                "schema": "tokmd.release_consumer_smoke.v2",
                "kind": surface,
            })
            entry["status"] = "failed"
            entry["reason"] = f"{job} did not complete successfully"
            entries[surface] = entry

    for surface in REQUIRED_SURFACES:
        if surface not in entries:
            entries[surface] = {
                "schema": "tokmd.release_consumer_smoke.v2",
                "kind": surface,
                "status": "failed",
                "reason": "required surface did not produce a receipt",
            }

    permitted = allowed_not_supported or set()
    statuses = []
    for key, entry in entries.items():
        status = entry.get("status", "failed")
        if status == "not_supported" and release_kind == "rc" and key in permitted:
            continue
        statuses.append(status)

    overall = "passed" if statuses and all(status == "passed" for status in statuses) else "failed"
    return {"overall": overall, "entries": entries}


def main() -> None:
    receipts: list[dict[str, Any]] = []
    for path in sorted(Path("receipts").rglob("*.json")):
        try:
            receipts.append(json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=unique_object))
        except (OSError, ValueError) as error:
            receipts.append(
                {
                    "kind": "invalid-receipt",
                    "status": "failed",
                    "reason": f"could not parse {path.name}: {error}",
                }
            )

    result = aggregate_entries(
        receipts,
        json.loads(os.environ.get("NEEDS_RESULTS", "{}")),
        os.environ.get("RELEASE_KIND", "stable"),
        set(filter(None, os.environ.get("ALLOWED_NOT_SUPPORTED", "").split(","))),
    )
    entries = result["entries"]
    subject = {
        "source_commit": os.environ.get("TAG_SHA", ""),
        "run_id": os.environ.get("GITHUB_RUN_ID", ""),
        "run_attempt": os.environ.get("GITHUB_RUN_ATTEMPT", ""),
        "repository": os.environ["RELEASE_REPOSITORY"],
        "tag": os.environ["TAG"],
        "expected_version": os.environ["EXPECTED_VERSION"],
        "release_kind": os.environ["RELEASE_KIND"],
    }
    receipt = {
        "schema": CONSUMER_SCHEMA,
        **subject,
        "overall": result["overall"],
        "entries": [entries[key] for key in sorted(entries)],
    }
    if result["overall"] == "passed":
        try:
            digest = os.environ.get("EXPECTED_DIGEST")
            if os.environ.get("GITHUB_EVENT_NAME") == "push":
                require(digest, "release run missing its verified digest")
            verify_consumers(receipt, subject, digest=digest or None)
            require(os.environ.get("DOWNLOAD_RESULT") == "success", "receipt download failed")
        except (KeyError, ValueError, TypeError, AttributeError) as error:
            receipt["overall"] = result["overall"] = "failed"
            receipt["reason"] = str(error)
    Path("tokmd.release_consumer_smoke.v2.json").write_text(
        json.dumps(receipt, indent=2) + "\n", encoding="utf-8"
    )
    with Path("release-consumer-smoke.md").open("w", encoding="utf-8") as output:
        output.write(f"# Release consumer smoke: {os.environ['TAG']}\n\n")
        output.write(f"Overall: `{result['overall']}`\n\n")
        output.write("| Surface | Status |\n| --- | --- |\n")
        for key in sorted(entries):
            output.write(f"| `{key}` | `{entries[key].get('status', 'failed')}` |\n")


if __name__ == "__main__":
    main()
