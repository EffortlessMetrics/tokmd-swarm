# Troubleshooting Guide

This guide covers common issues when using `tokmd` and how to resolve them.

## Missing Receipt or Baseline Files

If a command reports `Failed to read baseline from ...` or another missing-file
error, check the file named in the error and the current working directory.
An explicit CLI path such as `--baseline baseline.json` is relative to that
directory. Correct the path or pass an absolute path, then retry the same
command. A missing file produces an error before gate JSON is written to stdout.

The file-recovery hints also recognize operating-system `NotFound` errors on
Windows and in other locales. A missing file inside a command does not imply
that the command name was misspelled. For example, `tokmd lang anolyze --format
json` treats `anolyze` as an input directory: create or correct that path, then
retry. Subcommand suggestions still apply to a missing bare token in command
position, such as `tokmd anolyze`.

Names such as `rate_limit` or `timeout` in a missing or inaccessible local file
path do not call for provider retries or network backoff. Correct the selected
path or restore read/write access, then retry the same command. Genuine service
rate limits and transient network failures retain their network recovery hints.

## Missing Output Directories

If `tokmd badge --metric lines --output path/to/badge.svg` reports that it could not write the
badge, create the output file's parent directory and retry the same command.
The error names the output path, and its recovery hint concerns that directory.
The input can already exist. A missing output directory produces no SVG stdout.

## Malformed Receipt or Gate Policy Files

For `Failed to parse JSON from ...` or a receipt/baseline parse error, inspect
the file named above and regenerate a truncated or hand-edited receipt with
`tokmd run`, `tokmd export`, or `tokmd analyze`, then retry. A directory named
`toml` does not change the receipt's JSON format.

For export JSONL input, `tokmd analyze` names the selected payload and the
physical `JSONL line` that failed, counting blank lines. Syntax errors can
also include a column within that record. Invalid file rows and metadata
arguments report the reason without quoting field values. Correct or regenerate
the named export and retry the same command. A malformed export produces no
analysis receipt on stdout.

If `tokmd analyze` reports a run receipt cycle, set `export_file` in the named
manifest to the run's JSON or JSONL data file (normally `export.jsonl`).
Relative references in a chain start at the original run directory. To analyze
a source file directly, pass its path to `tokmd analyze` instead of linking it
from the manifest.

For `tokmd diff`, an explicit language receipt can have any filename, including
`receipt.json`. A run manifest selects its own `lang_file`. Check that the
declared file exists alongside the manifest or at the stated relative path.
A nearby `lang.json` cannot replace a missing declared file.

Gate `--policy` and `--ratchet-config` files use TOML, even when their filenames
end in `.json`. For `Failed to parse policy TOML`, fix the selected file's TOML
syntax and key names, then retry. Regenerating the input receipt does not repair
these policy files. Parse failures produce no gate JSON on stdout.

## Git Ref Diffs in JSON Pipelines

If a diff cannot resolve a Git ref, read stderr for the selected ref and Git's
diagnostic. Both refs must exist locally. Check them with
`git rev-parse --verify <ref>`, fetch or correct the missing ref, then retry the
same diff command:

```bash
tokmd --no-progress diff main HEAD --format json > diff.json
```

A successful Git-ref diff writes one JSON receipt to stdout. A ref-resolution
failure writes no receipt or worktree status text there. Git diagnostics and
progress use stderr; keep it separate from stdout when parsing the JSON. Worktree setup
and cleanup do not add status lines to either JSON or Markdown reports.

## Files Not Appearing in Scans

### Symptom
A file exists in your repository but doesn't appear in `tokmd` output.

### Diagnosis

Use `check-ignore` to understand why:

```bash
tokmd check-ignore path/to/file.rs
```

**Exit codes**:
- `0` = File is ignored (shows why)
- `1` = File is not ignored

**Verbose mode** shows the exact rule that matched:
```bash
tokmd check-ignore -v path/to/file.rs
```

### Common Causes

