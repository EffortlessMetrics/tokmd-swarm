# Product contract for tokmd

## The Core Promise

Use tokmd to inspect a repository, review a change, evaluate its evidence
and prepare bounded context for a person or a coding agent. The same CLI
works on its own and as a producer in the Effortless Metrics stack.

## The Problems We Solve

| Question | What tokmd supplies |
| --- | --- |
| What is in this repository? | A language summary, module rollups and an exportable file inventory. |
| What changed? | A comparison of specified inputs and a review packet with evidence about the change. |
| What supports this result? | Versioned receipts with the settings and outcomes their schemas define. |
| What will fit in context? | A selection with estimated charges, then an audit of the rendered output where available. |
| Where should I look next? | Measurements of structure, distribution, churn and other signals with their coverage limits. |

## Product Invariants

Use these requirements to evaluate a result. The
[implementation plan](plans/product-evidence-alignment.md) distinguishes
tested behavior from open questions.

### 1. One Scan, Many Views

Use the same inventory for language, module and export views. Content
analysis and Git history can require additional reads. Report their scope
and availability separately.

### 2. Reproducible results

For the same content, Git identities, settings, capabilities and tool and
schema versions, the semantic result should agree across runs. Preserve
ordering and tie-breaks, normalized paths, redaction settings, file
selection, estimates, warnings, omissions and their reasons. Compare
documented run metadata such as timestamps separately. A digest still
covers the actual bytes defined by its contract.

### 3. Checkable receipts

Check the schema for the receipt family. A streaming export row has
different fields from a handoff manifest. Validate the required input
identity, settings and outcomes before trusting a result. A digest can
confirm that covered bytes match. Freshness and execution require
independent evidence.

A producer can successfully write a receipt describing a failed command.
A gate must inspect that result, reject missing or contradictory required
evidence and keep skipped work distinct from successful execution.

### 4. Interpretable measurements

A density of 12% or 47 changes to a file needs context. Use compatible
populations for the numerator and denominator of a ratio. Distinguish
unreadable, unsupported, skipped and truncated inputs from measured ones.
If a tool measured fewer files, check the change in scope before treating
a lower score as improvement. Leave unavailable complexity unknown.

### 5. Code evidence

Tokmd produces evidence about code. In the wider Effortless Metrics stack,
`evidencebus` validates, collects, bundles and exports results from multiple
producers. The consuming workflow owns the global merge decision.

### 6. Reconcile selected and emitted context

A selection records intent. Keep inventory estimates, policy estimates,
packing charges and measured output bytes distinct. Account for headers and
truncation markers. Bound the bytes retained for excerpts even when a
single source line is very long.

For each required read, emit the selected content or report failure.
Identify any explicitly supported partial outcome. A complete bundle
must agree with its inventory, counts and diagnostics. After a failed
replacement, check the manifest and every payload before accepting a
generation. [Injected failures](../crates/tokmd/src/bundle_generation/tests.rs)
exercise restoration of the earlier files. Crash durability remains unverified.

## Safety Posture

Inspect a source bundle before sharing it. Redaction changes names within
the documented scope. The source itself may still contain sensitive text.
Filters, resource limits and warnings have different effects. For example,
`context --max-output-bytes` warns after writing, so the output can exceed
that threshold.

## Capabilities

These examples describe the source build covered by the
[recorded Linux run](plans/product-evidence-alignment.md#recorded-source-check).
Each link points to a test of the stated behavior. A release needs its
own installed-consumer checks.

| Capability | Example covered by a test |
| --- | --- |
| Human summary | [Language and module tables in Markdown](../crates/tokmd/tests/markdown_output.rs) |
| Machine receipt | [CycloneDX component inventory and metadata](../crates/tokmd/tests/cyclonedx_integration.rs) |
| Pipeline feed | [CSV headers and JSONL metadata and file rows](../crates/tokmd/tests/cli_output_formats.rs) |
| Monorepo view | [Module grouping by depth and normalized keys](../crates/tokmd/tests/bdd_module_scenarios_w50.rs) |
| Redaction | [Names and exclusions in run metadata](../crates/tokmd/tests/cli_run_redaction.rs) |
| Derived analytics | [Documentation density and COCOMO estimates](../crates/tokmd/tests/cross_crate_w58.rs) |
| Git history | [Hotspot order, coupling, freshness and author counts](../crates/tokmd-analysis/src/git/tests/bdd.rs) |
| Context packing | [Policy estimates charged by greedy and spread selection](../crates/tokmd/tests/context_budget_accounting.rs) |
| Advisory syntax | [Partial receipts, exclusions and read failures](../crates/tokmd/tests/cli_syntax_integration.rs) |
| Visualization | [SVG badge output and invalid metrics](../crates/tokmd/tests/cli_badge_e2e.rs) |

## Analysis Presets

Choose a preset by its focus. Each requests its own set of analyses.
Build features, available inputs and read limits determine what can be
measured. See the [CLI reference](reference-cli.md#tokmd-analyze) for the
options and the [preset grid](../crates/tokmd-analysis/src/grid/presets.rs)
for the analysis flags. Both `tokmd analyze` and `tokmd packet generate`
request the detailed effort report by default for `estimate` and `bun-ub`.

| Preset | Focus | Use Case |
| :--- | :--- | :--- |
| `receipt` | Core metrics plus duplicate, Git, complexity and API evidence when available | Repository overview |
| `estimate` | Effort in person-months, schedule and staffing | Project planning |
| `bun-ub` | Manual review candidates | Review packet |
| `health` | TODO density and complexity | Code hygiene review |
| `risk` | Git metrics and complexity | Risk assessment |
| `supply` | Assets and dependencies | Dependency audit |
| `architecture` | Import graph and API surface | Structure analysis |
| `topics` | Semantic topics | Domain discovery |
| `security` | Licenses and entropy | Security review |
| `identity` | Archetype and fingerprint | Project profiling |
| `git` | Predictive churn | Trend analysis |
| `deep` | Broad content, structure and Git analysis | Comprehensive review |
| `fun` | Novelty outputs | Team morale |

## Boundaries (Non-Goals)

Formatting, linting, test execution and dependency advisory databases
belong to their respective tools. The exit status of a routed test remains
part of the evidence. Tree-sitter syntax landmarks are advisory. Adding
them to default receipts requires schema review. Whole-program type
checking, developer rankings and absolute quality judgments are out of
scope.

## Acceptance and Implementation Gaps

The [product-evidence plan](plans/product-evidence-alignment.md) starts
from the 2026-10-10 audit of `5f5ca66c`. It links the specific fixes,
remaining issues and proof boundaries. For installed-artifact acceptance,
exercise the user journey through inspection, review, evidence and
handoff. Include failure and recovery cases. Browser checks follow the
[capability matrix](browser-capability-matrix.md) for the loaded bundle.

Refactor around coherent responsibilities. A smaller function count or a
lower complexity score alone cannot establish a better design. Measure
performance on bounded, repeatable inputs and verify that the semantic
output stays the same.

## Future Direction

The [roadmap](../ROADMAP.md#current-roadmap-status) owns prioritization.
Earlier proposals include server integration, watch mode, plug-ins and
context-aware suggestions. Each needs a concrete use case and acceptance
criteria before implementation.
