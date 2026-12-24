# tokmd CI inventory snapshot

The December 12, 2026 review covers the core Rust gate, runner controls,
bindings parity, CI timing and release preflight. See
`policy/ci-lane-whitelist.toml` for the complete job catalog. The tables below
summarize the main groups and their estimated cost.

Swarm requires `Tokmd Rust Result`. Publishing also depends on the live rules
of the publication repository. Check those separately before importing a
candidate. The old `CI (Required)` and routed Rust Small checks have retired.

The `Blocking` column reflects the lane's `blocking` field in the whitelist
(whether a failure fails its own job); it does not mean the lane is a required
branch-protection context. Only `Tokmd Rust Result` is a required context on swarm.

## Default-PR lanes (`default_pr = true`)

An explicit `ci:qualify` request identifies the head, base and merge commit.
Opening a PR or adding an unrelated label starts no runners in this group.
The catalog classifies the following jobs for an admitted PR. Actual selection
depends on the workflow and its conditions.

| Lane ID | Job | Workflow | Runner | Base LEM | Blocking | Notes |
|---------|-----|----------|--------|----------|----------|-------|
| `admission` | Admit explicit qualification | `ci.yml` | ubuntu | 1 | yes | Validate the exact request and shared deadline. |
| `route_ci_runner` | Route CI runner | `ci.yml` | ubuntu | 1 | no | Self-hosted primary vs GitHub-hosted overflow selector. |
| `tokmd_rust_result` | Tokmd Rust Result | `ci.yml` | mixed | 16 | yes | After Cargo Deny, run the locked gate, default-member tests, xtask tests and proof policy serially. UB Review is advisory. |
| `msrv_check` | MSRV Check | `ci.yml` | ubuntu | 2 | yes | `cargo check` on the MSRV toolchain (1.95.0). |
| `ci_detect_risk_packs` | Detect risk packs | `ci.yml` | ubuntu | 2 | yes | Classifies changed paths into risk packs for conditional routing. |
| `affected_proof_plan` | Affected Proof Plan | `ci.yml` | ubuntu | 4 | yes | PR affected proof artifacts (`affected`, `proof --profile affected`). |
| `fast_proof_run_advisory` | Fast Proof Run (Advisory) | `ci.yml` | ubuntu | 5 | no | Advisory fast proof-run observation. |
| `feature_boundaries` | Feature Boundaries | `ci.yml` | ubuntu | 5 | yes | Analysis feature combinations + `boundaries-check`. |
| `typos` | Typos | `ci.yml` | ubuntu | 1 | yes | Pinned checksum-verified typos 1.49.0 install with bounded retries and no fallback, then `typos`. |
| `cargo_deny` | Cargo Deny | `ci.yml` | ubuntu | 4 | yes | Advisories + licenses. |
| `version_consistency` | Publish Surface + Version consistency | `ci.yml` | ubuntu | 2 | yes | Release metadata alignment. |
| `docs_check` | Docs Check | `ci.yml` | ubuntu | 2 | yes | `docs --check` + `doc-artifacts --check`. |
| `publish_surface` | Publish Surface + Version consistency | `ci.yml` | ubuntu | 2 | yes | `publish-surface --json --verify-publish`. |
| `ci_actuals_advisory` | CI Actuals (Advisory) | `ci.yml` | ubuntu | 1 | no | LEM timing + actuals receipts; not aggregated for branch protection. |
| `no_bare_self_hosted` | No Bare Self-Hosted Routing | `ci-policy.yml` | ubuntu | 1 | yes | Runner routing policy guard. |
| `ci_lane_whitelist` | CI Lane Whitelist | `ci-policy.yml` | ubuntu | 3 | no | Strict catalog check. Failure is visible separately from the required Rust result. |
| `ci_gate_contract_reference` | CI Gate Contract (reference) | `ci-policy.yml` | ubuntu | 2 | yes | Reference gate fixture matches contract markers. |
| `ci_gate_contract_live_gap` | CI Gate Contract (live gap) | `ci-policy.yml` | ubuntu | 2 | yes | Live `ci.yml` keeps the single-tight gate contract shape. |
| `pr_cockpit_report` | PR Cockpit Report | `cockpit.yml` | ubuntu | 3 | no | PR cockpit metrics comment. |
| `no_panic_family` | No-panic Family | `no-panic-policy.yml` | ubuntu | 3 | yes | Panic-family allowlist + stale-entry policy. |
| `clippy_exceptions` | Clippy Exceptions | `clippy-exceptions-policy.yml` | ubuntu | 3 | yes | Clippy exception ledger + ledger-linked `expect`. |
| `pr_plan_advisory` | PR Plan (advisory) | `pr-plan.yml` | ubuntu | 1 | no | LEM-aware advisory PR plan. |
| `ripr_advisory` | ripr (advisory) | `ripr.yml` | ubuntu | 2 | no | Static oracle-gap signal on changed Rust files. |
| `scoped_coverage_executor_non_required` | Scoped Coverage Executor (Non-Required) | `proof-executor.yml` | ubuntu | 12 | no | Advisory proof executor on opted-in PR shapes. |

