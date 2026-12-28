# Spec: Release status receipt

- Status: active
- Schema families: `tokmd.release_status.v2` and stable live `tokmd.release_status.v3`
- Formal schema: [release-status.schema.json](../release-status.schema.json)
- Related ADRs: `docs/adr/0005-release-train-and-rc-semantics.md`
- Related proof scopes: `release_metadata`, `workspace_dependency_graph`, `proof_control_plane`

`cargo --locked xtask release-status` is a read-only inspection surface for release
state. It does not publish crates, create or edit GitHub Releases, move tags,
change GHCR aliases, or move the Action `v1` ref.

## Inputs

Supply a Git tag and, optionally, a JSON output path. Plain local inspection and
offline `--fixture` validation perform no network queries. Fixture mode checks
the formal schema, duplicate keys, blank evidence and field consistency.
A fixture cannot authenticate a remote claim. The mutually exclusive
`--preflight-manifest PATH` option checks hosted preflight evidence against
a verified local tag by default. Before a tag exists, add the full commit
selected by the release controller with `--preflight-source SHA`. The
preflight manifest and fixture cannot serve as output destinations, even
through another link to the same file.

## Outputs

By default the command writes the `tokmd.release_status.v2` receipt. It
reports each release surface independently and derives `complete` from those
states rather than trusting an imported boolean. The formal JSON Schema binds
the serialized structure and state-dependent fields; the command additionally
checks tag/version relationships, commit identity and the exact completion
calculation. Schema validity alone does not authenticate imported evidence.

Version 2 supersedes the unreleased v1 operator format. It adds
`authenticated`, the optional `rc_policy` observation and a registry-only
`policy_inapplicable` state. The verifier rejects v1 rather than inferring a
policy decision or remote provenance from legacy fields. Recreate those
receipts from the original evidence. Product CLI receipt versions are
unchanged. Local inspection, preflight-only inspection and offline fixture
validation always report `authenticated: false` for the entire release.

### Stable and RC requirements

Completion requires an exact `vMAJOR.MINOR.PATCH` or
`vMAJOR.MINOR.PATCH-rc.N` with canonical SemVer numbers and no build metadata.
The preflight verifier applies the same classification. The release workflow
treats hyphenated tags conservatively as prereleases. That check alone
cannot make an arbitrary prerelease a valid RC. Other well-formed Git
references can be inspected but remain incomplete. Stable completion
requires every surface to pass and forbids an RC observation.

An RC requires the same source, two-parent publication, graph, exact
products and consumer coverage. Its `rc_policy` records the tag, workspace
version, source SHA, run ID, attempt and SHA-256 digest of the observation
receipt. The release must be a prerelease and must stay off latest.
The before and after targets must match for Action `v1` and each stable GHCR
alias (major, major.minor and latest). For an RC the passing alias facts
mean unchanged targets. Finalization means verified non-promotion.

Until the first stable release of a new minor line, its major.minor image
may be absent. Only a patch-zero RC can report its minor target as
`{"confirmed_absent": "1.16"}` for `v1.16.0-rc.1`. The named alias must match
the release line. Both observations must confirm absence and cite the same
RC receipt. A failed lookup, missing field, null, changed digest or appearance
of the alias during the run cannot establish non-promotion. Major and latest
always require observed digests. An offline example cannot prove absence
at the registry.

The GitHub Release, registry, consumer, alias and finalization facts must
reference the same publication attempt and observation receipt. The exact
form is `https://github.com/EffortlessMetrics/tokmd/actions/runs/RUN/attempts/ATTEMPT#sha256:DIGEST`.
See the [offline RC example](../../xtask/tests/fixtures/release-status-rc.json).
All identifiers and digests in this example are synthetic.

Under [ADR-0005](../adr/0005-release-train-and-rc-semantics.md), the default
`omitted_by_adr_0005` decision requires `registry.state` to be
`policy_inapplicable` and its detail to be `ADR-0005`. An
`explicitly_authorized` publication instead requires a passed registry
inventory with distinct SHA-256 references for authorization and inventory.
The command can check consistency of these fields offline. It cannot grant
authorization, publish packages or certify that the referenced run exists.
Missing observations, unavailable checks or unproven aliases keep an RC
incomplete. Keep failed observations as failed surface facts and omit the
success-only policy record.

