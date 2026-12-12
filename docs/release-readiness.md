# Release Readiness

Use this guide to produce pre-release evidence before any release mutation.
The full operation and recovery checklist lives in
[`docs/releases/release-checklist.md`](releases/release-checklist.md).

This path composes existing `xtask` checks. It does not publish crates, create
tags, create GitHub Releases, move release aliases, push images, or approve a
release.

## Current stable baseline

The `1.15.0` release is complete. Its authoritative evidence is recorded in
the [incident closeout](releases/1.15.0-incident.md), [registry inventory](releases/1.15.0-registry-inventory.json),
and [history audit](releases/1.15.0-history-audit.md). The stable release
consumer matrix, exact container digest, Action aliases, and all expected
crates are recorded in the [1.15 ledger](releases/1.15-ledger.md).

The two local commands below timed out under Windows Cargo contention during
the 1.15.0 campaign and remain explicitly `not_proven_locally`; hosted release
and consumer workflows are the release evidence for that boundary:

```text
cargo test --workspace --all-features
cargo xtask publish --dry-run
```

Do not reopen 1.15.0 artifact recovery because of that bounded local gap. The
next release must close it with a terminal, adequately budgeted result.

## Release controls for 1.16.0

The [maintainer selected 1.16.0](https://github.com/EffortlessMetrics/tokmd-swarm/issues/523).
[Source admission](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670) records the reviewed commits and freeze decision.
[Release operations](https://github.com/EffortlessMetrics/tokmd-swarm/issues/535) governs publication. The [current roadmap](../ROADMAP.md#current-roadmap-status)
tracks the separate development work.

The reliability controls cover the following steps.

- create a draft or non-latest stable GitHub Release before registry work;
- inventory crates.io before mutation and persist one receipt per crate;
- resume only exact missing versions and wait for registry visibility;
- finalize the Release object and make it latest only after registry and exact
  consumer proof pass;
- promote GHCR and Action aliases through the protected, globally serialized,
  forward-only workflow;
- inspect the original tag during recovery and preserve its committed manifests.

### Receipt-backed publication resume

The stable tag job builds the locked Rust publisher before making a registry
credential available. It verifies the checked-out commit and records the
version and dependency order from `xtask publish --plan --json`. The same
operator checks `--expected-plan` against the resolved version and order
before a new publish or resume. It inventories the plan and checkpoints
each crate in a `tokmd.publish_receipt.v3`
file. Only the live Cargo publish command needs the token. Package checks, tests,
Git and registry reads run with both crates.io token variables removed. The job
has read-only repository access. RC tags skip this job.

For an authorized retry, rerun **all jobs** in the original stable tag workflow.
This refreshes consumer and publisher evidence for the same attempt. Each attempt
that reached the publisher uploads `release-publish-<commit>-<attempt>`
for 30 days, including partial results on ordinary failures. Attempts that
skipped publication keep separate `release-diagnostics-<commit>-<attempt>`
artifacts so they cannot hide a previous checkpoint. Check `workflow-identity.json`, the Rust receipt
and the separate `registry-inventory.json`. A successful command without fresh
evidence fails the job. The newest applicable artifact must match this run,
attempt, repository, tag and commit. Missing, malformed, expired or ambiguous
recovery evidence blocks publication. An attempt with no artifact can be
skipped only if the earlier job record shows publication never ran. Runner
loss can leave the result unknown. Preserve all evidence and reconcile the
registry before any further decision.

### Stable finalization

Retries preserve the existing non-draft Release and assets. Incomplete or
conflicting assets require separate investigation. Never recreate the tag.
The tag workflow only sets latest after checking the exact publication
checkpoint, complete non-yanked registry inventory and all ten consumer
observations against the same release, source, run and attempt. The finalizer
downloads `release-publish-<commit>-<attempt>` and
`consumer-smoke-final-<commit>-<attempt>` from that run, checks their hashes
and compares the observed downloads with the live Release asset digests.
The Action smoke must download a new binary on an isolated runner. It refuses
a preinstalled executable. The release's verified image digest lets the tag
workflow test its new version before the public container support list changes.

Inspect `release-finalization-<commit>-<attempt>` and the five states in the
[receipt contract](SCHEMA.md#stable-release-evidence). A failed download,
missing result or interrupted upload is a stop. Reconcile the Release and
registry before retrying. The gate checks every observation again on retry
and leaves an already verified latest release unchanged. RC releases cannot
enter this job.

For read-only diagnosis, dispatch **Inspect stable crate recovery** from
publication main with the original tag and its expected commit. It runs
the current inventory reader against the unmodified historical workspace.
The recovery artifact records the requested inputs in `request.json` even
if checkout or metadata fails. Only a matching source and version produce
`identity.txt`. Inspect `observation.txt` for the last phase and exit code.
A failed observation may leave partial registry data. A request or verified
identity alone says nothing about which crates are available. A successful
observation requires one complete registry inventory in the operator's
dependency order, including the expected versions and internal dependencies.

The local equivalents below perform real uploads and require separate release
authorization. Use only the second command when recovering the same plan.

```bash
cargo --locked xtask publish --receipt target/publishing/publish-receipt.json --bootstrap tokmd-types,tokmd-envelope --yes
cargo --locked xtask publish --resume --receipt target/publishing/publish-receipt.json --bootstrap tokmd-types,tokmd-envelope --yes
```

The resume invocation must repeat the exact original `--crates`, `--exclude`,
and `--bootstrap` selections (including explicit omissions). These options are
part of the receipt-bound plan and security identity; disagreement fails closed.

Inside the worktree, the receipt must remain under ignored `target/` so its
receipt, lock, and recovery snapshots cannot make the committed-source check
dirty. A path outside the worktree is also accepted. The exclusive `.lock` is
held for the live run; never remove it until the owning publisher is proven
stopped. Parent directories are created automatically. Paths containing `..`
are rejected, and containment is checked through existing symlink, junction,
and case aliases so a nominal `target/` path cannot escape into tracked state.
Name a file below `target/`. Naming the receipt `target` itself would put its
lock beside the ignored directory. A link from `target/` to external storage
is supported. A directory, a link into a tracked directory or a dangling link
is rejected before the lock is created.

The lock and recovery snapshots use the receipt's native path. If that path
cannot be shown as UTF-8, reuse the original `--receipt` argument and options
with `--resume`. A displayed replacement character can name a different file.

Development-only bootstrap cycles are opt-in and plan-bound. For the two
known bootstrap crates, an intentional release may pass
`--bootstrap tokmd-types,tokmd-envelope`; this maps only those selected crates
to Cargo's `--no-verify` publish mode. Ordinary crates retain Cargo
verification, and an unknown or out-of-plan bootstrap name is rejected.

The per-crate `bootstrap` field records whether the current publisher
invocation requested Cargo's `--no-verify`, including when Cargo reports
`already_present` or the attempt fails. It is an audit of the invocation
decision, not proof that an upload succeeded; receipt state and registry
visibility carry those outcomes. Earlier unmerged receipt schemas are rejected
because they do not bind immutable source identity.

`--resume` repeats live inventory for every planned crate; persisted visibility
is never skip authority by itself. Present non-yanked versions are reconciled
without upload. For a successful crates.io lookup, the package ID, name and
version rows must identify the requested crate. Each version must appear
once. The rows must agree with the reported count, version IDs, default
version and overall yank status when supplied. An empty, malformed or
inconsistent catalog gives `unavailable`. Recheck the inventory before
resuming. Such a response establishes neither presence nor absence.

Yanked, unavailable, changed-source, changed-tree, changed-plan,
changed-manifest, changed-registry, and changed-bootstrap evidence fails closed.
Receipt-backed publication rejects `--skip-checks`, `--skip-git-check`, `--from`,
and `--tag`. Before the first upload, preflight checks the package file list for every
planned crate and verifies that each normal, build, or otherwise
publish-relevant workspace dependency is in the same plan with a version
requirement matching the planned package version. A successful preflight records
`dependency_closure: true` for every planned crate. After a non-dry-run upload,
the publisher performs bounded crates.io visibility observations and records
`registry_visible`. Retry the visibility observation when a previously seen
version disappears or an upload has an uncertain outcome. A transport error
or an unrecognized Cargo failure stops a receipt-backed upload immediately.
The crate stays `in_progress` until a fresh inventory reconciles the attempt.
Known dependency propagation delays and rate limits retain bounded retries.
Repeated absence cannot license another upload. The optional `blocked_from` field distinguishes
those cases from a temporary outage before any upload. A yanked version blocks
release completion.
`dependency_closure` remains null until the package/closure proof records that
fact. Inventory is paced between crates, and live mutation explicitly passes
`--registry crates-io`; any package that excludes that registry fails before
publication. Local runs write only the recovery file. The stable workflow
retains a copy, but the publisher does not authenticate the separate preflight
receipt from
`.github/workflows/release-preflight.yml`; that distinct passed exact-source
evidence remains a prerequisite operator gate, not publication authorization.
Receipt completion does not prove a tag, GitHub Release, assets, latest state,
consumer installation, Action alias, or GHCR alias.

These controls are process and release-surface work. They do not authorize a
new product feature, schema change, dependency wave, or alias movement by
themselves.

## Evidence readiness is not publication readiness

Keep the release states separate:

| State | Evidence |
| --- | --- |
| Source prepared | Version and release metadata are aligned on committed source. |
| Source reviewed | Fresh exact-head independent agentic review has no unresolved actionable findings and required CI is green. |
| Publication imported | The two-parent publication merge exists and the repositories are graph-aligned. |
| Candidate verified | The unchanged aligned source passed pre-tag candidate proof. |
| Tag only | A Git tag exists; no GitHub Release object is proven. |
| Release created | The GitHub Release object exists with the intended prerelease/latest state. |
| Assets complete | Required assets, checksums, and attestations are retrievable. |
| Consumer verified | Exact downloaded artifacts passed the consumer-smoke workflow. |
| Stable promoted | Stable crates and mutable aliases moved only after exact proof. |
| Closeout complete | Ledger, readiness, changelog, planning docs, and graph alignment are final. |

A green build is not consumer proof. A tag is not a GitHub Release. A queued
job, timeout, missing receipt, or unavailable required surface is not a pass.

## Run first

[Check the four recorded inputs](#check-the-four-inputs) on the committed
source. Keep those values for both the local plan and the hosted run.

Check version alignment:

```bash
cargo xtask version-consistency
```

Check the package surface against committed source:

```bash
cargo xtask publish-surface --json --verify-publish
```

Check docs and proof-policy control surfaces:

```bash
cargo xtask doc-artifacts --check
cargo xtask docs --check
cargo xtask proof-policy --check
```

Check the strict panic-family policy:

```bash
cargo xtask check-no-panic-family --strict
```

If release metadata, workflow files, package manifests, `CHANGELOG.md`, or
publishing docs changed, plan affected proof:

```bash
cargo xtask affected \
  --base "$AFFECTED_BASE_SHA" \
  --head "$SOURCE_SHA" \
  --json-output target/proof/affected-release.json

cargo xtask proof \
  --profile affected \
  --base "$AFFECTED_BASE_SHA" \
  --head "$SOURCE_SHA" \
  --plan \
  --plan-json target/proof/proof-plan-release.json \
  --evidence-json target/proof/proof-evidence-release.json
```

The affected planner must report zero unknown files.

## Required release-prep proof

A release-preparation PR normally requires terminal results for:

```bash
cargo fmt-check
cargo gate-check
cargo xtask version-consistency
cargo xtask publish-surface --json --verify-publish
cargo xtask doc-artifacts --check
cargo xtask docs --check
cargo xtask proof-policy --check
cargo xtask check-no-panic-family --strict
cargo test --locked --workspace --all-features
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo deny --locked --all-features check
cargo xtask publish --dry-run
npm --prefix web/runner test
npm --prefix web/runner run build:wasm:archive-zip
```

`publish-surface --verify-publish` and `publish --dry-run` require a clean,
committed tree. A dirty-tree refusal is a pre-commit limitation, not the
authoritative release result. Commit the bounded preparation slice and rerun.

On Windows, prefer repo-native commands such as `cargo fmt-check` over raw
`cargo fmt --all`; the workspace can exceed formatter argv limits.

A local timeout is `not_run`, not `failed` and not `passed`. Obtain a terminal
hosted or adequately budgeted result before release acceptance.

## Hosted terminal preflight

### Check the four inputs

Use the exact values recorded by the [release operator](https://github.com/EffortlessMetrics/tokmd-swarm/issues/535).
In a clean full checkout, set `SOURCE_SHA` to the reviewed source commit and
`AFFECTED_BASE_SHA` to the start of the reviewed range. Set `EXPECTED_VERSION`
without the leading `v` and `RELEASE_KIND` to `stable` or `rc`. Keep the same
Bash session for the following commands.

After landing, `git merge-base origin/main HEAD` can select the source itself.
That produces a successful plan with zero changed files. For the public
import use the recorded prior public main and verify the two parents
[below](#public-import-preflight).

```bash
set -euo pipefail
: "${SOURCE_SHA:?}" "${AFFECTED_BASE_SHA:?}" "${EXPECTED_VERSION:?}" "${RELEASE_KIND:?}"
export GIT_NO_REPLACE_OBJECTS=1
changes=$(git status --porcelain)
test -z "$changes"
test "$(git rev-parse --is-shallow-repository)" = false
test "$(git rev-parse HEAD)" = "$SOURCE_SHA"
test "$(git rev-parse --verify --end-of-options "$AFFECTED_BASE_SHA^{commit}")" = "$AFFECTED_BASE_SHA"
git merge-base --is-ancestor "$AFFECTED_BASE_SHA" "$SOURCE_SHA"
base_tree=$(git rev-parse "$AFFECTED_BASE_SHA^{tree}")
source_tree=$(git rev-parse "$SOURCE_SHA^{tree}")
test "$source_tree" != "$base_tree"
version=$(cargo metadata --locked --format-version 1 | jq -er '
  .workspace_members as $ids | .packages[]
  | select(.name == "tokmd" and (.id as $id | $ids | index($id) != null)) | .version')
test "$version" = "$EXPECTED_VERSION"
[[ "$RELEASE_KIND:$version" =~ ^stable:[0-9]+\.[0-9]+\.[0-9]+$ ||
   "$RELEASE_KIND:$version" =~ ^rc:[0-9]+\.[0-9]+\.[0-9]+-rc\.[0-9]+$ ]]
```

### Dispatch the preparation check

With an approved preparation run, use the workflow on swarm `main`.
For the aligned public import use the [public dispatch](#public-import-preflight)
instead. PowerShell users can assign the four reviewed values with
`$env:NAME = ...` and pass `$env:NAME` to `gh`.

```bash
DISPATCHED_AFTER="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

gh workflow run release-preflight.yml \
  --repo EffortlessMetrics/tokmd-swarm \
  --ref main \
  -f source_sha="$SOURCE_SHA" \
  -f affected_base_sha="$AFFECTED_BASE_SHA" \
  -f expected_version="$EXPECTED_VERSION" \
  -f release_kind="$RELEASE_KIND"
```

Identify the new run by its dispatch branch (`main`), exact display
title and the pre-dispatch timestamp. Another branch can request the same
source and release kind. If more than 20 dispatches could fall in this
interval, check the full history before selecting a run.

```bash
RUN_TITLE="Release preflight $SOURCE_SHA ($RELEASE_KIND)"
export DISPATCHED_AFTER RUN_TITLE
RUN_ID=""
for attempt in {1..12}; do
  RUN_IDS="$(gh run list --repo EffortlessMetrics/tokmd-swarm \
    --workflow release-preflight.yml --event workflow_dispatch --branch main \
    --limit 20 --json databaseId,headBranch,displayTitle,createdAt \
    --jq '.[] | select(.headBranch == "main" and .displayTitle == env.RUN_TITLE
      and .createdAt >= env.DISPATCHED_AFTER) | .databaseId')"
  RUN_COUNT="$(printf '%s\n' "$RUN_IDS" | grep -cE '^[0-9]+$' || true)"
  if test "$RUN_COUNT" -gt 1; then
    echo "multiple matching preflight runs found; inspect Actions without guessing" >&2
    exit 1
  fi
  if test "$RUN_COUNT" -eq 1; then RUN_ID="$RUN_IDS"; break; fi
  sleep 5
done
if test -z "$RUN_ID"; then
  echo "no matching preflight run appeared before the polling deadline" >&2
  exit 1
fi
```

### Retain the preparation evidence

Use a fresh download directory even when a run fails. Keep the run's
exit status so that a successful download alone cannot pass the check.

```bash
set -euo pipefail
watch_status=0
gh run watch "$RUN_ID" --repo EffortlessMetrics/tokmd-swarm --exit-status || watch_status=$?
download=$(mktemp -d)
gh run download "$RUN_ID" --repo EffortlessMetrics/tokmd-swarm --name "release-preflight-$SOURCE_SHA" --dir "$download"
printf 'Preflight evidence in %s\n' "$download"
test "$watch_status" -eq 0
```

Read `receipt.json` first, then `identity.txt`, `commands.jsonl`, `affected.json`, and the log
named by each non-passing observation. Acceptance requires the expected schema,
all requested/resolved identities and object types to match, `overall=passed`,
every canonical command exactly once with status, duration, and artifact-relative
log, zero affected unknown files, and terminal workflow success. A missing
artifact, receipt, or command—or `failed`, `cancelled`, `unavailable`,
`not_run`, or timeout—is a stop. Retry with a new dispatch using the same
immutable inputs; never edit or reinterpret the prior receipt.

### Verify a pre-tag component on protected main

A preparation branch can prove its own commands. For pre-tag acceptance,
the dispatch commit, protected `main` and your clean checkout must all be
`SOURCE_SHA`. The expected tag must be absent locally. Keep the downloaded
evidence for diagnosis. Set `PREFLIGHT_REPO` to the repository used for
the dispatch. Keep its `RUN_ID` and record `RUN_ATTEMPT`, `JOB_ID`,
`ARTIFACT_ID` and `ARTIFACT_DIGEST` from that attempt. Use the upload
step's `sha256:` digest with 64 lowercase hex digits.

Build a fresh [manifest](specs/release-status.md#live-preflight-manifest)
from those values. The verifier checks the service records, downloads the
archive independently and compares the release text to your source.

```bash
set -euo pipefail
: "${RUN_ID:?}" "${RUN_ATTEMPT:?}" "${JOB_ID:?}" "${ARTIFACT_ID:?}" "${ARTIFACT_DIGEST:?}"
status_dir=$(mktemp -d)
jq -n --arg repo "$PREFLIGHT_REPO" --arg tag "v$EXPECTED_VERSION" \
  --arg source "$SOURCE_SHA" --arg base "$AFFECTED_BASE_SHA" --arg kind "$RELEASE_KIND" \
  --argjson run "$RUN_ID" --argjson attempt "$RUN_ATTEMPT" --argjson job "$JOB_ID" \
  --argjson artifact "$ARTIFACT_ID" --arg digest "$ARTIFACT_DIGEST" '
  {repository: $repo, tag: $tag, source_sha: $source, affected_base_sha: $base,
   release_kind: $kind, run_id: $run, run_attempt: $attempt, job_id: $job,
   artifact_id: $artifact, artifact_digest: $digest}' >"$status_dir/input.json"
cargo --locked xtask release-status --tag "v$EXPECTED_VERSION" \
  --preflight-source "$SOURCE_SHA" --preflight-manifest "$status_dir/input.json" \
  --json "$status_dir/status.json"
printf 'Pre-tag status in %s\n' "$status_dir/status.json"
jq -e --arg source "$SOURCE_SHA" --arg tag "v$EXPECTED_VERSION" '
  .schema == "tokmd.release_status.v2" and .tag == $tag and
  .preflight.state == "passed" and .preflight_source_sha == $source and
  .git_tag.state == "missing" and .source.state == "missing" and
  .complete == false' "$status_dir/status.json"
```

The inspection can exit zero while reporting `unavailable`. Require the
JSON check to pass. At this stage the release is still incomplete.

A passed preflight proves only the recorded source-side checks. It does not
publish crates, create or verify a tag or GitHub Release, prove downloadable
assets or registry visibility, run exact released-artifact consumer smoke, or
authorize GHCR/Action alias promotion. Continue the publication, candidate,
release-object, registry, consumer, and alias gates separately.

### Public import preflight

For stable, after the history-preserving publication merge and alignment,
prove the exact public import on protected `EffortlessMetrics/tokmd:main`.
Start in the clean aligned checkout. Confirm that the first parent is the
recorded prior public main, the second parent is the reviewed swarm head,
and the import tree equals that second parent's tree. The preparation
preflight above remains evidence for its original source only.
[Check the four inputs](#check-the-four-inputs) with this public source and
its prior public main. Set `REVIEWED_SWARM_SHA` to the exact reviewed
second parent. Run these commands in the same Bash session.

```bash
set -euo pipefail
test "$RELEASE_KIND" = stable
test "$(git rev-parse HEAD)" = "$SOURCE_SHA"
test "$(git log -1 --format=%P HEAD)" = "$AFFECTED_BASE_SHA ${REVIEWED_SWARM_SHA:?}"
git merge-base --is-ancestor "$AFFECTED_BASE_SHA" "$REVIEWED_SWARM_SHA"
import_tree=$(git rev-parse HEAD^{tree})
reviewed_tree=$(git rev-parse "$REVIEWED_SWARM_SHA^{tree}")
test "$import_tree" = "$reviewed_tree"
```

After these checks pass, start the public run and record its new `RUN_ID`.

```bash
DISPATCHED_AFTER="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
gh workflow run release-preflight.yml \
  --repo EffortlessMetrics/tokmd \
  --ref main \
  -f source_sha="$SOURCE_SHA" \
  -f affected_base_sha="$AFFECTED_BASE_SHA" \
  -f expected_version="$EXPECTED_VERSION" \
  -f release_kind=stable
```

Find the unique public dispatch by its title, time and head SHA. Wait for
terminal success and set `RUN_ID` to its ID. Check its
terminal receipt and [verify the pre-tag component](#verify-a-pre-tag-component-on-protected-main)
with `PREFLIGHT_REPO=EffortlessMetrics/tokmd`. Retain its exact IDs and SHA-256 digest for
[stable component readback](specs/release-status.md#stable-component-readback).
Keep this evidence and the candidate proof together. Both must finish
before the original tag push, even on a later release retry. Dispatching
preflight gives no authority to create a tag or publish.

## Open first

1. `version-consistency` output.
2. `publish-surface --json --verify-publish` output.
3. `doc-artifacts --check`, `docs --check`, and `proof-policy --check` output.
4. `check-no-panic-family --strict` output.
5. `target/proof/affected-release.json`.
6. `target/proof/proof-plan-release.json`.
7. `target/proof/proof-evidence-release.json`.
8. The exact-head independent agentic review evidence.
9. The final required-CI aggregate for that same SHA.

If CI or a maintainer script saves the first two outputs, use:

```text
target/publishing/publish-surface.json
target/publishing/version-consistency.txt
```

## What each check means

| Check | Means | Does not mean |
| --- | --- | --- |
| `version-consistency` | Workspace, package, binding, Action, and release metadata versions are aligned. | Package closure is valid or artifacts were uploaded. |
| `publish-surface --json --verify-publish` | Package taxonomy, non-dev publish closure, and package-list checks are valid for the committed workspace state. | Crates were published, crates.io has the version, or release mutation is approved. |
| `publish --dry-run` | The release publisher can package and order the full publish surface without mutating crates.io. | Publication succeeded or can be resumed without classifying prior partial state. |
| `doc-artifacts --check` | Required documentation-control artifacts are present and wired into policy. | The docs are complete, current, or release-approved. |
| `docs --check` | Generated and checked documentation surfaces are current for this workspace state. | The release note is sufficient or user adoption has been proven. |
| `proof-policy --check` | Proof policy parses and preserves its configured gate/upload behavior. | Proof was promoted or Codecov upload is enabled. |
| `affected` | Changed files route to proof scopes and unknown files are explicit. | Proof commands ran. |
| `proof --profile affected --plan` | Required and advisory proof commands were selected for the changed surface. | Planned proof passed. |
| `check-no-panic-family --strict` | Current panic-family findings match the governed policy. | Runtime behavior or release artifacts are consumer-proven. |
| Exact-head independent agentic review | The final SHA received a fresh review pass with actionable findings independently verified and conversations resolved. | A prior SHA remains valid after another push. |
| `Tokmd Rust Result` | The required repository aggregate passed for the exact head. | Release assets exist or work when downloaded. |

## Stop conditions

For a stable release, stop unless the [public import preflight](#public-import-preflight)
has a verified passing receipt for the two-parent import and its first parent.

Stop before release mutation when:

- `publish-surface` reports any violation;
- `version-consistency`, documentation, proof-policy, or strict panic-family
  checks fail;
- affected planning reports unknown release or publishing files;
- required proof selected by the affected plan has not run or is failing;
- full workspace tests, Clippy, cargo-deny, or publish dry-run lack a terminal
  required result;
- the final exact-head independent agentic review is missing or has unresolved actionable findings;
- the required CI aggregate is queued, in progress, cancelled, or failing;
- the publication import has not produced a two-parent merge commit;
- repository graph alignment is not `publication_ahead=0` and
  `swarm_ahead=0`;
- the final-source candidate proof has not passed against the exact commit to
  be tagged;
- tag, GitHub Release, publish, alias, or image mutation was not explicitly
  authorized.

## Release-preparation sequence

For an ordinary release-prep PR:

1. Change version and release metadata in `tokmd-swarm`.
2. Run the checks above against committed source.
3. Run a fresh exact-head independent agentic review and required CI.
4. Freeze unrelated swarm merges.
5. Squash-merge the swarm PR.
6. Import the exact swarm tip into `tokmd` with a merge commit.
7. Assert two parents, fast-forward swarm, and prove graph `0/0`.
8. For stable, run and verify the [public import preflight](#public-import-preflight).
   Run the candidate workflow on that same aligned commit for every release.
9. Tag only that proven publication commit.
10. Verify the GitHub Release object and exact asset set separately.
11. Run the exact-artifact consumer-smoke workflow.
12. Let consumer evidence decide whether another RC is required.

The repository has one human maintainer. The review control is a fresh
exact-head independent agentic review pass plus required checks, with
actionable conversations resolved. A separate reviewer account, native
approval, CODEOWNERS approval, or review-status check is not a checked-in
repository-policy requirement. Until the Settings app reconciles live branch
protection, any stale live review-status context remains an external merge
blocker and must not be reported as satisfied by this source change.

## Release-object and consumer proof

After tagging, verify independently:

- the tag points at the intended source commit;
- the GitHub Release object exists;
- draft/prerelease/latest flags are correct;
- required assets exist exactly once;
- checksums cover every distributed asset;
- attestations are retrievable and verify;
- the exact GHCR tag resolves to the intended digest.

Use the tag workflow's call to `.github/workflows/release-consumer-smoke.yml`
as the authoritative check of the downloaded release assets. Only the
verified tag run supplies the new container digest. Manual dispatch is a
diagnostic for tags whose checked-in Action already supports that image.
It cannot replace the tag run or its finalization evidence.

For required surfaces, missing receipts, crashed jobs, `unavailable`, and
`not_run` fail closed. A consumer failure rejects the RC and requires the next
RC number after the defect is fixed and re-imported. Never move an existing RC
tag.

## Tag-only and partial-release recovery

When a tag exists but no GitHub Release object is proven:

1. classify the state as `tag_only`;
2. do not call it published;
3. do not move, delete, or recreate the tag automatically;
4. determine whether source, workflow, or artifact bytes must change;
5. if they must change, cut the next RC;
6. allow a same-tag metadata-only recovery only through an explicit maintainer
   decision and durable receipt.

A release object with missing assets is not complete. Do not move stable aliases
while any exact asset, crate, or consumer gate is failing.

## Post-release GHCR visibility

Pre-release checks above do not prove public GHCR visibility. After an
intentional release from `EffortlessMetrics/tokmd`:

1. read the hosted release workflow's unauthenticated manifest result;
2. run the exact anonymous pull/version/mounted-packet checks owned by the
   release policy;
3. update the release ledger with `verified-public`, `pending`, or
   `private-only` for `ghcr.io/effortlessmetrics/tokmd`;
4. do not claim public pullability without a pass receipt.

Publication GHCR is verified-public for the currently recorded stable surface.
Swarm workbench GHCR remains a workbench/experimental runtime, not a supported
end-user install path.

Setting package visibility is a maintainer-only action. Repository workflows
and docs own the evidence and claim boundary.

## Related documents

- [Canonical release checklist](releases/release-checklist.md)
- [Short release entry point](../RELEASE.md)
- [Swarm publication topology](ci/swarm-routing.md)
- [Publishing evidence](publishing-evidence.md)
- [Publish surface policy](publish-surface.md)
- [Publishing evidence tree](examples/publishing-evidence-tree.md)
- [Copy-ready workflows](workflows.md)
- [GitHub Action quickstart](action-quickstart.md)
- [1.15 release note](releases/1.15.md)
- [1.15 readiness report](releases/1.15-readiness.md)
- [1.15 release ledger](releases/1.15-ledger.md)
- [1.14 release ledger](releases/1.14-ledger.md)
- [1.14 release readiness report](releases/1.14-readiness.md)
