# Spec: No-Panic Policy

- Status: active
- Index version `0.4` in `policy/no-panic-allowlist.toml`, entry format `0.3`
- Related ADRs: none
- Related proof scopes: `no_panic_policy`, `project_truth_docs`,
  `proof_control_plane`

## Contract

The no-panic policy treats panic-family behavior as governed engineering debt,
not as a local style preference. The durable goal is no unreceipted
panic-family behavior in production code or tests.

The policy has two complementary rails:

- Rail A is Clippy. Workspace lint policy catches panic-family shapes close to
  the code and must not use test carveouts for panic-family lints.
- Rail B is `cargo xtask check-no-panic-family`. The semantic checker parses
  workspace Rust files, classifies panic-family findings, and matches each
  finding against `policy/no-panic-allowlist.toml`.

The semantic checker is the authoritative exception mechanism. An exception is
valid only when the finding identity matches an allowlist entry with a valid
shape, non-expired review date, non-empty owner, non-empty explanation, accepted
classification, and selector fields that still match a current finding.

The checker has two modes:

- Advisory mode is the default. Schema, shape, stale-entry, and expired-entry
  failures are blocking. Unallowlisted findings are reported but are not
  blocking.
- Strict mode is enabled with `--strict`. It keeps the advisory failures and
  also makes every unallowlisted finding blocking.

This spec records current behavior. It does not flip the default checker mode,
promote no-panic to a stricter required check, change Clippy configuration, or
change any public `tokmd` receipt schema.

## Inputs

The policy consumes checked repository state:

| Input | Owner | Used for |
| --- | --- | --- |
| `policy/no-panic-allowlist.toml` | Machine policy | Explicit package file index. |
| `policy/no-panic/*.toml` | Machine policy | Approved version 0.3 exceptions, grouped by source package. |
| Workspace `*.rs` files | Source code | Semantic panic-family finding discovery. |
| `xtask/src/tasks/no_panic.rs` | Checker implementation | Family taxonomy, selector identity, report shape, and gate behavior. |
| `docs/NO_PANIC_POLICY.md` | User guide | Contributor workflow, examples, and rollout guidance. |
| `.github/workflows/no-panic-policy.yml` | GitHub Actions workflow | Hosted strict report generation and artifact upload. |
| `ci/proof.toml` `no_panic_policy` scope | Proof policy | Local proof commands for checker and workflow changes. |

The semantic checker must not depend on line and column for matching. Line and
column are review metadata only.

## Findings

The checker currently classifies these families:

| Family | Detected surface |
| --- | --- |
| `unwrap` | `.unwrap()` method calls. |
| `expect` | `.expect(...)` method calls. |
| `get_unwrap` | `.get(...).unwrap()` chains. |
| `panic_macro` | `panic!(...)` macro invocations. |
| `todo` | `todo!(...)` macro invocations. |
| `unimplemented` | `unimplemented!(...)` macro invocations. |
| `unreachable` | `unreachable!(...)` macro invocations. |
| `element_indexing` | Element indexing such as `value[index]`. |
| `range_indexing` | Range indexing such as `value[start..end]`. |

Assertion macros are outside the current taxonomy. Adding them to the policy
requires a separate contract change because it affects test-helper design and
the expected fallible-test workflow.

## Allowlist Identity

Every allowlist entry is keyed by:

```text
identity = path + family + selector
```

The selector is the tuple:

```text
kind + container + callee + receiver_fingerprint
```

Selector fields have these meanings:

- `kind`: `method_call`, `macro_invocation`, or `indexing`.
- `container`: enclosing function or method name, or `<top>` for module scope.
- `callee`: method name, macro path, or `[]` for indexing.
- `receiver_fingerprint`: normalized receiver text with collapsed whitespace.

Matching must use identity, not source location. A location-only match is not a
stable receipt because formatting, inserted code, or unrelated edits can move a
finding without changing its meaning.

## Allowlist Entries

Each record in `allow` has the following fields.

- `id`, using the local `panic-NNNN` convention;
- `path`, as a repo-relative Rust source path;
- `family`, from the current taxonomy;
- `classification`, currently one of `production`, `test_helper`, `fixture`,
  `tooling`, or `ffi`;
- `owner`;
- `explanation`;
- `expires`, as a future ISO-8601 date;
- `selector` with non-empty identity fields;
- optional `last_seen` review metadata.

An entry is valid through its final UTC day. The next UTC day, its
expiry is a failure in advisory and strict modes. A stale entry, where
the allowlist identity no longer matches any current finding, is also a failure
in advisory and strict modes.

## Outputs

