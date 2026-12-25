"""Build the fail-closed receipt for release consumer smoke jobs."""

from __future__ import annotations

import json
import os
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

AGGREGATE_FILE = "tokmd.release_consumer_smoke.v1.json"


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
                "schema": "tokmd.release_consumer_smoke.v1",
                "kind": "invalid-receipt",
                "status": "failed",
                "reason": "receipt must be an object with a canonical string surface key",
            }
        if key in entries:
            # A duplicate cannot select its own winning verdict by filesystem
            # enumeration order, even when the last receipt reports success.
            entries[key] = {
                "schema": "tokmd.release_consumer_smoke.v1",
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
                "schema": "tokmd.release_consumer_smoke.v1",
                "kind": surface,
            })
            entry["status"] = "failed"
            entry["reason"] = f"{job} did not complete successfully"
            entries[surface] = entry

    for surface in REQUIRED_SURFACES:
        if surface not in entries:
            entries[surface] = {
                "schema": "tokmd.release_consumer_smoke.v1",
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
    identity = {
        "schema": "tokmd.release_consumer_smoke.v1",
        "repository": os.environ["RELEASE_REPOSITORY"],
        "tag": os.environ["TAG"],
        "expected_version": os.environ["EXPECTED_VERSION"],
        "release_kind": os.environ["RELEASE_KIND"],
    }
    receipts: list[dict[str, Any]] = []
    for path in Path("receipts").glob("*.json"):
        try:
            entry = json.loads(path.read_text(encoding="utf-8"))
            # A rerun downloads every consumer-smoke-* artifact of the workflow
            # run, including the aggregate an earlier attempt uploaded. That is
            # this script's own output, not surface evidence. Anything else
            # under the same name is still judged, and fails, as a receipt.
            if (
                path.name == AGGREGATE_FILE
                and isinstance(entry, dict)
                and entry.keys() == {*identity, "overall", "entries"}
                and all(entry[key] == value for key, value in identity.items())
            ):
                continue
            receipts.append(entry)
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
    receipt = {
        **identity,
        "overall": result["overall"],
        "entries": [entries[key] for key in sorted(entries)],
    }
    Path(AGGREGATE_FILE).write_text(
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
