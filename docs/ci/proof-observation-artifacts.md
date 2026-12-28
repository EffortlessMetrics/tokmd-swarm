# Proof Observation Artifacts

This page inventories the proof-observation artifacts that exist today. It is a
decision-readiness guide, not a promotion decision.

The current proof-control mode remains advisory: fast proof-run observations,
scoped coverage executor observations, mutation evidence, and Codecov upload do
not become required gates unless maintainers intentionally change policy after
reviewing collected evidence.

## Reading Order

For a normal PR or maintainer review, start here:

1. `target/proof/affected.json`
2. `target/proof/proof-plan.json`
3. `target/proof/proof-evidence.json`
4. `target/proof-run/proof-run-summary.json`, when required proof was executed
5. `target/proof-run/proof-run-observation.json`, when required proof was
   converted into a compact observation
6. `target/proof/proof-executor-observation.json`, when advisory executor proof
   ran
7. `target/proof-observations/proof-executor-promotion-readiness.json`, when a
   maintainer is evaluating promotion readiness
8. `target/proof-observations/proof-observation-decision.json`, when multiple
   proof-observation receipts need one advisory decision surface
9. `target/proof-observations/proof-observation-decision-check.json`, before
   trusting the aggregate decision packet shape

The important distinction is planned versus executed evidence:

- `proof-plan.json` and `proof-evidence.json` describe selected or planned work.
- `proof-run-summary.json`, executor summaries with executed counts, and
  observation artifacts describe work that actually ran.
- Collection, readiness, and decision receipts summarize observations; they do
  not execute proof and do not make advisory evidence required.

## Artifact Inventory