**1. File is gitignored**

The file matches a pattern in `.gitignore`:
```bash
# Check if git ignores it
git check-ignore -v path/to/file.rs
```

**2. File is tracked but gitignored**

If a file was committed before being added to `.gitignore`, gitignore patterns don't apply:
```bash
# Untrack the file (keeps the local copy)
git rm --cached path/to/file.rs
```

**3. File matches .tokeignore pattern**

Check your `.tokeignore` file for patterns that might match.

**4. File excluded via --exclude flag**

If using `--exclude` patterns, ensure they don't match:
```bash
# Check what files are found without excludes
tokmd export --no-ignore
```

**5. File type not recognized by tokei**

Some file extensions aren't recognized as code. Check tokei's supported languages:
```bash
tokei --languages
```

---

## Exit Codes Reference

### Standard Exit Codes

| Code | Meaning |
|------|---------|
| `0` | Success |
| `1` | General error |
| `2` | Invalid arguments / CLI parsing error |

### Command-Specific Exit Codes

**`check-ignore`**:
| Code | Meaning |
|------|---------|
| `0` | File IS ignored |
| `1` | File is NOT ignored |

**`diff`**:
| Code | Meaning |
|------|---------|
| `0` | Comparison successful, changes found or no changes |
| `1` | Error during comparison |

**`gate`**:
| Code | Meaning |
|------|---------|
| `0` | All rules passed |
| `1` | One or more rules failed |
| `2` | Policy error (invalid file, parse error) |

**`sensor`**:
| Code | Meaning |
|------|---------|
| `0` | Sensor report generated successfully |
| `1` | Error during sensor execution |

---

## Inconsistent Byte Counts

### Symptom
Byte counts differ between runs or between systems.

### Causes

**Line endings (CRLF vs LF)**:
Windows uses CRLF (`\r\n`) while Unix uses LF (`\n`). This affects byte counts.

**Solution**: Normalize line endings in your repository:
```bash
# Add to .gitattributes
* text=auto
```

**Encoding differences**:
Files with different encodings may report different sizes.

---

## Context Packing Issues

### Symptom
`tokmd context` selects unexpected files or doesn't fit the expected content.

### Diagnosis

**Check what's selected**:
```bash
# List mode shows what would be packed
tokmd context --budget 128k --mode list
```

**Check token estimates**:
```bash
tokmd export --format csv | head -20
```

### Common Issues

**1. Token estimates differ from actual LLM counts**

`tokmd` uses a simple heuristic (~4 characters per token). Actual tokenization varies by model and content type.

**Workaround**: Use a smaller budget than your actual context window:
```bash
# For 128k context, use 100k budget
tokmd context --budget 100k --mode bundle
```

**2. Wrong files selected with greedy strategy**

Greedy takes largest files first. For better coverage:
```bash
tokmd context --budget 128k --strategy spread
```

**3. Comments and blanks consuming budget**

Strip them for maximum density:
```bash
tokmd context --budget 128k --mode bundle --compress
```

---

## Git Metrics Not Working

### Symptom
Git-related analysis (hotspots, freshness, coupling) shows empty or missing data.

### Diagnosis

**Check if git feature is enabled**:
```bash
# Force git metrics
tokmd analyze --preset risk --git
```

**Check git repository**:
```bash
git status  # Ensure you're in a git repo
git log --oneline -5  # Ensure there's history
```

### Common Causes

**1. Not in a git repository**

`tokmd` must be run from within a git repository for git metrics.

**2. Shallow clone**

CI systems often use shallow clones. Git metrics need history:
```bash
# In CI, fetch more history
git fetch --unshallow
# Or fetch specific depth
git fetch --depth=100
```

**3. No commits in analyzed paths**

If you're scanning a subdirectory with no commit history, git metrics will be empty.

**4. Git feature disabled at compile time**

If compiled without the `git` feature:
```bash
# Check if git support is available
tokmd analyze --preset risk --git 2>&1 | grep -i git
```