## Risk-gated / conditional lanes (`default_pr = false`)

Selected by push to `main`, an explicit label, or a matching path risk pack.

| Lane ID | Job | Workflow | Runner | Base LEM | Trigger |
|---------|-----|----------|--------|----------|---------|
| `build_test_windows` | Build & Test (Windows) | `ci.yml` | windows | 20 | push, `windows`, `full-ci`, or Windows path risk. |
| `wasm_compile_test` | Wasm Compile & Test | `ci.yml` | ubuntu | 8 | push, `wasm`, `full-ci`, or WASM path risk. |
| `proptest_smoke` | Proptest Smoke | `ci.yml` | ubuntu | 3 | push, `property-tests`, `full-ci`, or core-receipts/analysis path risk. |
| `nix_pr_package_gate` | Nix PR Package Gate | `ci.yml` | ubuntu | 35 | publication repo only; push, `nix`, `release-check`, `full-ci`, or release path risk. |
| `mutation_required` | Mutation Testing | `ci.yml` | ubuntu | 10 | push, `mutation`, or `full-ci`. |
| `bindings_parity` | Bindings Parity (advisory) | `bindings-parity.yml` | ubuntu | 8 | advisory bindings/FFI envelope parity. |

## Push / scheduled / dispatch lanes

| Lane ID | Job | Workflow | Runner | Base LEM | Trigger |
|---------|-----|----------|--------|----------|---------|
| `build_macos_push` | Build & Test (macOS) | `ci.yml` | macOS | 60 | push to `main` (10× runner multiplier). |
| `rust_coverage` | Codecov Coverage | `coverage.yml` | ubuntu | 30 | push, dispatch, `coverage`, or `full-ci`. |
| `collect_proof_executor_observations` | Collect Proof Executor Observations | `proof-observation-collection.yml` | ubuntu | 5 | dispatch. |
| `nightly_fuzz` | Fuzz Targets | `fuzz.yml` | ubuntu | 60 | schedule, dispatch. |
| `mutation_testing_calibration` | Mutation Testing | `mutants.yml` | ubuntu | 90 | dispatch. |
| `swarm_image_qualification` | Qualify Swarm OCI Image | `swarm-ghcr.yml` | ubuntu | 20 | matching main push, dispatch; no registry writes. |
| `swarm_ghcr_publish` | Publish Qualified Swarm OCI Image | `swarm-ghcr-publish.yml` | ubuntu | 20 | deliberate main dispatch only. |
| `ghcr_container_smoke` | GHCR Container Smoke | `ghcr-container-smoke.yml` | ubuntu | 4 | dispatch. |

## Release preflight

A deliberate dispatch or workflow call runs `release-preflight.yml` against
the specified source and base commits. The job uploads command logs and the
decision receipt and requires a passing local decision. The release consumer
must separately verify the downloaded evidence against the selected run and
source before accepting it. The catalog estimates 75 LEM for this job.

## Release and Action checks

| Lane ID | Job | Workflow | Runner | Base LEM |
|---------|-----|----------|--------|----------|
| `release_build` | Build Release | `release.yml` | ubuntu | 30 |
| `release_wasm` | Build tokmd-wasm Artifact | `release.yml` | ubuntu | 15 |
| `release_create` | Create GitHub Release | `release.yml` | ubuntu | 5 |
| `release_publish_crates` | Publish to crates.io | `release.yml` | ubuntu | 12 |
| `release_docker` | Build and Push Docker Image | `release.yml` | ubuntu | 20 |
| `test_action_main` | Test tokmd-receipt Action | `test-action.yml` | ubuntu | 8 |
| `test_action_formats` | Test export formats | `test-action.yml` | ubuntu | 6 |
| `test_action_modes` | Test explicit modes | `test-action.yml` | ubuntu | 6 |
| `test_action_packet` | Test packet mode | `test-action.yml` | ubuntu | 6 |

## Retired lanes

Folded into `tokmd_rust_result` in phase 2 (#226): `quality_gate` (Quality
Gate), `proof_policy` (Proof Policy), `build_test_linux` (Build & Test (Linux)).

Removed in phase 3 (#299) when the duplicate `em-routed-rust-small.yml`
frontdoor was retired: `tokmd_rust_small_route`, `tokmd_rust_small_self_hosted`,
`tokmd_rust_small_github`, `tokmd_rust_small_result`. Branch protection already
required only `Tokmd Rust Result`, so no required context changed.

## Estimated cost of the default PR jobs

The 24 catalog entries with `default_pr = true` total **80 LEM**.
This is the sum of their `base_lem` estimates. See the CI actuals artifact
for observed timings when available.

Expensive Windows, WASM, Nix, mutation, proptest, coverage, fuzz, macOS, and
release lanes are label, path-risk, push, dispatch, or tag routed instead of
ordinary PR defaults.
