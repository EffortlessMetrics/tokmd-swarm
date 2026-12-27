# Source review for tokmd 1.16.0

**On 25 December 2026 the maintainer chose 1.16.0 and retained the CLI changes.**
[The version decision](https://github.com/EffortlessMetrics/tokmd-swarm/issues/523)
settles the target only. This checkpoint still reports 1.15.0. The source
remains unfrozen and publication requires separate authorization.
[Source admission](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670)
records what is in the range and which results can be reused.
[The release operator](https://github.com/EffortlessMetrics/tokmd-swarm/issues/535)
owns execution under the [release checklist](release-checklist.md).

## Which changes are under review?

| Git object | Identity |
| --- | --- |
| [Released 1.15.0 commit](https://github.com/EffortlessMetrics/tokmd/commit/70113a874583b36f6aedabbf9f70b62435314326) | `70113a874583b36f6aedabbf9f70b62435314326` |
| [Publication main and only merge base](https://github.com/EffortlessMetrics/tokmd/commit/ff0588903142cedda2dbc4903bbb7128fa1cbb3e) | `ff0588903142cedda2dbc4903bbb7128fa1cbb3e` |
| [Swarm main through PR 950](https://github.com/EffortlessMetrics/tokmd-swarm/commit/d8dbcf2ebd6e9d60354f976a4eae4ba161d93ec1) | `d8dbcf2ebd6e9d60354f976a4eae4ba161d93ec1` |
| Swarm tree | `8e6f7407fb0df92d104d16d458e1473c347d85d1` |

Publication contains 53 commits after the release. Its 19 net paths leave
`crates/`, the workspace manifest and the lockfile unchanged. Compare behavior
with the released client. Use publication main to plan the import.

Swarm adds 243 single-parent commits. Publication has no unique commits.
The swarm commits touch 921 distinct paths. At the end, 916 differ
(345 added, 570 modified and one deleted). Five paths were added and
later removed. PRs 826/835, 793/854 and 935/941 accounted for three
implementation files. PR 867 added a WASM policy file that PR 929 removed.
PR 895 added a CLI release note that PR 939 removed.

## Included source and compatibility

Each number identifies one [swarm PR](https://github.com/EffortlessMetrics/tokmd-swarm/pulls?q=is%3Apr+is%3Amerged).
The following groups partition the 243 commits. Review the history together.
A separate distribution decision applies to the experimental bindings.

| Surface | PRs | What to verify on upgrade |
| --- | --- | --- |
| CLI selection and recovery | 648 652 653 654 656 659 660 661 662 663 664 665 706 708 719 740 742 884 886 911 916 934 943 | Supply valid inputs and profiles. Check configured redaction and regenerate tool bindings against schema v2. |
| Streams and writes | 715 717 723 803 815 895 898 936 | Check exit status on a closed pipe. Completed files survive diagnostic failures. |
| Saved inputs and replay | 578 583 759 807 860 861 887 891 | Compare the selected receipt. Avoid relying on fallback to a sibling or generated file. |
| Scan roots and files | 587 666 700 702 713 739 744 793 820 | Recount overlapping roots, unreadable selections and native paths. Check generated destinations and Git unignore rules. |
| Embedded languages | 776 923 947 | Count embedded code once per parent in the inventory and the effort estimate. Keep orphan contributions without adding files. Check real group names against folded summaries. |
| Gates and Action | 595 681 782 862 879 881 889 922 948 | Repeat preset and path checks from root and nested directories. Check early stopping, integer precision, invalid versions and active writers. |
| Context and handoff | 657 690 693 695 732 789 802 806 818 821 864 865 914 | Check selected roots, rendered overhead and omitted source. Preserve verified output if a refresh fails. |
| Git and reviews | 607 616 724 773 825 833 841 854 876 878 883 909 920 937 946 | Open the rename destination. Check path attribution, LCOV spelling and the effect of unmeasured files on diff coverage. Keep omitted lines and incomplete history visible. |
| Analysis | 804 809 810 826 829 835 842 855 856 857 858 863 869 892 928 935 941 | Check effort roots, coverage, byte limits, selected inputs, redaction and function metrics before reusing baselines. |
| Integrity | 720 | Check the advertised algorithm. A path containing a line feed selects `blake3-ff-v1`. |
| Syntax previews | 845 847 850 859 866 | Recheck declaration boundaries and parser eligibility separately from default analysis. |
| Rendering and paths | 733 872 930 | Preserve HTML, redaction hashes and safe suffixes. Distinguish an empty complexity sample from a measured zero. |
| Windows reports | 880 893 896 897 | New files inherit directory access. Replacements retain existing restrictions. Check both on Windows. |
| Library, FFI and WASM | 797 817 822 827 885 888 933 | Keep Rust imports and struct construction working. Check overflow and redaction. Test both locked npm builds and switch between loaded files and archives. |
| Experimental Node binding | 837 | Hold separate wrapper releases. See the TypeScript incompatibility below. |
| Dependencies and builds | 480 481 539 628 735 868 | Verify the committed graph, minimum Rust toolchain, archive behavior and published package contents. |
| Release tooling | 538 542 546 550 589 596 682 683 796 831 848 852 875 877 899 900 902 924 925 927 950 | Require a changed tree and an ancestor as the affected base. Check version, release kind and body at both ends. Verify preflight, registry, consumption, recovery and promotion separately. |
| CI and policy | 510 540 543 544 552 573 581 588 594 600 602 609 611 625 629 655 669 694 737 752 770 771 781 813 814 824 867 874 905 913 915 919 931 938 940 942 945 | Preserve explicit qualification and coverage. Check advisory runtime and keep image publication separate. |
| Development commands | 747 750 785 791 828 871 901 | Recheck workspace discovery, command locking, fixtures and review evidence. |
| Guides and history | 545 571 580 591 605 612 649 692 701 751 769 787 788 851 873 890 894 932 939 944 | Check README links in the package. Keep local packets out of later scans and verify saved handoffs. |
| Historical reports | 470 560 597 623 626 | Preserve dated scope. Issues 631 and 633 own provenance and omitted coverage. |
| Tests | 579 614 618 620 622 704 783 784 830 832 838 839 840 844 849 853 870 908 910 912 929 | Keep regression controls. Recheck their inputs and the actual installed clients. |

### Why 1.16.0

- Compare the [released Linux client](https://github.com/EffortlessMetrics/tokmd/releases/tag/v1.15.0)
  with a locked installation from `crates/tokmd` at the [version decision](https://github.com/EffortlessMetrics/tokmd-swarm/commit/0b25b78cab241eb19ad539c96637405a7c82bec0).
  Both report 1.15.0. Their SHA-256 digests start with `4819d953` and
  `ddda6a01`, respectively. On a one-line Rust file, run
  `tokmd lang --format json source.rs` with a missing, malformed or unreadable
  explicit `TOKMD_CONFIG`, or malformed project or user config. All five cases
  changed from success with a receipt to exit 1 without a receipt. Four
  controls still pass, including an unsearchable automatic config location.
- `changie next auto` selects 1.16.0. The [change policy](../../.changie.yaml)
  maps `changed` to minor. The config, packet verdict and precommit entries
  have that classification. Requesting a patch explicitly yields 1.15.1.
- With identical export rows at that earlier decision, the released
  module receipt counted 849,904 code lines. The new total of 843,847
  excludes the second count of 6,057 embedded code lines. All five
  [quickstart commands](../../crates/tokmd/README.md) passed on both clients.
  Analysis still reported partial coverage. The Markdown warning does
  not establish the debt denominator.
- [All 16 publishable crates at PR 948](https://github.com/EffortlessMetrics/tokmd-swarm/issues/523#issuecomment-8120236219)
  passed Rust API comparisons against publication main on Linux. With Rust
  1.100.1 and cargo-semver-checks 0.52.0 at patch thresholds, 3,760 checks
  passed and 704 were skipped for each of two runs, default features and
  all features. This compares Rust interfaces. CLI compatibility needs
  separate checks.
- A TypeScript 5.9.3 client using `interface LocalScan extends LangOptions`
  fails with TS2312 after PR 837 because the new type is a union. Use an
  intersection type for that client. Keep npm and PyPI releases separate
  until [binding compatibility](../specs/bindings-parity.md) is reviewed.

### Check the changed CLI behavior

- In the [effort check](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670#issuecomment-8119918807)
  two eight-line parents contributed 16 lines even with embedded languages.
  One parent plus two unmatched child rows contributed 10. Keeping only
  those unmatched rows from a generated file gave two generated lines
  and zero parent files. An ambiguous saved path can leave the estimate
  absent. Require a value explicitly if a missing estimate must fail a gate.
- [PR 948](https://github.com/EffortlessMetrics/tokmd-swarm/pull/948#issuecomment-8120224580)
  fixed six false passes in a [15-case preset comparison](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670#issuecomment-8119918807)
  on RIPR. Check `--preset` and `[gate].preset` when scanning, replaying a
  run or reading an export. Supplied JSON analysis keeps its recorded preset.
  With `--fail-fast`, the first failed error ends that rule set. Warnings
  let evaluation continue. Totals cover only evaluated rules.

### What installed readers saw

[Four installed CLIs](https://github.com/EffortlessMetrics/tokmd-swarm/issues/526#issuecomment-8109248546)
included the 1.15.0 Linux asset and registry build, plus two private 1.16.0
builds. The latter used a local registry and an isolated version change on
`985a02ed`. Keep their binary digests with their receipts. These tests do
not establish public availability or select a release commit.

- On [nine moved or edited RIPR files](https://github.com/EffortlessMetrics/ripr-swarm/compare/77336e84d9403e3ef26d7f26ec77614b5bed2082...3eaad5c64276837bbf368523d7ea090c74597345),
  all reported 33,074 code lines. The 1.15.0 readers opened six of nine
  destinations. The private builds opened all nine. For the
  [seven-path change](https://github.com/EffortlessMetrics/ripr-swarm/commit/c138abcdaa7af6d8b21dedd3fa2e64cd5395cacb)
  the 60,000-token handoff omitted all 19 new test calls. Reading the
  full diff recovered them. The [receiving check](https://github.com/EffortlessMetrics/tokmd/issues/2863#issuecomment-8109462127)
  used a separate MCP SDK adapter that invokes the CLI. The tool schema
  does not start a native MCP server. The [RIPR profile](../specs/ripr-metric-profile.md)
  selects 2,802 files at that commit. The [module-health comparison](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670#issuecomment-8059301728)
  covers 3,698 files and uses a different definition of lines.
- In a [comparison of the five original and seven resulting paths](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670#issuecomment-8110321513),
  `tokmd diff` on 1.15.0 named the selected `receipt.json` but used the
  counts from a neighboring `lang.json`. That gave +27,095 code lines.
  Both private builds used the selected report and gave +340.
- [The saved bundle audit](https://github.com/EffortlessMetrics/tokmd-swarm/issues/534#issuecomment-8110224976)
  shows why a full-file source budget can be smaller than the rendered
  estimate. File headers added 168 bytes after selection in that example.
  Run `tokmd context --output-dir DIR` and check `bundle_audit.tokens_est`
  in `DIR/receipt.json`. Single-file JSON output omits the audit.
- When exercising the [local walkthrough](https://github.com/EffortlessMetrics/tokmd-swarm/issues/680#issuecomment-8109611109),
  repeat the scan. The revised local packet destination kept all 1,973
  parent rows unchanged. Put artifacts outside the checkout for scans
  that include hidden files.

### Package and browser checks

A [private 1.16.0 rehearsal](https://github.com/EffortlessMetrics/tokmd-swarm/issues/526#issuecomment-8111681532)
combined the seven proposals from PRs 934 through 940 on PR 933 with
draft notes and version metadata. All 16 unpacked packages passed frozen
checks on Linux. The [installed CLI](https://github.com/EffortlessMetrics/tokmd/issues/2863#issuecomment-8111669663)
from that local registry opened all nine RIPR destinations. The larger
handoff showed 154 of 403 additions. The reviewer recovered all 19 new
test labels from Git.

The standalone `tokmd-wasm` package failed to compile for
`wasm32-unknown-unknown` because registry `home` 0.5.12 lacks a fallback.
The [workspace patch](../specs/dependency-maintenance.md#vendored-home-patch)
applies when building from the checkout. That path passed 74 Node tests
and ten browser checks on the locally packed runner. Repeat the
[ZIP smoke test](../browser-zip-smoke.md) on the actual release artifact.

## Exclusions and pending decisions

At 13:54 UTC on 27 December 2026, 84 public and 24 swarm PRs were open.
None had auto-merge enabled. Of the 108 heads, 85 touched a net path.
No proposal already matched this tree on every proposed path. Keep all
open heads outside this checkpoint. Recheck each owner and head before
admission through the [integration queue](https://github.com/EffortlessMetrics/tokmd-swarm/issues/761).

The source review checked [the public queue](https://github.com/EffortlessMetrics/tokmd-swarm/issues/671#issuecomment-8121992555)
against publication main before testing each clean merge against swarm.
Of the public heads, 43 conflicted with publication, 28 conflicted with
swarm after a clean public merge and 13 would add changes. Recompute
on any movement. A clean Git merge does not authorize an import.

| Pending swarm PRs | Follow-up issues | Disposition |
| --- | --- | --- |
| 949 | 903 and 761 | Recheck the proposed production exception removals on the current parent. Retain the expiry policy. |
| 843 and 846 | 674 and 675 | Authorize the proposed workflow read access separately. Require verified registry and consumer receipts before finalization and a single protected alias writer. |
| 882 | 674 | Keep as fallback only. PR 843 already separates consumer evidence by attempt. |
| 637 and 658 | 671 | Keep dependency policy and moving badge updates separate. |
| 640–643, 746 and 836 | 670 | Defer the dependency proposals. Check compatibility independently. |
| 638, 645, 650, 709, 745, 772, 778 and 780 | 631 and 633 | Keep the historical reports with the provenance and omitted-coverage review. |
| 774 and 926 | 761 and 766 | Keep the review procedure and advisory syntax work separate. |
| 786 and 790 | 688 and 689 | Keep the proposed analysis v10 changes out of this range. Resolve sample coverage, debt denominators and Rust compatibility before any schema migration. |

### What remains to be proved

- [Complexity coverage](https://github.com/EffortlessMetrics/tokmd-swarm/issues/688#issuecomment-8108682423)
  and [debt ratios](https://github.com/EffortlessMetrics/tokmd-swarm/issues/689#issuecomment-8107872941)
  need the measured population. A partial result can make comparisons
  misleading. For [maintainability](https://github.com/EffortlessMetrics/tokmd-swarm/issues/765#issuecomment-8120868421),
  the pilot compares two files. A closure can make nesting unavailable.
  Keep that value unknown instead of counting it as zero.
- [Exception review](https://github.com/EffortlessMetrics/tokmd-swarm/issues/903)
  has a separate deadline. Remaining no-panic exceptions expire at the end
  of 31 December 2026 UTC. Recheck the ledger on the selected source and
  obtain a maintainer decision on any cohort that needs a new date.
- The [held transaction rehearsal](https://github.com/EffortlessMetrics/tokmd-swarm/issues/679#issuecomment-8106308095)
  used a private composition that omitted deployment read access and
  repaired the recovery fixture. A [later rehearsal](https://github.com/EffortlessMetrics/tokmd-swarm/issues/679#issuecomment-8110984271)
  also verified the served release text and asset digests before each
  simulated update. With PR 950 and the proposed controls applied locally,
  [all 16 interruption points](https://github.com/EffortlessMetrics/tokmd-swarm/issues/679#issuecomment-8121822901)
  produced 32 complete receipts that passed verification and 48 incomplete
  ones that failed. This used 1.15.0 manifests and an in-memory publisher.
  The remote PRs have different trees.
  Resolve the schema and release checklist conflicts on the authorized
  source. Repeat the full transaction matrix including recovery.
- [Publication protection](https://github.com/EffortlessMetrics/tokmd-swarm/issues/672#issuecomment-8106199406)
  lists `Codex Review Gate` without an app binding. Identify its producer
  or obtain an explicit reviewed decision on equivalent protection. Verify
  classic protections, bypass actors and [exclusive import authority](https://github.com/EffortlessMetrics/tokmd-swarm/issues/458)
  before import. The visible public ruleset permits both merge and squash.
- [The hosted PR 872 archive](https://github.com/EffortlessMetrics/tokmd-swarm/issues/527#issuecomment-8081606301)
  and a separate [cache bypass archive](https://github.com/EffortlessMetrics/tokmd-swarm/issues/567#issuecomment-8083857432)
  now have independent readbacks. Both belong to earlier sources. The
  [local PR 924 run](https://github.com/EffortlessMetrics/tokmd-swarm/issues/527#issuecomment-8092797022)
  failed two of 17 commands. Separate controls for the scratch directory
  and advisory refresh do not change that result. [PR 950](https://github.com/EffortlessMetrics/tokmd-swarm/pull/950#issuecomment-8121887767)
  rejects empty ranges and preserves logs during recovery. Follow the
  [operator guide](../release-readiness.md) on the accepted release
  source. Require a fresh hosted preflight and an independent download.
  The [two npm build paths](https://github.com/EffortlessMetrics/tokmd-swarm/issues/527#issuecomment-8110936409)
  now check the lock before wasm-pack can change it.

## Reproduce this checkpoint

Use a clean, full Git checkout at the recorded swarm commit with both Git
objects available. Run from its root in Bash. Save the generated files
outside the checkout. The proof command prints a plan only.

```bash
set -euo pipefail
base=ff0588903142cedda2dbc4903bbb7128fa1cbb3e
head=d8dbcf2ebd6e9d60354f976a4eae4ba161d93ec1
test "$(git rev-parse --is-shallow-repository)" = false
test "$(git rev-parse HEAD)" = "$head"
test "$(git rev-parse HEAD^{tree})" = 8e6f7407fb0df92d104d16d458e1473c347d85d1
test -z "$(git status --porcelain)"
test "$(git merge-base --all "$base" "$head")" = "$base"
out=$(mktemp -d)
printf '%s\n' "$out"
git rev-list --topo-order --reverse "$base..$head" > "$out/commits"
git diff --name-status --no-renames -z "$base" "$head" -- > "$out/paths"
sha256sum "$out/commits" "$out/paths"
cargo --locked xtask repo-graph --publication "$base" --swarm "$head" \
  --expect swarm-ahead --json "$out/graph.json"
cargo --locked xtask affected --base "$base" --head "$head" \
  --json-output "$out/affected.json"
cargo --locked xtask proof --profile affected --plan --base "$base" --head "$head" \
  --plan-json "$out/plan.json" --evidence-json "$out/evidence.json"
```

| File | Expected SHA-256 |
| --- | --- |
| `commits` | `0b553a7567516ad8a3e0668443c3eeea6315a285614726656ac2d7a3fb9f3905` |
| `paths` | `299f8454f49be5f46aa4a63a0bec7eb97ddc5c723d75220f84b60be40038d0aa` |

The graph, affected output and plan must agree on the two commits.
The affected and plan file lists must match all 916 net paths, with no
unknowns. The 77 scopes select 703 command entries, 294 required.
There are 577 distinct commands overall and 260 distinct required
commands. Verify execution separately.

The owning PR usually appears in the commit subject. For subjects without
a suffix, match the hosted PR merge SHA for PRs 595, 600, 591, 602, 607, 605, 609 and 720 in that order.

## Freeze handoff

Resolve the critical Gate 0 and Gate 1 items in issue 523 before freezing.
Refresh the full range, package list, open heads, dispositions, scopes and
measurements for the reviewed 1.16.0 preparation PR.
Record both main SHAs, the reviewed tree, owner, lease start and expiry,
exact checks and terminal receipt links in issue 670. Mirror the decision
in issue 523 and the release preparation record. Any moved main, changed
version, changed release input or expired lease requires a fresh decision.
Under [issue 677](https://github.com/EffortlessMetrics/tokmd-swarm/issues/677)
verify both ordered parents and the chosen source tree on the public import.
Fast-forward swarm and require a new aligned 0/0 graph under the
[import procedure](../ci/swarm-routing.md). Issue 678 owns fresh preflight
and candidate proof on that aligned commit. Issue 680 requires the actual
registry, asset, package and consumer evidence before alias promotion.
Publication, tags and promotion each require authorization.