| Artifact | Schema | Usual path | Writer | Decision use | Verification |
| --- | --- | --- | --- | --- | --- |
| `affected.json` | `tokmd.affected.v1` | `target/proof/affected.json` | `cargo xtask affected --json-output <path>` | Shows changed files, matched proof scopes, and unknown files before proof is planned. The changed files come from the selected Git `--base` / `--head` comparison, not uncommitted working-tree state. | Inspect unknown files; affected planning must report zero unknown files before scoped proof is trusted. Confirm `--head` already contains the intended diff before citing the receipt. |
| `proof-policy.json` | `tokmd.proof_policy.v1` | `target/proof/proof-policy.json` or `target/proof-observations/proof-policy.json` | `cargo xtask proof-policy --json-output <path>` | Captures checked proof policy, executor defaults, promotion thresholds, and Codecov/default-gate state. | `cargo xtask proof-policy --check`. |
| `proof-plan.json` | `tokmd.proof_plan.v1` | `target/proof/proof-plan.json` | `cargo xtask proof --profile affected --plan --plan-json <path>` | Shows required and advisory commands selected from affected scopes. | Re-run the same plan command against the same base/head. |
| `proof-evidence.json` | `tokmd.proof_evidence_plan.v1` | `target/proof/proof-evidence.json` | `cargo xtask proof --plan --evidence-json <path>` | Shows planned evidence families and status before execution. | Treat `planned` / `not_executed` as not passing proof. |
| `proof-plan.md` | markdown summary | `target/proof/proof-plan.md` | `cargo xtask proof --plan --summary-md <path>` | Gives a PR-comment-friendly summary of the selected proof plan. | Compare with `proof-plan.json` if counts or command text matter. |
| `proof-run-summary.json` | `tokmd.proof_run_summary.v1` | `target/proof-run/proof-run-summary.json` or `target/proof/proof-run-summary.json` | `cargo xtask proof --run-required --proof-run-summary <path>` | Shows required proof commands that actually executed under an explicit local or CI guard. | `cargo xtask proof-run-artifacts-check --proof-run-summary <path>`. |
| `proof-run-artifacts-check.json` | `tokmd.proof_run_artifacts_check.v1` | `target/proof-run/proof-run-artifacts-check.json` | `cargo xtask proof-run-artifacts-check --json-output <path>` | Verifies the required proof-run summary and records checked counts, guard reason, source path, and validation errors. | It verifies only `proof-run-summary.json`; it does not execute proof or promote advisory evidence. |
| `proof-run-observation.json` | `tokmd.proof_run_observation.v1` | `target/proof-run/proof-run-observation.json` | `cargo xtask proof-run-observation --proof-run-summary <path> --output <path>` | Compact required-proof observation for routine collection and cockpit import. | Verify the source `proof-run-summary.json` first; collection rejects failed or count-drifted observations. |
| `proof-run-observation-collection.json` | `tokmd.proof_run_observation_collection.v1` | `target/proof-run-observations/proof-run-observation-collection.json` | `cargo xtask proof-run-observations-summary ...` | Summarizes required proof-run observations by profile, scope, guard, and source-run window. | Use as trend evidence only; it is not a proof executor and not a gate. |
| `executor-summary.json` | `tokmd.proof_executor_summary.v1` | `target/proof/executor-summary.json` | `cargo xtask proof --executor-summary <path>` | Shows planner-selected non-required executor commands and execution/skipped status. | `cargo xtask proof-artifacts-check` for non-executed artifacts or `cargo xtask proof-execution-artifacts-check` for executed artifacts. |
| `executor-manifest.json` | `tokmd.proof_executor_manifest.v1` | `target/proof/executor-manifest.json` | `cargo xtask proof --executor-manifest <path>` | Provides stable executor command ids, policy guard state, and selection metadata. | Check summary/manifest consistency with the relevant proof artifact checker. |
| `proof-artifacts-check.json` | `tokmd.proof_artifacts_check.v1` | `target/proof/proof-artifacts-check.json` | `cargo xtask proof-artifacts-check --json-output <path>` | Verifies planned, non-executed executor summary/manifest consistency and records source paths, checked counts, guard reason, and validation errors. | It does not prove coverage artifacts exist and does not run advisory proof. |
| `proof-execution-artifacts-check.json` | `tokmd.proof_execution_artifacts_check.v1` | `target/proof/proof-execution-artifacts-check.json` | `cargo xtask proof-execution-artifacts-check --json-output <path>` | Verifies executed executor artifacts, including coverage artifact presence/shape where declared. | It does not promote scoped coverage, upload Codecov, or replace required proof. |
| `proof-executor-observation.json` | `tokmd.proof_executor_observation.v1` | `target/proof/proof-executor-observation.json` | `cargo xtask proof-execution-observation --executor-summary <path> --executor-manifest <path> --output <path>` | Compact observation of executed non-required executor evidence, currently scoped coverage. | Source summary and manifest must pass `proof-execution-artifacts-check`; collection rejects failed or count-drifted observations. |
| `proof-executor-observation-collection.json` | `tokmd.proof_executor_observation_collection.v1` | `target/proof-observations/proof-executor-observation-collection.json` | `cargo xtask proof-execution-observations-summary --observations-dir <dir> --output <path>` | Summarizes downloaded executor observations by family, scope, source-run window, and missing/unmatched artifacts. | Use with saved `runs.json`; it is collection evidence, not a gate. |
| `proof-executor-promotion-readiness.json` | `tokmd.proof_executor_promotion_readiness.v1` | `target/proof-observations/proof-executor-promotion-readiness.json` | `cargo xtask proof-execution-observations-summary --collector-runs-json <path> --promotion-readiness <path>` with the five checked minima below | Compares collected executor observations against policy-backed promotion thresholds. | Read as readiness evidence only; promotion still requires a maintainer decision and policy/workflow change. |
| `proof-observation-decision.json` | `tokmd.proof_observation_decision.v1` | `target/proof-observations/proof-observation-decision.json` | `cargo xtask proof-observation-status --json <path>` | Advisory aggregate over supplied proof artifacts: source artifacts, required/advisory proof counts, freshness, thresholds, criteria met/missing, and reproduction commands. | It does not execute proof, promote gates, upload Codecov, or replace the source artifact verifiers. |
| `proof-observation-decision-check.json` | `tokmd.proof_observation_decision_check.v1` | `target/proof-observations/proof-observation-decision-check.json` | `cargo xtask proof-observation-status-check --decision <path> --json <path>` | Verifies the advisory decision packet shape, policy guardrails, source artifact references, count consistency, criteria shape, and reproduction commands. | It verifies only the aggregate packet. Source artifacts still need their own verifiers before a promotion decision. |
| `coverage-receipt.json` | `tokmd.coverage_receipt.v1` | `target/coverage/coverage-receipt.json` | `cargo xtask coverage-receipt` | Inventories coverage artifacts and byte counts for coverage telemetry. | Pair with coverage workflow logs and executor observations; byte counts do not prove coverage quality. |
| `thresholds.env` | shell env | `target/proof-observations/thresholds.env` | `cargo xtask proof-observation-thresholds --proof-policy-json <path> --env-output <path>` | Resolves collector thresholds from checked policy plus optional manual overrides. | It is workflow glue, not evidence by itself. |
| `run-ids.txt` | text | `target/proof-observations/run-ids.txt` | `cargo xtask proof-observation-run-ids --runs-json <path> --output <path>` | Turns a saved GitHub run-list window into deterministic download ids for the collector. | Verify the source `runs.json`; external `gh run list` remains the GitHub Actions boundary. |
| artifact-check text/JSON outputs | verifier-specific | `target/proof/*check*` | `cargo xtask proof-artifacts-check`, `proof-execution-artifacts-check`, or `proof-run-artifacts-check` | Shows whether planned, executed, or required proof artifacts satisfy their local verifier contract. | Prefer the JSON receipt when it exists; text output is for human logs and summaries. |

