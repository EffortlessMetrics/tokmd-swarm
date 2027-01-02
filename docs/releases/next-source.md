# Source review for tokmd 1.16.0

**On 25 December 2026 the maintainer chose 1.16.0 and retained the CLI changes.**
[The version decision](https://github.com/EffortlessMetrics/tokmd-swarm/issues/523)
settles the target only. The workspace here still reports 1.15.0. The source
remains unfrozen and publication requires separate authorization.
As of 1 January 2027, the [no-panic policy](https://github.com/EffortlessMetrics/tokmd-swarm/issues/903#issuecomment-8270026241)
blocks integration on this source.
[Source admission](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670)
records what is in the range and which results can be reused.
[The release operator](https://github.com/EffortlessMetrics/tokmd-swarm/issues/535)
owns execution under the [release checklist](release-checklist.md).

## Which changes are under review?

| Git object | Identity |
| --- | --- |
| [Released 1.15.0 commit](https://github.com/EffortlessMetrics/tokmd/commit/70113a874583b36f6aedabbf9f70b62435314326) | `70113a874583b36f6aedabbf9f70b62435314326` |
| [Publication main and only merge base](https://github.com/EffortlessMetrics/tokmd/commit/ff0588903142cedda2dbc4903bbb7128fa1cbb3e) | `ff0588903142cedda2dbc4903bbb7128fa1cbb3e` |
| [Swarm main through PR 1012](https://github.com/EffortlessMetrics/tokmd-swarm/commit/a821e1ee27cc95c6d27856ef883b8b15b5133b2c) | `a821e1ee27cc95c6d27856ef883b8b15b5133b2c` |
| Swarm tree | `fd2fd6e330591172c319583022127635545901e8` |

Publication contains 53 commits after the release. Its 19 net paths leave
`crates/`, the workspace manifest and the lockfile unchanged. Compare behavior
with the released client. Use publication main to plan the import.

Swarm adds 294 single-parent commits. Publication has no unique commits.
The commits touch 1,345 distinct paths. The final comparison has 1,333
paths (409 added, 923 modified and one deleted). Twelve paths were added
and later removed. Three were implementation files (PRs 826/835, 793/854
and 935/941). PR 895 added a CLI release note that PR 939 removed.
Eight of the policy pages added in PR 867 were removed by PRs 929, 978,
995, 997, 998, 999, 1000 and 1009.

## Included source and compatibility

Each number identifies one [swarm PR](https://github.com/EffortlessMetrics/tokmd-swarm/pulls?q=is%3Apr+is%3Amerged).
The following groups partition the 294 commits. Review the history together.
A separate distribution decision applies to the experimental bindings.

| Surface | PRs | What to verify on upgrade |
| --- | --- | --- |
| CLI selection and recovery | 648 652 653 654 656 659 660 661 662 663 664 665 706 708 719 740 742 884 886 911 916 934 943 | Supply valid inputs and profiles. Check configured redaction and regenerate tool bindings against schema v2. |
| Streams and writes | 715 717 723 803 815 895 898 936 973 | Check pipes and inherited sockets for stdin. Check exit status on a closed pipe. Completed files survive diagnostic failures. |
| Saved inputs and replay | 578 583 759 807 860 861 887 891 | Compare the selected receipt. Avoid relying on fallback to a sibling or generated file. |
| Scan roots and files | 587 666 700 702 713 739 744 793 820 | Recount overlapping roots, unreadable selections and native paths. Check generated destinations and Git unignore rules. |
| Embedded languages | 776 923 947 | Count embedded code once per parent in the inventory and the effort estimate. Keep orphan contributions without adding files. Check real group names against folded summaries. |
| Gates and Action | 595 681 782 862 879 881 889 922 948 952 | Check presets, paths, early stopping and integer precision. Use a verified publication tag for the container. A staged version alone does not establish image availability. |
| Context and handoff | 657 690 693 695 732 789 802 806 818 821 864 865 914 967 | Check selected roots, rendered overhead and both per-file limits. Recover omitted source from Git. Preserve verified output if a refresh fails. |
| Git and reviews | 607 616 724 773 825 833 841 854 876 878 883 909 920 937 946 | Open the rename destination. Check path attribution, LCOV spelling and the effect of unmeasured files on diff coverage. Keep omitted lines and incomplete history visible. |
| Analysis | 804 809 810 826 829 835 842 855 856 857 858 863 869 892 928 935 941 1010 | Recheck effort roots, coverage, byte limits, selected inputs, redaction and function metrics. Overall topic scores should survive a change in module depth. |
| Integrity | 720 | Check the advertised algorithm. A path containing a line feed selects `blake3-ff-v1`. |
| Syntax previews | 845 847 850 859 866 958 966 | Check declaration boundaries, parser eligibility and the index of per-file syntax receipts separately from default analysis. |
| Rendering and paths | 733 872 930 | Preserve HTML, redaction hashes and safe suffixes. Distinguish an empty complexity sample from a measured zero. |
| Windows reports | 880 893 896 897 | New files inherit directory access. Replacements retain existing restrictions. Check both on Windows. |
| Library, FFI and WASM | 797 817 822 827 885 888 933 | Keep Rust imports and struct construction working. Check overflow and redaction. Test both locked npm builds and switch between loaded files and archives. |
| Experimental Node binding | 837 | Hold separate wrapper releases. See the TypeScript incompatibility below. |
| Dependencies and builds | 480 481 539 628 735 868 | Verify the committed graph, minimum Rust toolchain, archive behavior and published package contents. |
| Release tooling | 538 542 546 550 589 596 682 683 796 831 848 852 875 877 899 900 902 924 925 927 950 953 955 956 957 959 963 | Require a changed tree and an ancestor as the affected base. Check version, release kind, schema, citation and body. Verify archived plans, required outputs and retry limits. |
| CI and policy | 510 540 543 544 552 573 581 588 594 600 602 609 611 625 629 637 655 669 694 737 752 770 771 781 813 814 824 867 874 905 913 915 919 931 938 940 942 945 954 965 969 972 974 976 977 991 1011 | Preserve explicit qualification and coverage. Check dependency cooldowns, proof receipts, cache hits, runner time and mutation outcomes. Keep image publication separate. |
| Development commands | 747 750 785 791 828 871 901 980 | Recheck workspace discovery, renamed and inherited dependencies, command locking, fixtures and review evidence. |
| Guides and history | 545 571 580 591 605 612 649 692 701 751 769 787 788 851 873 890 894 932 939 944 951 | Check README links in the package. Keep local packets out of later scans and verify saved handoffs. |
| Historical reports | 470 560 597 623 626 | Preserve dated scope. Issues 631 and 633 own provenance and omitted coverage. |
| Tests | 579 614 618 620 622 704 783 784 830 832 838 839 840 844 849 853 870 908 910 912 929 960 962 964 968 970 971 975 978 979 981 982 995 | Check nonempty inputs, runner isolation, received artifacts and report files. Compare scanner and physical lines on the same files. |
| Inventory and receipt tests | 996 997 998 999 1000 1001 1002 1003 1004 1005 1006 1007 1008 1009 1012 | Check file and schema identities, disabled features, rename destinations, embedded rows, similarity pairs and real license findings. Verify that selected suites execute. |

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

- The [January readback](https://github.com/EffortlessMetrics/tokmd/issues/2863#issuecomment-8278743622) used the released Linux asset
  and a locked debug installation of PR 1012. Both print 1.15.0. Keep
  their respective SHA-256 prefixes `4819d953` and `5b78d67b` with the
  [nine-path RIPR change](https://github.com/EffortlessMetrics/ripr-swarm/compare/77336e84d9403e3ef26d7f26ec77614b5bed2082...3eaad5c64276837bbf368523d7ea090c74597345).
  Both counted 33,074 code lines and both review packets passed all five
  integrity checks. The released map opened six destinations and failed
  as input to `handoff`. The new map opened all nine and the command
  succeeded. The module total fell from 35,007 to 34,695 lines. Six
  embedded rows account for the difference of 306 comments and six blanks.
  On the same paths both clients lost 312 lines with `lang --children separate`.
  The [PR 1019 draft](https://github.com/EffortlessMetrics/tokmd-swarm/commit/13f8409625fdfad474a23fbeb6ae631322004f04)
  recovered them. All three language reports omitted a 235-line plain-text
  group with no code. Use export rows to check the complete file inventory.
- The [seven-path change](https://github.com/EffortlessMetrics/ripr-swarm/commit/c138abcdaa7af6d8b21dedd3fa2e64cd5395cacb)
  exposed a separate limit. At 60,000 tokens, the two spread handoffs
  showed 155 and 154 complete additions out of 403. Both omitted all 19
  new test calls. Use the complete Git diff. The [earlier MCP check](https://github.com/EffortlessMetrics/tokmd/issues/2863#issuecomment-8109462127)
  used a separate SDK adapter that invokes the CLI. The tool schema does
  not start a native MCP server.
- On that same commit the [RIPR profile](../specs/ripr-metric-profile.md)
  selected 2,802 of 3,714 tracked regular files under three roots. Both
  clients reported 2,273,829 parent lines. Those files have 2,276,091
  physical lines. The [module-health comparison](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670#issuecomment-8059301728)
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

At 09:51 UTC on 1 January 2027 the [queue review](https://github.com/EffortlessMetrics/tokmd-swarm/issues/671#issuecomment-8278348321)
covered 84 open public PRs and 40 open swarm PRs. Of those, 68 public
and 34 swarm proposals touched a net path. No proposal matched the
selected tree on every proposed path. Auto-merge settings were unverified.
Keep these heads outside the checkpoint. Refresh owners and heads through
the [integration queue](https://github.com/EffortlessMetrics/tokmd-swarm/issues/761).

Of the public heads, 43 conflicted with publication. Of the 41 that
applied cleanly there, 27 conflicted with swarm and 14 would add changes. Eleven swarm
heads conflicted directly with swarm main. A clean Git merge does not
authorize an import.

| Pending swarm PRs | Follow-up issues | Disposition |
| --- | --- | --- |
| 949 | 903 and 761 | Receive an accepted refresh or explicit deferral of the 39 production removals. Preserve PR 1012’s page edits. |
| 983, 988, 989, 992, 986, 987, 994 and 984 | 903 | Receive fixtures and test changes in that order. Reconcile index conflicts in 988, 989, 992 and 984. Retain nonempty Git and worker error checks. |
| 1013, 1014, 1015 and 1018 | 903 | Verify the stacked test changes together. Their projected removals have no effect on main yet. |
| 1017 | 903 | Verify a clean checkout of the zero-entry ledger and retain strict rejection of missing pages. |
| 961 and 985 | 670 and 761 | Review packet command descriptions and path containment independently. Coordinate shared test paths. |
| 1016 and 1019 | 523 and 670 | Test MPL classification and separate language totals on the proposed binaries. Keep both fixes outside PR 1012 results. |
| 843 and 846 | 674 and 675 | Authorize the proposed workflow read access separately. Require verified registry and consumer receipts before finalization and a single protected alias writer. |
| 882 | 674 | Keep as fallback only. PR 843 already separates consumer evidence by attempt. |
| 658 | 671 | Defer moving badge data. |
| 640–643, 990 and 993 | 670 | Defer the dependency proposals. Check compatibility independently. |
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
- [The exception deadline](https://github.com/EffortlessMetrics/tokmd-swarm/issues/903#issuecomment-8270026241) passed at
  00:00 UTC on 1 January 2027. The 7,403 expired IDs on main cover 7,582
  sites. The ledger has 39 production IDs, five fixture IDs and 7,359 test
  helper IDs. Both modes exit 1 and three live W94 tests fail. The
  evaluator reads UTC when it runs. Resolve each entry with its owner,
  then run both modes, W94, all-feature xtask tests and protected checks
  on the accepted source.
- [Main mutation CI](https://github.com/EffortlessMetrics/tokmd-swarm/actions/runs/52851816441/job/163611337258)
  timed out. The [local follow-up](https://github.com/EffortlessMetrics/tokmd-swarm/issues/734#issuecomment-8271352349)
  covered 26 variants on a different tree. Require an uploaded hosted
  result within budget. Measure workflow wall time and runner occupancy
  separately before claiming savings.
- The [four-archive rehearsal](https://github.com/EffortlessMetrics/tokmd-swarm/issues/679#issuecomment-8231841952)
  used a private checkout and a simulated publisher. The reader's 49
  observations remained unauthenticated and incomplete. Check the JSON
  facts even when the command exits successfully. PR 843 applied cleanly
  in the January comparison. PR 846 still conflicted in the schema and
  checklist. Resolve permission decisions and repeat the transaction,
  including recovery, on authorized source.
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
  rejects empty ranges and preserves logs during recovery.
  [PR 963](https://github.com/EffortlessMetrics/tokmd-swarm/issues/527#issuecomment-8144126754)
  checks required outputs before aggregation. Follow the
  [operator guide](../release-readiness.md) on the accepted release
  source. Require all 17 hosted commands, upload and an independent
  download and verification of the receipt.
  The [two npm build paths](https://github.com/EffortlessMetrics/tokmd-swarm/issues/527#issuecomment-8110936409)
  now check the lock before wasm-pack can change it.

## Reproduce this checkpoint

Use a clean, full Git checkout at the recorded swarm commit with both Git
objects available. Run from its root in Bash. Save the generated files
outside the checkout. The proof command prints a plan only.

```bash
set -euo pipefail
base=ff0588903142cedda2dbc4903bbb7128fa1cbb3e
head=a821e1ee27cc95c6d27856ef883b8b15b5133b2c
test "$(git rev-parse --is-shallow-repository)" = false
test "$(git rev-parse HEAD)" = "$head"
test "$(git rev-parse HEAD^{tree})" = fd2fd6e330591172c319583022127635545901e8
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
| `commits` | `f38c678bae0a7fd1d0c72063b84be9c03efd261e55fa8415278cce4f4bc2aa59` |
| `paths` | `455f7de20b299233dc668fc5fb0f7a0b6237a8a208ebc621c356db37b20dc7fc` |

The graph, affected output and plan must agree on the two commits.
The affected and plan file lists must match all 1,333 net paths, with no
unknowns. The 175 scopes select 850 command entries, 401 required.
There are 720 distinct commands overall and 365 distinct required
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