---

## Performance Issues on Large Repos

### Symptom
`tokmd` runs slowly or uses excessive memory on large repositories.

### Solutions

**1. Limit analysis scope**:
```bash
# Only analyze specific directories
tokmd -p src crates

# Limit file walking
tokmd analyze --preset supply --max-files 10000
```

**2. Limit git history scanning**:
```bash
tokmd analyze --preset risk --max-commits 500 --max-commit-files 50
```

**3. Limit content scanning**:
```bash
tokmd analyze --preset health --max-bytes 100000000 --max-file-bytes 1000000
```

Each content scan has its own allowance. In this example, TODO and complexity
analysis can each read up to 100 MB, with at most 1 MB per file. The final file
can be sampled with just the remaining bytes. Setting either limit to zero
disables these reads. Inventory totals still describe the selected files.

For imports, the allowance includes line endings and bytes already buffered
from the file. The parser drops an incomplete final line to avoid reporting a
cut-off import path.

The license scan in `security` and `deep` spends one allowance across
manifests, then license texts, in path order within each group. Cargo
`license-file` paths are relative to their manifest and must be in the
selected file list. If a scan is partial, check its warnings and the file
and byte limits before interpreting an empty set of findings.

**4. Use lighter presets**:
```bash
# Instead of 'deep', use targeted presets
tokmd analyze --preset receipt  # Fastest
tokmd analyze --preset health   # Adds TODO scanning
```

**5. Exclude heavy directories**:
```bash
tokmd --exclude "vendor/" --exclude "node_modules/"
```

**6. Use .tokeignore**:
Create a `.tokeignore` file to exclude paths from all `tokmd` runs:
```gitignore
# .tokeignore
vendor/
node_modules/
*.lock
testdata/large/
```

---

## Complexity Scores Change Without Source Changes

### Symptom
The technical debt ratio or maintainability index from `tokmd analyze` moves,
but the source code did not change.

### Causes

- Both scores count code in every selected file, including files without
  complexity results such as JSON. The complexity values come only from
  measured source files. Adding a large data file can lower the debt ratio.
- A NUL byte or invalid UTF-8 in the sample can leave a source file out of
  complexity results. The report can still say `complete` with no warning.
  If a byte limit cuts through a UTF-8 character, tokmd keeps the complete
  text before that character and warns that the scan was partial. An
  incomplete character at the actual end of the file counts as invalid text.

### Solutions

Compare scores from the same `tokmd` build with the same file selection
and limits. Exclude data files from both reports:

```bash
tokmd analyze . --preset health --exclude '**/*.json'
```

### A measured file is missing from the details

The JSON list at `/complexity/files` shows up to 100 files ranked by
cyclomatic complexity. A file outside that list can still contribute to
`total_functions` and the scores. Increasing `--max-files` does not raise
the 100-file display limit.

To see one file's functions, run the health preset on that path. Try
this example from the tokmd repository root. The `--config none` option
skips tokei scan configuration files. Settings in `tokmd.toml` can still
apply.

```bash
tokmd analyze --preset health --format json --detail-functions \
  --config none --no-progress -- crates/tokmd-analysis/src/content/io.rs
```

For a larger selection, request details in disjoint groups of at most
100 files. Check the status, warnings and returned paths for each group.
Keep the original report for aggregate scores. A missing path alone
cannot tell you whether a file was read or how many functions it contains.

---

## Memory Usage Optimization

### Symptom
`tokmd` uses excessive memory on very large codebases.

### Solutions

**1. Process in chunks**:
Instead of analyzing everything at once, process directories separately:
```bash
for dir in crates/*; do
  tokmd analyze -p "$dir" --preset receipt --format json > "$dir.json"
done
```

**2. Use export for large repos**:
The `export` command streams output and uses less memory:
```bash
tokmd export --format jsonl > inventory.jsonl
```

**3. Limit the number of files**:
```bash
tokmd export --max-rows 5000
```

---

## Configuration Not Loading