## Decision-Ready Signals

These artifacts are immediately useful for a maintainer decision:

- `proof-policy.json`, because it records whether evidence is advisory or
  required and whether Codecov upload is default-enabled.
- `affected.json`, because it shows whether proof routing covered all changed
  files.
- `proof-run-summary.json` plus `proof-run-observation.json`, because they show
  required proof that actually ran.
- `executor-summary.json`, `executor-manifest.json`, and
  `proof-executor-observation.json`, because they show advisory executor proof
  that actually ran and which artifacts it produced.
- `proof-executor-observation-collection.json`, because it shows repeated
  evidence across a source-run window.
- `proof-executor-promotion-readiness.json`, because it applies checked policy
  thresholds to the collected executor observations.
- `proof-observation-decision.json` plus
  `proof-observation-decision-check.json`, because they turn the supplied
  source receipts into one verified advisory summary without replacing the
  source artifact verifiers.

These artifacts still need repeated collection and maintainer judgment before
they are comfortable for a promotion review:

- Multiple source-run windows need a compact trend view. The current collection
  receipt can show one window; a decision packet should make repeated windows
  easy to compare without opening raw GitHub artifacts.
- Required proof-run and executor observations are separate collections. A
  decision packet should place required, advisory, skipped, missing, and stale
  evidence in one review surface.
- Coverage receipts prove artifact presence and byte counts, not assertion
  quality. Any promotion decision still needs mutation, targeted tests, or
  maintainer judgment where relevant.
- Current collection receipts identify missing and unmatched artifacts, but
  they do not decide whether that absence is acceptable.

## Reproduction Commands

Generate the core plan and planned-evidence receipts:

```bash
cargo xtask affected --base origin/main --head HEAD --json-output target/proof/affected.json
cargo xtask proof --profile affected --base origin/main --head HEAD --plan --plan-json target/proof/proof-plan.json --evidence-json target/proof/proof-evidence.json --summary-md target/proof/proof-plan.md
```

These commands use `git diff --name-only <base> <head> --` for changed-file
discovery. Run them after the intended changes are committed to the selected
`--head`, or point `--head` at another revision that already contains those
changes. Dirty working-tree edits are outside the affected receipt.

Execute and verify required proof when a lane intentionally opts in:

```bash
cargo xtask proof --profile affected --base origin/main --head HEAD --run-required --allow-local-required-execution --proof-run-summary target/proof-run/proof-run-summary.json
cargo xtask proof-run-artifacts-check --proof-run-summary target/proof-run/proof-run-summary.json
cargo xtask proof-run-observation --proof-run-summary target/proof-run/proof-run-summary.json --output target/proof-run/proof-run-observation.json
```

For required proof, the checker and observation writer validate the profile,
base and head labels, each command and scope, the recorded local or CI opt-in
and the count arithmetic. Within one run each combination of scope, kind and
command must be unique. The same command can occur in different scopes or
in separate runs. A comparison with no required commands can pass with zero
entries. A compact observation retains the context and reason but
omits the opt-in flags and artifact paths. The collector rechecks its retained
fields and the combined counts. Keep the original summary for the full check.
These consistency checks cannot establish the identity of the producer or
replay the commands.

### Check one advisory execution

Start with the summary, manifest and coverage directory from the same run.
Run this block as a unit. Use the collection only if the block succeeds.
A failed check or write can leave an older observation in place.

