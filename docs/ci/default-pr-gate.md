# Default PR gate (phase 2, #226)

The [explicit qualification request](qualification-request-candidate.md)
selects the PR checks below. Apply risk labels before `ci:qualify`. Opening
a PR or pushing to its branch does not request qualification.

Swarm requires **`Tokmd Rust Result`**. After admission, routing and a
successful Cargo Deny check, the runner executes four locked commands in
sequence under the shared deadline.

1. `cargo --locked xtask gate --check`
2. `cargo test --locked --all-features`
3. `cargo test --locked -p xtask --all-features`
4. `cargo --locked xtask proof-policy --check`

UB Review is advisory. Separate jobs cover MSRV, docs, typos, risk-gated
builds and proof planning. Check the live publication requirements
independently before an import.

| Job | Selection for an admitted PR |
|-----|----------------------------|
| `Tokmd Rust Result` | always (required) |
| `Route CI runner` | always (advisory) |
| `MSRV Check` | always (satellite) |
| `Cargo Deny` | always (satellite) |
| `Typos` | always (satellite) |
| `Docs Check` | always (satellite) |
| `Feature Boundaries` | always (satellite) |
| `Publish Surface + Version consistency` | always (both commands must pass) |
| `Affected Proof Plan` | pull_request only |
| `Build & Test (Windows)` | Windows paths, `windows` or `full-ci` (also every main push) |
| `Build & Test (macOS)` | push-only (unchanged) |
| `Wasm Compile & Test` | Wasm paths, `wasm` or `full-ci` |
| `Nix PR Package Gate` | public repo only, Nix/release paths or `nix`, `release-check`, `full-ci` |
| `Mutation Testing` | label `mutation` / `full-ci` |
| `Proptest Smoke` | core receipt or analysis paths, `property-tests` or `full-ci` |

## Retired lanes (folded into `Tokmd Rust Result`)

- `Quality Gate` → `cargo --locked xtask gate --check` in the serial gate job
- `Build & Test (Linux)` → `cargo test --locked --all-features` in the serial gate job
- `Proof Policy` → `cargo --locked xtask proof-policy --check` in the serial gate job
- `CI (Required)` → replaced by single required check + `CI Actuals (Advisory)`
- `Tokmd Rust Small Result` + routed `em-routed-rust-small.yml` frontdoor
  (`Route Tokmd Rust Small`, `Tokmd Rust Small on Self Hosted`, `Tokmd Rust
  Small on GitHub Hosted`) → retired in phase 3 (#299); routing folded into the
  `Route CI runner` lane of `ci.yml` and the required `Tokmd Rust Result` gate

## Advisory lane summary

`CI Actuals (Advisory)` attempts to publish timing receipts and a lane
table. Swarm requires a successful `Tokmd Rust Result` on the intended
subject. A missing or cancelled result provides no proof of qualification.
Review blocking failures in satellite jobs before integration even when
only one context is required by protection.

Default PR lanes marked `default_pr` and `blocking` in the lane catalog must not be
moved behind a same-repository guard unless the PR also adds a separate hosted
fork-safe path. This includes cheap static proof such as `Typos` and the CI
Policy workflow's `No Bare Self-Hosted Routing` guard.

## Estimating an admitted PR

The [inventory](inventory.md) records 24 default policy entries with a
combined static estimate of 80 lane-equivalent minutes (LEM). This
includes 1 for admission and 16 for `Tokmd Rust Result`. Risk labels,
changed paths and historical estimates can increase the plan.

`publish_surface` and `version_consistency` keep their separate 2 LEM
estimates and owners. Their execution uses a single runner, so count the
`publish-plan` duration once. Report observed workflow wall time and
total occupied job seconds separately. Consult [CI Actuals](ci-actuals.md)
for the limits of the timing data.

The duplicate routed Rust Small frontdoor (`em-routed-rust-small.yml`) was
retired in phase 3 (#299). Runner routing for `tokmd-swarm` workbench PRs now
lives in the `Route CI runner` lane of `ci.yml`, and its check/test work is the
single required `Tokmd Rust Result` gate. The historical routing contract is
preserved in `docs/ci/routed-ci-policy.md`.

The gate in [the CI specification](../specs/ub-review-ci-gate.md) is checked
against its reference fixture and live workflow by `cargo xtask ci-gate-contract`.

## Anti-patterns

- Don't use `full-ci` to dodge a real failure; the deep lanes catch
  things the default lane is *intentionally* skipping.
- Don't apply per-pack labels to silence routing — fix the change.
- Don't depend on the matrix entry name "windows" appearing under
  `build` — the matrix split is intentional so `if:` can gate Windows
  independently.
