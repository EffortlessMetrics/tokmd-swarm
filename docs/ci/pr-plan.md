# PR Plan

The PR Plan job (`.github/workflows/pr-plan.yml`) emits a `ci-plan.json`
artifact for every PR. It is the source of truth for the planner's view of
changed files, hit risk packs, selected lane IDs, and the estimated LEM band.

It is not execution proof. Workflows can still skip conditional jobs, fail
after selection, or be superseded by a newer run for the same head. Open the
route receipt for changed-file routing, the hosted check list for actual job
state, and execution receipts such as `ci-actuals.json` or
`proof-run-summary.json` before treating proof as run.

Lane selection is advisory, but budget enforcement is active: when `--enforce`
estimates more than the hard LEM ceiling, the PR Plan job fails until the PR is
split or an explicit override label is present.

## How it works

1. Fetch the base ref and compute
   `git diff --no-renames --name-only -z base...head --`.
2. Read `policy/ci-lane-whitelist.toml` for the lane catalogue + budget.
3. Read `policy/ci-risk-packs.toml` for path -> lane routing.
4. For each non-expensive `default_pr` lane: include it in the advisory plan.
5. For each risk pack whose paths match a changed file: include its
   `lanes`, and (if a matching label or `full-ci` is set) its
   `deep_lanes`.
6. Include any lane whose `policy/ci-lane-whitelist.toml` entry names a
   matching lane-selection label, such as `windows`, `wasm`, `coverage`, or
   `mutation`. Job and risk-pack labels ignore ASCII case to match GitHub
   Actions. Receipts preserve the original spelling. Budget acknowledgements
   and overrides still require the exact label names.
7. Check PR eligibility before summing runner-multiplied estimates.
   When `GITHUB_EVENT_NAME=pull_request` and `GITHUB_REPOSITORY` identifies
   `EffortlessMetrics/tokmd` or `EffortlessMetrics/tokmd-swarm`, omit jobs
   restricted to other triggers. Only the publication repo can run the Nix
   package gate, and only for a Nix or release path or a matching label.
   A deep risk pack can recommend Windows. Count that job only when
   `windows_path`, the `windows` label or `full-ci` selects it.
   A coverage request counts only when at least one changed path matches
   the PR filter in `coverage.yml`. For example, `docs/install.md` alone
   selects public Nix but does not start coverage.
   Keep the conservative catalog estimate for other or unknown contexts.
   The route still records skipped jobs and the path flags still drive CI.
8. Classify the band:

   | Band | LEM range |
   |------|-----------|
   | `normal` | <= default_limit_lem (35) |
   | `elevated` | <= elevated_limit_lem (75) |
   | `high-cost` | <= hard_limit_lem (125) |
   | `override-required` | > hard_limit_lem |

9. Write `target/ci/ci-plan.json`, write
   `target/ci/proof-pack-route.json`, emit budget annotations, and append a
   Markdown summary to `GITHUB_STEP_SUMMARY`.
10. Upload both receipt files as a strict artifact. A missing PR plan or route
   receipt is a workflow failure because reviewers lose the actionable routing
   evidence.

## Git path identity and renames

The CI planner and `cargo xtask affected` retain both the removed and added
paths of a rename. Both paths can carry proof obligations.

Range selection is command-specific. `cargo xtask affected` and affected proof
planning compare the supplied `<base>` and `<head>` trees directly; the CI
planner uses `<base>...<head>`, from their merge base to head. With divergent
refs, the direct comparison can include base-only differences, and those paths
remain subject to affected policy. Native qualification checks out the actual
composed merge candidate, whose base is a parent, so these ranges agree for that
candidate.

For `cargo xtask affected` and affected proof planning, a removed path that has
no scope stays in `unknown_files`; when `fail_on_unknown_non_rust` is true,
an unknown removed non-Rust path fails discovery and affected proof
planning just like an unknown added path. For example, moving an unscoped
`docs/brand-new.md` to scoped `docs/architecture.md` still needs scope policy for
the old path. Reporting only the destination would hide that missing evidence.
Add a warranted specific scope mapping rather than dropping the removed path
or widening unrelated policy globs.