The checker produces a human summary and exit code. The summary includes counts
for total findings, matched findings, unallowlisted findings, stale entries,
expired entries, and shape errors.

The checker can also emit machine-readable JSON:

```bash
cargo xtask check-no-panic-family --json
cargo xtask check-no-panic-family --json-output target/tokmd/reports/no-panic-report.json
```

The hosted workflow uploads the JSON report as the `no-panic-policy-report`
artifact. The JSON report is gate evidence for the checker run, but it is not a
public `tokmd` product receipt and does not replace `ci/proof.toml` proof
planning.

The proposal helper:

```bash
cargo xtask no-panic-propose
```

writes proposed entries to `target/no-panic-proposed-allowlist.toml`. Proposed
entries are drafts. Repeated findings with a shared identity get one
proposal ID. Copy reviewed blocks to a package page for indexed ledgers or
directly to the single file for a flat ledger. Fill in the required review
fields and run the strict checker without regenerating the baseline.

The baseline helper requires an explicit calendar date strictly after
today in UTC. Reject missing, malformed, current or past dates before
writing the ledger or its receipt. To inspect a flat export, run

```bash
# Set REVIEWED_EXPIRY to the agreed future date before exporting a review copy.
cargo xtask no-panic-baseline --expires "$REVIEWED_EXPIRY" \
  --write target/no-panic-review.toml \
  --receipt-output target/no-panic-review.json
```

This exports current findings deduplicated by selector identity. Without
`--write` the helper replaces the managed ledger. Keep the historical
receipt intact during routine reviews. CI runs `cargo xtask check-no-panic-family --strict` against
the committed baseline in `policy/no-panic-allowlist.toml`.

## Compatibility

The 0.4 index contains a schema version and an explicit list of part names.
The loader requires regular files directly under `policy/no-panic/`. It
rejects duplicate names, missing or extra files, symlinks, nested indexes,
unknown versions and entries filed under the wrong source package. It
combines all entries before checking IDs, selectors, expiry and stale debt.
ID allocation uses the highest numeric ID across the whole ledger.

The baseline command groups the checked policy by package in deterministic
pages of up to 1,300 entries.
The generator validates staged files before replacement
and attempts rollback on ordinary installation failures. A failed rollback
reports where the saved files remain. A refresh requires exclusive access
through installation. Concurrent checks and crash recovery are unsupported.
Exports to a different `--write` path retain the portable, single-file 0.3
format. Standalone 0.3 ledgers remain readable as regular files. Replace
a symlink with a regular copy before use. The checker rejects symlinks
at the ledger path and at output destinations, including portable exports.
The package directory is reserved for indexed files. Reports, proposals,
receipts and custom exports must stay outside it. The loader rejects an
absent index if its package directory remains, even in advisory mode.

The generation receipt records a particular refresh. Its counts can differ
from the current files after reviewed edits.

Strict rollout began on 2026-06-22 with 21,783 unique identities.
The 2026-06-28 receipt in `policy/no-panic-baseline-receipt.json` records
a later generation of 21,898 entries. Neither count is a target for future
edits.

Local `cargo xtask check-no-panic-family` remains advisory by default.
CI and `ci/proof.toml` use `--strict`. The workflow in
`.github/workflows/no-panic-policy.yml` publishes the strict JSON report.
See `docs/NO_PANIC_POLICY.md` for the contributor workflow. The storage
change leaves release, signing, Nix, Codecov and product CLI behavior intact.

Any change that flips strict mode in CI, changes the allowlist schema version,
adds a finding family, removes a classification, changes identity matching, or
makes no-panic results part of another product receipt must update this spec,
the user guide, checker tests, and proof policy in the same review.

## Proof Requirements

For documentation-only changes to this contract:

```bash
cargo xtask doc-artifacts --check
cargo xtask docs --check
cargo xtask proof-policy --check
cargo xtask affected --base origin/main --head HEAD --json-output target/proof/affected-no-panic-policy-spec.json
cargo xtask proof --profile affected --base origin/main --head HEAD --plan --plan-json target/proof/proof-plan-no-panic-policy-spec.json --evidence-json target/proof/proof-evidence-no-panic-policy-spec.json
cargo fmt-check
git diff --check
```

For checker, workflow, or policy implementation changes, also run the focused
current-behavior checks:

```bash
cargo xtask check-no-panic-family --strict
cargo test -p xtask no_panic --verbose
cargo clippy -p xtask --all-targets -- -D warnings
```

Hosted PR evidence should include the `No-panic Policy` workflow when workflow
behavior or uploaded report paths change.

## Open Questions

- Whether the JSON checker report should eventually get a named schema family.
- Whether assertion macros should join the no-panic taxonomy.