### Symptom
Settings in `tokmd.toml` aren't being applied.

### Diagnosis

**Check file location**:
`tokmd` looks for configuration in this order:
1. The file named by `TOKMD_CONFIG`, if set
2. `./tokmd.toml` (current directory)
3. Parent directories (walking up to root)
4. User config: `~/.config/tokmd/tokmd.toml` on Unix, or
   `%APPDATA%\tokmd\tokmd.toml` on Windows

**Verify TOML syntax**:
```bash
# Check for syntax errors
cat tokmd.toml | python -c "import sys, tomllib; tomllib.loads(sys.stdin.read())"
```

If an existing `tokmd.toml` is malformed or unreadable, the CLI reports the
selected file and exits before producing a receipt. Fix that file and retry;
`tokmd init --force` is not a configuration repair command. If you set
`TOKMD_CONFIG`, check that the selected file exists and is readable first.

`Invalid TOKMD_CONFIG value ...` (exit code 2) means that the value contains a
control character or is not valid UTF-8. Rename the file if its name causes the
problem. `TOKMD_PROFILE` and `--profile` report the same error. A blank value
counts as unset.

A discovered location that cannot be searched, such as an inherited `HOME` that
belongs to another user, counts as having no configuration. The CLI prints one
`note: skipped config location ...` line on stderr and continues. Restore access
to that directory, or set `TOKMD_CONFIG`, if it holds settings you need. With a
selected profile, `export` and `run` can stop instead, as described below for a
legacy file that cannot be loaded.

### Common Issues

**1. Wrong section names**

Use the correct section structure:
```toml
[scan]
paths = ["."]

[module]
roots = ["src"]

[analyze]
preset = "receipt"
```

**2. Profile not specified**

Named profiles require `--profile`:
```bash
tokmd --profile llm
```

An unmatched `--profile`/`--view` or `TOKMD_PROFILE` exits with code 2 and
empty stdout before running the command. The error lists available names.
Use `tokmd --show-config` to inspect the selected configuration sources,
then correct the selector or define that name in `[view.NAME]` (or the legacy
JSON profiles map) and retry. `--show-config` still reports unmatched names
successfully without scanning.

For `lang` and `module`, a selected profile format outside `md`, `tsv`, and
`json` also exits with code 2 and empty stdout before scanning. Correct the
winning profile's `format`, or override it with command-local `--format json`
(for example, `tokmd --profile ci module --format json`), then retry.

If the error includes `Failed to parse legacy JSON configuration from ...` or
`Failed to read legacy JSON configuration from ...`, repair the named JSON file
or restore read access, then retry the same command. Parse errors include the
line and column. `tokmd --show-config` reports this captured failure and repair
guidance even when no profile is selected; it does not scan or produce a receipt.
A missing legacy file remains optional. Commands without a profile selector,
or with a matching TOML view, retain their existing successful fallback when
the legacy file cannot be loaded. The exception is `export` or `run` with a
selected profile. If neither `--redact` nor TOML sets a redaction mode, the
command exits with code 2 before scanning, because the unreadable file may
request redaction. The same applies if the directory that holds `config.json`
cannot be searched, even if the file does not exist. Repair the file or restore
access, set `redact` in the TOML view or pass `--redact`.

If `run` reports that the output directory contains an existing `analysis.json`
or `analysis.md` and exits with code 1, a `paths` or `all` mode now applies, and
the older analysis may contain real paths. Use a fresh output directory, or pass
`--analysis` to replace both reports.

**3. Environment variable override**

Check if `TOKMD_CONFIG` is set:
```bash
echo $TOKMD_CONFIG
```

---

## JSON Schema Validation Errors

### Symptom
External tools reject `tokmd` JSON output as invalid.

### Diagnosis

Check the schema version:
```bash
tokmd export --format jsonl | head -1 | jq '.schema_version'
```

### Solutions

**1. Update downstream tools**

Ensure tools expect the current schema version.

**2. Check schema documentation**

