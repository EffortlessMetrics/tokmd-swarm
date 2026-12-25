# Explicit CI qualification (#734)

For a PR targeting main, finish local proof and review, set the requested
risk labels, then submit one exact request with `ci:qualify`. The main CI
workflow and ten companion workflows select only labeled PR events. A
different label event skips their jobs before runner allocation, even when
the PR already carries `ci:qualify`. Opening, reopening, synchronizing or
marking a PR ready does not request these workflows. Other services,
including security review, have their own triggers.

The main CI workflow uses one 20-minute work deadline on both qualified PRs
and pushes to main. A push still verifies its own commit. A successful PR
head alone cannot prove the tree, parent or workflow of a later push. The
existing native job limits on non-PR companion workflows are separate.
A work deadline does not cap queue delay or service cleanup.

For Rust changes, `cargo --locked xtask check-no-panic-family --strict`
can catch new findings before submitting a request. The affected command
plan may omit this check even when the hosted policy will run it.

For a PR that changes `.githooks/pre-commit`, `.githooks/pre-push`,
`xtask/src/tasks/changelog.rs` or Rust files under `xtask/src/tasks/changelog/`,
set the `windows` label before qualification to exercise the staged index and
both junction guards on Windows. These three xtask tests run after the
default tests within the same job and deadline. Changing a release note
alone leaves this step off.

The Windows and macOS test steps register a GitHub problem matcher for
failed Rust test names, panic locations and Cargo's rerun commands. Check
the job annotations first if a large verbose log does not open. Cargo's
exit status still decides the step result. macOS runs on pushes to main.

## Request and subject

Use exactly one PR-body manifest per request.

```text
<!-- tokmd-qualification:v1
{"pull_request":"<number>","head_sha":"<full head SHA>","base_sha":"<full main SHA>","merge_sha":"<full PR merge SHA>","generation":"<head SHA>:<main SHA>","deadline_epoch":"<UTC epoch no more than 20 minutes ahead>","expected_green":"true"}
-->
```

Admission requires an open PR to main, matching native PR/head/base/merge and
workflow source, actual checkout and current Git head/main/merge refs. The single
request expiry is shared across workflow/job starts; later phases cannot renew
it. Each job anchors that remaining wall-clock allowance once to its monotonic
clock. Revalidation retains the anchor. Wrong/malformed/stale/expired subjects
refuse before proof. The supported dispatch interface validates exact inputs but
still refuses proof because it lacks the native PR context of the retained
risk/affected/review obligations. Checkout labels do not change native subjects.

The shared workflow supports exactly `EffortlessMetrics/tokmd-swarm` and
`EffortlessMetrics/tokmd`. Native run, event and PR base repository identities
must agree. Public source refs come from that validated repository; a fork head
cannot choose the source URL. Unsupported native repositories refuse before
source reads, including main pushes. This preserves the shared-history workflow
contract without executing a foreign fork or expanding credentials.

Each companion job runs the same request validator before heavyweight setup.
The coverage job still requires `coverage` or `full-ci` for PRs. Missing or
stale requests on the deliberate label must reach the validator and fail.
The required job retains `always()` on requests so a failed admission or
Cargo Deny cannot produce a skipped required result. Unrelated label events
use separate check names. Native event selection and admission are both
covered by the source-bound control suite.

PR-open state is the native request event's snapshot. Revalidation checks the
current head, main and merge refs, rather than polling collaboration state or
cancelling valid work merely because the PR is subsequently closed.

The `Publish Surface + Version consistency` job shares one checkout and
locked xtask build. Both commands block the job. Metadata diagnostics still
run after a surface failure if setup succeeded and budget remains. Neither
command can clear a prior failure. The two owners, risk-pack selections,
proof obligations and conservative estimates remain in the lane catalog.
CI Actuals counts the shared runner once under `publish-plan`.

## Shared work boundary

The existing core command boundary now owns one unique child process group and
uses one monotonic deadline. Timeout/cancellation sends TERM, retains the leader
PID without reaping during its finite grace, kills the remaining group and
records the distinct outcome. Normal/source-error completion also settles the
owned group before reaping its leader, so descendants remaining in that group
cannot hold inherited stdout beyond its termination boundary. A descendant that
creates a separate session/group is outside this ownership guarantee; native
teardown for such a process remains unverified. Source exits including 124 and 137 are not guessed
to be timeouts. Cancellation stops later proof commands; an independent new
invocation can recover. The four locked Cargo obligations remain intact.

Setup/toolchain/cache/review/upload allowance comes from the same anchor. The
existing cache and review caps remain tighter where applicable. Core work
reserves finalization time. Satellite and companion phases refresh their
remaining allowance and use native step timeouts, with final source/deadline
validation after body work. Windows retains its actual test command and uses
native runner cancellation, not the POSIX child-group implementation. That
Windows cancellation behavior has not been exercised by these local Linux tests.

The existing blocking risk-path classifier remains blocking and executes in
parallel with Cargo Deny, as in production. Both precede dependent platform
proof. Full Rust proof waits for Cargo Deny. No proof is removed/reclassified to
shorten the critical path. The existing lane owners and proof obligations remain in the catalog.

