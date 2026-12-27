# Changelog workflow

tokmd captures post-1.15.0 release intent in file-based Changie fragments. The
repository pins the expected Changie release in `.changie-version` and keeps
the prompt vocabulary in `.changie.yaml`.

## Capture a change

Run this while the change is fresh:

```bash
cargo change --kind fixed --component CLI \
  --body "Describe the user-visible correction"
```

`cargo change` is the repository's xtask shortcut for creating a Changie
fragment, so contributors do not need a separate global `changie` install for
this step. The CLI accepts case-insensitive component/kind input and writes
canonical values. Staged fragments must already use the exact configured
component spelling (`CLI`, `Release`, `Browser/WASM`, and so on) and lowercase
kind keys (`added`, `changed`, `fixed`, `security`, `documentation`, `internal`).
Each staged fragment contains one `field: value` per line. Include
`component`, `kind`, and `body`. You can also include `time`. Use plain
single-line strings or the double-quoted strings that `cargo change`
generates. Quote bodies containing YAML punctuation, comments, or newlines.
Write `/` and characters such as `🚀` literally. Changie cannot read `\/`
or JSON surrogate pairs like `\uD83D\uDE80`. The generator escapes control
characters and Unicode line breaks.

The hook accepts blank lines and standalone comments. It rejects duplicate
or unknown fields, collections, block scalars, and unsupported escapes.
Optional `time` values use RFC3339 with a four-digit year, uppercase `T`/`Z`
and no leap seconds; quoted timestamps are accepted.
The `documentation` and `internal` kinds are intentionally `auto: none`: a
batch containing only those kinds must use an explicit version, never
`batch auto`.

Stage the fragment with the corresponding change, then run:

```bash
cargo precommit
```

