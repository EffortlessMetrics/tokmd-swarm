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
Verify the archive against the published checksums. The following example
previews a patch after 1.15.0. Supply the version selected during release
review.

```bash
cargo --locked xtask changelog-check --verify-tool
preview="$(mktemp)"
cargo --locked xtask changelog-check --batch 1.15.1 > "$preview" && cat "$preview"
```

Both commands run the pinned renderer in a disposable copy. An interrupted
preview leaves every input in the checkout intact. A batch requires a newer
stable version and at least one valid fragment. Empty batches, duplicate
headings, repeated link definitions and implicit version selection fail.
Check any notes already under Unreleased in the header against the preview.
Carry each one into the new release or leave it in Unreleased. Changie only
batches the fragment files.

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

## Evidence boundary

The Changie files record release-note intent. They do not prove a release was
published, that artifacts are complete, or that a stable alias was promoted.
Those claims require the release receipts and exact consumer proof described in
the [release readiness guide](release-readiness.md).