See `docs/SCHEMA.md` and `docs/schema.json` for the formal schema definition.

---

## Path Does Not Exist Error

### Symptom
`tokmd` fails with an error like "path does not exist: /path/to/file".

### Explanation

As of v1.3.0, `tokmd` now returns an error when input paths don't exist, rather than silently succeeding with empty output. This prevents silent failures in CI pipelines and scripts.

### Solutions

**1. Verify paths exist**:
```bash
ls -la path/to/scan
```

**2. Use glob patterns carefully**:
Shell expansion happens before `tokmd` sees the paths. If no files match, the shell may pass the literal pattern:
```bash
# May fail if no .rs files exist
tokmd -p "src/*.rs"

# Use quotes to let tokmd handle the pattern
tokmd -p src --exclude "*.txt"
```

**3. Handle missing paths in scripts**:
```bash
if [[ -d "$DIR" ]]; then
  tokmd -p "$DIR"
else
  echo "Directory $DIR not found"
  exit 1
fi
```

---

## Cockpit Command Issues

### "Not in a git repository" Error

**Symptom**:
`tokmd cockpit` fails with "Not in a git repository" error.

**Cause**:
The cockpit command requires a git repository to compute metrics like commit counts, branch information, and other git-based evidence gates.

**Solutions**:

**1. Ensure you're in a git repository**:
```bash
git status  # Should show repository status
git rev-parse --git-dir  # Should print .git or path to git directory
```

**2. Initialize a git repository if needed**:
```bash
git init
git add .
git commit -m "Initial commit"
```

**3. Check for detached worktree issues**:
If using git worktrees, ensure the worktree is properly linked:
```bash
git worktree list
```

---

### Inaccurate Line Counts in Cockpit

**Symptom**:
The `change_surface` metrics in cockpit output show incorrect or unexpected line counts when comparing branches or tags.

**Cause**:
Git diff syntax matters. Two-dot (`A..B`) and three-dot (`A...B`) produce different results:

| Syntax | Meaning |
|--------|---------|
| `A..B` | Direct comparison between A and B |
| `A...B` | Changes since the branches diverged (merge-base) |

**Solution**:
For comparing releases or tags, use explicit refs:
```bash
# Comparing releases (uses two-dot internally)
tokmd cockpit --base v1.3.0 --head v1.4.0

# Comparing branches
tokmd cockpit --base main --head feature-branch
```

If you're seeing unexpected counts in CI, ensure your refs are correct:
```bash
# Verify what git sees
git log --oneline v1.3.0..v1.4.0  # Two-dot for direct comparison
```

---

### Understanding Gate Statuses

Run the following commands from the repository root. Change `main` to the
base you want to compare with `HEAD`. Use `--format json` to inspect the
receipt.

```bash
tokmd cockpit --base main --head HEAD --format json | jq '.evidence'
```

Check `.evidence.overall_status` first. The table lists the statuses in
order of precedence.

| Status | Meaning |
|--------|---------|
| `fail` | A check failed. Inspect its measurements. |
| `pending` | A check still needs evidence. |
| `warn` | A check raised a warning. |
| `pass` | All checks passed, or some passed and the rest were skipped. |
| `skipped` | All checks were skipped. |

An individual gate can report `skipped`. An optional gate can also be absent.

### Evidence Gate Failures

List failed checks by name, then inspect how many files and lines changed.

```bash
tokmd cockpit --base main --head HEAD --format json | jq '.evidence | to_entries[] | select(.value | type == "object") | select(.value.status == "fail")'
tokmd cockpit --base main --head HEAD --format json | jq '.change_surface'
```

For diff coverage, check the result and the reported uncovered hunks.

```bash
tokmd cockpit --base main --head HEAD --format json | jq '.evidence.diff_coverage // "No diff coverage result"'
```

If there is no result, check that the range contains added lines in scope
and that the report is readable. Cockpit searches for `coverage/lcov.info`,
`target/coverage/lcov.info`, then `lcov.info`. Verify which revision produced
the report before using it as evidence.