This checks the Git index, so unstaged edits do not change its verdict. It
requires a fragment for user-visible or unknown paths, reports explicit
test/generated-only exemptions, and rejects invalid staged fragments. Git
paths use forward slashes. A literal backslash in a Unix filename neither
creates a directory exemption nor invalidates a file under `tests/`.
The hook leaves files and the index unchanged. Optional `cargo --locked xtask hooks
install` adds the check to the existing local hook workflow described in
[CONTRIBUTING.md](../CONTRIBUTING.md#local-hooks). The pre-commit launcher runs
only this staged validator, preserving partial staging without lint fixes or
automatic restaging. The installer validates both managed hooks and prepares
their executable modes on Unix before configuring Git. An unrelated effective
hook configuration is preserved and reported as an error.

### Pinned layout and creation boundary

`.changes/unreleased/` is part of the pinned contract shared by `.changie.yaml`
and `xtask/src/tasks/changelog.rs`. Changes to `changesDir`, `unreleasedDir`,
components, or kind keys must update both surfaces together; a focused test
checks that the committed configuration and validator agree.

Fragments are direct `.yaml` children of that directory. The pinned tool does
not discover `.yml` or uppercase extensions, so creation and staged validation
reject them, including when a valid sibling fragment is staged. Custom
`--output` values cannot be absolute, traverse parents, select nested paths,
or contain colons/control characters. Creation rejects symlink or junction
directories. Contents are written and synced in a temporary file in the same
directory before installation without overwriting existing files or leaf
symlinks. Ordinary write failures discard the temporary file; abrupt process
termination can leave a `.tokmd-change-*.tmp` file, but no partial fragment is
installed. Generated filename collisions retry with a numbered suffix;
explicit `--output` collisions remain errors. These checks assume repository
directories and temporary files are not being replaced concurrently by another
process, and do not claim crash-durable directory metadata.

## Prepare a release

The repository stores the normalized history through 1.15.0 as one version
file, `.changes/1.15.0.md`. The header and version files reproduce
`CHANGELOG.md` with one blank line between sections. The checker normalizes
CRLF to LF before comparing the files. It also verifies the pin, the configuration,
the historical text, version headings, the Unreleased comparison link and
every pending fragment. The historical text includes the original reference
links. Only the Unreleased link changes with the latest stable version.

Run the offline check from the checkout with the committed Cargo lock.

```bash
cargo --locked xtask changelog-check
```

For the renderer check, install the exact version from `.changie-version`
from the [Changie releases](https://github.com/miniscruff/changie/releases).
Verify the archive against the published checksums. This example previews 1.16.0, the
[version selected for review](releases/next-source.md). For a later release,
substitute the version selected during that review.

```bash
cargo --locked xtask changelog-check --verify-tool
preview="$(mktemp)"
cargo --locked xtask changelog-check --batch 1.16.0 > "$preview" && cat "$preview"
```

Both commands run the pinned renderer in a disposable copy. An interrupted
preview leaves every input in the checkout intact. A batch requires a newer
stable version and at least one valid fragment. Empty batches, duplicate
headings, repeated link definitions and implicit version selection fail.
Compare each note under Unreleased in `.changes/header.tpl.md` with the
preview. Changie batches only the fragment files. If advice should ship but
is missing, commit a fragment for it first and repeat the preview. The staged
check can then detect a dropped bullet. Leave advice for later releases in
Unreleased.

Keep the preview outside `.changes/` until the command succeeds. The output
includes the comparison link to the previous version. After review, install
it as `.changes/VERSION.md`, update `.changes/header.tpl.md` and advance the
Unreleased reference in `.changes/1.15.0.md`. Use `changie merge --dry-run` to
review the combined document before replacing `CHANGELOG.md`. Preserve the
original fragments until the offline check and `--verify-tool` both pass.

Stage the changelog files and removal of the consumed fragments together in
a dedicated commit. Leave the empty `.gitkeep` in place. Run `cargo precommit`.
The staged check allows consumption of the last fragments only when the new
version is the newest one, its comparison link and combined history match,
and every removed body has its own bullet. It reads the selected Git index
and the committed fragments, without invoking Changie. Keep version bumps
and other source edits in separate commits from this cleanup.
Publication follows the [release checklist](releases/release-checklist.md).

## Preview the GitHub Release body

Run this after preparing the workspace version. Use the proposed tag, including
the leading `v`. This command writes Markdown to stdout. It does not create a
tag or contact GitHub.

```bash
cargo --locked xtask changelog-check --release-tag "$tag"
```

For a stable version such as `1.16.0`, finish the batch above and leave only
`.gitkeep` in `.changes/unreleased/`. Put the narrative in
`docs/releases/1.16.0.md`. Start with `# tokmd 1.16.0` and a paragraph explaining
who benefits and how to upgrade. Give each of these second-level headings
its own text, in this order.

1. Highlights
2. Release reliability
3. Changelog workflow
4. Documentation and first-hour UX
5. Compatibility
6. Known boundaries
7. Verification

Use ordinary paragraphs, lists and inline code in the narrative. Avoid code
blocks, HTML, additional headings and link definitions. These can hide sections
or redirect the batch comparison.

In Verification, put the two public links in a separate paragraph. Leave a
blank line before and after the links. Use one link per line with an unindented,
plain text label containing letters, numbers, spaces or hyphens.

```markdown
[Readiness report](https://github.com/EffortlessMetrics/tokmd/blob/v1.16.0/docs/releases/1.16.0-readiness.md)
[Release ledger](https://github.com/EffortlessMetrics/tokmd/blob/v1.16.0/docs/releases/1.16.0-ledger.md)
```

Replace the version everywhere for a different release. Record the evidence
available before the tag. Keep pending observations explicit and add actual
results during closeout.

Use actual text after a list or quote marker. A wrapped fragment stays in its
list item. A new paragraph in that item needs at least two spaces of indentation.
The product terms `TODO Density`, `TODO tags`, `FIXME tags` and `TODO/FIXME/HACK`
are valid. Quote literal `TODO` and `FIXME` names with backticks in a sentence.
A marker on its own still fails.

The checker rejects missing sections, uncategorized entries, stale history,
unresolved markers such as `TBD`, and exact duplicates of Changie bullets.
Review the wording against the frozen scope, especially defaults, failure
behavior, browser capabilities and any schema or toolchain changes. Keep
the checked body within 120,000 UTF-8 bytes, including the batch and
the commit history link. The command appends the checked version file,
then links to the history at the exact tag under Merged changes. The link
stays useful when GitHub generates no additional text. On creation and
retry, compare the complete rendered prefix with the release body and
check that the appendix appears only once.

Keep the staged consumption result with the release evidence. The tag checkout alone cannot prove how fragments were removed.
The preflight archive includes the rendered body for comparison. A matching
`vX.Y.Z-rc.N` prints a short prerelease notice instead of the stable narrative.
Use `--batch` separately while preparing a new batch.

## Evidence boundary

The Changie files record release-note intent. They do not prove a release was
published, that artifacts are complete, or that a stable alias was promoted.
Those claims require the release receipts and exact consumer proof described in
the [release readiness guide](release-readiness.md).
