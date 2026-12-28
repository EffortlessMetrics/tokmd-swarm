# Spec: RIPR repository inventory profile

- Status: draft
- Metric definition version: 1
- Related proof scopes: `ripr_inventory_profile`, `file_policy`
- Tracking: [tokmd#2863](https://github.com/EffortlessMetrics/tokmd/issues/2863), [ripr-swarm#2348](https://github.com/EffortlessMetrics/ripr-swarm/issues/2348)

## Contract

The `ripr_inventory_v1` profile measures the existing tokmd export and module
receipts on an exact RIPR checkout. It scans recognized file types under the
RIPR crate, VS Code extension, and xtask source roots. Hidden files are
excluded. The profile ignores ambient ignore files and tokei configuration.
The proof supplies the full tokmd configuration and its explicit exclusions.

| Category | Selection |
| --- | --- |
| Generated | Exclude `generated/` and `*.generated.rs` / `*.generated.ts`. |
| Test | Exclude `test/`, `tests/`, `*_test.rs`, `*_tests.rs`, `*.test.ts`, and `*.spec.ts`. Inline tests contribute to their containing file. |
| Fixture | Exclude `fixture/` and `fixtures/`. |
| Vendored | Exclude `vendor/`, `vendored/`, and `node_modules/`. |
| Build output | Exclude `target/`, `dist/`, and `out/`. |
| Remaining source-root inventory | Include recognized visible files under the three roots. |

Directory patterns match at any depth inside the checkout. The proof
prefixes the rules with the literal checkout path for each scan so that
an ancestor named _target_ cannot remove the entire inventory.
The exclusion digest covers the portable profile rules. The machine-local
checkout prefix is absent from the proof record.
The selection uses the written patterns. In particular, `nested/tests.rs`
is selected, while `nested/tests/check.rs` and `nested/cli_tests.rs` are
excluded. A file named `fixtures.rs` also remains selected. Use
`selected_basenames` to see the counts and parent lines for those two exact
basenames. They are already included in the totals. A name alone cannot
establish the purpose of the file. Changing the selection needs a new
exclusion digest and a separate baseline.

File identity uses the repository-relative forward-slash path and the tracked
blob ID. Module identity uses two components under `crates` and `editors`,
and the first component elsewhere. Keep both paths on a rename and record a
deletion as absence at head. An extraction can redistribute lines within the
same module with no aggregate line reduction. Architectural claims require
separate evidence.

| Metric ID | Unit | Definition |
| --- | --- | --- |
| `file.lines` | lines | Parent total of code, comment and blank lines, including embedded languages once. |
| `file.code` | lines | Parent code lines, including code in embedded languages once. |
| `module.lines` | lines | Sum of selected parent rows' line totals. Embedded languages contribute no separate rows. |
| `module.files` | files | Count of selected parent files grouped by module. |

The five-line Markdown fixture contains a fenced one-line Rust function.
Its parent contributes five lines and one code line. Adding a separate
child contribution would double-count the Rust line.

Version 1 uses no measurement thresholds. RIPR's current `module-health`
counts newline characters in Rust and TypeScript files and applies a default
`>= 2000` line flag. It separately applies `>= 12` to a heuristic union of
implementation targets and public item prefixes. Those signals and thresholds
remain RIPR-specific. Tokmd's file lines and the RIPR newline count have
different definitions.

## Observation owners

The [RIPR source snapshot](https://github.com/EffortlessMetrics/ripr-swarm/commit/a820aa8eec739ab8fb2dac0d197947d7579081e2)
separates inventory, review, and actions. Only the four metric IDs above
belong to version 1. The other rows describe existing calculations and the
decision to make before adopting a metric. Do not combine their results into
a version 1 score.

| Observation or action | Owner | Unit and boundary |
| --- | --- | --- |
| File and module size | tokmd | Selected parent lines, code lines and files under the three roots, with the rules above. |
| [Module health](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/xtask/src/reports/module_health.rs#L70-L94) | RIPR | Newlines and responsibility clusters per Rust or TypeScript file, with separate advisory thresholds. |
| [Capability metrics](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/xtask/src/main.rs#L8250-L8262) | RIPR | `metrics` lists capability records and their statuses. It stops on parse errors. [`check-capabilities`](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/xtask/src/main.rs#L14506-L14518) separately checks statuses and matrix alignment. |
| [Function complexity](../../crates/tokmd-analysis/src/complexity/mod.rs) | tokmd | Heuristic points and function counts over the analyzed text. Record missing or clipped inputs before comparing averages. |
| [Exact duplicates](../../crates/tokmd-analysis/src/content/duplicates.rs) | tokmd | Whole-file groups, paths and bytes within the content limits. A clipped prefix cannot establish equality. |
| [Duplicate test discriminators](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/xtask/src/main.rs#L9130-L9154) | RIPR | Groups of eligible tests by owners reached, oracle characteristics and observed values. Mutation and evidence decisions remain local. |
| [Risk](../../crates/tokmd-cockpit/src/risk.rs) and [effort](../../crates/tokmd-analysis-types/src/effort/results.rs) | tokmd | Cockpit risk is a 0–100 score using health and files with over 300 changed lines. Effort uses a separate model with person-months, schedule months and staff estimates. Retain its size basis and assumptions. |
| [Change surface](../../crates/tokmd-cockpit/src/change_surface.rs) and [review plan](../../crates/tokmd-cockpit/src/review_plan.rs) | tokmd | Paths, insertions and deletions for a named Git range. Review complexity is 1 through 100 changed lines, 3 through 300, then 5. It measures churn. The separate Rust gate measures cyclomatic complexity. |
| [Review map](../../crates/tokmd-cockpit/src/render/review_map.rs) | tokmd | Ranks review-plan paths by evidence category, then priority, complexity, changed lines, path and original index. Includes evidence status, source index and proof references. |
| [Import targets](../../crates/tokmd-analysis/src/imports/mod.rs) and dependency observations | tokmd | Import parsing depends on language. Define how to resolve edges and count fan-in and fan-out before comparing dependency metrics. |
| [Proof routing](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/xtask/src/reports/proof_route.rs#L141-L178) | RIPR | Routes selected changed paths to repository checks. Keep the exact range and its path rules. |
| [Shape actions](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/xtask/src/main.rs#L2852-L2864) and [action log](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/xtask/src/main.rs#L19504-L19517) | RIPR-local mutation | Formatting and tracked allowlist sorting can rewrite files. The report lists what the command did. Inventory can observe the resulting diff independently. |
| Readiness and merge decisions | cockpitctl | Compose evidence under the receiving policy. No inventory threshold authorizes a merge. |
| Workflow selection and orchestration | Flow Studio | Schedule the work separately from measurement. |

## Inputs

Run the local controls from the tokmd workbench. The command builds the CLI
with the workspace lockfile and reads its location from Cargo. To use an
existing binary, pass its path after `--corpus-only`.

```bash
python3 scripts/ripr_metric_profile_proof.py --corpus-only
```

For a full observation, provide a source-built tokmd binary and a clean,
disposable RIPR checkout at the requested commit. Set `RIPR_HEAD` to the
full Git commit ID before running the commands.

```bash
cargo build --locked -p tokmd
python3 scripts/ripr_metric_profile_proof.py target/debug/tokmd /path/to/ripr "$RIPR_HEAD"
```

The selected roots are:

```text
crates/ripr/src
editors/vscode/src
xtask/src
```

## Outputs

The proof emits a deterministic JSON record with repository remote and HEAD,
tokmd version and binary SHA-256, profile and exclusion SHA-256, and selected
file and module identities. Each observation includes the two basename
subsets under `selected_basenames`. The corpus records one representative
path per category in `category_controls` and a path for each individual
exclusion in `rule_controls`. A local-only run sets `ripr` to `null`.

## Proof Requirements

The proof verifies every tracked regular file under the roots against its Git
blob before and after the measurements. It rejects absent files even when
Git status reports a clean checkout, as exercised by a skip-worktree control.
The proof repeats both CLI calls after removing their generation
timestamps and verifies module aggregation against export. The two-commit
corpus removes each of the five categories and each of the 17 rules in
turn. Only the affected paths may appear. It checks an exact rename,
deletion, a file split, both selected basename subsets, and expected
repository-relative file and module names.

## Checking line counts on the same paths

Pass `--compare-lines` on a full observation to compare the selected
parent rows with the bytes verified against Git. The normal JSON on
stdout stays the same. Keep the diagnostic on stderr alongside it.

```bash
python3 scripts/ripr_metric_profile_proof.py --compare-lines \
  "$TOKMD" "$RIPR" "$RIPR_HEAD" >profile.json 2>lines.txt
```

Check the exit status before using either file. The diagnostic identifies
the RIPR commit and tokmd executable, then shows the selected and tracked
file counts. Its totals cover only selected files. It lists every path
where the three counts disagree, in path order, with JSON quoting.

- Parent lines come from the scanner. They include embedded contributions once.
- LF counts each newline byte, including one per CRLF pair.
- Physical lines count LF bytes plus one for a nonempty final fragment.
  Empty files contribute zero.

On [RIPR #22303](https://github.com/EffortlessMetrics/ripr-swarm/compare/a201b7fd704fe72cab614aef5cd4b173fa6effbc...94213c23409ca544858d0d0a00f62061388f9deb),
the Linux 1.15.0 release executable and the installed
[`c1205c0b`](https://github.com/EffortlessMetrics/tokmd-swarm/commit/c1205c0be0bbe7d3967839555d788ed7cbb124e6)
build agreed. Use the [binary digests](https://github.com/EffortlessMetrics/tokmd/issues/2863#issuecomment-8148916219)
to distinguish them.

| Same profile at each commit | Parent | Head | Change |
| --- | ---: | ---: | ---: |
| Tracked regular files under the roots | 4,209 | 4,210 | +1 |
| Selected files | 3,224 | 3,225 | +1 |
| Selected parent lines | 2,492,333 | 2,492,813 | +480 |
| Selected physical lines | 2,494,959 | 2,495,441 | +482 |

At head, 691 Rust files had fewer parent lines than physical lines.
One other file lacked its final newline, bringing the LF total to
2,495,440. The [new Rust file](https://github.com/EffortlessMetrics/ripr-swarm/blob/94213c23409ca544858d0d0a00f62061388f9deb/crates/ripr/src/analysis/language/python/boundary/one_sided_raise.rs)
had 213 parent lines and 215 physical lines. Six of ten changed paths
were in scope. Use the full Git diff for all 904 additions and 81 deletions.
The diagnostic leaves the profile metrics and RIPR thresholds unchanged.

## A change outside the selected roots

Compare [RIPR #20918](https://github.com/EffortlessMetrics/ripr-swarm/compare/40e39af9691ee1d0fcce2d22e6c68482ee68e089...a820aa8eec739ab8fb2dac0d197947d7579081e2)
at each exact checkout using the same executable. The Git patch adds 13
lines and removes one in [crates/ripr/tests/mcp_workspace_config.rs](https://github.com/EffortlessMetrics/ripr-swarm/blob/a820aa8eec739ab8fb2dac0d197947d7579081e2/crates/ripr/tests/mcp_workspace_config.rs).
The new test checks that 10,000 names generated for one label are distinct.
The file is outside [crates/ripr/src](https://github.com/EffortlessMetrics/ripr-swarm/tree/a820aa8eec739ab8fb2dac0d197947d7579081e2/crates/ripr/src).
All 2,884 selected paths, their blob IDs and 2,321,662
parent lines were unchanged for each executable below. Use the full diff
to review the test even when every selected metric agrees.

Each Linux executable printed `tokmd 1.15.0`. Record its SHA-256 to
distinguish the release asset, registry install and workspace build.

| Executable | SHA-256 |
| --- | --- |
| [Release asset](https://github.com/EffortlessMetrics/tokmd/releases/tag/v1.15.0) | `4819d9531c70aac9efac77ec70cfffd2baed5a9a0b24c6b4a453df55d7985d11` |
| Locked Cargo install from crates.io | `dd14c64f990f33a82c1be88111ba1a21de05acd11434e04d8568b754791013f3` |
| Locked debug install from [2de7ae25](https://github.com/EffortlessMetrics/tokmd-swarm/commit/2de7ae259aac3017b8efced049b2fea04be439c9) | `46e13dca937600c4ed728ef82cdcaae19ca1977c6953de53480dfd23370c25e1` |

## Reading a real extraction

Run the full observation above on clean checkouts of
[661a017d](https://github.com/EffortlessMetrics/ripr-swarm/commit/661a017d6528fa2d74cd4c20b8d49cd5ba7d238a)
and its [ledger extraction](https://github.com/EffortlessMetrics/ripr-swarm/commit/b15693c8c16ce32d7a7b986662bab5480da47823).
Compare only records with the same binary, profile and exclusion digests.
Check the paths and Git blob IDs before interpreting totals. The Linux
1.15.0 release asset with SHA-256
`4819d9531c70aac9efac77ec70cfffd2baed5a9a0b24c6b4a453df55d7985d11`
gave the following parent line counts under [crates/ripr/src/cli](https://github.com/EffortlessMetrics/ripr-swarm/tree/b15693c8c16ce32d7a7b986662bab5480da47823/crates/ripr/src/cli).

| Path | Parent | Extraction | Change |
| --- | ---: | ---: | ---: |
| `commands.rs` | 2,493 | 2,101 | −392 |
| `commands/pr/ledger.rs` | absent | 427 | +427 |
| `commands/pr/mod.rs` | absent | 13 | +13 |
| `help/tests.rs` | 1,928 | 1,929 | +1 |

The [crates/ripr](https://github.com/EffortlessMetrics/ripr-swarm/tree/b15693c8c16ce32d7a7b986662bab5480da47823/crates/ripr) module grew from 2,215 files and 1,715,138 lines to
2,217 files and 1,715,187 lines. The source file shrank while the module
gained 49 lines. The changed policy file lies outside the selected roots.
At the extraction head, 855 files named `tests.rs` contributed 809,912
of the 2,294,824 selected lines across all three modules. Those totals
cannot stand in for production-only size or architectural quality.

## Comparing RIPR reports on that extraction

Keep the three-root inventory separate from change review. The [RIPR
packet](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/xtask/src/reports/pr_evidence.rs#L435-L473)
reads the three-dot Git range with the ACMR filter and NUL-separated
paths. Its [path digest](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/xtask/src/reports/pr_evidence.rs#L838-L856)
uses sorted, distinct UTF-8 paths with a NUL after each path. That scope
includes all five changed files here, including the policy file. It
excludes deletions. Keep both names for renames in the full diff.

[Module health](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/xtask/src/reports/module_health.rs#L193-L274)
walks the same three roots for Rust and TypeScript. It skips directories
named `node_modules`, `dist`, `out` and `test`. It keeps many files
excluded by the profile. Its schema 0.2 counts newline characters and
counts distinct responsibility clusters per file. Its flags use inclusive
thresholds. A file with 2,000 newlines is flagged.

| Comparison | Parent | Extraction |
| --- | ---: | ---: |
| Module health paths | 3,734 | 3,736 |
| Profile paths | 2,834 | 2,836 |
| Paths in both | 2,833 | 2,835 |
| Shared paths with different line counts | 598 | 598 |
| Profile lines minus newline counts on shared paths | −2,280 | −2,280 |
| Shared paths changing sides of the 2,000-line threshold | 0 | 0 |

The same [RIPR tool build](https://github.com/EffortlessMetrics/ripr-swarm/commit/c138abcdaa7af6d8b21dedd3fa2e64cd5395cacb)
read both checkouts. Its SHA-256 was
`086be42de10d065ca6f9807319e5a9dc7d0500f03d5b26e5448732d96d68eee2`.
The module health source matched both commits. The single profile-only
path on each side was a sample JUnit XML file. Each side had 901 paths
unique to module health. The absence of threshold crossings on shared paths
does not establish agreement on scope or line units.

| Other operation | Owner and unit |
| --- | --- |
| [Capability metrics](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/xtask/src/main.rs#L8211-L8224) | RIPR parses the manifest and reports its capability records. Both inputs produced the same 87 records. |
| [Repository exposure](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/xtask/src/main.rs#L10438-L10497) | RIPR inventories seams and classifies the strength of test evidence for each seam. These observations cannot be derived from file size. |
| [Shape](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/xtask/src/main.rs#L2825-L2838) | RIPR runs formatting, [sorts text allowlists](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/xtask/src/main.rs#L19378-L19402) and writes an action report. A reader can inspect that report without invoking the mutating command. |

## Reviewing all five changed files

For a separate review, pass all five paths to the CLI. At both ends of
the comparison below the CLI printed `1.15.0`. The source binary was
built on Linux from [d84a0aae](https://github.com/EffortlessMetrics/tokmd-swarm/commit/d84a0aaec3585a686adc65f6f6929df8fa8fef11)
with SHA-256 `8ddfee39ee5e5da5b2512cd43c962241259958e8431088f69b28a9d79ed9f053`.

- The five export parents totalled 4,711 lines. Four embedded Markdown
  rows described 193 of those lines. The release counted 4,904 in its
  default module total. The source build counted 4,711. Both language
  reports counted five parent files but only 4,470 lines because they
  omit the zero-code Plain Text group. Use export parents for this check.
- Both cockpit reports named the five real destinations. With the optional
  API checker absent, both reported a pending check. The release counted
  one tested path. The source build correctly credited none.
- Both standard spread handoffs at 60,000 tokens included all five paths
  and exposed 450 of the 452 added lines. Both missed the two additions
  in [the help tests](https://github.com/EffortlessMetrics/ripr-swarm/blob/b15693c8c16ce32d7a7b986662bab5480da47823/crates/ripr/src/cli/help/tests.rs#L957).
  The source work order disclosed 90,260 omitted bytes. Inspect the full
  Git diff to recover the new parser source and its use at line 1,186.
- The health packet completed analysis and parsed all four Rust files.
  Syntax coverage was partial because the plain text policy file has no
  supported parser. A separate
  Python MCP SDK adapter invoked four CLI tools. Neither executable
  provided a native MCP subcommand.

## What a receiving reviewer can recover

The release asset and the `d84a0aae` build were used on the [nine-path
relocation](https://github.com/EffortlessMetrics/ripr-swarm/compare/77336e84d9403e3ef26d7f26ec77614b5bed2082...3eaad5c64276837bbf368523d7ea090c74597345).
The module reports agreed on nine files and 33,074 lines of code. Git showed
six edits and three renames. Only six paths from the released cockpit review
plan opened at the head commit. The source build opened all nine, and their
bytes matched the destination blobs. Compare the review plan to the actual
destinations even when the code totals match.

When another reviewer receives a packet, run
`cargo --locked xtask review-packet-check --dir "$packet" --json "$check"`
in the tokmd workspace. Use absolute paths for the received directory and
a new check receipt outside it. Require a successful exit and `ok: true`
in that fresh receipt. A failed check can leave an older receipt in place.
Read the advisory verdict separately from the artifact integrity check.

In the RIPR checkout, follow each review map item’s `source_index` to the
corresponding `cockpit.json` review plan entry. Check that the paths agree
and open the intended Git blob. For the nine-path relocation, verify the
packet’s base and head against the expected commits, then read the raw
NUL-delimited status and path fields with

```bash
base=77336e84d9403e3ef26d7f26ec77614b5bed2082
head=3eaad5c64276837bbf368523d7ea090c74597345
git diff --find-renames --name-status -z "$base" "$head" --
```

Expect six `M` records and three renames (one `R099` and two `R100`).
Each rename has the old path followed by the new path. Use the new path
at the head even if the released map shows Git’s brace notation. For a
deletion, read the base blob instead. Keep the original packet and record
any discrepancy.

To carry those references into handoff, add
`--review-packet-dir "$packet" --review-packet-check "$check"` to the
handoff command. Inspect `review-links.json` at the destination. These links
point outside the bundle. Moving the handoff alone leaves the packet and
receipt behind. Compare `map.jsonl` with the actual excerpts in `code.txt`
before relying on a file’s contents.

On the [seven-path
change](https://github.com/EffortlessMetrics/ripr-swarm/compare/0fbd4186ba5ac1e6c3c4437e405cf8aca65d2777...c138abcdaa7af6d8b21dedd3fa2e64cd5395cacb),
the source handoff at a 60,000-token budget omitted 1,589,435 bytes. Only
154 of 403 added lines appeared in the excerpts. The complete patch adds
13 `case(` calls and six `control(` calls in `literal_row_honesty.rs`.
None of those calls or their labels appeared in the excerpts. Read the
complete patch before drawing a conclusion about added tests.

To reproduce this check, set `TOKMD` to the absolute path of the executable
and start Bash in a clean RIPR checkout at the indicated head. Use a new
output directory outside the checkout for each executable. Confirm its digest
against the identity recorded above.

```bash
set -euo pipefail
before=0fbd4186ba5ac1e6c3c4437e405cf8aca65d2777
after=c138abcdaa7af6d8b21dedd3fa2e64cd5395cacb
test "$(git rev-parse HEAD)" = "$after"
test "$(git rev-parse HEAD^)" = "$before"
test -z "$(git status --porcelain)"
sha256sum "$TOKMD"
out=$(mktemp -d)
mapfile -d '' -t paths < <(git diff --find-renames --name-only -z "$before" "$after" --)
test "${#paths[@]}" = 7
for path in "${paths[@]}"; do
  test -f "$path"
  test ! -L "$path"
  git cat-file blob "$after:$path" | cmp - "$path"
done
"$TOKMD" handoff --preset standard --strategy spread --budget 60000 \
  --config none --no-progress --output-dir "$out/handoff" "${paths[@]}"
git diff --no-textconv --no-ext-diff --no-color --binary --full-index \
  --unified=3 --find-renames \
  "$before" "$after" -- > "$out/complete.diff"
sha256sum "$out/complete.diff"
git diff --no-textconv --no-ext-diff --no-color --unified=0 \
  "$before" "$after" -- crates/ripr/tests/literal_row_honesty.rs \
  | grep -Ec '^\+[[:space:]]*(case|control)\($'
printf 'Full patch and handoff saved in %s\n' "$out"
```

The count should be 19. With the paths and refs above, the complete patch
had SHA-256 `70977e1d1117a8d79a0a90517fa7717a71d91a439ef90c83b1c5649ac2f00aae`
at Git abbreviation lengths 8, 9, and 12. Keep `--full-index` when comparing
patch bytes across checkouts. Otherwise Git can shorten the blob IDs
differently even when the two trees match.

### Physical paths and displayed language rows

Use the same checkout and `paths` array to compare two selections at **one
commit**. The first six paths omit only
[docs/specs/RIPR-SPEC-0197-owner-return-pins.md](https://github.com/EffortlessMetrics/ripr-swarm/blob/c138abcdaa7af6d8b21dedd3fa2e64cd5395cacb/docs/specs/RIPR-SPEC-0197-owner-return-pins.md).
The final path adds one file with 6,140 lines and 39 lines of code.

```bash
test "${paths[6]}" = docs/specs/RIPR-SPEC-0197-owner-return-pins.md
for n in 6 7; do
  "$TOKMD" --config none --no-progress export --format json --children parents-only \
    "${paths[@]:0:n}" > "$out/parents-$n.json"
  "$TOKMD" --config none --no-progress lang --format json \
    "${paths[@]:0:n}" > "$out/lang-$n.json"
  jq '[.rows | length, (map(.lines) | add), (map(.code) | add)]' "$out/parents-$n.json"
done
"$TOKMD" --config none --no-progress diff --format json \
  "$out/lang-6.json" "$out/lang-7.json" | jq '.totals | {delta_files, delta_lines, delta_code}'
```

Both builds returned 32,154 and 38,294 parent lines. The language diff
reported two additional files and 6,142 additional lines. The smaller
selection includes `changelog.d/19988-row-pins.md`, a two-line file with
zero code. Its Markdown group is absent from the smaller language report.
When the specification joins it, the whole Markdown group appears. Use
export parents for the path inventory and the language diff to explain
changes in displayed groups. Neither result measures test coverage.

## Compatibility

The JSON is local proof output. Keep earlier results bound to their binary
and configuration. Cross-platform checks, normalized parity and cutover
remain open. The ownership inventory grants no authority to mutate RIPR.