A file in `scope.tested` can have zero hits. Compare `lines_covered` with
`lines_added`, check the reported paths against the diff, and add tests for
uncovered behavior. Cockpit limits the number of `uncovered_hunks` it lists.
See [diff coverage](SCHEMA.md#diff-coverage-gate-diff_coverage) for the
thresholds and path matching rules.

For Rust style and lint issues in this workspace, run the local checks.

```bash
cargo clippy -- -D warnings
cargo fmt-check
```

On Windows, `cargo fmt-check` avoids the long argument list that can cause
`cargo fmt --all --check` to fail with `os error 206`.

---

## Windows Target Directory Ballooning

**Symptom**:
`target/debug` grows into tens of gigabytes, often after repeated `cargo test` runs.

**Diagnosis**:

Inspect reclaimable build artifacts:
```bash
cargo trim-target --check
```

Large Windows workspaces often accumulate two categories under `target/debug`:

- MSVC `.pdb` files for each test binary
- `target/debug/incremental/` directories from repeated local compiles

**Solutions**:

**1. Trim reclaimable build artifacts**:
```bash
cargo trim-target
```

**2. Keep one category if needed**:
```bash
cargo trim-target --check --keep-pdb
cargo trim-target --check --keep-incremental
```

**3. Prefer repo aliases for quality checks**:
```bash
cargo fmt-check
cargo gate-check
```

`cargo gate-check` now uses a disposable temp `CARGO_TARGET_DIR` and forces
`CARGO_INCREMENTAL=0` unless you override `CARGO_TARGET_DIR` yourself, so the
quality gate does not leave a long-lived local build tree behind.
On Unix-like systems, `cargo gate-check` also refuses to start when free disk
drops below the `TOKMD_MIN_FREE_GB` threshold.

The gate cleans up only the disposable target it creates for the current
invocation. Targets left by interrupted runs are preserved, as are targets
selected through `CARGO_TARGET_DIR`. Neither gate startup nor self-hosted CI
setup deletes other runs' targets by age: fresh writes inside `debug/deps` do
not refresh the top-level directory's modification time, so age cannot establish
that a target is abandoned. `TOKMD_GATE_STALE_HOURS` no longer controls cleanup.

Accumulated targets can still exhaust disk space. The existing
`TOKMD_MIN_FREE_GB` guard continues to refuse builds under pressure. Arrange
owner-directed cleanup after identifying which targets are no longer needed;
preserve active builds, reusable caches, and evidence.

This repo also defaults Windows MSVC builds to line-table debuginfo so future local builds generate much smaller symbol files than full PDB output.
If you need full local symbols for a debugging session, use:
```powershell
$env:RUSTFLAGS='-C debuginfo=2'
cargo test ...
```

---

## Optional Local sccache

**Symptom**:
Repeated local rebuilds still spend too much time recompiling the same crates.

**Diagnosis**:

Verify that `sccache` is installed and the repo-native wrapper is available:
```bash
cargo sccache-check
```

**Solutions**:

**1. Run Cargo through the opt-in wrapper**:
```bash
cargo with-sccache test --workspace --all-features
```

For `check`, `clippy`, and `test`, the wrapper now uses a disposable temp
`CARGO_TARGET_DIR` when you have not already set one, so validation runs clean
up after themselves instead of accreting under the repo-local `target/`.

**2. Inspect hit rates**:
```bash
cargo sccache-stats
```

**3. Stop the local server when you are done**:
```bash
cargo sccache-stop
```

The wrapper sets `RUSTC_WRAPPER=sccache` and defaults `CARGO_INCREMENTAL=0` because incrementally compiled Rust crates do not produce sccache hits. If you prefer to preserve your current incremental setting, use:
```bash
cargo xtask sccache --keep-incremental -- test --workspace --all-features
```

If you want cache reuse across multiple worktrees or checkout roots, use:
```bash
cargo xtask sccache --basedir <PATH> -- test --workspace --all-features
```

On Unix-like systems, both `cargo gate-check` and `cargo with-sccache ...`
refuse to start once free disk drops below the `TOKMD_MIN_FREE_GB` threshold,
which defaults to `8`.

The repo-native wrapper also picks a deterministic per-workspace `SCCACHE_SERVER_PORT` so it does not collide with another local `sccache` server already using the default `127.0.0.1:4226`. If you need a different port, set `SCCACHE_SERVER_PORT` explicitly before running the wrapper.

Expect the biggest wins on repeated library and dependency compiles; final binary and test-binary link steps still run uncached.

---

## Gate Command Issues

### Policy File Parsing Errors

**Symptom**:
`tokmd gate` fails with errors about parsing the policy file.

**Diagnosis**:

**Verify TOML syntax**:
```bash
cat .tokmd-gates.toml | python -c "import sys, tomllib; tomllib.loads(sys.stdin.read())"
```

**Common Causes**:

**1. Invalid TOML syntax**:
```toml
# Wrong - missing quotes around string with special chars
path = /some/path
```

Quote string values in TOML.
```toml
path = "/some/path"
```

**2. Wrong section structure**:
```toml
# Wrong
[rules]
name = "has-totals"
```

Use an array of rules. Give each rule a name, pointer and operator.
```toml
[[rules]]
name = "has-totals"
pointer = "/derived/totals"
op = "exists"
```

**3. Invalid key or operator names**:
Rules use `op` and `value`, not `operator` and `threshold`. A misspelled
`value` key is ignored, so the rule loads and then fails with
`expected value is missing`.

In a policy file, `op` must be one of these names. Symbols such as `>=` are
rejected.

| Operator | Meaning |
|----------|---------|
| `gt`, `gte` | Greater than, greater than or equal |
| `lt`, `lte` | Less than, less than or equal |
| `eq`, `ne` | Equal, not equal |
| `in` | The value is in the `values` list |
| `contains` | The string or array contains `value` |
| `exists` | The pointer resolves; needs no `value` |

**Solutions**:

Validate your policy file structure:
```bash
tokmd gate . --policy .tokmd-gates.toml --format json
```

---

### JSON Pointer Not Found

**Symptom**:
A `tokmd gate` rule fails with `Pointer '...' not found in receipt`.

**Cause**:
The JSON pointer in your policy rule doesn't match the structure of the input data.

**Diagnosis**:

**1. Inspect the actual JSON structure**:
Match the input and preset you used for the gate. The examples below assume
`tokmd gate . --preset receipt`. When you scan without `--preset`, check
`[gate].preset` in `tokmd.toml` first. If neither is set, use `health`
when you pass `--baseline` and `receipt` otherwise. A baseline set only
in `tokmd.toml` leaves that default at `receipt`. Replace `--preset receipt`
in these commands with the preset used for the scan. For a saved analysis
receipt, inspect the JSON file directly.
```bash
tokmd analyze . --preset receipt --format json | jq 'keys'
tokmd analyze . --preset receipt --format json | jq '.derived | keys'
```

**2. Check your pointer syntax**:
JSON pointers use `/` as separator and are case-sensitive:
```toml
# Correct pointer syntax
pointer = "/derived/doc_density/total/ratio"

# Wrong - using dots instead of slashes
pointer = ".derived.doc_density.total.ratio"
```

**Solutions**:

**1. Use valid JSON pointer syntax**:
```toml
[[rules]]
name = "min-doc-density"
pointer = "/derived/doc_density/total/ratio"
op = "gte"
value = 0.05
```

**2. Handle nested arrays**:
Use numeric indices for array elements:
```toml
[[rules]]
name = "largest-file"
pointer = "/derived/top/largest_lines/0/lines"
op = "lte"
value = 5000
```

**3. Test your pointer interactively**:
```bash
tokmd analyze . --preset receipt --format json | jq '.derived.doc_density.total.ratio'
```

---

### Rule Evaluation Failures

**Symptom**:
Policy rules fail to evaluate or produce unexpected results.

**Diagnosis**:

**1. Run with JSON output**:
```bash
tokmd gate . --policy .tokmd-gates.toml --format json
```

**2. Check individual rule results**:
```bash
tokmd gate . --policy .tokmd-gates.toml --format json | jq '.policy.rule_results'
```

**Common Causes**:

**1. Type mismatch**:
Comparing a string value with a number:
```toml
# Wrong - mode is a string, so this rule always fails
[[rules]]
name = "mode-as-number"
pointer = "/mode"
op = "eq"
value = 1

# Correct - compare a string with a string
[[rules]]
name = "mode-as-string"
pointer = "/mode"
op = "eq"
value = "analysis"
```

**2. Missing values**:
A missing pointer fails a comparison by default. To let comparisons pass
when the pointer is missing, set `allow_missing = true` at the top of the
policy file, before the first `[[rules]]`. There is no per-rule setting.

An `exists` rule still checks whether the pointer resolves. Use `negate = true`
with `exists` to require its absence. A JSON `null` counts as present.
```toml
allow_missing = true

[[rules]]
name = "max-avg-cyclomatic"
pointer = "/complexity/avg_cyclomatic"
op = "lte"
value = 10
```

**3. Incorrect operator for the comparison**:
```toml
# Wrong - contains works only on strings and arrays, so this rule always fails
[[rules]]
name = "code-contains"
pointer = "/derived/totals/code"
op = "contains"
value = 80

# Correct
[[rules]]
name = "min-code"
pointer = "/derived/totals/code"
op = "gte"
value = 80
```

**Solutions**:

**1. Validate input data first**:
```bash
tokmd analyze . --preset receipt --format json > analysis.json
jq '.derived.totals' analysis.json
```

**2. Test rules incrementally**:
Start with simple rules and add complexity:
```toml
[[rules]]
name = "simple-test"
pointer = "/schema_version"
op = "exists"
```

**3. Check the gate command documentation**:
```bash
tokmd gate --help
```

---

## Sensor Command Issues

### Missing or Incomplete Envelope

**Symptom**:
`tokmd sensor` produces an envelope with missing fields or empty metrics.

**Common Causes**:

**1. Shallow git clone**

The sensor enriches the envelope with git metadata (commit SHA, branch name). Shallow clones may lack this information:
```bash
# In CI, ensure sufficient history
git fetch --unshallow
# Or fetch enough depth
git fetch --depth=100
```

**2. No git repository**

The sensor works without git, but the envelope will lack git-related fields (commit, branch, repository URL). This is expected behavior.

**3. Envelope format expectations**

The sensor produces a `sensor.report.v1` envelope. Ensure downstream consumers expect this format:
```bash
# Inspect the envelope structure
tokmd sensor --format json | jq 'keys'

# Verify schema discriminator
tokmd sensor --format json | jq '.schema'
```

### Sensor in CI Pipelines

**Symptom**:
Sensor output is empty or missing metrics when run in CI.

**Solutions**:

**1. Ensure paths exist**:
```bash
# Verify the scan directory is available
ls -la src/
tokmd sensor
```

**2. Check feature availability**:
The sensor uses the same feature flags as other commands. Git and content features must be enabled at compile time for full metrics.

**3. Pipe output correctly**:
```bash
# Write to file for artifact upload
tokmd sensor --format json > sensor-report.json

# Or pipe to a collector
tokmd sensor --format json | curl -X POST -d @- https://your-collector/api/reports
```

---

## Getting More Help

If you're still stuck:

1. **Run with verbose output**: Add `-v` or `--verbose` to commands
2. **Check the version**: `tokmd --version`
3. **Report issues**: https://github.com/EffortlessMetrics/tokmd/issues

Include in bug reports:
- `tokmd --version` output
- Operating system
- Minimal reproduction steps
- Actual vs expected behavior