A narrow reporter optimization reuses an already installed compiler only when
its full version and toolchain equal the compiler selected by the current
required job. Otherwise the existing toolchain action runs. It changes neither
the selected compiler nor cache policy. The final finite Linux summary script
uses the existing command boundary, including sub-minute remaining time. Earlier
proof/source failures remain failures even when finalization succeeds.
Optional cache/review/upload allocation refusal skips its optional action; it
does not invent a failed mandatory proof while time remains. Final source and
deadline validation remain blocking. Git source reads use the smaller request,
admission and retained monotonic allowance; Linux source reads reuse owned-group
cleanup. Other platforms use the portable child timeout without attempting the
Linux group observer. Their native process-tree cancellation remains unverified.
This applies to phase allocators throughout the inventoried workflows, including
the advisory final reporter: an allocator cannot promote its following explicitly
best-effort action into a new requirement. Advisory review reserves two minutes
for downstream final reporting; the observed reporter takes about 35 seconds, and
native action admission itself requires a whole minute of remaining allowance.

Native job setup/download, queue delay, cancellation grace and post-job actions
remain platform behavior. Native action timeouts accept positive integer minutes;
a source-side timer cannot prove a strict service creation-to-completion bound.
Process creation may itself be noninterruptible on a platform; the command
boundary retains the absolute admitted endpoint and does not restart an
allowance after spawning returns.
No hard whole-service guarantee is claimed from these source controls. Native
qualification must measure the complete workflow, including Windows and final
reporting, not merely the named Rust job.

## Actual retained critical-path evidence

Main `0aa2dd065b51c8fbb927b752648b98b9cba124a9` has the exact tree of qualified
PR #735 head `463b885fd98a9ea430e69d37b45fdbdedb4b1c10`. All returned non-skipped jobs
of run 39071174151 completed successfully. The Windows log reports **no cache
found**, compilation from 21:31:42.166 to 21:38:24.174 (6m42s observed window), then
test execution through 21:48:07.828 (about 9m44s). Its first/last log timestamps span
17m02.6s. These are log windows, not invented job timestamps.

Cargo Deny's log spans 9.1s, risk detection 73.5s, and final CI Actuals 31.6s. The
last CI Actuals log line is 21:48:46.902, 19m00.9s after the supplied run creation
21:29:46. That is supporting chronology, not an independently read native
workflow-completion timestamp. It includes the actual Windows path.

The reporter's toolchain action spent 8.6s and reported an existing, unchanged
stable compiler (`rustc 1.99.1`). That supports the exact-compiler reuse path;
no cache hit, compiler-version change or cold-build time saving is assumed.
Local static-tool reuse used the separately pinned 1.95.0 environment and is not
relabeled as that native compiler proof. No full Cargo build or remote run was
started for these controls, and active #735 work was not interrupted.

The separately qualified #732 composition `67fdcbd3` subsequently passed native
run 39075087883. Its coordinating owner's native receipt gives 22:26:35→22:46:37
creation/completion (**20m02**, including queue/final accounting), with required
Rust 22:26:42→22:45:56 (**19m14**). Final reporting logs span 35.0s and the captured
cross-job work/cleanup window is 19m56.5s. These distinct observations motivate
the reporting reserve; they do not qualify this candidate or establish a hard
20-minute service-lifetime contract. The #732 source remains separately preserved.

The first deployed request in PR #737 passed admission and Cargo Deny. It exposed
integration defects: the macOS Action guard reported an unsupported
process-operation permission error, and the affected planner correctly rejected
six new helper/test paths missing from the existing control-plane scope. The
repair selects the portable source-read boundary before spawning on non-Linux
platforms (no permission change or denied-operation retry), registers those exact
paths with the existing scope, and executes the registered Python control suite
inside the required Linux job. The live gate-contract checker also rejected the
conditional check name and route fallback; the repair preserves its unchanged
markers in the executable name/routing expressions. Qualified checks keep the
canonical name, while observations receive a distinct suffix. Independent review
identified an undeclared Node CLI prerequisite in the new mandatory suite. The
existing pinned GitHub Script action now supplies its runtime's absolute path to
the Python fixtures, and a production-step regression removes Node from PATH and
checks both successful and failing child results. That failed native request is
not acceptance of the repair. Its required Rust suite also exposed an existing
CI Actuals contract test whose aggregate text count included the new best-effort
allocators. The repair checks each setup action and each admitted reporting step
directly, preserving ordering and permission assertions and adding executable
positive/refusal cases for the actual reporting conditions.

## Native evidence

For each request, keep the exact head, base, GitHub merge SHA, deadline,
required check and run attempt together. Check both job results and the
availability of artifacts. Record workflow wall time separately from the
sum of job durations. Skipped jobs contribute no execution time. Report a
missing upload explicitly even if the advisory job succeeds.

Follow [#734](https://github.com/EffortlessMetrics/tokmd-swarm/issues/734)
for native receipts and [#761](https://github.com/EffortlessMetrics/tokmd-swarm/issues/761)
for the landed composition. The PR label is a qualification request.
GitHub merge queue activation requires separate repository configuration.
Swarm image qualification on selected main changes is separate from the
explicit publication workflow under #760.

See [workflow events and subjects](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows),
[native timeouts and steps](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax),
[native concurrency](https://docs.github.com/en/actions/how-tos/write-workflows/choose-when-workflows-run/control-workflow-concurrency).
