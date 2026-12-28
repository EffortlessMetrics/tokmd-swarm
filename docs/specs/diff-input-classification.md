# Spec: Diff Input Classification

- Status: active
- Schema family, if any: n/a
- Related ADRs: `docs/adr/0010-diff-input-classification.md`
- Related proof scopes: `tokmd_cli`, `project_truth_docs`

## Contract

`tokmd diff` accepts two input references through positional arguments or
through `--from` and `--to`. Each input may be either a local receipt path or a
git revision.

The command must classify each input in this order:

1. If the input exists as a filesystem path, load a language receipt from that
   path. A broken link still selects that entry. Report inspection failures
   and invalid receipts without falling back to Git. Text that is not a legal
   filename on the platform, such as `HEAD@{2026-01-31 10:00:00}` or `:/text`
   on Windows, does not exist as a path.
2. If the input does not exist but is clearly path-like, fail with an invalid
   reference/path error before trying git revision resolution.
3. Otherwise, resolve the input as a git revision.

This order is required so missing receipt paths produce a path-input error even
when the current directory is not inside a git repository. Git repository
preconditions must not hide the more specific missing-path problem for clearly
path-like inputs.

## Inputs

Diff inputs can be supplied as:

```bash
tokmd diff <from> <to>
tokmd diff --from <from> --to <to>
```

The CLI resolves existing paths as follows.

- An explicitly selected language receipt supplies its own rows, even if the
  file is named `receipt.json` and a sibling `lang.json` exists.
- A run manifest selects one language receipt via `lang_file`. The path must
  be relative, stay within the manifest's directory and end in a filename.
  Trailing separators, `/.` and `/..` are invalid. A legacy artifacts-only
  manifest must list `lang.json` exactly once.
- A receipt that mixes language keys (`mode`, `rows`) and run keys (`lang_file`,
  `artifacts`) is ambiguous even when the conflicting value is `null`.
- A directory selects its `receipt.json` when present. Only an absent manifest
  permits loading `lang.json` directly. A dangling link counts as present.
- A directly selected input may also be a pipe, including shell process
  substitution and `/dev/stdin`. A socket inherited as stdin is readable
  through `/dev/stdin`, `/dev/fd/0` or, on Linux, `/proc/self/fd/0`. A named
  socket cannot supply a receipt. All other inputs, including every artifact
  found through a directory or manifest, must resolve to regular files.
- A regular file on `/dev/stdin` is read through its descriptor, even when its
  pathname is gone or unsearchable. While that name can be reached, a bundle
  reservation in its directory still refuses the read.
- Language and run receipts must match the current core receipt schema version.
  Missing, unreadable, malformed, incompatible or ambiguous inputs fail with
  source context. The CLI never substitutes an unrelated sibling.
- JSON and Markdown output identify the selected source on each side.

The shared `tokmd-core` diff facade used by the Python and Node bindings also
accepts source paths for compatibility. It recognizes a run-artifact directory
when `receipt.json` is a tokmd run manifest, and resolves that directory to
`lang.json`. An explicit mode other than `run` rules out a run, even if a
legacy artifact list mentions `lang.json`. A readable, unrelated `receipt.json`
is ordinary source. Without a mode, the facade recognizes a complete
`RunReceipt` or a legacy object containing only a string array named
`artifacts` with exactly one `lang.json` entry. Discovery skips pipes and devices at that name and reports
inspection or read failures. A selected sibling must resolve to a regular file. A
`receipt.json` input is parsed directly first when it is itself a language
receipt; otherwise a run manifest resolves to sibling `lang.json`.
Missing or malformed sibling language receipts fail with artifact-path context
rather than falling back to scanning JSON artifacts as source. A source
directory that merely contains a file named `lang.json` remains a source scan.
An existing file named exactly `lang.json` is an unambiguous canonical language
receipt candidate, so a malformed one fails with path and parse context rather
than falling back to a source scan. Other existing files, including generic
JSON source files, remain eligible for source scanning after the direct receipt
parse attempt. Repo-owned artifact basenames are case-sensitive: `lang.json`
and `receipt.json` are reserved, while differently-cased JSON filenames remain
compatible source paths.

A missing input is classified as path-like when any of these are true:

- it is an absolute path;
- it has a file extension and does not resolve to a commit in the current
  repository;
- it starts with `./`;
- it starts with `../`;
- it starts with `.\\`;
- it starts with `..\\`.

Inputs that do not match those path-like rules remain eligible for git revision
resolution. Examples include `HEAD`, `main`, branch names, and tag names,
including dotted names such as `v1.0.0` and `release/1.1`.

The commit check applies only to inputs whose sole path-like trait is the
extension. If git or a repository is unavailable, the check does not resolve
and the input stays a missing path.
For a dotted revision, a reserved bundle directory prevents a withdrawn
receipt from being mistaken for the revision. If the receipt reappears
during selection, read the receipt. Use `./old.json` to require a local file
even when a commit is available under the name `old.json`.

## Outputs

For a missing path-like input, `tokmd diff` fails and includes:

```text
invalid reference or path '<input>': path does not exist
```

The command may wrap that message with the higher-level source being loaded,
such as:

```text
Failed to load diff source '<input>'
```

For non-path inputs, git resolution owns the error. When git support is
disabled, unavailable, or the current directory is not inside a git repository,
the corresponding git-resolution error remains valid for non-path inputs.

## Compatibility

This spec preserves the current dual input model. It does not add explicit
path/ref mode flags, change receipt schemas, change diff output schemas, change
git revision scanning behavior, or alter public release behavior.

The path-like heuristic is intentionally conservative. Extensionless missing
relative paths can still be interpreted as git revisions. Expanding the
heuristic must be treated as a CLI behavior change and must update this spec,
ADR-0010, and tests in the same review.

## Proof Requirements

For documentation-only changes to this contract:

```bash
cargo xtask doc-artifacts --check
cargo xtask docs --check
cargo xtask proof-policy --check
cargo xtask affected --base origin/main --head HEAD --json-output target/proof/affected-diff-input-classification.json
cargo xtask proof --profile affected --base origin/main --head HEAD --plan --plan-json target/proof/proof-plan-diff-input-classification.json --evidence-json target/proof/proof-evidence-diff-input-classification.json
cargo fmt-check
git diff --check
```

For implementation changes to diff input classification, also run the focused
current-behavior tests:

```bash
cargo test --locked -p tokmd --test diff_source_identity --verbose
cargo test --locked -p tokmd --test run_diff dotted --verbose
cargo test -p tokmd --test cli_error_paths_w51 diff_nonexistent_before_after --verbose
cargo test -p tokmd --test cli_error_paths_w51 --verbose
cargo test -p tokmd --test cli_errors_w66 diff_with_nonexistent_files_produces_error --verbose
```

Hosted release/Nix validation should be used when the change is intended to
repair or protect a Nix sandbox failure path.

## Open Questions

- Whether extensionless missing relative paths should ever be treated as paths
  before git refs.
- Whether a future explicit `--from-path` / `--from-ref` mode would reduce
  ambiguity enough to justify the CLI surface.
