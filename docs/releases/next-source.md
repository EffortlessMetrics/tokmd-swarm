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
| [Swarm main through PR 902](https://github.com/EffortlessMetrics/tokmd-swarm/commit/0b25b78cab241eb19ad539c96637405a7c82bec0) | `0b25b78cab241eb19ad539c96637405a7c82bec0` |
| Swarm tree | `94f206c8751172f046201a34bcb226c432701db9` |

Publication contains 53 commits after the release. Its 19 net paths leave
`crates/`, the workspace manifest and the lockfile unchanged. Compare behavior
with the released client. Use publication main to plan the import.

Swarm adds 199 single-parent commits. Publication has no unique commits.
The swarm commits touch 760 distinct paths, of which 758 differ at the end (266 added,
491 modified and one deleted). PRs 826/835 and 793/854 added and then removed
two implementation files. Counting every commit and comparing both final
trees answers different questions.

## Included source and compatibility

Each number identifies one [swarm PR](https://github.com/EffortlessMetrics/tokmd-swarm/pulls?q=is%3Apr+is%3Amerged).
The following groups partition the 199 commits. Carry the history together.
A separate distribution decision applies to the experimental bindings.

| Surface | PRs | What to verify on upgrade |
| --- | --- | --- |
| CLI selection and recovery | 648 652 653 654 656 659 660 661 662 663 664 665 706 708 719 740 742 884 | Supply valid selected inputs and profiles. Previously ignored errors can now fail the command. |
| Streams and writes | 715 717 723 803 815 895 898 | Check exit status on a closed pipe. Completed files survive diagnostic failures. |
| Saved inputs and replay | 578 583 759 807 860 861 887 891 | Compare the selected receipt. Avoid relying on fallback to a sibling or generated file. |
| Scan roots and files | 587 666 700 702 713 739 744 793 820 | Recount overlapping roots, unreadable selections and native paths. Check generated destinations and Git unignore rules. |
| Embedded languages | 776 | Count embedded code once per parent. Preserve orphan contributions without adding files. |
| Gates and Action | 595 681 782 862 879 881 889 | Repeat configured policy and ratchet checks from root and nested directories. Invalid versions, active writers and failed gates must remain visible. |
| Context and handoff | 657 690 693 695 732 789 802 806 818 821 864 865 | Check budget omissions and selected roots. Preserve verified output if a refresh fails. |
| Git and reviews | 607 616 724 773 825 833 841 854 876 878 883 | Open the rename destination. Keep failed tools, omitted lines and incomplete history visible. |
| Analysis | 804 809 810 826 829 835 842 855 856 857 858 863 869 892 | Compare coverage, byte limits, selected inputs, redaction and function metrics before reusing baselines. |
| Integrity | 720 | Check the advertised algorithm. A path containing a line feed selects `blake3-ff-v1`. |
| Syntax previews | 845 847 850 859 866 | Recheck declaration boundaries and parser eligibility separately from default analysis. |
| Rendering and paths | 733 872 | Preserve HTML, redaction hashes and safe suffixes across allocation changes. |
| Windows reports | 880 893 896 897 | New files inherit directory access. Replacements retain existing restrictions. Check both on Windows. |
| Library, FFI and WASM | 797 817 822 827 885 | Keep Rust imports and struct construction working. Check size overflow and archive options and module redaction on the receiving platform. |
| Experimental Node binding | 837 | Hold separate wrapper releases. See the TypeScript incompatibility below. |
| Dependencies and builds | 480 481 539 628 735 868 | Verify the committed graph, minimum Rust toolchain, archive behavior and published package contents. |
| Release tooling | 538 542 546 550 589 596 682 683 796 831 848 852 875 877 899 900 902 | Recheck exact version, release notes, preflight, registry, consumer, recovery and promotion evidence for each candidate. |
| CI and policy | 510 540 543 544 552 573 581 588 594 600 602 609 611 625 629 655 669 694 737 752 770 771 781 813 814 824 867 874 | Preserve explicit qualification, locked proof, measured budgets, coverage and the separation of image publication. |
| Development commands | 747 750 785 791 828 871 901 | Recheck workspace discovery, command locking, fixtures and review evidence. |
| Guides and history | 545 571 580 591 605 612 649 692 701 751 769 787 788 851 | Recheck versioned claims and destinations against the final packages. |
| Historical reports | 470 560 597 623 626 | Preserve dated scope. Issues 631 and 633 own provenance and omitted coverage. |
| Tests | 579 614 618 620 622 704 783 784 830 832 838 839 840 844 849 853 870 | Keep regression controls. Recheck their inputs and the actual installed clients. |

### Why 1.16.0

- Compare the [released Linux client](https://github.com/EffortlessMetrics/tokmd/releases/tag/v1.15.0)
  with a locked installation from `crates/tokmd` at this checkpoint.
  Both report 1.15.0. Their SHA-256 digests start with `4819d953` and
  `ddda6a01`, respectively. On a one-line Rust file, run
  `tokmd lang --format json source.rs` with a missing, malformed or unreadable
  explicit `TOKMD_CONFIG`, or malformed project or user config. All five cases
  changed from success with a receipt to exit 1 without a receipt. Four
  controls still pass, including an unsearchable automatic config location.
- `changie next auto` selects 1.16.0. The [change policy](../../.changie.yaml)
  maps `changed` to minor. The config, packet verdict and precommit entries
  have that classification. Requesting a patch explicitly yields 1.15.1.
- With identical export rows on the recorded swarm tree, the released
  module receipt counted 849,904 code lines. The new total of 843,847
  excludes the second count of 6,057 embedded code lines. All five
  [quickstart commands](../../crates/tokmd/README.md) passed on both clients.
  Analysis still reported partial coverage. The Markdown warning does
  not establish the debt denominator.
- All 16 publishable crates passed default-feature and all-feature Rust
  API comparisons against publication with cargo-semver-checks 0.52.0
  and Rust 1.100.1. Each ran 235 checks and skipped 44 per configuration.
  The two copies of the product schema changed only six descriptions.
  Neither test covers executable behavior.
- A TypeScript 5.9.3 client using `interface LocalScan extends LangOptions`
  fails with TS2312 after PR 837 because the new type is a union. Use an
  intersection type for that client. Keep npm and PyPI releases separate
  until [binding compatibility](../specs/bindings-parity.md) is reviewed.
- The earlier [PR 872 checkpoint](https://github.com/EffortlessMetrics/tokmd-swarm/commit/8402f3d5609160127356d24d835643a6e45ca92e)
  used the source build with SHA-256 prefix `caf0b364`.
  On [nine relocated or edited RIPR files](https://github.com/EffortlessMetrics/ripr-swarm/compare/77336e84d9403e3ef26d7f26ec77614b5bed2082...3eaad5c64276837bbf368523d7ea090c74597345),
  both counted 33,074 code lines. Total lines changed from 35,007 to
  34,695. Six of nine released cockpit references opened, versus all nine
  on that earlier build. Check destinations as well as counts.
- At that earlier checkpoint, on [a separate RIPR change](https://github.com/EffortlessMetrics/ripr-swarm/commit/c138abcdaa7af6d8b21dedd3fa2e64cd5395cacb)
  the 60,000-token handoff omitted 1,589,435 bytes and all 19 added test
  calls. Reading the full Git diff recovered all 19. The source-built CLI
  was called through an external MCP SDK adapter. It has no native MCP
  subcommand. The [RIPR profile](../specs/ripr-metric-profile.md) selects
  2,802 files at that commit. The [module-health comparison](https://github.com/EffortlessMetrics/tokmd-swarm/issues/670#issuecomment-8059301728)
  covers a separate 3,698-file selection and a different definition of lines.

## Exclusions and pending decisions

The [disposition ledger](https://github.com/EffortlessMetrics/tokmd-swarm/issues/671#issuecomment-8041651694)
records owners for the public proposals. At 19:21 UTC, 84 public and 27 swarm
PRs were open. None had auto-merge enabled. Of the 111 heads, 86 touched at
least one net path. No head had every proposed path already identical on
swarm. A matching path alone never establishes that a change was covered.

Leave every open head outside this checkpoint. Reassess subsequent changes
through the [integration queue](https://github.com/EffortlessMetrics/tokmd-swarm/issues/761).
The numbers in the next table identify open swarm proposals and their
follow-up issues at the checkpoint. Recheck each live head and owner before
using any result.

| Pending proposal | Owner | Condition for admission |
| --- | --- | --- |
| PR 886 | Issue 670 | Preserve PR 884's early return and bounded FIFO test, resolve the three review threads, then verify configured export redaction on the updated base. |
| PR 888 | Issue 670 | Verify loaded inputs across mode changes. Test the released WASM archive separately under issue 680. |
| PR 873 | Issue 680 | Check the README links in the actual package. |
| PR 890 | Issue 534 | Align the upgrade notes with accepted changes before the release batch. |
| PRs 843 and 846 | Issues 674 and 675 | Verify registry and consumer receipts before finalization. Require one protected alias writer. Keep PR 882 as the fallback to 843. |

- Issue 671 defers the policy change in PR 637. Keep dependency proposals
  640–643, 746 and 836 separate. Defer PRs 786 and 790 until the coverage
  and denominator decisions in issues 688 and 689.
- The [held workflow proposal](https://github.com/EffortlessMetrics/tokmd-swarm/issues/679#issuecomment-8061986779)
  requests Actions read access for finalization and promotion. Unlike the
  earlier remote branch of PR 846, the proposal omits deployment read access.
  Confirm authorization, reconcile the two documentation conflicts and
  repeat the transaction tests on the integrated source.
- [Publication protection](https://github.com/EffortlessMetrics/tokmd-swarm/issues/672)
  still lists `Codex Review Gate` without an app binding. Identify its
  producer or obtain a reviewed equivalent. Verify classic protections,
  bypass actors and [exclusive import authority](https://github.com/EffortlessMetrics/tokmd-swarm/issues/458)
  before any public import. The visible publication ruleset permits both
  merge and squash.
- [Swarm main CI](https://github.com/EffortlessMetrics/tokmd-swarm/actions/runs/51831901921)
  passed. A local rehearsal at the recorded commit passed 17 preflight
  observations, including 23,116 workspace tests, 70 browser tests and
  a 16-crate publisher dry run with zero uploads. The [older hosted run](https://github.com/EffortlessMetrics/tokmd-swarm/issues/527#issuecomment-8059786772)
  used the PR 872 checkpoint. Its ZIP could not be independently verified.
  Require fresh hosted preflight and authenticated readback on the final
  source.

## Reproduce this checkpoint

Use a clean, full Git checkout at the recorded swarm commit with both Git
objects available. Run from its root in Bash. Save the generated files
outside the checkout. The proof command prints a plan only.

```bash
set -euo pipefail
base=ff0588903142cedda2dbc4903bbb7128fa1cbb3e
head=0b25b78cab241eb19ad539c96637405a7c82bec0
test "$(git rev-parse --is-shallow-repository)" = false
test "$(git rev-parse HEAD)" = "$head"
test "$(git rev-parse HEAD^{tree})" = 94f206c8751172f046201a34bcb226c432701db9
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
| `commits` | `a9070a9120ccd9b53e885b9d9de4a223e4deb83ea58837bde3a1a24b29bbb7dd` |
| `paths` | `df8ca41499bda6ee29024551b1b57b060b95b8b2938135f592cb0806918bb070` |

The graph, affected output and plan must agree on the two commits.
The affected and plan file lists must match all 758 net paths, with no
unknowns. The 71 scopes select 644 command entries, 285 required. There are
523 distinct commands overall and 251 distinct required commands.
The owning PR usually appears in the commit
subject. For subjects without a suffix, match the hosted PR merge SHA
for PRs 595, 600, 591, 602, 607, 605, 609 and 720 in that order.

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
