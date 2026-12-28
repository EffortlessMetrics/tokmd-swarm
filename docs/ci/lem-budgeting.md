# LEM: Lane-Equivalent Minutes

`LEM` is the operating unit we use to compare CI cost across runners and
lanes.

```text
LEM = wall-clock job minutes × runner multiplier
```

The repository uses `ubuntu-latest = 1.0` as its estimate baseline. These
weights are planning inputs and do not establish provider charges.

## Default multipliers

| Runner | Multiplier | Reasoning |
|--------|------------|-----------|
| `ubuntu-latest` | 1.0 | Baseline. |
| `windows-latest` | 2.0 | Windows planning weight. |
| `macos-latest` | 10.0 | macOS planning weight. |
| `nix-build` | 4.0 | Nix evaluator + sandbox cost dominates wall-clock. |
| `external-ai-review` | 4.0 | LLM-bound lane, rate-limit-bound, capped budget. |

The canonical multipliers live in `policy/ci-lane-whitelist.toml` under
`[runner_multipliers]`.

## Bands

| Band | LEM | Meaning |
|------|-----|---------|
| Pennies | 0–12 | Tiny PR, docs-only, single-crate change. |
| Normal | 13–35 | Default sub-$0.50 ordinary PR target. |
| Elevated | 36–75 | Risk-pack-hit PR. Warns. |
| High-cost | 76–125 | Known-broad or heavily routed change. Strong warning; `ci-budget-ack` may acknowledge. |
| Override | >125 | Requires `full-ci` or `ci-budget-override`. |

## Worked example

An admitted PR starts with 24 default policy entries and 80 LEM of
static estimates. They include admission (1 LEM) and the serial Rust
gate (16 LEM). Inspect the [inventory](inventory.md) for each entry.
An unrelated collaboration event does not request this proof.

For example, selecting Windows adds 40 LEM under the current policy.
An 80 LEM default with that addition yields 120 LEM before any further
routing or learned adjustments. The sum is an estimate. Count each actual
job once when measuring occupancy, including the single runner shared by
Publish Surface and Version consistency. The two operations have separate
blocking checks and separate conservative policy entries.

Changed paths and labels can select additional proof. Push, dispatch and
release triggers follow their own rules.

## Estimation vs. actuals

By default, estimates are **static floors** taken from
`policy/ci-lane-whitelist.toml :: base_lem`. When a caller provides
`--actuals-dir` with past `ci-actuals.json` receipts, the planner uses:

```text
estimate     = max(static_floor, p50_recent_actual × 1.15)
warning      = p90_recent_actual
hard ceiling = p95_recent_actual
```

The planner treats the uploaded CI aggregate `needs` keys as telemetry names,
not lane ids. It normalizes hyphenated keys such as `docs-check` and maps
known aggregate names such as `build`, `msrv`, `mutation`, and `nix-pr` to
their lane ids before using the samples.

The static floor still applies in learned mode so a brand-new lane never
reports `0 LEM` because no data has been collected yet. The hosted PR Plan
workflow uses a best-effort cache of recent successful `main` CI actuals and
falls back to static estimates when no valid cache is available.