## Commands

Inspect the local source and tag facts:

```text
cargo --locked xtask release-status --tag v1.15.1 --json target/release/status.json
```

Validate an offline receipt assembled from release-system evidence:

```text
cargo --locked xtask release-status \
  --tag v1.15.1 \
  --fixture target/release/status-fixture.json \
  --json target/release/status-checked.json
```

Inspect the exact hosted preflight named by a manifest:

```text
cargo --locked xtask release-status --tag v1.15.1 \
  --preflight-manifest preflight-input.json --json target/release/status.json
```

Before tagging, use the expected tag name and the approved full SHA of the
protected main branch. This example assumes the controller set `SOURCE_SHA`
and chose version 1.15.1.

```text
cargo --locked xtask release-status --tag v1.15.1 \
  --preflight-manifest preflight-input.json --preflight-source "$SOURCE_SHA" \
  --json target/release/pre-tag-status.json
```

The pre-tag path keeps both `git_tag` and the tag-bound `source` missing.
Even a verified preflight leaves `complete` false. This command never
creates a temporary tag.

Plain local inspection records remote surfaces as `not_run`. Requesting
preflight inspection adds a `preflight` fact and keeps the other remote
surfaces at `not_run`. Offline fixture input must omit `preflight`, including
an explicit null. This field is reserved for the hosted adapter.

Local inspection discovers the workspace from the current directory using the
parsed `workspace` table in `Cargo.toml`. A comment or string mentioning
`[workspace]` does not identify a workspace. Failure to locate or parse a
workspace candidate remains a command error because the inspection root cannot
be established. After a root is established, version-read failures and Git
query failures become `unavailable` facts with diagnostic context. A missing Git
executable or an extracted workspace without Git metadata therefore still
produces an incomplete receipt. A confirmed absent tag or unborn HEAD remains
`missing`; a version mismatch and a tag/HEAD commit mismatch are reported
separately. Invalid tag names and invalid fixture input remain command errors.

A matching tag and HEAD also require clean tracked source and a regular,
tracked `Cargo.toml` at the repository root. The workspace version must
match the manifest in the resolved tag commit. Staged and unstaged edits
both fail the source check. The check also fails if **any** index entry
uses `skip-worktree` or `assume-unchanged`, since Git can hide changes to
those files. The status query disables optional Git index writes. If Git
cannot report the status, the source state is `unavailable`. Untracked
files are outside this source-identity check, including requested receipt
outputs; this is not a hermetic build or consumer-execution claim.

Local Git subprocesses discard inherited repository, object-store, discovery,
and command-config overrides, so source and tag facts refer to the discovered
workspace even when invoked from a Git hook carrying another repository's
environment.

Tag-name validation does not launch Git, so offline fixture validation does not
require Git to be installed. It follows the Git refname rules for
`refs/tags/<tag>` and also rejects Unicode whitespace in the supplied tag.

## Live preflight manifest

Provide one JSON object with the following fields. Numeric IDs are positive
JSON integers and hashes refer to immutable objects.

| Field | Identifies |
| --- | --- |
| `repository` | `EffortlessMetrics/tokmd` or `EffortlessMetrics/tokmd-swarm` on GitHub.com |
| `tag` | The exact requested Git tag |
| `source_sha`, `affected_base_sha` | Full source and affected-plan base commit IDs |
| `release_kind` | `stable` or `rc` |
| `run_id`, `run_attempt`, `job_id` | The workflow run, its attempt, and its job |
| `artifact_id`, `artifact_digest` | The artifact ID and `sha256:` followed by its lowercase hexadecimal digest |

The manifest supplies lookup coordinates. By default the verified local tag
and source establish the expected commit and workspace version. Failure to
verify either fact yields `unavailable` before a hosted lookup.

