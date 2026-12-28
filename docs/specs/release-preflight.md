# Spec: Terminal release preflight receipt

- Status: active
- Schema family: `tokmd.release_preflight.v2` (schema version `2`)
- Related ADRs: none
- Related proof scopes: `release_preflight`
- Tracking: issue #527

## Contract

The workflow verifies commit-object existence, exact checkout, base
ancestry and different endpoint trees. The Rust-owned `release-preflight` command validates the recorded
identity observation, requested/resolved equality, object-type fields, and
required command set, then writes one terminal decision receipt. A passed
identity requires distinct commit IDs. A failed identity can record a repeated
ID so the failure is visible in the archive. The reader cannot compare trees
from commit IDs alone. It does not independently query Git, execute release
commands, or publish any artifact.

The aggregate is `passed` only when every required command is `passed`.
Missing, failed, cancelled, unavailable, or not-run commands remain terminal
non-passing outcomes. Input validation reports all empty, unknown, and
duplicate command IDs together so a failed preflight gives operators one
complete repair list.

## Inputs

`cargo xtask release-preflight` consumes JSON with schema
`tokmd.release_preflight_input.v2`. The input records:

- an immutable lowercase 40- or 64-character commit-object `source_sha`;
- an immutable lowercase 40- or 64-character commit-object `affected_base_sha` that is
  an ancestor of the source with a different tree;
- the independently resolved source/base commit IDs and object types;
- a stable version or `X.Y.Z-rc.N` matching the requested release kind, without
  a `v` prefix or build metadata;
- `release_kind` (`rc` or `stable`); and
- command results for the required IDs:
  `identity_check`, `affected_plan`, `proof_plan`, `fmt_check`, `gate_check`, `version_consistency`,
  `publish_surface`, `doc_artifacts`, `docs_check`, `proof_policy`,
  `no_panic`, `workspace_tests`, `clippy`, `cargo_deny`, `publish_dry_run`,
  `browser_tests`, and `browser_wasm_archive`.

The existing `doc_artifacts` observation checks the documentation and renders
the [GitHub Release body](../changelog-workflow.md#preview-the-github-release-body)
for the same version. Both checks must succeed and `release-body.md` must be
nonempty. This preview is part of the preflight archive. It is excluded from
the public release assets. Historic receipts from earlier workflow revisions
do not establish this check.

## Outputs

The command writes `tokmd.release_preflight.v2`, containing the exact source
and affected-base identities, expected version, release kind, aggregate
status, deterministic artifact name, and required command observations. Every
log pointer is exactly `logs/<command-id>.log`; absolute, drive/UNC, and
dot-segment paths are rejected. Missing required results are
materialized as `not_run`, so an incomplete input cannot pass.

Before aggregation the workflow checks that each successful command has a
regular log file. Silent commands may have empty logs. The workspace test
log, `affected.json`, `proof-plan.json`, `proof-evidence.json` and
`release-body.md` must be nonempty. A directory or symbolic link cannot
stand in for a file. If a check fails, the workflow records the affected
command as `unavailable` in both `commands.jsonl` and `input.json`. It keeps
the duration and log path and identifies the missing evidence in the detail.
Failures, cancellations and other non-passing observations keep their status.
This checks local file availability. Release status independently verifies
the uploaded bytes against the selected source.

The receipt is evidence about the exact source/base identity and command
observations. It does not prove that a release was published, tagged, or
promoted.

## Compatibility

`.github/workflows/release-preflight.yml` owns command execution, log/artifact
collection, per-command bounds inside a 175-minute internal proof budget, exact-SHA checkout, and input
assembly. It invokes this aggregator and consumes its receipt for go/no-go
instead of reinterpreting raw logs. The workflow is reusable and manually
dispatchable, but is not a default PR lane. Existing consumer smoke receipts
remain authoritative for released-artifact consumer proof.

The workflow measures command and identity durations and the shared proof
budget with the runner's monotonic clock. A wall-clock adjustment cannot
extend the budget or turn a failed command into an invalid negative duration.

The workflow reserves time beneath its job ceiling for input synthesis,
aggregation, upload, and enforcement. An ordinary command failure or internal
proof-budget exhaustion therefore records a non-passing receipt and uploads its
logs. Manual workflow cancellation, runner loss, checkout failure, or a GitHub
service outage can prevent finalization; a missing receipt is unavailable and
never a pass.

The workflow records one terminal result for every required command and uploads
the input, logs, affected-plan output, and decision receipt with `always()`. A
missing input or receipt fails the workflow. Aggregation moves any prior
receipt outside the archive and fails that attempt. For a fresh receipt it
records both the command exit code and the SHA-256 of the bytes produced.
Enforcement requires successful input assembly, aggregation and upload, a
zero aggregator exit, and the same single passing v2 receipt bound to the
requested commits, version, release kind and artifact name. A normal failing
decision still uploads its receipt and logs. Release status separately
verifies the hosted artifact and reaggregates the archived input.
For a passing aggregate, [release status](release-status.md) also requires
workspace test output and reproduces the three planning files from the exact
commit range and source policy. Keep `affected.json`, `proof-plan.json` and
`proof-evidence.json` unchanged in the archive. Planning records no executed
coverage or mutation work.

The optional boolean `bypass_cache` defaults to false on dispatch and in
reusable calls. Set it to true to exercise the full proof without the Rust
build cache. Verify the cache step is skipped and the uploaded `cache.txt`
records both `rust_cache=skipped` and `bypass_requested=true`. A cache service
failure records its actual outcome with `bypass_requested=false`. Cache
availability never supplies a command result. The same locked workspace tests,
Clippy, dependency checks and terminal receipt are required in either case.

## Proof Requirements

- `python3 -m unittest scripts/release_preflight_test.py` exercises the
  workflow shell on Linux using Bash, GNU `timeout` and `jq`. It covers a
  backward clock adjustment, cache bypass, cache failure, version mismatch
  and exhausted proof budget. It also checks missing or empty evidence,
  directories, symbolic links, silent commands, prior or altered receipts,
  request identity, failed and cancelled steps, and skipped uploads.
- fixture tests cover complete pass, missing required command, failed versus
  unavailable precedence, mixed input validation, and invalid identity;
- `affected_plan` runs `cargo xtask affected` against the immutable base/head
  and requires zero unknown files, while `proof_plan` separately runs
  `cargo xtask proof --profile affected --plan` for that same identity;
- `cargo fmt-check` and `cargo test --locked -p xtask release_preflight` run against the
  exact committed source when Cargo is available;
- the hosted preflight workflow passes actionlint and records a terminal
  result, duration, and log path for every required command;
- the workflow checks out exact source/base SHAs, uploads evidence under
  `always()`, and fails closed when the receipt is missing or non-passing; and
- no release publication, tagging, alias promotion, or consumer-smoke
  duplication belongs to this contract.

## Open Questions

- Which RC/stable preparation workflow should become the first caller of the
  reusable preflight after this standalone manual lane is hosted-green.
