# No-panic policy

Tokmd treats panic-family behavior as governed engineering debt rather than a
local code-style preference. The goal is *no unreceipted panic-family behavior
in production or tests*. The policy is enforced by two complementary rails:

1. **Clippy** (rail A) catches panic-family shapes close to the code, with full
   editor and IDE feedback. Workspace-level `clippy::unwrap_used`,
   `clippy::expect_used`, `clippy::panic`, `clippy::todo`,
   `clippy::unimplemented`, `clippy::unreachable`, `clippy::indexing_slicing`,
   `clippy::string_slice`, `clippy::get_unwrap`, and friends are denied. There
   are no test carveouts (`allow-unwrap-in-tests` and similar are explicitly
   forbidden).
2. **The semantic checker** (rail B), `cargo xtask check-no-panic-family`, is
   the authoritative exception mechanism. It parses every workspace `.rs` file
   with `syn`, finds panic-family expressions, and matches each finding against
   `policy/no-panic-allowlist.toml`. Stale and expired entries fail the gate in
   both modes; findings without an allowlist entry become blocking when the
   checker is run with `--strict`.

## Families

The semantic checker currently classifies the following families:

| Family             | Detected shape                                                |
|--------------------|---------------------------------------------------------------|
| `unwrap`           | method call `.unwrap()`                                       |
| `expect`           | method call `.expect(...)`                                    |
| `get_unwrap`       | method call `.get_unwrap(...)`                                |
| `panic_macro`      | macro invocation `panic!(...)`                                |
| `todo`             | macro invocation `todo!(...)`                                 |
| `unimplemented`    | macro invocation `unimplemented!(...)`                        |
| `unreachable`      | macro invocation `unreachable!(...)`                          |
| `element_indexing` | indexing expression `x[idx]` with a non-range index           |
| `range_indexing`   | indexing expression `x[a..b]`                                 |

Without type information, the semantic checker cannot prove that a range
index targets a `&str`/`String` (Clippy's `string_slice` lint does that with
type info on rail A), so range and element indexing are reported as separate
families and left to rail A for the type-narrowed call.

Assertion macros (`assert!`, `assert_eq!`, `debug_assert!`, …) are not yet
classified; making them part of the no-panic ledger is a separate decision and
requires fallible test helpers to land first.

## Identity

Every allowlist entry is keyed by

```text
identity = path + family + selector
```

where `selector` is the four-tuple `(kind, container, callee, receiver_fingerprint)`:

* `kind` — `method_call`, `macro_invocation`, or `indexing`.
* `container` — the textual name of the enclosing function (or `<top>` if at module
  scope). For methods, the impl type is included as a `Type::method` prefix.
* `callee` — the method name, the macro path, or `[]` for indexing.
* `receiver_fingerprint` — the textual form of the receiver expression, with
  whitespace collapsed.

Line and column are recorded in `last_seen` for review only. They are
never part of the identity, so re-formatting source files does not invalidate
allowlist entries.

## Allowlist schema

`policy/no-panic-allowlist.toml` is the version 0.4 index. Its `parts` list
names the version 0.3 files under `policy/no-panic/`. Each source package
starts with its own file, such as `xtask.toml`. Larger packages continue in
numbered files, such as `tokmd-analysis.2.toml`. Use the same normalized
source path as the checker when choosing the package.

| Source path | First package file |
|-------------|--------------------|
| `crates/<package>/…` | `<package>.toml` |
| `xtask/…` | `xtask.toml` |
| `fuzz/…` | `fuzz.toml` |
| All other paths, including `tools/helper/…` | `workspace.toml` |

The `owner` field identifies the team responsible for the exception.
To retire an exception, delete its record. Remove an empty package file
and its index entry together while other exceptions remain.

When retiring the last exception, keep one tracked page so Git recreates
`policy/no-panic/` on checkout. Set `parts = ["workspace.toml"]` in the
version 0.4 index. Keep only `schema_version = "0.3"` in that page, with
no `[[allow]]` records. Remove the empty page and its index entry when
another package gets a record, or reuse it for a workspace record.
Both checker modes still reject missing and unlisted parts.

Run `cargo xtask check-no-panic-family --strict` after editing the ledger.

For a new package, list its filename in the index and use this format
in the package file. Choose an unused ID.

```toml
schema_version = "0.3"

[[allow]]
id = "panic-0001"
path = "crates/tokmd-format/src/render.rs"
family = "unwrap"
classification = "test_helper"   # production | test_helper | fixture | tooling | ffi
owner = "format"
explanation = "Fixture setup helper; migrate to fallible fixture builder."
expires = "2099-12-31"           # ISO-8601, future date

[allow.selector]
kind = "method_call"
container = "renders_boundary_fixture"
callee = "unwrap"
receiver_fingerprint = "std::fs::read_to_string(path)"

[allow.last_seen]
line = 42
column = 17
```

## Workflow

1. Try to remove the panic-family call. The first response to a finding is
   *make it fallible*, not *receipt it*.