With `--preflight-source SHA`, the expected tag must be absent locally.
The clean checkout, tracked root manifest, exact HEAD and expected version
must agree with the controller's selection before and after a passing check.
The repository must report the same protected `main` commit on both reads.
For this path the workflow must run from that exact commit on `main`.
On an observed, available pre-tag component the receipt includes
`preflight_source_sha`. This field is separate from `source.sha` and must
be absent in offline fixtures. For passing evidence the verifier checks
both local source and hosted identity again after retrieval. A moved ref, stale
attempt, unprotected branch or failed lookup cannot produce a passing fact.
A verified pre-tag result says nothing about a future publication tag.

A live inspection uses the host's `gh` executable, its GitHub.com credentials,
and read access to repository contents, Actions metadata, logs, and artifacts.
In tag mode it resolves the hosted tag to a commit, including annotated
tags. Both modes check the workflow bytes against the release-preflight workflow embedded in the
installed verifier. The supported provenance is a manual `workflow_dispatch`
of that workflow. Reusable workflow calls and unsupported execution layouts
yield `unavailable`.

The verifier checks the attempt, its sole expected job, and the upload step
against service metadata. The job must name the same run attempt and
workflow commit. The verifier checks the current run and selected Git ref
again after the download before accepting a pass. In the attempt log, the numbered upload
step must report exactly one artifact ID and digest. The verifier checks each
row of `commands.jsonl` against the input used to build the receipt. A filename or a timestamp alone
cannot associate an artifact with a rerun. The artifact download must match
that digest, and its terminal preflight receipt and command observations must
match the source, base, version and explicit dispatch release kind.
The verifier accepts only the canonical stable or RC tag for that kind. The
verifier hashes the downloaded bytes in process. Denied access, expired
evidence, or unverifiable associations produce an unavailable preflight fact.
GitHub requests have time and byte limits.

For a passing aggregate, the verifier renders the expected release body with
the same checks as `changelog-check --release-tag`. The archived
`release-body.md` must match byte for byte, including its final newline.
Untracked or ignored files cannot supply a missing changelog, narrative,
readiness record or ledger. A failed or unrun producer may have no body.
The verifier keeps its non-passing result.

For a pass, keep both commit objects, the intervening history and the source
tree available locally. The affected base must be an exact ancestor with a
different tree. The verifier reads the source commit's `ci/proof.toml` and
recomputes the changed paths, including both sides of renames. Every path must
map to a scope. The archived `affected.json`, `proof-plan.json` and
`proof-evidence.json` must each match the regenerated file byte for byte.
These are plans. The verifier never runs their commands or credits planned
coverage and mutation entries as executed.

The verifier reads each required command log and rejects an empty workspace
test log for a passing aggregate. A successful formatter may produce no output.
Log presence alone establishes neither suite counts nor command success.

A successful preflight references the hosted run, attempt, job, artifact
and digest. It establishes one release component. Publication, registry health,
consumer proofs, aliases, finalization, and release completion still require
their respective evidence. The operator trusts the installed verifier, local
tools, and authenticated GitHub service responses. The operation is read-only.

## Stable component readback

Use a clean checkout of the public two-parent import and a trusted build of
the verifier from that source. Put the [lookup manifest](../release-components.schema.json)
outside the tracked tree. For example, after the authorized release and
promotion attempts have finished, the release operator can run

```bash
cargo --locked xtask release-status --tag "$RELEASE_TAG"   --component-manifest "$LOOKUP_MANIFEST" --json "$FRESH_RECEIPT"
```

This mode writes [`tokmd.release_status.v3`](../release-status-components.schema.json).
A successful invocation means that inspection returned a report. Use a fresh
output file, check the exit code and require the requested tag and source,
`authenticated: true` and `complete: true` in that invocation's report.
An error can leave an older output intact. Earlier local, preflight and RC
modes keep v2. No fixture input is accepted in component mode.