```bash
(
  set -eu
  cargo xtask proof-execution-artifacts-check --executor-summary target/proof/executor-summary.json --executor-manifest target/proof/executor-manifest.json
  cargo xtask proof-execution-observation --executor-summary target/proof/executor-summary.json --executor-manifest target/proof/executor-manifest.json --output target/proof/proof-executor-observation.json
  cargo xtask proof-execution-observations-summary \
    --observation target/proof/proof-executor-observation.json \
    --output target/proof/proof-executor-observation-collection.json \
    --summary-md target/proof/proof-executor-observation-collection.md
)
```

The checker and writer require a passing plan with no unknown paths, even
when the affected planner permits unmapped Rust files. They verify the
recorded local or CI opt-in, labels, command IDs, selection limit and
exclusions. Only the affected profile lists changed paths and selects
advisory coverage. The readers check required coverage exclusions against
the planner. For example, the deep profile excludes its one required
coverage command. An empty selection can pass and contributes zero
executions and zero artifacts.

Each run can count a coverage scope and its output only once. The recorded
command and artifact path must agree with the planned path for that scope.
The readers inspect the LCOV files beside the summary, including downloads
with the `target/proof` prefix stripped. With no adjacent coverage tree they
look in the working directory.

The collector checks the context and reason, labels, counts and recorded
scope outputs in each compact observation. It cannot recheck the opt-in
flags, selection limit or LCOV contents. Retain the original pair, the LCOV
files and the source run when you need that evidence.

### Check a collection against policy

Use a fresh directory with `runs/`, `runs.json` and `collector-runs.json`
from the same [collection workflow](../../.github/workflows/proof-observation-collection.yml).
A summary with no explicit minima uses zero for every threshold. An `ok`
result against those defaults can include zero passing collector runs.

Generate the thresholds from the checked policy and pass all five to the
reader. If any step fails, stop before consuming a readiness file.

```bash
(
  set -eu
  dir=target/proof-observations
  cargo xtask proof-policy --json-output "$dir/proof-policy.json"
  cargo xtask proof-observation-thresholds \
    --proof-policy-json "$dir/proof-policy.json" \
    --env-output "$dir/thresholds.env"
  . "$dir/thresholds.env"
  cargo xtask proof-execution-observations-summary \
    --observations-dir "$dir/runs" \
    --source-runs-json "$dir/runs.json" \
    --collector-runs-json "$dir/collector-runs.json" \
    --min-observations "$MIN_OBSERVATIONS" \
    --min-executed "$MIN_EXECUTED" \
    --min-scopes "$MIN_SCOPES" \
    --min-artifacts "$MIN_ARTIFACTS" \
    --min-passing-collector-runs "$MIN_PASSING_COLLECTOR_RUNS" \
    --output "$dir/proof-executor-observation-collection.json" \
    --summary-md "$dir/proof-executor-observation-collection.md" \
    --promotion-readiness "$dir/proof-executor-promotion-readiness.json"
)
```

Aggregate the supplied artifacts into an advisory decision-status packet:

```bash
cargo xtask proof-observation-status \
  --affected target/proof/affected.json \
  --proof-policy target/proof-observations/proof-policy.json \
  --proof-plan target/proof/proof-plan.json \
  --proof-evidence target/proof/proof-evidence.json \
  --proof-run-observation target/proof-run/proof-run-observation.json \
  --executor-observation-collection target/proof-observations/proof-executor-observation-collection.json \
  --promotion-readiness target/proof-observations/proof-executor-promotion-readiness.json \
  --json target/proof-observations/proof-observation-decision.json

cargo xtask proof-observation-status-check \
  --decision target/proof-observations/proof-observation-decision.json \
  --json target/proof-observations/proof-observation-decision-check.json
```

## What This Does Not Decide

This inventory does not decide that any proof family is ready to promote. It
only identifies which artifacts a future proposal, spec, or decision record
should cite.

The draft aggregate contract lives in
[`docs/specs/proof-observation-decision-packet.md`](../specs/proof-observation-decision-packet.md).
It defines a future advisory packet shape for summarizing the artifacts listed
here without executing proof or changing policy.

Promotion still requires:

- a maintainer decision;
- a policy change in `ci/proof.toml`;
- matching workflow behavior in the same review;
- a rollback path;
- evidence that the promoted proof catches meaningful failures within an
  acceptable runtime and flake budget.

Until then, routine proof observations remain advisory evidence.
