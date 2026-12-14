# Plan: Product Evidence Alignment

- Status: active
- Related spec: [Product contract](../PRODUCT.md), [Handoff schema](../handoff-schema.md)
- Related ADR: [Architecture decisions](../adr/README.md)
- Related issues: [#761](https://github.com/EffortlessMetrics/tokmd-swarm/issues/761), [#670](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670), [#523](https://github.com/EffortlessMetrics/tokmd-swarm/issues/523)
- Evidence baseline: `5f5ca66c0bb353e969947519ac6dca219854acaf`, audited 2026-10-10

## Goal

A reviewer should be able to tell what tokmd selected, read, measured,
emitted and verified. A coding agent needs the same information when it
uses a handoff bundle. Reconcile the receipt with observable behavior at
each step from inventory and review through context packing.

The [roadmap](../../ROADMAP.md#current-roadmap-status) sets priorities.
The linked issues own execution and acceptance. [#761](https://github.com/EffortlessMetrics/tokmd-swarm/issues/761) coordinates
changes that touch the same code or behavior.

## Non-goals

This plan uses the existing CLI, review evidence and bundle formats.
Changes to schemas, default capabilities or release contents require
their own compatibility decisions. Publication stays with the
[release operations owner](https://github.com/EffortlessMetrics/tokmd-swarm/issues/535).

## Work Packets

| Issue | What to verify | Source or dependency |
| --- | --- | --- |
| [#684](https://github.com/EffortlessMetrics/tokmd-swarm/issues/684) | Keep the same policy estimate when selecting and charging a full file. Check multibyte files under both strategies. | Landed in [#690](https://github.com/EffortlessMetrics/tokmd-swarm/pull/690). Estimation still differs from exact tokenization. |
| [#685](https://github.com/EffortlessMetrics/tokmd-swarm/issues/685) | Bound retained bytes for head and tail excerpts even when one line spans most of the file. Include framing in the output audit. | Landed in [#695](https://github.com/EffortlessMetrics/tokmd-swarm/pull/695). |
| [#686](https://github.com/EffortlessMetrics/tokmd-swarm/issues/686) | Fail on a required read error and withhold a successful completion signal. | Landed in [#693](https://github.com/EffortlessMetrics/tokmd-swarm/pull/693). |
| [#687](https://github.com/EffortlessMetrics/tokmd-swarm/issues/687) | Preserve a usable generation during failed replacement. Check missing files, mismatched hashes, rollback and recovery. | Landed in [#789](https://github.com/EffortlessMetrics/tokmd-swarm/pull/789). Ordinary rollback tests do not establish durability across crashes. |
| [#688](https://github.com/EffortlessMetrics/tokmd-swarm/issues/688) | Capture coverage and read outcomes during the actual complexity pass. | Record the files and lines measured, including limits on partial inputs. |
| [#689](https://github.com/EffortlessMetrics/tokmd-swarm/issues/689) | Compare ratios only when the measured populations and estimators support comparison. | Requires #688 and an explicit decision for old baselines and schema versions. |
| [#691](https://github.com/EffortlessMetrics/tokmd-swarm/issues/691) | Measure fixed-budget scaling and verify file order, selection and charges on identical inputs. | Landed in [#806](https://github.com/EffortlessMetrics/tokmd-swarm/pull/806). Retain the accounting and rendering checks when measuring the spread strategy. |

Each landed reference identifies a swarm repair. Check the issue for
current status and the [admission record](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670) before assigning any
change to a release.

## Acceptance Matrix

| Consumer | Evidence to retain |
| --- | --- |
| Inspect a repository | Stable grouping and exclusions, including a repeated run with output under the input root. |
| Review a change | Exact base and head, plus recovery from dirty, shallow or missing history. |
| Evaluate a gate | Configuration provenance independent of the invocation directory. [#681](https://github.com/EffortlessMetrics/tokmd-swarm/pull/681) covers the configured ratchet baseline. Exercise missing and incompatible evidence too. |
| Prepare context | Compare selection, charges, observed source bytes, emitted bytes and omission reasons under greedy and spread selection. |
| Refresh a bundle | Inject failures on initial creation, replacement and rollback. Inspect the public manifest and all referenced payloads at each boundary. |
| Interpret metrics | Add unreadable, unsupported or excluded files to a known fixture and check that the smaller measured scope cannot fabricate an improvement. |
| Use installed artifacts | Exercise the exact candidate under [#678](https://github.com/EffortlessMetrics/tokmd-swarm/issues/678) and installed consumers under [#680](https://github.com/EffortlessMetrics/tokmd-swarm/issues/680), including the supported [browser capabilities](../browser-capability-matrix.md). |

## Validation

Run the existing integration targets from the repository root. All three
targets are present on swarm main. Confirm that each target executed its
named regressions and reported no failures.

```sh
cargo test --locked -p tokmd --all-features --test context_budget_accounting
cargo test --locked -p tokmd --all-features --test context_head_tail_bounds
cargo test --locked -p tokmd --all-features --test context_required_reads
cargo --locked xtask doc-artifacts --check
cargo --locked xtask docs --check
```

The first target covers greedy and spread selection with ASCII and
multibyte data. The second checks a giant line, truncation and repair.
The third checks failed reads and an absolute input root. Record the
source revision, settings, test counts and actual outcomes. Validate
receipt fields against their schema, including any omitted defaults.

Use bounded, isolated fixtures and controlled faults before broader
benchmarks. Report timing or memory only when measured. These checks
cover the local workspace. The [release dependency graph](https://github.com/EffortlessMetrics/tokmd-swarm/issues/523)
defines installed-artifact and publication evidence separately.

## Stop Conditions

Keep a change open when a required regression did not run, the current
candidate failed a required check, or a review finding remains unresolved.
Recheck interactions when a base change affects the behavior under test.

Route changes to schema compatibility, metric interpretation or release
scope to [#670](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670). That decision precedes release admission. Source
investigation and independently scoped repairs can continue on swarm.

## Closeout

Record the protected squash, its tests and remaining constraints on the
owning issue. Preserve past observations with their original scope. Use
the [operating guide](../NEXT.md) for the current workflow.