The CI planner records paths with no risk-pack route in `unmatched_files` in
`proof-pack-route.json`. An unmatched removed path prevents the planner from
claiming `docs_only_change`; unmatched paths alone do not hard-fail the planner.
The planner does not use `unknown_files` or `fail_on_unknown_non_rust`.

Git emits repository-relative paths with `/` directory separators. The NUL
decoder preserves the actual filename for both matching and every receipt path
field, including whitespace, embedded newlines and literal backslashes. A
backslash in a Git filename is a filename character, not a Windows directory
separator: `web/runner/back\slash.mjs` differs from
`web/runner/back/slash.mjs`. The normal forward-slash separator convention does
not authorize rewriting that character. JSON represents a literal backslash as
`\\`; consumers must decode JSON without replacing filename characters. Paths
that are not UTF-8 fail explicitly rather than becoming a lossy match.

Policy patterns use glob syntax rather than raw filename spelling. On Unix,
a glob needs `\\` to match one literal backslash. For the filename above, use
the TOML literal-string pattern `paths = ['web/runner/back\\slash.mjs']`.
A single-backslash pattern such as `paths = ['web/runner/back\slash.mjs']`
escapes the `s` instead; it does not match that filename. TOML literal strings
preserve these glob backslashes without adding another string-escape layer.

## Output

The route receipt is the first artifact to open when a path did not select the
expected proof. `changed_files` records manifest matches, `unmatched_files`
records paths with no route, and `skipped_by_policy` records lanes that were
known but intentionally not selected. Route-relevant unselected lanes are
reported even when they are not expensive, so deep proof packs can be audited
without reading the lane catalogue by hand:

Each `changed_files[]` row names the changed path in `changed_file`, the
canonical surface in `surface`, and the proof packs required by that surface in
`required_packs`. The older `path` and `proof_packs` fields remain in the same
row as compatibility aliases for existing cockpit and handoff readers.

Specific authority packs can supersede generic packs in
`policy/ci-risk-packs.toml`. For example, handoff and review-packet contract
docs route as `handoff_review_packet` instead of also appearing as generic
`docs`, so the receipt names the surface that actually owns the proof.

```json
{
  "schema": "tokmd.proof_pack_route.v1",
  "schema_version": 5,
  "changed_files": [
    {
      "changed_file": "crates/tokmd/src/main.rs",
      "path": "crates/tokmd/src/main.rs",
      "surface": "core_receipts",
      "required_packs": ["core_receipts"],
      "proof_packs": ["core_receipts"],
      "reason": "manifest_match",
      "policy": "blocking",
      "lanes": ["build_test_linux", "proof_policy", "ripr_advisory", "proptest_smoke"],
      "deep_lanes": ["build_test_windows"]
    }
  ],
  "unmatched_files": [],
  "summary": {
    "changed_file_count": 1,
    "routed_file_count": 1,
    "unmatched_file_count": 0,
    "skipped_lane_count": 1,
    "skipped_reason_counts": {
      "deep_lane_requires_label": 1
    }
  },
  "skipped_by_policy": [
    {
      "lane": "build_test_windows",
      "status": "skipped_by_policy",
      "reason": "deep_lane_requires_label",
      "matched_files": ["crates/tokmd/src/main.rs"],
      "lane_kind": "rust",
      "tier": "risk-gated",
      "blocking": true,
      "expensive": true,
      "required_labels": ["windows"],
      "estimated_lem": 40,
      "estimate_source": "static"
    }
  ]
}
```

The summary reason counts are an at-a-glance index over the detailed
`skipped_by_policy` array. Use the per-lane entries for matched files and
lane-specific evidence. Route receipt v5 also records `lane_kind`, `tier`,
`blocking`, `expensive`, `required_labels`, `estimated_lem`, `estimate_source`,
and optional learned percentile fields for each skipped row so skipped deep
proof can be audited without opening the lane whitelist. The estimate fields
explain policy cost; they do not mean the skipped lane ran, passed, or seeded a
learned estimate sample:

