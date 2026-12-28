# Learned LEM estimates

`cargo xtask ci-plan` can consume past `ci-actuals.json` artifacts when
`--actuals-dir <DIR>` is provided. The planner walks the directory, collects
`duration_seconds` per lane id, and computes:

```text
estimate     = max(static_floor, p50_recent_actual × 1.15)
warning      = p90_recent_actual         (reported alongside)
hard ceiling = p95_recent_actual         (reported alongside)
```

The static floor in `policy/ci-lane-whitelist.toml :: base_lem` is the fallback
when no actuals exist for a lane. This guarantees a brand-new lane never
reports `0 LEM` because no calibration window has elapsed.

The hosted PR Plan workflow uses a best-effort cache of recent successful
`main` CI `ci-actuals` artifacts. When the cache download succeeds, PR Plan
passes `--actuals-dir target/ci/actuals-cache` and reports learned estimate
sources in the plan and route receipts. When no receipt is available, static
`base_lem` estimates remain the fallback.

## Output

Each lane in `lanes_selected` now has:

```json
{
  "id": "build_test_linux",
  "estimated_lem": 12,
  "estimate_source": "learned-p50",
  "learned_p50_lem": 10.5,
  "learned_p90_lem": 14.0,
  "learned_p95_lem": 16.0,
  ...
}
```

`estimate_source` is `static` until at least one valid sample exists
for the lane; `learned-p50` once one or more samples are present. The
percentile fields are omitted when the estimate is static.

`proof-pack-route.json` `skipped_by_policy` rows use the same estimate fields
for skipped lanes. Those rows are policy and cost telemetry only: they do not
mean the lane executed, and they do not feed the learned-estimate cache.

## Storage

`ci-actuals.json` can be emitted by `cargo xtask ci-actuals`. Hosted PR Plan
currently uses recent successful `CI` artifacts from `main` as a small rolling
cache. For longer durable history across runs, copy artifacts into a
long-lived store (for example, an object bucket or an ad-hoc nightly that
aggregates recent runs) and pass that local cache as `--actuals-dir`.

The advisory `ci-actuals` receipt uses workflow job IDs. The planner maps
`build-macos` and the earlier `build_test_macos` name to `build_macos_push`.
An alias points to the same sample and adds no execution time.

The hosted cache reads successful main runs. The PR-only `affected-plan`
and `fast-proof-run` normally supply no samples there. A local directory
that includes successful PR observations can supply samples for
`affected_proof_plan` and `fast_proof_run_advisory`. Keep that population
separate when comparing a local plan with a hosted plan.

The planner also accepts legacy cached artifacts that used `actual_seconds`,
but the Rust-owned `ci-actuals` receipt writes `duration_seconds`.

The first calibration window is intentionally small: a handful of
runs is enough to start beating the static floor on lanes that vary
significantly with cache state.

## Replaying a cache

The planner checks a `tokmd.ci_actuals.v3` receipt's job and timing counts
against its rows. It learns from selected, successful jobs with a measured
positive duration and matching lane ID. If both seconds and minutes are
present they must agree.

Versioned CI receipts identify an attempt by repository, run ID and attempt
number. Copies contribute one sample per lane. If eligible copies disagree
on duration, the planner omits that sample. Other jobs in the attempt remain
eligible. Separate attempts stay separate.

Local receipts may omit `github` or set both run ID and attempt to null.
These and ad hoc inputs count independently. Earlier v1, v2 and ad hoc job
rows may omit `result` or use `actual_seconds`. An explicit result must be
`success`. Very large totals saturate at the integer limit so that arithmetic
overflow cannot make an expensive plan look cheap.

## Outliers

The current model uses simple sorted-rank percentiles. Jobs with an explicit
non-`success` result are ignored by `load_actuals`, and zero-duration samples
are filtered out, so failures and skipped lanes do not seed learned estimates.
A pathological cold-cache run
contributes a high p95 — that's intentional; reviewers should see the
real worst-case.

A future slice may layer in median-absolute-deviation or quantile-cap trimming
if outlier behavior becomes a problem in practice.