2. If the panic is intentional and bounded (a hard invariant, a fixture
   helper, a one-shot CLI exit), run

   ```bash
   cargo xtask no-panic-propose
   ```

   to write `target/no-panic-proposed-allowlist.toml` with selector blocks for
   each distinct unapproved identity. Repeated occurrences share one proposal.
   Outside `xtask/` and `fuzz/`, proposals suggest `test_helper` for test-only
   findings, paths containing `/tests/` or `/benches/`, and files named
   `tests.rs` under `src/`. A container that starts with `tests::` or contains
   `::tests::` gets the same suggestion, even for an unconditional
   `mod tests`. Check whether production builds include that code before
   accepting the suggestion. Other proposals leave `classification` as `TODO`.
3. Put each reviewed block on a [package page](#allowlist-schema) and fill in
   `owner`, `classification`, `explanation`, and a future `expires` date. Use
   `id = "panic-NNNN"` with a zero-padded number of at least four digits that is unique
   across all package files.
4. In source code, pair the entry with a narrow

   ```rust
   #[expect(
       clippy::unwrap_used,
       reason = "policy:no-panic:panic-0001 — fixture builder, expires 2099-12-31"
   )]
   ```

   so reviewers can reach the receipt from the suppression site.
5. Run `cargo xtask check-no-panic-family --strict`. Stale entries (selector no longer
   matches a finding) and expired entries fail the gate, so removed code or
   missed expirations are caught.

## Anti-patterns

* Do not enable test carveouts in `clippy.toml`.
* Do not write `#[allow(clippy::unwrap_used)]`; use `#[expect(...)]` with a
  non-empty `reason` and a `policy:no-panic:<id>` link.
* Do not edit `[allow.last_seen]` by hand. The checker treats it as advisory.
* Do not rely on path+line+column identity. Selector identity is path + family
  + (kind, container, callee, receiver_fingerprint).

## Gate and staging

```bash
cargo xtask check-no-panic-family            # advisory (default)
cargo xtask check-no-panic-family --strict   # blocking (CI mode)
cargo xtask check-no-panic-family --json-output target/tokmd/reports/no-panic-report.json
```

The gate runs in two modes:

* **Advisory (default)** — schema/shape errors, expired allowlist entries, and
  stale entries (allowlist entries with no matching finding) are blocking.
  Unallowlisted findings are reported but do not fail the gate.
* **Strict (`--strict`)** — every unallowlisted finding is also blocking.
  CI and the `no_panic_policy` proof scope run strict mode after the receipted
  baseline landed in `policy/no-panic-allowlist.toml`.

An existing entry is valid through its expiry date in UTC. Both modes
reject it on the following day. For routine changes, remove obsolete
entries and review individual proposals with the owning team.

Reserve `no-panic-baseline` for an intentional full refresh. It requires
an explicit `--expires YYYY-MM-DD` after the current UTC day. It reassigns
IDs and replaces reviewed ownership, explanations and expiry dates.
Use a clean checkout with exclusive access. Pause other writers and
checkers until the refresh completes. The parts directory and index
are installed in separate steps, so a concurrent reader can see a
missing directory or inconsistent files. Review every change and verify
any source references to exception IDs.

```bash
# Set REVIEWED_EXPIRY to the agreed future date before exporting a review copy.
cargo xtask no-panic-baseline --expires "$REVIEWED_EXPIRY" \
  --write target/no-panic-review.toml \
  --receipt-output target/no-panic-review.json
```

This writes a flat review copy. Omitting `--write` replaces the live index
and package pages. Keep the historical receipt intact. Run
`cargo xtask check-no-panic-family --strict` against the actual ledger
after any reviewed edits.

The checker is wired into the `no_panic_policy` proof scope in
`ci/proof.toml` and runs as a strict job in
`.github/workflows/no-panic-policy.yml` on explicitly qualified PRs and
pushes to main. The workflow writes the
uploaded JSON report through `--json-output` so the report path is owned by the
Rust checker instead of shell stdout redirection. Baseline stats live in
`policy/no-panic-baseline-receipt.json`.

## Family taxonomy

The current detector recognises the following families
(see `xtask/src/tasks/no_panic.rs :: Family`):

| Family | Surface |
|--------|---------|
| `unwrap` | `.unwrap()` method calls. |
| `expect` | `.expect("…")` method calls. |
| `get_unwrap` | `.get(idx).unwrap()` chains. |
| `panic_macro` | `panic!(…)`. |
| `todo` | `todo!()`. |
| `unimplemented` | `unimplemented!()`. |
| `unreachable` | `unreachable!()`. |
| `element_indexing` | `slice[idx]` element indexing. |
| `range_indexing` | `slice[a..b]` range indexing. |

Future families considered in the rollout plan but not yet implemented:
`string_slice`, `unchecked_time_subtraction`. These can be added by
extending `Family` and the AST visitor in `xtask/src/tasks/no_panic.rs`.

## Adding entries

```bash
cargo xtask no-panic-propose
```

`no-panic-propose` writes `target/no-panic-proposed-allowlist.toml`.
Follow the [workflow](#workflow) to review the entries and put them on
the appropriate [package page](#allowlist-schema). On a checkout with
a flat 0.3 ledger, add the reviewed blocks directly to
`policy/no-panic-allowlist.toml` and leave the parts directory absent.

Run `cargo xtask check-no-panic-family --strict` directly after editing.
See [Gate and staging](#gate-and-staging) for an intentional full refresh.
The index, parts, portable ledgers and output files must be regular files.
Replace a symlink with a regular copy before reading or writing a ledger.