- `publication_repository_only` records a requested Nix gate on a swarm PR.
- `nix_trigger_not_selected` records a Nix estimate on a public PR without
  a matching path or label.
- `windows_trigger_not_selected` records a Windows recommendation without
  the path or job label required by the workflow.
- `coverage_path_not_selected` records a coverage request outside the
  coverage workflow's PR path filter.
- `trigger_excludes_pull_request` records a requested lane whose catalog
  triggers exclude PRs, such as the released WASM consumer.
- `deep_lane_requires_label` means a matching surface has label-gated deep proof
  that was not requested.
- `not_selected_by_policy` means the lane matched the changed surface directly,
  but the current planner policy did not select it for this run.
- `docs_only_change` means an expensive lane was skipped with every changed
  path routed to a recognized documentation pack and no unmatched paths. A
  removed unmatched path prevents this claim, even if its destination is docs.
- `not_selected_for_changed_surface` means the lane is known to the planner but
  was not selected by the current surface policy. When `unmatched_files` is
  nonempty, routing coverage is incomplete; this reason does not establish that
  those unmatched paths have no proof obligations or that the lane passed.
- `no_changed_files` means the planner saw no changed paths for the comparison
  range, so expensive lanes were reported as skipped rather than silently
  omitted.

The advisory plan keeps its existing shape. Treat `lanes_selected` as planner
selection, not proof that those jobs executed or passed:

```json
{
  "schema_version": 1,
  "base": "origin/main",
  "head": "HEAD",
  "labels": ["wasm"],
  "changed_files": [...],
  "risk_packs_hit": [
    { "name": "wasm", "description": "...", "matched_files": [...] }
  ],
  "lanes_selected": [
    {
      "id": "build_test_linux",
      "workflow": ".github/workflows/ci.yml",
      "job": "Build & Test (Linux)",
      "kind": "rust",
      "tier": "frontdoor",
      "runner": "ubuntu_latest",
      "blocking": true,
      "estimated_lem": 12,
      "estimate_source": "static",
      "reason": "default_pr"
    }
  ],
  "estimated_lem": 32,
  "band": "normal",
  "budget": { ... }
}
```

## Current behavior

- `cargo xtask ci-plan --github-output <path>` writes workflow-compatible
  risk-pack booleans for the CI detect job. The workflow keeps existing
  `needs.detect.outputs.*` names, but path classification comes from the
  Rust-owned planner and checked `policy/ci-risk-packs.toml` rather than
  duplicated shell matching.
- `cargo xtask ci-plan --route-json-out <path>` writes the changed-file route
  receipt used to see matched proof packs, unmatched files, and explicit
  skipped-by-policy lanes before broad CI proof starts.
- The GitHub step summary shows each selected lane's estimate source so
  reviewers can tell static floors from learned actuals without opening
  `ci-plan.json`.
- `--enforce` fails only the hard-ceiling band (`override-required`) when
  neither `ci-budget-override` nor `full-ci` is present. Lower bands emit
  warnings but do not fail the job.
- `ci-budget-ack` acknowledges elevated and high-cost warnings below the hard
  ceiling. It does not bypass `override-required`.
- The hosted PR Plan workflow downloads recent successful `CI` run
  `ci-actuals` artifacts from `main` into `target/ci/actuals-cache` when
  GitHub makes them available, then passes that directory to `ci-plan` with
  `--actuals-dir`. The download is advisory: if no receipt is available or the
  lookup fails, the planner falls back to static `base_lem` values from
  `policy/ci-lane-whitelist.toml`.

## CI Actuals Interpretation

`target/ci/ci-actuals.json` is written by the advisory `CI Actuals (Advisory)`
job using the same run's `needs` payload and optional timing observations.
Open it when you need the observed
required-job results and timing coverage behind the required `Tokmd Rust Result`
check.

Treat the fields as telemetry, not a replacement verdict:

