# Advisory Rust callable baseline

- Status: draft
- Related proof scope: `rust_callable_baseline`

## Contract

Issue [#765](https://github.com/EffortlessMetrics/tokmd-swarm/issues/765) starts with two source-controlled paths in `tokmd-analysis` at `07d878beee199568dbfa7698686ca1999addb7c8`. They cover Rust syntax landmark extraction and panic-seam analysis. The pilot reads regular blobs directly from Git, up to the repository syntax limit of 1 MiB per file. Larger blobs are recorded as unmeasured before their contents are read. Both commits must be available locally. The path-to-module mapping describes the lexical source under observation, without resolving Cargo or compiler configuration.

## Inputs

The affected-proof scope selects the comparator for the two source paths, the syntax limit and its re-export, policy, lockfile, documentation, checker and its command dispatch. With no candidate argument it resolves the checked-out commit once. To select an explicit commit or reproduce the baseline:

```sh
cargo --locked xtask rust-maintainability --candidate "$(git rev-parse HEAD)"
cargo --locked xtask rust-maintainability --candidate "$(git rev-parse HEAD)" --json
cargo --locked xtask rust-maintainability --emit-baseline > target/rust-callable-baseline.json
git diff --no-index -- policy/rust-callable-baseline-receipt.json target/rust-callable-baseline.json
```

Comparison regenerates the pinned receipt and verifies its bytes against the committed copy. A reviewable baseline change includes the immutable source, metric/policy version, analyzer lock identity, changed population and supporting controls. The analyzer records a digest of its compiled-in Cargo.lock. A lock change requires reviewing the baseline even when the measured sources are unchanged. The checker never writes the baseline. Missing Git objects or a stale baseline stop the command. Threshold observations, identity ambiguity and scope changes remain advisory.

The xtask unit tests compare the compiled lock digest and syntax byte limit
with the receipt even in a shallow checkout. After a lockfile edit, regenerate
the receipt in a checkout with the pinned source commit, inspect the diff and
include the reviewed change alongside the lockfile. The unit test checks
input identity only. It applies no thresholds to candidate functions.

## Outputs

The v1 receipt records the source commit, file blob, module, package, language, analyzer identity and per-file read/parse status. Source lines are one-based and inclusive. Byte ranges are zero-based and half-open, from the `fn` token through the closing brace or end of a bodyless signature. All offsets refer to the original blob.

- **Parameters** count syntactically declared arguments, including a variadic argument and excluding a receiver. The target maximum is six. A signature edit changes the exact identity.
- **Control nesting** counts the maximum syntactic nesting of `if`, `for`, `while`, `loop` and `match` expressions. An `else if` is a nested `if`. The target maximum is four. A declaration without a body, or one whose body contains a closure, async/const block, opaque parser tokens or macro invocation, has unavailable nesting. List attributes on statements or expressions are metadata. They do not mask the lexical nesting of the underlying code. Nested items have separate ownership.
- **Population** includes free functions, trait/impl methods and items declared directly in a measured function body or inline module. Attributes other than documentation exclude a callable or its enclosing module/trait/impl/file. Compiler expansion, local items inside unnamed blocks, anonymous callables, and files outside the two named paths are outside the measurement. There is no configuration evaluation or compiler identity claim.

The pilot measures neither boolean parameters/fields, NLOC, cognitive complexity, type complexity nor a maintainability index. It computes no debt ratio, coverage-adjusted grade or cross-population improvement. The heuristic complexity receipt and its coverage/denominator work in #688/#689 stay separate.

### Reading a comparison

An exact match requires one occurrence per side with the same path, lexical owners and token-normalized signature. Lines and byte ranges are evidence attached to the match. After exact matching, the checker groups unresolved symbols by a BLAKE3 fingerprint of the signature with its name replaced and the normalized body tokens. One-to-one matches are possible moves or renames for review. Multiple plausible pairings are ambiguous. An unmatched baseline row remains unresolved, including after a signature change, truncation that still parses, or a move outside the two files. The report makes no deletion or debt-retirement inference.

A missing file, unsupported Git entry, non-UTF-8 blob, excluded file or parse failure preserves its file status. Loss of a previously parsed file retains the old rows; loss of nesting inside an exact callable has its own observation. Lower syntax depth in one function alone cannot establish a whole-change improvement, for example after extracting a wrapper.

## Compatibility

The baseline uses `tokmd.rust_callable_pilot.v1`; the comparison uses `tokmd.rust_callable_comparison.v1`. Metric definitions, admission and population changes require a reviewed version and baseline decision. Existing AST shadow and product complexity receipts retain their own schemas.

## Proof Requirements

Run `cargo test --locked -p xtask --bin xtask rust_maintainability` and compare the pinned baseline bytes. Exercise line shifts, enclosing renames, ambiguous structural matches, parse/scope loss and exact source spans. The affected proof plan selects the checker and these controls.

The rollout remains advisory pending broader metric and scope coverage, false-positive calibration, negative controls and periodic full-population proof. No blocking workflow is enabled by this slice.