The manifest has schema `tokmd.release_components.v1`. It names the repository
`EffortlessMetrics/tokmd`, a stable v1 tag, `workspace_version`, the public
import `source_sha`, its `source_tree`, first parent `publication_base_sha`
and second parent `swarm_sha`. IDs are numeric. Each locator has `run_id`,
`run_attempt`, `job_id`, `artifact_id` and an artifact digest in the form
`sha256:` followed by 64 lowercase hex digits.

| Field | Producer and binding |
| --- | --- |
| `preflight` | The protected-main preflight manifest above, for the public source and exact first parent. |
| `candidate` | Candidate locator, including upload log evidence because the artifact name omits its attempt. |
| `release` | Tag-push run ID and attempt. The `publisher`, `consumer` and `finalization` locators must all identify that attempt. |
| `promotion` | The separately authorized main-branch alias promotion locator. |

Missing coordinates leave that component missing or its dependents unrun.
The parser rejects unknown fields, duplicate keys, mixed attempts and input
larger than 32 KiB. The operator supplies no verdicts. The verifier checks
both protected main refs, tag, merge base, parent order and tree. It reads
the official attempt, matching workflow source, job, required steps and
named artifact. ZIP members, upload time, byte count and SHA-256 must agree.
It confirms the current run after retrieval. A source or ref change can
invalidate the result, so recheck at closeout. Candidate and public
[import preflight](../release-readiness.md#public-import-preflight) must
finish strictly before the original tag-push run was created. A later
attempt's start does not extend that window. The separate promotion must
start after the successful release attempt ends.

The candidate evidence covers both Linux architectures and mounted packet
verification. The stable chain requires the existing publisher identity and
plan, a complete non-yanked registry inventory, fresh registry visibility,
the ten assets with digests, the installed consumer v2 aggregate and its ten
surfaces, finalization v1, current latest and promotion v2. The inspector
checks the exact image, major, minor and latest index digests and the Action
`v1` target. Legacy producer runs without this evidence remain incomplete.
Synthetic tests exercise these boundaries without authenticating a release.

The stable Release must start with the full verified Markdown. The checker
accepts a generated appendix after a blank line. The tag and both latest
reads must return the same full text, including any appendix. Only CRLF and
trailing newlines are normalized in the API responses. A passing comparison
establishes the curated prefix and agreement between reads. It does not
verify the completeness of the generated list of changes.

With a valid release identity but no verified preflight copy, `github_release`
stays `not_run`. A mismatch with the verified copy gives `failed`. Both cases
leave finalization unrun. Asset digests and consumers can still be checked
independently against the identified release.

The trust boundary includes the installed Git, Cargo, GitHub CLI and
curl (7.84 or newer), the local source and the official service responses.
Use existing GitHub CLI read access to the two repositories, including
Actions metadata, artifacts and attempt logs. Curl reads the public GHCR
and crates.io APIs without its default configuration or redirects. GHCR
readback requests an anonymous pull grant for `effortlessmetrics/tokmd`
and sends it only through a pipe to a fixed public manifest endpoint.
It checks the returned digest header, exact index bytes and both Linux
architectures. Docker, Buildx and user registry credentials are unnecessary.

Each planned crate must have one matching version with the correct name
and `yanked: false`. One curl process visits the crates in publication order
with at most one transfer start per second, a 60-second total limit and
no parallel requests. Each response must have HTTP status 200 and an
unambiguous identity. The command issues no release, dispatch, tag,
deployment, alias or registry write. Provider errors, expired
evidence and failed checks prevent authentication. A later observation
requires a new invocation. RC policy remains with the v2 ADR-0005 verifier.

## Contract

The receipt schema is `tokmd.release_status.v2`. It reports independent facts
for:

- source version and exact tag SHA;
- hosted preflight provenance and terminal proof when requested;
- publication merge SHA, parent count, and repository graph ahead/behind;
- GitHub Release state and asset inventory;
- registry inventory;
- exact and mutable GHCR references;
- exact Action and mutable `v1` references;
- consumer, Nix, and WASM/browser proof; and
- finalization state.

Each surface uses one of these states:

| State | Meaning |
| --- | --- |
| `missing` | The expected object or reference was not found. |
| `pending` | The surface exists but its terminal proof is not complete. |
| `passed` | The supplied evidence proves the surface's local contract. |
| `failed` | Evidence exists and contradicts the contract. |
| `unavailable` | The authoritative source could not be queried. |
| `not_supported` | The surface is outside the current inspection capability. |
| `not_run` | No evidence was supplied or the check was intentionally not executed. |
| `policy_inapplicable` | The RC registry omission is supported by the recorded ADR-0005 decision. |

The vocabulary applies to fixture components and local inspection. In
this slice, `not_supported` can be supplied by a fixture; it is not emitted by
the local inspector, which leaves remote surfaces `not_run`. A fixture surface marked `not_supported` keeps `complete` false. No adapter capability is inferred from the presence of that enum value.

The verifier derives `complete` from the channel requirements above.
Publication must have exactly two parents and both repository graph
counters must be zero. The source/tag SHA and publication merge
SHA must identify the same commit (hexadecimal letter case is insignificant).
Fixtures that mark both surfaces passed while naming different commits are
rejected even if they claim `complete: false`. A status receipt can therefore be useful
for diagnosing an incomplete release without claiming that the release is
complete.

The fixture validator rejects schema/version mismatches, tag mismatches, and
stale `complete` claims. A structurally complete fixture therefore means that
all supplied facts satisfy this receipt contract, not that the fixture itself
proves its evidence came from a trusted release system. For stable verification use the authenticated
component readback above.

The output must be separate from fixture data and Git metadata. Use an
untracked path such as `target/release/status.json`. Before creating output
directories the writer checks the destination against the index and HEAD,
including staged deletions. If Git cannot verify a destination inside a
worktree, select a path outside the worktree. Offline fixture checks with no
in-worktree output require no Git. Select a regular file rather than a symlink.
Git diagnostics retain the failed operation and exit status. Fixture parse
errors report the line and column without copying private paths or values.
The all-zero Git object ID is never a valid commit, including in SHA-256
repositories.

JSON output uses a synced temporary file in the destination directory before
atomic replacement. Preparation failures preserve a previous receipt and clean
up the temporary file. Abrupt termination can leave a temporary file; directory
metadata crash durability is not claimed. Fixture reads are capped during the
read, including when the input file grows concurrently.

## Compatibility

The receipt is additive and versioned. Existing publish, graph, alias, and
consumer receipts remain authoritative for their own surfaces; this command
does not replace or reinterpret them. A future schema revision must preserve
`not_run` and unavailable evidence as distinct states.

## Proof Requirements

- Unit fixtures must discriminate a complete stable release from draft,
  partial-asset, partial-registry, exact-proof/alias-pending, and missing-proof
  states.
- Fixture validation must reject stale completion claims and tag/schema
  mismatches.
- Local checks must prove deterministic formatting and JSON field ordering.
- Local-source tests cover subdirectory discovery without changing process cwd,
  unavailable Git/version queries, missing refs, and distinct source mismatch
  diagnostics. Tag validation has valid/invalid reference controls.
- An executable-level test must inspect one tagged workspace while inheriting
  another repository's Git overrides and retain the workspace's source SHA.
- Executable fixtures reject staged and unstaged tracked changes at a matching
  tag and preserve source contents. Full receipt bytes match a checked-in golden
  fixture, and injected output failure preserves the previous valid receipt.
- RC cases must reject moved aliases, latest promotion, missing evidence,
  noncanonical tags and registry omissions on stable releases.
- Every channel must require matching source and publication commits,
  two publication parents and a graph ahead/behind count of `0/0`.
- Serialized complete/incomplete receipts must satisfy the formal schema;
  fixtures cover unknown fields/states, invalid types, missing required fields
  and passed-state prerequisites. Semantic tests separately reject mixed commit
  identities and stale completion claims.

## Open Questions

The other remote receipt adapters and the closeout consumer are separate
follow-up slices. They must name their authoritative source and preserve the
same state vocabulary before being wired into this command.