- `status.ok` means the receipt was generated successfully. It does not mean
  every CI job passed.
- `jobs[].result` is the per-required-job result from GitHub Actions `needs`.
  Use it to find failed, cancelled, skipped, or successful inputs to the
  aggregate. Two proof jobs can also appear when already complete and
  successful at sampling time. The aggregate does not wait for `affected-plan`
  or `fast-proof-run`. Their absence alone says nothing about their outcome.
- `jobs[].summary_key` is the workflow job ID, while `jobs[].lane_id`
  and `jobs[].aliases` make the row usable by canonical lane-id planning.
- `jobs[].selected` records whether the workflow selected the job for
  execution. Skipped rows include `skip_reason` when the workflow exposed one,
  otherwise `github_actions_condition_false`.
- `route_target`, `estimated_lem`, `actual_lem`, and `queue_seconds` are
  nullable telemetry fields. Missing values mean the workflow did not observe
  them.
- `estimate_source` is nullable telemetry copied from aggregate job outputs
  when available. Use it to distinguish static LEM floors from advisory learned
  estimate sources in both the workflow summary and `ci-actuals.json`.
- `status.missing_timing` means timing telemetry was unavailable for those
  jobs. It is not a zero-second duration and not a job failure by itself.
- `duration_seconds`, `duration_minutes`, `runner`, and `cache_hit` are cost
  observations. They do not promote learned estimates, change required gates,
  or make a skipped job passing evidence.
- `status.unused_timing` records timing sidecar entries the reader could
  not use. Check for name drift and proof observations that conflict with
  direct `needs` results.

The aggregate CI job also appends a `CI Actuals (advisory)` table to the
workflow summary. Use it for first-read diagnosis of selected lanes, expected
and actual LEM, duration, route target, learned-estimate source, and skip
reasons. Download `ci-actuals.json` when you need the stable machine-readable
receipt.

## Runner routing (Route CI runner)

The separate routed Rust Small frontdoor was retired in phase 3 (#299). Runner
routing for `tokmd-swarm` workbench PRs now lives in the advisory `Route CI
runner` job of `ci.yml`: it selects a trusted self-hosted runner when idle
healthy capacity exists and falls back to GitHub-hosted overflow otherwise. The
single required `Tokmd Rust Result` gate then runs on the selected runner.

There are no longer separate mutually-exclusive implementation jobs or an
aggregate `Tokmd Rust Small Result` lane to budget. PR Plan budgets the gate
through the `tokmd_rust_result` lane; the advisory `Route CI runner` job is
cheap and never required. Runner health and fallback behavior are documented in
`docs/ci/runner-health-runbook.md`; the historical routing contract is preserved
in `docs/ci/routed-ci-policy.md`.

## Override handling

Use `ci-budget-ack` when a PR is intentionally elevated or high-cost but still
below the hard ceiling. Use `ci-budget-override` when a high-LEM PR is
intentionally broad enough to exceed the hard ceiling and splitting would make
the evidence worse. Use `full-ci` when the PR should also request every default
blocking lane.

The workflow runs on `labeled` and `unlabeled` events. If the first PR Plan run
fails before the override label is visible, rerun the failed PR Plan run or wait
for the label-triggered replacement run. Treat the latest successful PR Plan
for the current head SHA as the actionable budget signal; older failed attempts
can remain in the check history.

## Local invocation

```bash
cargo xtask ci-plan \
  --base "origin/main" \
  --head HEAD \
  --labels-json '[{"name":"full-ci"}]' \
  --json-out target/ci/ci-plan.json \
  --route-json-out target/ci/proof-pack-route.json \
  --enforce
```

To generate the same output flags consumed by `.github/workflows/ci.yml`:

```bash
cargo xtask ci-plan \
  --base "origin/main" \
  --head HEAD \
  --labels-json '[{"name":"full-ci"}]' \
  --json-out target/ci/ci-plan.json \
  --route-json-out target/ci/proof-pack-route.json \
  --github-output target/ci/ci-plan.outputs
```
