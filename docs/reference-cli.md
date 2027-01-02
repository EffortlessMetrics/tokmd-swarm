# tokmd CLI Reference

This document details the command-line interface for `tokmd`.

## Global Arguments

These arguments apply when you invoke `tokmd` directly without an explicit subcommand. They describe the root language-summary surface, not a universal flag set shared by every subcommand.

| Flag | Description |
| :--- | :--- |
| `--exclude <PATTERN>` | Glob pattern to exclude (e.g., `*.lock`, `vendor/`). Can be used multiple times. |
| `--config <MODE>` | Scan config strategy: `auto` (default, reads `tokei.toml`/`.tokeirc`) or `none`. `tokmd.toml` is discovered separately; `TOKMD_CONFIG` overrides its path. |
| `--hidden` | Count hidden files and directories (start with `.`). |
| `--no-ignore` | Disable all ignore files (`.gitignore`, `.ignore`, `.tokeignore`). |
| `--no-ignore-parent` | Do not traverse parent directories for ignore files. |
| `--no-ignore-dot` | Do not read `.ignore` or `.tokeignore` files. |
| `--no-ignore-vcs` | Do not read `.gitignore` files. |
| `--treat-doc-strings-as-comments` | Treat doc strings (e.g., `///`) as comments instead of code. |
| `-v, --verbose` | Enable verbose logging. |
| `--no-progress` | Disable progress spinners (useful for CI/non-TTY). Does not disable machine-readable progress events; see [`docs/specs/progress-events.md`](specs/progress-events.md). |
| `--format <FORMAT>` | Output format (`md`, `tsv`, `json`). Default is `md`. |
| `--top <TOP>` | Show only the top N rows (by code lines), plus a summary row if needed ("Other" unless taken). Use 0 to show all rows. |
| `--files` | Include file counts and average lines per file. |
| `--children <CHILDREN>` | How to handle embedded languages (`collapse`, `separate`). Default is `collapse`. |
| `--profile <PROFILE>` | Configuration profile to use (e.g., `llm_safe`, `ci`). Alias: `--view`. |
| `--show-config` | Print the resolved configuration sources and profile-layered values, then exit without scanning. See [`docs/specs/config-explainability.md`](specs/config-explainability.md). |

> **Note**: Paths to scan are specified as positional arguments on each subcommand (e.g., `tokmd lang ./src`), not as global flags.

---

## Standard output and exit status

A successful command finishes writing and flushing stdout before it exits.
If the reader closes the pipe or the destination fills up, tokmd exits 1.
When stderr is writable, tokmd reports the failed operation and its cause
there. Redirecting stderr to the same closed pipe with `2>&1` preserves the
error exit. Discard any partial stream and retry with a writable destination.
A failure can occur after the reader has received a prefix or after a
separate file was saved.

Help and version use Clap's formatting. `--show-config` writes a text report.
Progress and recovery hints go to stderr. File output replaces stdout unless
the table says otherwise. A completed command normally exits 0. Usage errors
exit 2. LF means one line feed.

The format or mode column lists `--format` values, context modes, completion
shells, render presets and nested commands. A dash means none apply.

<!-- stdout-inventory -->
| Command | Format or mode | Stdout on success | Ordering or verdict | Regression test |
| --- | --- | --- | --- | --- |
| `lang` | md, tsv, json | Markdown, TSV or compact JSON with LF | Also the default command | cli_stdout_contract |
| `module` | md, tsv, json | Markdown, TSV or compact JSON with LF | Summary writer | cli_stdout_contract |
| `export` | csv, jsonl, json, cyclonedx | CSV, JSONL, JSON or CycloneDX with LF | Rows stream in export order | cli_stdout_contract |
| `analyze` | md, json, jsonld, xml, svg, mermaid, obj, midi, tree, html | Renderer bytes, including binary formats, or line-oriented explanations | Binary formats refuse terminals | cli_analysis_stdout |
| `badge` | — | SVG without an added LF | File or stdout | cli_badge_stdout |
| `init` | — | Literal template with `--print` | Otherwise creates files | cli_stdout_contract |
| `completions` | bash, elvish, fish, powershell, zsh | Shell generator bytes with original line endings | Generated before output | cli_completions_stdout |
| `run` | — | Destination announcement with LF | After directory creation, before reports | cli_stdout_contract |
| `diff` | md, json | Rendered Markdown or compact JSON with LF | Color and compact flags apply to Markdown | cli_diff_stdout |
| `context` | list, json, bundle | Markdown list, JSON with LF or streamed bundle | Appends log only after output completes | cli_stdout_contract |
| `check-ignore` | — | One status line per path plus verbose details | Exit 1 if any path is visible | cli_check_ignore_stdout |
| `tools` | openai, anthropic, jsonschema, clap | Compact or pretty schema JSON with LF | All tool formats | cli_tools_stdout |
| `gate` | text, json | Text lines or pretty JSON with LF | Exit 1 for a failed verdict after flush | cli_gate_json_stdout, cli_stdout_contract |
| `cockpit` | json, md, comment, sections | Rendered JSON, Markdown, comment or sections | Requested artifacts precede output, sensor mode emits JSON | cli_stdout_contract |
| `baseline` | — | None | Writes a baseline file | baseline_integration |
| `handoff` | — | None | Writes a bundle directory | handoff_integration |
| `sensor` | json, md | Report JSON without LF or Markdown with LF | Report, comment and sidecar precede output | cli_stdout_contract |
| `syntax` | — | Pretty JSON with LF when AST support is enabled | Exit 1 for reported errors after flush | cli_stdout_contract |
| `evidence-packet` | — | Pretty manifest JSON with LF | Manifest saved first, failed status exits 1 after flush | cli_stdout_contract |
| `packet` | generate | Same manifest as `evidence-packet` | Generate writes the packet first | cli_stdout_contract |
| `render` | bun-ub-handoff, bun-ub-pr-body, bun-ub-ledger-note, bun-ub-review-map, bun-ub-next-pick | Markdown with a final LF | File or stdout | cli_stdout_contract |
<!-- /stdout-inventory -->

## Commands

### `tokmd` (Default / `lang`)

Generates a summary of code statistics grouped by **Language**.

<!-- HELP: lang -->
```text
Language summary (default)

Usage: tokmd lang [OPTIONS] [PATH]...

Arguments:
  [PATH]...
          Paths to scan (directories, files, or globs). Defaults to "."

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --format <FORMAT>
          Output format [default: md]

          Possible values:
          - md:   Markdown table (great for pasting into ChatGPT)
          - tsv:  Tab-separated values (good for piping to other tools)
          - json: JSON (compact)

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --top <TOP>
          Show only the top N rows (by code lines), plus a summary row if needed ("Other" unless taken). Use 0 to show all rows

      --files
          Include file counts and average lines per file

      --hidden
          Count hidden files and directories

      --children <CHILDREN>
          How to handle embedded languages (tokei "children" / blobs) [default: collapse]

          Possible values:
          - collapse: Merge embedded content into the parent language totals
          - separate: Show embedded languages as separate "(embedded)" rows

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd lang --top 10 --files
  tokmd lang crates --format json
```
<!-- /HELP: lang -->

**Usage**: `tokmd [FLAGS] [OPTIONS]`

| Option | Description | Default |
| :--- | :--- | :--- |
| `--format <FMT>` | Choose `md` (Markdown table), `tsv` or `json`. | `md` |
| `--top <N>` | Only show the top N languages (by lines of code). A final row groups the remainder. | `0` (all) |
| `--children <MODE>` | How to handle embedded languages (e.g., JS inside HTML). | `collapse` (`lang`), `separate` (`module`, `export`) |
| | `collapse`: Embedded code counts toward the parent file's language. | |
| | `separate`: Embedded code is counted separately under its own language. | |

**Example**:
```bash
# Top 5 languages, JSON output, including hidden files
tokmd --format json --top 5 --hidden
```

### `tokmd module`

Generates a summary grouped by **Module** (directory structure).

For both `module` and `lang`, a positive `--top N` keeps up to N named rows.
If more groups exist, one extra row summarizes the rest. Use `--top 0` to
show every group without a summary.

In JSON, `rows[N]` is the summary only when N is positive and the array
contains more than N rows. The `total` object is separate. In Markdown
and TSV, count only data rows. Exclude the table header, any separator
and the final `Total` footer. Exactly N data rows means there is no summary.

A real group can be named `Other`. The summary uses `Other` unless a real
group has that name, even if the group is hidden by the limit. In a
collision, the first available label is `Other (remaining)`, then
`Other (remaining 2)`, and so on.

<!-- HELP: module -->
```text
Module summary (group by path prefixes like `crates/<name>` or `packages/<name>`)

Usage: tokmd module [OPTIONS] [PATH]...

Arguments:
  [PATH]...
          Paths to scan (directories, files, or globs). Defaults to "."

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --format <FORMAT>
          Output format [default: md]

          Possible values:
          - md:   Markdown table (great for pasting into ChatGPT)
          - tsv:  Tab-separated values (good for piping to other tools)
          - json: JSON (compact)

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --top <TOP>
          Show only the top N modules (by code lines), plus a summary row if needed ("Other" unless taken). Use 0 to show all rows

      --hidden
          Count hidden files and directories

      --module-roots <MODULE_ROOTS>
          Treat these top-level directories as "module roots" [default: crates,packages].

          If a file path starts with one of these roots, the module key will include `module_depth` segments. Otherwise, the module key is the top-level directory.

      --module-depth <MODULE_DEPTH>
          How many path segments to include for module roots [default: 2].

          Example: crates/foo/src/lib.rs  (depth=2) => crates/foo crates/foo/src/lib.rs  (depth=1) => crates

          [alias: --depth]

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --children <CHILDREN>
          Whether to collect embedded-language detail rows [default: separate].

          Both modes count embedded code once per parent row.

          Possible values:
          - separate:     Include embedded-language detail rows alongside summarized parent rows
          - parents-only: Omit child detail rows while retaining embedded content in parent totals

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd module --depth 3 --top 10
  tokmd module crates --format json
```
<!-- /HELP: module -->

**Example**:
```bash
# Analyze 'crates' and 'packages' directories, 2 levels deep
tokmd module --module-roots crates,packages --module-depth 2
```

### `tokmd export`

Generates a row-level inventory of files. Best for machine processing.

<!-- HELP: export -->
```text
Export a file-level dataset (CSV / JSONL / JSON)

Usage: tokmd export [OPTIONS] [PATH]...

Arguments:
  [PATH]...
          Paths to scan (directories, files, or globs). Defaults to "."

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --format <FORMAT>
          Output format [default: jsonl]

          Possible values:
          - csv:       CSV with a header row
          - jsonl:     One JSON object per line
          - json:      A single JSON array
          - cyclonedx: CycloneDX 1.6 JSON SBOM format

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --output <PATH>
          Write output to this file instead of stdout

          [alias: --out]

      --hidden
          Count hidden files and directories

      --module-roots <MODULE_ROOTS>
          Module roots (see `tokmd module`) [default: crates,packages]

      --module-depth <MODULE_DEPTH>
          Module depth (see `tokmd module`) [default: 2]

          [alias: --depth]

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --children <CHILDREN>
          Whether to include embedded-language detail rows [default: separate]

          Possible values:
          - separate:     Include embedded-language detail rows alongside summarized parent rows
          - parents-only: Omit child detail rows while retaining embedded content in parent totals

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --min-code <MIN_CODE>
          Drop rows with fewer than N code lines [default: 0]

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --max-rows <MAX_ROWS>
          Stop after emitting N rows (0 = unlimited) [default: 0]

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --meta <META>
          Include a meta record (JSON / JSONL only). Enabled by default

          [possible values: true, false]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --redact <REDACT>
          Redact paths (and optionally module names) for safer copy/paste into LLMs [default: none]

          Possible values:
          - none:  Do not redact
          - paths: Redact file paths
          - all:   Redact file paths and module names

      --no-progress
          Disable progress spinners

      --strip-prefix <PATH>
          Strip this prefix from paths before output (helps when paths are absolute)

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd export --format csv --output inventory.csv
  tokmd export crates --min-code 10 --redact paths
```
<!-- /HELP: export -->

**Sorting**: Output is automatically sorted by lines of code (descending), then by path. This ensures deterministic, reproducible output across all runs. There is no `--sort` flag.

**Example**:
```bash
# Export top 100 files > 10 LOC, redacted, as JSONL
tokmd export --min-code 10 --max-rows 100 --redact paths
```

### `tokmd run`

Executes a full scan and saves all artifacts to a run directory.

<!-- HELP: run -->
```text
Run a full scan and save receipts to a state directory

Usage: tokmd run [OPTIONS] [PATH]...

Arguments:
  [PATH]...
          Paths to scan

          [default: .]

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --output-dir <OUTPUT_DIR>
          Output directory for artifacts (defaults to `.runs/tokmd` inside the repo, or system temp if not possible). Existing output contents are excluded from scans unless they contain a scan root

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --name <NAME>
          Tag or name for this run

      --analysis <ANALYSIS>
          Also emit analysis receipts using this preset

          Possible values:
          - receipt:      Core metrics, duplicates, Git history, complexity and API surface.
          - estimate:     Effort in person-months, schedule and staffing.
          - bun-ub:       Manual-candidate UB review packet analysis.
          - health:       TODO density and code complexity.
          - risk:         Git hotspots, coupling, freshness and code complexity.
          - supply:       Supply-chain assets, dependency locks, and dependency manifests.
          - architecture: Import graph and architecture-oriented relationships.
          - topics:       Semantic topic clouds and repository themes.
          - security:     License radar and entropy-oriented security profiling.
          - identity:     Repository archetype and organizational identity signals.
          - git:          Predictive churn and advanced git history metrics.
          - deep:         Broad content, structure and Git analysis.
          - fun:          Eco-label and novelty-oriented outputs.

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --redact <REDACT>
          Redact paths (and optionally module names) for safer copy/paste into LLMs

          Possible values:
          - none:  Do not redact
          - paths: Redact file paths
          - all:   Redact file paths and module names

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd run --name baseline
  tokmd run crates --analysis health --output-dir .runs/tokmd
```
<!-- /HELP: run -->

**Output files**:
- `lang.json` — Language summary receipt
- `module.json` — Module summary receipt
- `export.jsonl` — File-level inventory
- `receipt.json` — Core run receipt
- `analysis.json` / `analysis.md` — Derived metrics when `--analysis <PRESET>` is supplied

To save the effort breakdown, use `tokmd run --analysis estimate` and check
`effort.size_basis` in `analysis.json`. The `bun-ub` preset also requests
this report. With `--redact paths` or `--redact all`, analysis uses only
the inventory and omits the detailed estimate. Markdown can still show a
basic COCOMO estimate from the line count.

Check `source.module_roots` when comparing estimates. A run groups `src/`
as one module. Direct analysis of the same paths splits `src/` by its
first subdirectory. A commit that touches `src/a/x.rs` and `src/b/y.rs`
can therefore add a coupling factor only in the direct analysis.

**Example**:
```bash
# Save a baseline run
tokmd run --analysis receipt --output-dir .runs/baseline

# Full run with deep analysis
tokmd run --analysis deep --output-dir .runs/full
```

### `tokmd analyze`

Derives additional metrics and optional enrichments from a run directory, receipt, export file, or paths.

> **Effort model note**: the CLI currently executes `cocomo81-basic` end-to-end. Other enum values shown in help are reserved surface area and currently return an error if selected explicitly.

<!-- HELP: analyze -->
```text
Analyze receipts or paths to produce derived metrics

Usage: tokmd analyze [OPTIONS] [INPUT]...

Arguments:
  [INPUT]...
          Inputs to analyze (run dir, receipt.json, export.jsonl, or paths)

          [default: .]

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --preset <PRESET>
          Analysis preset to run [default: receipt]

          Possible values:
          - receipt:      Core metrics, duplicates, Git history, complexity and API surface.
          - estimate:     Effort in person-months, schedule and staffing.
          - bun-ub:       Manual-candidate UB review packet analysis.
          - health:       TODO density and code complexity.
          - risk:         Git hotspots, coupling, freshness and code complexity.
          - supply:       Supply-chain assets, dependency locks, and dependency manifests.
          - architecture: Import graph and architecture-oriented relationships.
          - topics:       Semantic topic clouds and repository themes.
          - security:     License radar and entropy-oriented security profiling.
          - identity:     Repository archetype and organizational identity signals.
          - git:          Predictive churn and advanced git history metrics.
          - deep:         Broad content, structure and Git analysis.
          - fun:          Eco-label and novelty-oriented outputs.

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --format <FORMAT>
          Output format [default: md]

          [possible values: md, json, jsonld, xml, svg, mermaid, obj, midi, tree, html]

      --hidden
          Count hidden files and directories

      --window <WINDOW>
          Context window size (tokens) for utilization bars

      --git
          Force-enable git-based metrics

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-git
          Disable git-based metrics

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --output-dir <OUTPUT_DIR>
          Output directory for analysis artifacts

      --max-files <MAX_FILES>
          Limit how many files are walked for asset/deps/content scans

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --max-bytes <MAX_BYTES>
          Limit total bytes read during content scans

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --max-file-bytes <MAX_FILE_BYTES>
          Limit bytes per file during content scans [default for file-backed scans: 131072]

      --max-commits <MAX_COMMITS>
          Limit how many commits are scanned for git metrics

      --no-progress
          Disable progress spinners

      --max-commit-files <MAX_COMMIT_FILES>
          Limit files per commit when scanning git history

      --granularity <GRANULARITY>
          Import graph granularity [default: module]

          [possible values: module, file]

      --effort-model <EFFORT_MODEL>
          Effort model for estimate calculations [default: cocomo81-basic]

          [possible values: cocomo81-basic, cocomo2-early, ensemble]

      --effort-layer <EFFORT_LAYER>
          Effort layer for report detail [default: full]

          [possible values: headline, why, full]

      --effort-base-ref <EFFORT_BASE_REF>
          Base reference for effort delta computation

      --effort-head-ref <EFFORT_HEAD_REF>
          Head reference for effort delta computation

      --monte-carlo
          Enable Monte Carlo simulation for effort estimation

      --mc-iterations <MC_ITERATIONS>
          Monte Carlo iterations when effort estimation is enabled [default: 10000]

      --mc-seed <MC_SEED>
          Monte Carlo seed for deterministic effort estimation

      --detail-functions
          Include function-level complexity details in output

      --near-dup
          Enable near-duplicate file detection (opt-in)

      --near-dup-threshold <NEAR_DUP_THRESHOLD>
          Near-duplicate similarity threshold (0.0–1.0) [default: 0.80]

          [default: 0.80]

      --near-dup-max-files <NEAR_DUP_MAX_FILES>
          Maximum files to analyze for near-duplicates [default: 2000]

          [default: 2000]

      --near-dup-scope <NEAR_DUP_SCOPE>
          Near-duplicate comparison scope [default: module]

          Possible values:
          - module: Compare files within the same module
          - lang:   Compare files within the same language
          - global: Compare all files globally

      --near-dup-max-pairs <NEAR_DUP_MAX_PAIRS>
          Maximum near-duplicate pairs to emit (truncation guardrail) [default: 10000]

          [default: 10000]

      --near-dup-exclude <GLOB>
          Exclude files matching this glob pattern from near-duplicate analysis. Repeatable

      --explain <KEY>
          Explain a metric or finding key and exit

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd analyze --preset receipt --format md
  tokmd analyze . --preset risk --output-dir .runs/analysis
```
<!-- /HELP: analyze -->

**Choosing a preset**

Each preset requests its own analyses. Use `health` for TODO density and
complexity, or `risk` for complexity and Git history. The
[preset table](design.md#preset-system) lists all 13 presets.
For effort in person-months, schedule and staffing, choose `estimate`.
Pass both `--effort-base-ref` and `--effort-head-ref` for a comparison.

**Reading the results**

- A Rust trait with three declarations and one method of complexity 2 has
  four functions and an `avg_cyclomatic` of 2. Completed declarations
  ending in `;` contribute to the count. Only the method contributes to
  this average. A file containing only declarations still contributes
  one file-level score. Review thresholds when comparing older receipts.
- Effort estimates count embedded code once per parent. An HTML file
  with eight lines of code, including one line of JavaScript and one of CSS,
  contributes eight lines. If a filtered export keeps only the two child
  rows, those rows contribute two lines to effort and no parent files to
  the derived totals.
- For live scans, effort classification reads generated-file markers from
  the selected files. It recognizes `vendor/` and `generated/` even as the
  first directory in the path. Folders above the scan root do not count.
  For an absolute or `..` input, that root is the Git checkout containing
  the input, or the input itself outside a checkout. Selecting only an
  absolute or `..` path to a `vendor/` folder outside a checkout therefore
  counts its code as authored. When inputs overlap, a live scan keeps
  folders under the outermost input, even if a nested path contains `..`
  or starts another checkout. If the same folder is named by both an
  absolute path and an ordinary relative path, live classification uses
  the relative name.
  Saved exports do not record the checkout, so each absolute or `..` input
  is its own root. Export the whole project to keep the names of its
  top-level folders. A live scan distinguishes absolute and relative paths
  even when their displayed labels share a prefix. Test density, context
  selection and handoff use that distinction too, before any redaction.
  When a saved row could belong to either root, analysis warns you.
  Test density uses those rows' saved labels, and analysis omits the
  effort estimate. The CLI refuses to write a report over a possible
  local source even when the label is ambiguous. If a relative input
  contains `..` and cannot be matched inside the replay directory, use
  a fresh output directory to avoid replacing a file of the same name.
  Analyze the original paths or export them separately.
  Replay treats a saved input such as `D:/build/app` as a Windows
  path. If `D:` is a literal directory on Unix, analyze the live path
  to keep the folder names above `app` in the classification.
  An effort estimate needs the original file names and scan roots. A
  redacted export, a stripped prefix, or missing or repeated export
  metadata leaves those names uncertain. Analysis reports a warning,
  marks the result partial and omits the estimate. A gate on vendored
  lines then sees a missing field. Use the source paths or a fresh
  unredacted export with metadata to check a policy that requires it.
  On replay, only matched local files with original relative names can
  supply generated-file markers. A disjoint absolute or `..` input does
  not block a relative file's marker. If a filter removed a parent row,
  its embedded languages can still use the file's marker. They share one
  slot in the marker file limit and stay out of parent-only reports.
  With live paths or a standalone export, the CLI reads `.gitattributes` in
  its working directory. With a run directory or its `receipt.json`, the
  CLI uses the run directory. When several live inputs name the same
  folder or file, patterns match its physical name relative to the rules
  directory, or its scan name outside that directory. A single alias and
  a saved export keep their original spelling.
  Library and FFI scans use the first input directory, or the parent of
  the first input file. They do not search parent directories for more rules.
- A low-entropy sample shortened by the remaining `--max-bytes` budget
  is inconclusive. A complete short file can still appear in the findings,
  as can a sample limited only by `--max-file-bytes`.
- The entropy sample must fit both the receipt's 32-bit unsigned byte count
  and a single buffer on the host. A large limit is valid for a small file.
  If a sample exceeds either bound, the analysis receipt reports partial
  status with a warning and omits the entire entropy report, including
  earlier findings. Reduce `--max-file-bytes` or `--max-bytes` and retry.

**Examples**:
```bash
# Basic derived analysis in Markdown
tokmd analyze --preset receipt --format md

# Check context window fit
tokmd analyze --preset receipt --window 128000 --format md

# Deep analysis (git + content + assets) to files
tokmd analyze --preset deep --format json --output-dir .runs/analysis

# Analyze a previous run
tokmd analyze .runs/baseline --preset health

# Produce scoped Bun UB review-bot evidence
tokmd analyze src/runtime/api --preset bun-ub --effort-base-ref BASE --effort-head-ref HEAD --format md --no-progress
```

### `tokmd baseline`

Generates a complexity baseline for tracking trends over time. The baseline captures current project metrics that can be compared against future runs.

<!-- HELP: baseline -->
```text
Generate a complexity baseline for trend tracking

Usage: tokmd baseline [OPTIONS] [PATH]

Arguments:
  [PATH]
          Target path to analyze

          [default: .]

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --output <OUTPUT>
          Output path for baseline file

          [default: .tokmd/baseline.json]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --determinism
          Include determinism baseline (hash build artifacts)

  -f, --force
          Force overwrite existing baseline

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd baseline
  tokmd baseline crates --output .tokmd/baseline.json --force
```
<!-- /HELP: baseline -->

**Examples**:
```bash
# Generate baseline for current project
tokmd baseline

# Generate baseline with determinism tracking
tokmd baseline --determinism

# Overwrite existing baseline
tokmd baseline --force

# Generate baseline for specific path
tokmd baseline ./src --output baselines/src-baseline.json
```

### `tokmd badge`

Renders a simple SVG badge for a metric.

<!-- HELP: badge -->
```text
Render a simple SVG badge for a metric

Usage: tokmd badge [OPTIONS] --metric <METRIC> [INPUT]...

Arguments:
  [INPUT]...
          Inputs to analyze (run dir, receipt.json, export.jsonl, or paths)

          [default: .]

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --metric <METRIC>
          Metric to render

          [possible values: lines, tokens, bytes, doc, blank, hotspot]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --preset <PRESET>
          Optional analysis preset to use for the badge

          Possible values:
          - receipt:      Core metrics, duplicates, Git history, complexity and API surface.
          - estimate:     Effort in person-months, schedule and staffing.
          - bun-ub:       Manual-candidate UB review packet analysis.
          - health:       TODO density and code complexity.
          - risk:         Git hotspots, coupling, freshness and code complexity.
          - supply:       Supply-chain assets, dependency locks, and dependency manifests.
          - architecture: Import graph and architecture-oriented relationships.
          - topics:       Semantic topic clouds and repository themes.
          - security:     License radar and entropy-oriented security profiling.
          - identity:     Repository archetype and organizational identity signals.
          - git:          Predictive churn and advanced git history metrics.
          - deep:         Broad content, structure and Git analysis.
          - fun:          Eco-label and novelty-oriented outputs.

      --git
          Force-enable git-based metrics

      --hidden
          Count hidden files and directories

      --no-git
          Disable git-based metrics

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --max-commits <MAX_COMMITS>
          Limit how many commits are scanned for git metrics

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --max-commit-files <MAX_COMMIT_FILES>
          Limit files per commit when scanning git history

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --output <OUTPUT>
          Output file for the badge (defaults to stdout)

          [alias: --out]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd badge --metric lines
  tokmd badge --metric hotspot --preset risk --output badge.svg
```
<!-- /HELP: badge -->

**Example**:
```bash
# Token badge to a file
tokmd badge --metric tokens --output badge.svg

# Lines badge to stdout
tokmd badge --metric lines

# Documentation percentage badge
tokmd badge --metric doc --output docs-badge.svg
```

### `tokmd diff`

Compares two runs, receipts, or directories and shows the delta.

<!-- HELP: diff -->
```text
Compare two receipts or runs

Usage: tokmd diff [OPTIONS] [REF] [REF]...

Arguments:
  [REF] [REF]...
          Two refs/paths to compare (positional)

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --from <FROM>
          Base receipt/run or git ref to compare from

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --to <TO>
          Target receipt/run or git ref to compare to

      --format <FORMAT>
          Output format

          Possible values:
          - md:   Markdown table output
          - json: JSON receipt with envelope metadata

          [default: md]

      --hidden
          Count hidden files and directories

      --compact
          Compact output for narrow terminals (summary table only)

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --color <COLOR>
          Color policy for terminal output

          Possible values:
          - auto:   Enable color when stdout is a TTY and color env vars allow it
          - always: Always emit ANSI color
          - never:  Never emit ANSI color

          [default: auto]

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd diff --from main --to HEAD
  tokmd diff base.json current.json --format json
```
<!-- /HELP: diff -->

**Examples**:
```bash
# Compare two runs
tokmd diff .runs/baseline .runs/current

# Compare git refs (scans each)
tokmd diff main HEAD

# Compare a release tag to current HEAD
tokmd diff v1.0.0 HEAD

# Equivalent explicit form
tokmd diff --from v1.0.0 --to HEAD

# Compare a saved run to the current state
tokmd run --output-dir .runs/current
tokmd diff .runs/baseline .runs/current
```

An existing receipt takes precedence over a Git ref of the same name.
If `old.json` is absent and Git resolves that name to a commit, `tokmd diff`
compares the commit. Use `./old.json` to require a local receipt. A broken
link, unreadable entry or withdrawn bundle receipt reports an input error.

### `tokmd init`

Creates a default `.tokeignore` file in the current directory.

<!-- HELP: init -->
```text
Write a `.tokeignore` template to the target directory

Usage: tokmd init [OPTIONS]

Options:
      --dir <DIR>
          Target directory (defaults to ".")

          [default: .]

      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --force
          Overwrite an existing `.tokeignore`

      --hidden
          Count hidden files and directories

      --print
          Print the template to stdout instead of writing a file

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --template <TEMPLATE>
          Which template profile to use

          [default: default]
          [possible values: default, rust, node, mono, python, go, cpp]

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --non-interactive
          Skip interactive wizard and use defaults

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd init --template rust
  tokmd init --non-interactive --template node --force
```
<!-- /HELP: init -->

**Example**:
```bash
# Generate a .tokeignore template
tokmd init

# Generate a Rust-specific template
tokmd init --template rust

# Preview the template without writing
tokmd init --print

# Overwrite existing file
tokmd init --force

# Skip interactive wizard
tokmd init --non-interactive
```

**Interactive Mode**:

When run in a TTY without `--print` or `--non-interactive`, `tokmd init` launches an interactive wizard that:
1. Detects your project type (Rust, Node, Python, Go, C++, Monorepo)
2. Suggests appropriate module roots
3. Configures module depth and context budget
4. Optionally creates both `.tokeignore` and `tokmd.toml`

### `tokmd context`

Packs files into an LLM context window within a token budget. Intelligently selects files to maximize value while staying under the budget.

> **Note**: `--rank-by churn` and `--rank-by hotspot` require git history. If no git data is available, they fall back to ranking by `code` lines with a warning.

<!-- HELP: context -->
```text
Pack files into an LLM context window within a token budget

Usage: tokmd context [OPTIONS] [PATH]...

Arguments:
  [PATH]...
          Paths to scan (directories, files, or globs). Defaults to "."

Options:
      --budget <BUDGET>
          Token budget with optional k/m/g suffix, or 'unlimited' (e.g., "128k", "1m", "1g", "unlimited")

          [default: 128k]

      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --strategy <STRATEGY>
          Packing strategy

          Possible values:
          - greedy: Select files by value until budget is exhausted
          - spread: Round-robin across modules/languages for coverage, then greedy fill

          [default: greedy]

      --hidden
          Count hidden files and directories

      --rank-by <RANK_BY>
          Metric to rank files by

          Possible values:
          - code:    Rank by lines of code
          - tokens:  Rank by token count
          - churn:   Rank by git churn (requires git feature)
          - hotspot: Rank by hotspot score (requires git feature)

          [default: code]

      --mode <OUTPUT_MODE>
          Output mode

          Possible values:
          - list:   Print list of selected files with stats
          - bundle: Concatenate file contents into a single bundle
          - json:   Output JSON receipt with selection details

          [default: list]

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --compress
          Strip blank lines from bundle output

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-smart-exclude
          Disable smart exclusion of lockfiles, minified files, and generated artifacts

      --module-roots <MODULE_ROOTS>
          Module roots (see `tokmd module`)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --module-depth <MODULE_DEPTH>
          Module depth (see `tokmd module`)

          [alias: --depth]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --git
          Enable git-based ranking (required for churn/hotspot)

      --no-git
          Disable git-based ranking

      --no-progress
          Disable progress spinners

      --max-commits <MAX_COMMITS>
          Maximum commits to scan for git metrics

          [default: 1000]

      --max-commit-files <MAX_COMMIT_FILES>
          Maximum files per commit to process

          [default: 100]

      --output <PATH>
          Write output to file instead of stdout

          [alias: --out]

      --force
          Overwrite existing output file

      --output-dir <DIR>
          Write bundle to directory with manifest (for large outputs)

          [alias: --bundle-dir]

      --max-output-bytes <MAX_OUTPUT_BYTES>
          Warn if output exceeds N bytes (default: 10MB, 0=disable)

          [default: 10485760]

      --log <PATH>
          Append JSONL record to log file (metadata only, not content)

      --max-file-pct <MAX_FILE_PCT>
          Maximum fraction of a finite token budget per file (greater than 0 and at most 1)

          [default: 0.15]

      --max-file-tokens <MAX_FILE_TOKENS>
          Per-file token limit (default 16000). The smaller of this limit and the --max-file-pct share applies. --budget unlimited ignores both limits

      --require-git-scores
          Error if git scores are unavailable when using churn/hotspot ranking

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd context --budget 128k --mode bundle --output context.txt
  tokmd context crates/tokmd xtask --strategy spread --budget 200k
```
<!-- /HELP: context -->

**Examples**:
```bash
# List files that fit in 128k tokens
tokmd context --budget 128k

# Create a bundle ready to paste into Claude
tokmd context --budget 128k --mode bundle --output context.txt

# Spread coverage across modules instead of taking largest files
tokmd context --budget 200k --strategy spread

# Compressed bundle (no blank lines)
tokmd context --budget 100k --mode bundle --compress --output bundle.txt

# JSON receipt for programmatic use
tokmd context --budget 128k --mode json --output selection.json

# Bundle to directory for large outputs
tokmd context --budget 200k --bundle-dir ./ctx-bundle

# Track context runs over time
tokmd context --budget 128k --log runs.jsonl
```

### `tokmd handoff`

Creates a handoff bundle for LLM review and automation. Each generation
contains `manifest.json`, `map.jsonl`, `intelligence.json`, `code.txt` and
`work-order.md`. Linked evidence can add `review-links.json`,
`proof-links.json` and `evidence-packet-links.json`. Use the manifest to
identify which files belong to this generation.

<!-- HELP: handoff -->
```text
Bundle codebase for LLM handoff

Usage: tokmd handoff [OPTIONS] [PATH]...

Arguments:
  [PATH]...
          Paths to scan (directories, files, or globs). Defaults to "."

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --output-dir <OUT_DIR>
          Output directory for handoff artifacts. `--out-dir` is a compatibility alias

          [default: .handoff]
          [alias: --out-dir]

      --budget <BUDGET>
          Token budget with optional k/m/g suffix, or 'unlimited' (e.g., "128k", "1m", "1g", "unlimited")

          [default: 128k]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --hidden
          Count hidden files and directories

      --strategy <STRATEGY>
          Packing strategy for code bundle

          Possible values:
          - greedy: Select files by value until budget is exhausted
          - spread: Round-robin across modules/languages for coverage, then greedy fill

          [default: greedy]

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --rank-by <RANK_BY>
          Metric to rank files by for packing

          Possible values:
          - code:    Rank by lines of code
          - tokens:  Rank by token count
          - churn:   Rank by git churn (requires git feature)
          - hotspot: Rank by hotspot score (requires git feature)

          [default: hotspot]

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --preset <PRESET>
          Intelligence preset level

          Possible values:
          - minimal:  Minimal: tree + map only
          - standard: Standard: + complexity, derived
          - risk:     Risk: + hotspots, coupling (default)
          - deep:     Deep: everything

          [default: risk]

      --module-roots <MODULE_ROOTS>
          Module roots (see `tokmd module`)

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --module-depth <MODULE_DEPTH>
          Module depth (see `tokmd module`)

          [alias: --depth]

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --force
          Overwrite existing output directory

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --compress
          Strip blank lines from code bundle

      --no-progress
          Disable progress spinners

      --no-smart-exclude
          Disable smart exclusion of lockfiles, minified files, and generated artifacts

      --no-git
          Disable git-based features

      --max-commits <MAX_COMMITS>
          Maximum commits to scan for git metrics

          [default: 1000]

      --max-commit-files <MAX_COMMIT_FILES>
          Maximum files per commit to process

          [default: 100]

      --max-file-pct <MAX_FILE_PCT>
          Maximum fraction of a finite token budget per file (greater than 0 and at most 1)

          [default: 0.15]

      --max-file-tokens <MAX_FILE_TOKENS>
          Per-file token limit (default 16000). The smaller of this limit and the --max-file-pct share applies. --budget unlimited ignores both limits

      --review-packet-dir <REVIEW_PACKET_DIR>
          Link an existing cockpit review packet directory from the handoff bundle.

          If this packet contains proof/proof-pack-route.json and --proof-route is absent, handoff links that packet-local route as proof-route evidence.

      --review-packet-check <REVIEW_PACKET_CHECK>
          Link an existing review-packet verifier receipt from the handoff bundle

      --affected <AFFECTED>
          Link an existing affected-proof report from the handoff bundle

      --proof-plan <PROOF_PLAN>
          Link an existing proof-plan report from the handoff bundle

      --proof-route <PROOF_ROUTE>
          Link an existing proof-pack route receipt from the handoff bundle

      --evidence-packet <PATH>
          Link an existing tokmd evidence packet manifest from the handoff bundle

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd handoff crates/tokmd xtask --output-dir .handoff --budget 128k
  tokmd handoff . --review-packet-dir .tokmd/review --proof-route target/ci/proof-pack-route.json --proof-plan target/proof/proof-plan.json
  tokmd handoff --no-git
```
<!-- /HELP: handoff -->

**Examples**:
```bash
# Default handoff bundle to .handoff/
tokmd handoff

# Custom output directory
tokmd handoff --out-dir ./artifacts/handoff

# Control token budget and strategy
tokmd handoff --budget 128k --strategy spread

# Disable git enrichment
tokmd handoff --no-git
```

### `tokmd check-ignore`

Explains why files are being ignored. Useful for troubleshooting when files unexpectedly appear or disappear from scans.

<!-- HELP: check-ignore -->
```text
Check why a file is being ignored (for troubleshooting)

Usage: tokmd check-ignore [OPTIONS] <PATH>...

Arguments:
  <PATH>...
          File path(s) to check

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

  -v, --verbose
          Show verbose output with rule sources

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')
```
<!-- /HELP: check-ignore -->

**Exit codes**:
- `0` means all paths are ignored.
- `1` means a path is visible or a runtime error occurred. Check stderr for access and output errors.
- `2` indicates invalid usage.

> **Note**: Tracked files are not considered ignored by gitignore rules. If a file is already tracked by git, `.gitignore` patterns do not apply to it. Use `-v` to see if a file is tracked.

**Examples**:
```bash
# Check if a file is ignored
tokmd check-ignore target/debug/myapp

# Check multiple files
tokmd check-ignore src/main.rs target/release/myapp

# Verbose output showing rule sources
tokmd check-ignore -v node_modules/lodash/index.js
```

### `tokmd tools`

Outputs the CLI schema as JSON for AI agent tool use. This enables LLMs and AI agents to understand and invoke tokmd commands programmatically.

<!-- HELP: tools -->
```text
Output CLI schema as JSON for AI agents

Usage: tokmd tools [OPTIONS]

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --format <FORMAT>
          Output format for the tool schema

          Possible values:
          - openai:     OpenAI function calling format
          - anthropic:  Anthropic tool use format
          - jsonschema: JSON Schema Draft 7 format
          - clap:       Raw clap structure dump

          [default: jsonschema]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --pretty
          Pretty-print JSON output

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd tools --format openai --pretty
  tokmd tools --format anthropic
```
<!-- /HELP: tools -->

**Formats**:

| Format | Description |
| :--- | :--- |
| `jsonschema` | JSON Schema Draft 7 with tool definitions |
| `openai` | OpenAI function calling format (`{"functions": [...]}`) |
| `anthropic` | Anthropic tool use format (`{"tools": [...]}` with `input_schema`) |
| `clap` | Raw internal schema structure |

For [tool schema v3](SCHEMA.md#tool-schema-tool_schema_version), pass JSON
booleans for flags and arrays of strings for repeated path arguments.
A single path such as `output_dir` still takes a string. For example,
the `analyze` request `{"inputs":["src"],"no_git":true}` maps to
`tokmd analyze --no-git src`. The CLI validates the combination of
arguments. Use `tokmd tools --format jsonschema` to check the contract
version before generating bindings for a provider; clients pinned to v1
or v2 should regenerate bindings when `schema_version` moves to `3`.

For the v3 `packet` tool, map `command` to a subcommand and `paths` to
positional inputs. For example, `{"command":"generate","base":"main","out":"review","paths":["src"]}`
maps to `tokmd packet generate --base main --output-dir review src`.
Packet generation requires a build with the `analysis` and `git` features,
Git on your path and refs that resolve in the repository. Check `status`
and `warnings` in `review/manifest.json` for partial results.

**Examples**:
```bash
# Generate OpenAI-compatible function schema
tokmd tools --format openai --pretty

# Generate Anthropic tool use schema
tokmd tools --format anthropic > tools.json

# Generate JSON Schema for documentation
tokmd tools --format jsonschema --pretty > schema.json
```

### `tokmd cockpit`

Generates comprehensive PR metrics for code review automation. This command analyzes changes between two git refs and produces a structured report with evidence gates for CI integration.

<!-- HELP: cockpit -->
```text
Generate PR cockpit metrics for code review

Usage: tokmd cockpit [OPTIONS]

Options:
      --base <BASE>
          Base reference to compare from (default: main)

          [default: main]

      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --head <HEAD>
          Head reference to compare to (default: HEAD)

          [default: HEAD]

      --format <FORMAT>
          Output format

          Possible values:
          - json:     JSON output with full metrics
          - md:       Markdown output for human readability
          - comment:  Compact PR comment markdown
          - sections: Section-based output for PR template filling

          [default: json]

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --output <PATH>
          Output file (stdout if omitted)

      --artifacts-dir <DIR>
          Write cockpit artifacts (`cockpit.json`, `report.json`, `comment.md`) to directory

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --review-packet-dir <DIR>
          Write review packet artifacts (`manifest.json`, `cockpit.json`, `evidence.json`, `review-map.json`, `review-map.md`, `comment.md`) to directory

      --baseline <PATH>
          Path to baseline receipt for trend comparison.

          When provided, cockpit will compute delta metrics showing how the current state compares to the baseline.

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --proof-run-summary <PATH>
          Import required proof-run summary evidence into review packets

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --proof-observation <PATH>
          Import proof-run observation evidence into review packets

      --executor-observation <PATH>
          Import proof-executor observation evidence into review packets

      --no-progress
          Disable progress spinners

      --coverage-receipt <PATH>
          Import coverage receipt evidence into review packets

      --proof-route <PATH>
          Import proof-pack route evidence into review packets

      --doc-artifacts-check <PATH>
          Import doc-artifacts checker receipt evidence into review packets

      --diff-range <DIFF_RANGE>
          Diff range syntax: two-dot (default) or three-dot

          Possible values:
          - two-dot:   Two-dot syntax (A..B) - direct diff between commits
          - three-dot: Three-dot syntax (A...B) - diff from merge-base

          [default: two-dot]

      --sensor-mode
          Run in sensor mode for CI integration.

          When enabled: - Writes only sensor.report.v1 envelope to artifacts_dir/report.json - Exits 0 if receipt written successfully (verdict in envelope instead of exit code)

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd cockpit --base origin/main --head HEAD --format comment
  tokmd cockpit --base origin/main --head HEAD --review-packet-dir .tokmd/review
```
<!-- /HELP: cockpit -->

**Usage**: `tokmd cockpit [OPTIONS]`

| Option | Description | Default |
| :--- | :--- | :--- |
| `--base <REF>` | Base reference to compare from (e.g., `main`, commit SHA). | `main` |
| `--exclude <PATTERN>` | Exclude pattern(s) using gitignore syntax. | `(none)` |
| `--head <REF>` | Head reference to compare to (e.g., `HEAD`, branch name). | `HEAD` |
| `--format <FORMAT>` | Output format: `json`, `md`, `sections`. | `json` |
| `--output <PATH>` | Write output to file instead of stdout. | `(stdout)` |
| `--artifacts-dir <DIR>` | In standard cockpit mode, write `cockpit.json`, `report.json`, and `comment.md` to a directory. | `(none)` |
| `--review-packet-dir <DIR>` | Write review packet artifacts (`manifest.json`, `cockpit.json`, `evidence.json`, `review-map.json`, `review-map.md`, `comment.md`) to a directory. | `(none)` |
| `--baseline <PATH>` | Path to baseline receipt for trend comparison. | `(none)` |
| `--proof-run-summary <PATH>` | Import required proof-run summary evidence into review packets. | `(none)` |
| `--proof-observation <PATH>` | Import proof-run observation evidence into review packets. | `(none)` |
| `--executor-observation <PATH>` | Import proof-executor observation evidence into review packets. | `(none)` |
| `--coverage-receipt <PATH>` | Import coverage receipt evidence into review packets. | `(none)` |
| `--proof-route <PATH>` | Import proof-pack route evidence into review packets. | `(none)` |
| `--doc-artifacts-check <PATH>` | Import doc-artifacts checker receipt evidence into review packets. | `(none)` |
| `--diff-range <MODE>` | Diff range syntax: `two-dot` or `three-dot`. | `two-dot` |
| `--sensor-mode` | Run in sensor mode for CI integration (see below). | `false` |
| `--no-progress` | Disable progress spinners. | `false` |
| `--profile <PROFILE>` | Configuration profile to use. | `(none)` |
| `--show-config` | Print resolved config sources and values, then exit. | `false` |

**Output Formats**:

| Format | Description |
| :--- | :--- |
| `json` | Full metrics receipt with all sections (best for CI parsing) |
| `md` | Human-readable Markdown summary |
| `sections` | Section-based output for PR template filling |

**Receipt Sections**:

| Section | Contents |
| :--- | :--- |
| `change_surface` | Files added/modified/deleted, lines added/removed |
| `composition` | Production vs test vs config code breakdown |
| `code_health` | Complexity, doc coverage, test coverage metrics |
| `risk` | Hotspot analysis, coupling, freshness indicators |
| `contracts` | API/schema changes detected |
| `evidence` | Hard gates with pass/fail/skipped/pending status |
| `review_plan` | Prioritized file list for review |

**Evidence Gates**:

| Gate | Description |
| :--- | :--- |
| `mutation` | Mutation testing results (always present) |
| `diff_coverage` | Test coverage of changed lines (optional) |
| `contracts` | Contract/API compatibility check (optional) |
| `supply_chain` | Dependency change analysis (optional) |
| `determinism` | Output reproducibility check (optional) |

**Gate Statuses**: `pass`, `fail`, `skipped` (no relevant changes), `pending` (results unavailable)

> **Note**: Requires the `git` feature. If git is not available or you're not in a git repository, the command will fail with an error.

> **Diff Syntax**: The cockpit command uses two-dot diff syntax (`A..B`) internally for accurate line counts when comparing refs. This provides direct comparison between the base and head, which is appropriate for comparing tags, releases, or explicit refs.

**Examples**:
```bash
# Generate JSON metrics for current PR
tokmd cockpit

# Compare specific refs with Markdown output
tokmd cockpit --base origin/main --head feature-branch --format md

# Generate sections for PR template
tokmd cockpit --format sections --output pr-metrics.txt

# Write canonical cockpit artifacts
tokmd cockpit --artifacts-dir artifacts/tokmd

# Custom base ref for release branches
tokmd cockpit --base release/v1.2 --head HEAD

# Sensor mode: emit only the sensor.report.v1 envelope for CI ingestion
tokmd cockpit --sensor-mode --artifacts-dir artifacts/tokmd
```

### `tokmd sensor`

Runs tokmd as a conforming sensor, producing a `sensor.report.v1` envelope backed by cockpit computation. It always writes the canonical JSON envelope to `--output`, and stdout follows `--format` (`json` echoes the envelope, `md` prints a markdown summary).

<!-- HELP: sensor -->
```text
Run as a conforming sensor, producing a SensorReport

Usage: tokmd sensor [OPTIONS]

Options:
      --base <BASE>
          Base reference to compare from (default: main)

          [default: main]

      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --head <HEAD>
          Head reference to compare to (default: HEAD)

          [default: HEAD]

      --hidden
          Count hidden files and directories

      --output <PATH>
          Output file for the sensor report

          [default: artifacts/tokmd/report.json]

      --format <FORMAT>
          Output format

          Possible values:
          - json: JSON sensor report
          - md:   Markdown summary

          [default: json]

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd sensor --base main --head HEAD
  tokmd sensor --format md --output report.md
```
<!-- /HELP: sensor -->

**Usage**: `tokmd sensor [OPTIONS]`

| Option | Description | Default |
| :--- | :--- | :--- |
| `--base <REF>` | Base reference to compare from. | `main` |
| `--head <REF>` | Head reference to compare to. | `HEAD` |
| `--output <PATH>` | Output file for the sensor report. | `artifacts/tokmd/report.json` |
| `--format <FMT>` | Output format: `json`, `md`. | `json` |

**Output**:

The sensor command produces a `sensor.report.v1` JSON envelope containing:
- **verdict**: Overall pass/fail/warn mapped from cockpit evidence gates
- **findings**: Risk hotspots, bus factor warnings, and contract change signals
- **gates**: Evidence gate results from the cockpit computation
- **data.summary_metrics**: Slim change, health, and risk summary for quick routing
- **artifacts[id=cockpit]**: Full cockpit receipt sidecar at `extras/cockpit_receipt.json`

The JSON envelope is always written to `--output`. Stdout follows `--format`: `json` echoes the envelope, while `md` prints a markdown summary.

> **Note**: Requires the `git` feature and a git repository. Uses two-dot diff syntax for accurate line counts.

**Examples**:
```bash
# Generate sensor report with defaults
tokmd sensor

# Custom refs and output path
tokmd sensor --base origin/main --head feature-branch --output ci/report.json

# Markdown summary to stdout, JSON to file
tokmd sensor --format md
```

### `tokmd syntax`

Emits advisory Tree-sitter syntax receipts for explicitly scoped files or
directories. Included in default `tokmd` builds (`ast` feature). Does not change
default `analyze`, `cockpit`, `context`, or `handoff` behavior.

<!-- HELP: syntax -->
```text
Emit feature-gated Tree-sitter syntax receipts

Usage: tokmd syntax [OPTIONS] <PATH>...

Arguments:
  <PATH>...
          Paths to parse into advisory syntax receipts

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --max-bytes <MAX_BYTES>
          Maximum bytes per file before syntax parsing is skipped

          [default: 1048576]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --include-generated-vendor
          Include generated and vendor paths instead of recording policy skips

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd syntax src/runtime/api
  tokmd syntax --max-bytes 262144 src/runtime/api src/bun.js/bindings
```
<!-- /HELP: syntax -->

**Usage**: `tokmd syntax [OPTIONS] <PATH>...`

Use `tokmd syntax` when a review workflow needs syntax-backed receipt evidence
over a named path scope. The packet schema is `tokmd.syntax_receipts.v1`; each
file receipt uses `tokmd.syntax_receipt.v1` and records parse status,
degradation, advisory review signals, and non-claims.

**Examples**:
```bash
tokmd syntax src/runtime/api

tokmd syntax --max-bytes 262144 src/runtime/api src/bun.js/bindings
```

### `tokmd evidence-packet`

Writes a scoped evidence packet manifest over existing sensor artifacts.

<!-- HELP: evidence-packet -->
```text
Write a scoped evidence packet manifest

Usage: tokmd evidence-packet [OPTIONS] <PATH>...

Arguments:
  <PATH>...
          Changed paths or scoped review inputs used to generate the packet

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --preset <PRESET>
          Analysis preset used to generate analyze.md and analyze.json

          Possible values:
          - receipt:      Core metrics, duplicates, Git history, complexity and API surface.
          - estimate:     Effort in person-months, schedule and staffing.
          - bun-ub:       Manual-candidate UB review packet analysis.
          - health:       TODO density and code complexity.
          - risk:         Git hotspots, coupling, freshness and code complexity.
          - supply:       Supply-chain assets, dependency locks, and dependency manifests.
          - architecture: Import graph and architecture-oriented relationships.
          - topics:       Semantic topic clouds and repository themes.
          - security:     License radar and entropy-oriented security profiling.
          - identity:     Repository archetype and organizational identity signals.
          - git:          Predictive churn and advanced git history metrics.
          - deep:         Broad content, structure and Git analysis.
          - fun:          Eco-label and novelty-oriented outputs.

          [default: bun-ub]

      --base <BASE>
          Base reference used by analyze artifacts

          [default: origin/main]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --head <HEAD>
          Head reference used by analyze artifacts

          [default: HEAD]

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --output <PATH>
          Output path for the evidence packet manifest

          [default: sensors/tokmd/manifest.json]

      --analyze-md <PATH>
          Path to the Markdown analysis artifact

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --analyze-json <PATH>
          Path to the JSON analysis artifact

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --context-md <PATH>
          Path to the context Markdown artifact

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --syntax-json <PATH>
          Path to the optional syntax JSON artifact

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --context-budget <CONTEXT_BUDGET>
          Context budget used for the context artifact reproduction command

          [default: 64000]

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd evidence-packet --base origin/main --head HEAD src/runtime/api
  tokmd evidence-packet --output sensors/tokmd/manifest.json --preset bun-ub src/runtime/api/MarkdownObject.rs
```
<!-- /HELP: evidence-packet -->

**Usage**: `tokmd evidence-packet [OPTIONS] <PATH>...`

Run this after producing `sensors/tokmd/analyze.md`,
`sensors/tokmd/analyze.json`, and `sensors/tokmd/context.md`. The command
writes `sensors/tokmd/manifest.json` by default, validates the artifact paths,
checks `analyze.json` preset/path/status coherence, preserves analysis
warnings, records optional `syntax_json` when `sensors/tokmd/syntax.json`
exists or `--syntax-json` is supplied, surfaces syntax `review_signals` as
optional advisory `review_priority` items, and exits nonzero for failed
packets while leaving the manifest on disk for inspection.

**Examples**:
```bash
tokmd evidence-packet --base origin/main --head HEAD src/runtime/api

tokmd evidence-packet \
  --preset bun-ub \
  --base "$BASE" \
  --head "$HEAD" \
  "$@"
```

### `tokmd packet`

Thin orchestrator that generates a complete `sensors/tokmd/` evidence packet
over the existing receipt commands.

<!-- HELP: packet -->
```text
Generate evidence packets over the existing receipt commands

Usage: tokmd packet [OPTIONS] <COMMAND>

Commands:
  generate  Generate a complete evidence packet over the existing receipts
  help      Print this message or the help of the given subcommand(s)

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')
```
<!-- /HELP: packet -->

**Usage**: `tokmd packet generate [OPTIONS] <PATH>...`

`tokmd packet generate` coordinates `analyze`, `context`, `syntax`, and
`evidence-packet` so one command produces `analyze.md`, `analyze.json`,
`context.md`, optional `syntax.json`, and `manifest.json` under `--out`
(default `sensors/tokmd`). It runs a single analysis pass rendered to both the
JSON and Markdown artifacts, keeps the same `--base`/`--head` refs and path
scope across every artifact, and applies the evidence packet `complete` /
`partial` / `failed` status rules. Optional syntax evidence is best-effort:
when it cannot be produced the packet degrades to `partial`. Unresolved refs
fail the command before artifacts are written.

**Examples**:
```bash
tokmd packet generate --base origin/main --head HEAD src/runtime/api

tokmd packet generate \
  --preset bun-ub \
  --base origin/main \
  --head HEAD \
  --out sensors/tokmd \
  --no-syntax \
  src/runtime/api src/bun.js/bindings
```

See [PR evidence packet workflows](packet-workflows.md) for the full workflow
support model.

### `tokmd render`

Render audience-specific Markdown from cross-tool packet bundles (for example
unsafe-review `tokmd-packets.json` exports). Formatting only: preserves producer
`non_claims` and emits explicit limitations for absent inputs.

<!-- HELP: render -->
```text
Render audience-specific Markdown from cross-tool packet bundles

Usage: tokmd render [OPTIONS] --from-packets <DIR> --preset <PRESET>

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --from-packets <DIR>
          Packet bundle directory containing `tokmd-packets.json`

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --preset <PRESET>
          Audience-specific packet preset to render

          [possible values: bun-ub-handoff, bun-ub-pr-body, bun-ub-ledger-note, bun-ub-review-map, bun-ub-next-pick]

      --hidden
          Count hidden files and directories

  -o, --output <PATH>
          Optional output file. Prints to stdout when omitted

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd render --from-packets ./bundle --preset bun-ub-handoff
  tokmd render --from-packets ./bundle --preset bun-ub-pr-body --output handoff.md
```
<!-- /HELP: render -->

**Usage**: `tokmd render --from-packets <DIR> --preset <PRESET>`

Reads `tokmd-packets.json` from the bundle directory, validates
`tokmd.packets/v1`, and renders Markdown for one Bun UB audience preset.
Missing `preset_inputs` or sections produce explicit `## Limitations` notes;
`non_claims` are reproduced verbatim.

**Examples**:
```bash
tokmd render --from-packets ./bundle --preset bun-ub-handoff

tokmd render \
  --from-packets ./bundle \
  --preset bun-ub-pr-body \
  --output pr-body.md
```

See [packet preset renderer spec](specs/tokmd-packets-render.md).

### `tokmd gate`

Evaluates policy rules against analysis receipts for CI gating. Use this to enforce code quality standards in your pipeline.

<!-- HELP: gate -->
```text
Evaluate policy rules against analysis receipts

Usage: tokmd gate [OPTIONS] [INPUT]

Arguments:
  [INPUT]
          Input analysis receipt or path to scan

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --policy <POLICY>
          Path to policy file (TOML format)

      --baseline <PATH>
          Path to baseline receipt for ratchet comparison.

          When provided, gate will evaluate ratchet rules comparing current metrics against the baseline values.

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --hidden
          Count hidden files and directories

      --ratchet-config <PATH>
          Path to ratchet config file (TOML format).

          Defines rules for comparing current metrics against baseline. Can also be specified inline in tokmd.toml under [[gate.ratchet]].

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --preset <PRESET>
          Analysis preset (for compute-then-gate mode)

          Possible values:
          - receipt:      Core metrics, duplicates, Git history, complexity and API surface.
          - estimate:     Effort in person-months, schedule and staffing.
          - bun-ub:       Manual-candidate UB review packet analysis.
          - health:       TODO density and code complexity.
          - risk:         Git hotspots, coupling, freshness and code complexity.
          - supply:       Supply-chain assets, dependency locks, and dependency manifests.
          - architecture: Import graph and architecture-oriented relationships.
          - topics:       Semantic topic clouds and repository themes.
          - security:     License radar and entropy-oriented security profiling.
          - identity:     Repository archetype and organizational identity signals.
          - git:          Predictive churn and advanced git history metrics.
          - deep:         Broad content, structure and Git analysis.
          - fun:          Eco-label and novelty-oriented outputs.

      --format <FORMAT>
          Output format

          Possible values:
          - text: Human-readable text output
          - json: JSON output

          [default: text]

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --fail-fast
          Stop each rule set after its first error

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')

Examples:
  tokmd gate analysis.json --policy tokmd-gate.toml
  tokmd gate . --preset health --policy tokmd-gate.toml --format json
```
<!-- /HELP: gate -->

**Usage**: `tokmd gate [INPUT] [OPTIONS]`

`INPUT` is positional: pass either an analysis receipt or a path to scan. If omitted, `tokmd gate` scans `.`.

On Unix, an explicit receipt or `--baseline` can be a pipe.
`tokmd analyze . --format json | tokmd gate /dev/stdin --policy tokmd-gate.toml`
checks the analysis produced by the first command. If a parent process
supplies a socket as stdin, use `/dev/stdin` or `/dev/fd/0`. Linux also accepts
`/proc/self/fd/0`. A baseline selected through `tokmd.toml` must resolve to
a regular file.

For a rule on `/effort/size_basis/vendored_lines`, run
`tokmd gate src --preset estimate --policy tokmd-gate.toml`. Both
`estimate` and `bun-ub` request effort when computing an analysis.
If the field is missing, check the warnings from `tokmd analyze` with the
same input and preset. A saved analysis receipt keeps its original fields.

| Option | Description | Default |
| :--- | :--- | :--- |
| `--policy <PATH>` | Path to policy TOML file. | from config |
| `--ratchet-config <PATH>` | Path to ratchet config TOML file. | from config |
| `--baseline <PATH>` | Path to baseline JSON file for ratchet comparison. | from config |
| `--preset <PRESET>` | Analysis preset for compute-then-gate mode. | From config or the scan defaults below |
| `--format <FMT>` | Output format: `text`, `json`. | `text` |
| `--fail-fast` | Stop each rule set after its first error. | `false` |

When computing an analysis, `--preset` overrides `[gate].preset` in
`tokmd.toml`. Without either, the default is `health` with `--baseline` and
`receipt` otherwise. Setting only a baseline path in `tokmd.toml` leaves
the default at `receipt`. Use a preset listed by `tokmd gate --help`.
An invalid selected preset in the configuration exits 2 before gate JSON
is written.

These settings apply to scans, export JSONL and run directories. A saved
analysis `.json` file or an explicit Unix stream already supplies the
receipt. In that case the configured preset is ignored.

**Policy Sources** (in order of precedence):
1. `--policy <path>` CLI argument
2. `[gate].policy` path in `tokmd.toml`
3. `[[gate.rules]]` inline rules in `tokmd.toml`

**Ratchet Sources** (in order of precedence):
1. `--ratchet-config <path>` CLI argument
2. `[[gate.ratchet]]` inline rules in `tokmd.toml`

Relative `policy` and `baseline` paths under `[gate]` start at the directory
that contains the loaded `tokmd.toml`. Relative `--policy`, `--baseline` and
`--ratchet-config` paths start at the current directory.

**Stopping at the First Error**:
`fail_fast = true` stops a rule set after its first failed `error` rule. Later
rules in that set are not evaluated or reported. Set it where the rules live:
- at the top of a `--policy` or `--ratchet-config` file, for that file
- under `[gate]` in `tokmd.toml`, for inline `[[gate.rules]]` and `[[gate.ratchet]]`

Policy and ratchet rules are separate sets, so a stop in one does not skip the
other. Use `--fail-fast` to enable this behavior for both sets, even if a file
sets `fail_fast = false`. A warning alone does not stop either set.

**Pointer Rules**:
Ratchets use [JSON Pointer (RFC 6901)](https://datatracker.ietf.org/doc/html/rfc6901) to reference values in the baseline.
- `/` separates tokens.
- `~1` represents `/` in a token.
- `~0` represents `~` in a token.

**Pointer Discovery**:
To find valid pointers for your project, run this command against a baseline JSON:
```bash
# Show all scalar JSON Pointers in the baseline
jq -r 'paths(scalars) as $p | "/" + ($p | map(tostring) | join("/"))' baseline.json | sort
```

**Exit Codes**:
| Code | Meaning |
|------|---------|
| `0` | No error-level rule failed. Warnings alone allow success. |
| `1` | An error-level rule failed, or evaluation failed, for example while reading a receipt or baseline. |
| `2` | Invalid arguments, selected preset, policy or ratchet configuration. |

**Policy File Format** (`policy.toml`):
```toml
fail_fast = false
allow_missing = false

[[rules]]
name = "max_tokens"
pointer = "/derived/totals/tokens"
op = "lte"
value = 500000
level = "error"
message = "Codebase exceeds token budget"

[[rules]]
name = "min_doc_density"
pointer = "/derived/doc_density/total/ratio"
op = "gte"
value = 0.1
level = "warn"
message = "Documentation below 10%"

[[rules]]
name = "allowed_licenses"
pointer = "/license/effective"
op = "in"
values = ["MIT", "Apache-2.0", "BSD-3-Clause"]
level = "error"
```

**Ratchet Rules (Gradual Improvement)**:

Ratchet rules ensure metrics improve (or don't regress) over time by comparing against a baseline.

```toml
# In tokmd.toml or ratchet.toml
[[gate.ratchet]]
pointer = "/complexity/avg_cyclomatic"   # JSON pointer to metric in baseline
max_increase_pct = 0.0                   # No increase allowed (omit to skip the baseline comparison)
# max_increase_pct = 5.0                 # Allow 5% regression
max_value = 10.0                         # Absolute ceiling (fail if > 10 regardless of baseline)
level = "error"
description = "Average cyclomatic complexity"

[[gate.ratchet]]
pointer = "/complexity/avg_function_length"
max_increase_pct = 2.0
level = "warn"
description = "Average function length"
```

`max_increase_pct` has no default. A rule without it does not compare against
the baseline. Set `max_increase_pct`, `max_value` or both. In a
`--ratchet-config` file, `level` must be exactly `warn` or `error`.
Ratchet limits use floating point, so integers above 2^53 can round.

**Supported Operators**:
| Operator | Description |
|----------|-------------|
| `gt` | Greater than (>) |
| `gte` | Greater than or equal (>=) |
| `lt` | Less than (<) |
| `lte` | Less than or equal (<=) |
| `eq` | Equal (==) |
| `ne` | Not equal (!=) |
| `in` | Value is in list (use `values` array) |
| `contains` | String/array contains value |
| `exists` | JSON pointer exists |

**Examples**:
```bash
# Gate using rules from tokmd.toml (no --policy needed)
tokmd gate

# Gate an existing receipt with explicit policy
tokmd gate analysis.json --policy policy.toml

# Compute then gate with specific preset
tokmd gate --preset health --policy policy.toml

# Gate with JSON output for CI parsing
tokmd gate --format json --policy policy.toml

# Stop each rule set at its first error
tokmd gate --fail-fast --policy policy.toml
```

**Using inline rules in tokmd.toml**:
```toml
[gate]
preset = "receipt"
fail_fast = false

[[gate.rules]]
name = "max_tokens"
pointer = "/derived/totals/tokens"
op = "lte"
value = 500000
level = "error"
message = "Codebase exceeds token budget"

[[gate.rules]]
name = "has_docs"
pointer = "/derived/doc_density/total/ratio"
op = "gte"
value = 0.05
level = "warn"
```

### `tokmd completions`

Generates shell completions for various shells.

<!-- HELP: completions -->
```text
Generate shell completions

Usage: tokmd completions [OPTIONS] <SHELL>

Arguments:
  <SHELL>
          Shell to generate completions for

          [possible values: bash, elvish, fish, powershell, zsh]

Options:
      --exclude <PATTERN>
          Exclude pattern(s) using gitignore syntax. Repeatable.

          Examples: --exclude target --exclude "**/*.min.js"

          [alias: --ignore]

      --config <MODE>
          Whether to load scan config files (`tokei.toml` / `.tokeirc`). `tokmd.toml` is discovered separately; set `TOKMD_CONFIG` to override its path

          Possible values:
          - auto: Read scan config files (`tokei.toml` / `.tokeirc`) if present
          - none: Ignore scan config files (`tokei.toml` / `.tokeirc`)

          [default: auto]

      --hidden
          Count hidden files and directories

      --no-ignore
          Don't respect ignore files (.gitignore, .ignore, etc.).

          Implies --no-ignore-parent, --no-ignore-dot, and --no-ignore-vcs.

      --no-ignore-parent
          Don't respect ignore files in parent directories

      --no-ignore-dot
          Don't respect .ignore and .tokeignore files (including in parent directories)

      --no-ignore-vcs
          Don't respect VCS ignore files (.gitignore, .hgignore, etc.), including in parents

          [alias: --no-ignore-git]

      --treat-doc-strings-as-comments
          Treat doc strings as comments (language-dependent)

      --no-progress
          Disable progress spinners

      --profile <PROFILE>
          Configuration profile to use (e.g., "llm_safe", "ci")

          [alias: --view]

      --show-config
          Print the resolved configuration sources and values, then exit

  -h, --help
          Print help (see a summary with '-h')
```
<!-- /HELP: completions -->

**Examples**:
```bash
# Bash completions (add to ~/.bashrc)
tokmd completions bash >> ~/.bashrc

# Zsh completions (add to ~/.zshrc or fpath)
tokmd completions zsh > ~/.zfunc/_tokmd

# Fish completions
tokmd completions fish > ~/.config/fish/completions/tokmd.fish

# PowerShell completions
tokmd completions powershell >> $PROFILE
```

If writing or flushing stdout fails, completions exits with code `1` and reports
the I/O error on stderr. Repair the destination and rerun the same command.

---

## Exit Codes

### Standard Exit Codes

| Code | Meaning |
|------|---------|
| `0` | Success |
| `1` | General error (runtime failure, I/O error, non-existent path) |
| `2` | Invalid arguments / CLI parsing error |

> **Note**: As of v1.3.0, specifying a non-existent input path returns exit code 1 with an error message, rather than succeeding with empty output. This prevents silent failures in CI pipelines.

### Command-Specific Exit Codes

**`check-ignore`**:
| Code | Meaning |
|------|---------|
| `0` | File IS ignored (output shows the matching rule) |
| `1` | File is NOT ignored |

**`diff`**:
| Code | Meaning |
|------|---------|
| `0` | Comparison completed successfully |
| `1` | Error during comparison (invalid inputs, missing files) |

---

## Configuration File

`tokmd` supports a `tokmd.toml` configuration file for persistent settings.

This application config is separate from the top-level `--config <MODE>` flag. `--config` only controls scan-layer `tokei.toml` / `.tokeirc` loading; `tokmd.toml` discovery follows the precedence chain below.

### File Location Precedence

Configuration is loaded from the first file found (highest to lowest priority):

1. **Environment variable**: Path specified in `TOKMD_CONFIG`
2. **Current directory**: `./tokmd.toml`
3. **Parent directories**: Walking up from current directory to root
4. **User config**: `~/.config/tokmd/tokmd.toml` (Unix) or `%APPDATA%\tokmd\tokmd.toml` (Windows)

### Environment Variables

| Variable | Description |
|----------|-------------|
| `TOKMD_CONFIG` | Path to configuration file (overrides automatic discovery) |
| `TOKMD_PROFILE` | Default profile to use (equivalent to `--profile`) |

A blank value counts as unset. If `TOKMD_CONFIG` or the effective profile
selector (`--profile`, else `TOKMD_PROFILE`) contains a control character or is
not valid UTF-8, the command exits with code `2` before scanning.

### Full Configuration Schema

```toml
# =============================================================================
# Module Command Settings
# =============================================================================
[module]
# Root directories for module grouping
roots = ["crates", "packages", "src"]

# Depth for module grouping (default: 2)
depth = 2

# Children handling: "separate" or "parents-only" (default: "separate")
children = "separate"

# =============================================================================
# Export Command Settings
# =============================================================================
[export]
# Minimum lines of code to include (default: 0)
min_code = 10

# Maximum rows in output (default: 0 = unlimited)
max_rows = 500

# Redaction mode: "none", "paths", or "all" (default: "none")
# Also applies to `tokmd run`
redact = "none"

# Output format: "jsonl", "csv", "cyclonedx" (default: "jsonl")
format = "jsonl"

# Children handling: "separate" or "parents-only" (default: "separate")
children = "separate"

# =============================================================================
# Analyze Command Settings
# =============================================================================
[analyze]
# Analysis preset (default: "receipt")
preset = "receipt"

# Context window size for utilization analysis
window = 128000

# Output format (default: "md")
format = "md"

# Force git metrics on/off (default: auto-detect)
# git = true

# Resource limits for large repositories
max_files = 50000
max_bytes = 500000000
max_file_bytes = 5000000
max_commits = 1000
max_commit_files = 100

# Import graph granularity: "module" or "file" (default: "module")
granularity = "module"

# Effort-estimation settings for the estimate preset
effort_model = "cocomo81-basic"
effort_layer = "full"
# effort_base_ref = "main"
# effort_head_ref = "HEAD"
# effort_monte_carlo = true
# effort_mc_iterations = 10000
# effort_mc_seed = 42

# =============================================================================
# Context Command Settings
# =============================================================================
[context]
# Token budget with optional k/m suffix (default: "128k")
budget = "128k"

# Packing strategy: "greedy" or "spread" (default: "greedy")
strategy = "greedy"

# Ranking metric: "code", "tokens", "churn", "hotspot" (default: "code")
rank_by = "code"

# Output mode: "list", "bundle", "json" (default: "list")
output = "list"

# Strip blank lines in bundle output (default: false)
compress = false

# =============================================================================
# Badge Command Settings
# =============================================================================
[badge]
# Default metric for badges
metric = "lines"

# =============================================================================
# Gate Command Settings (CI Policy Enforcement)
# =============================================================================
[gate]
# Path to external policy file (alternative to inline rules)
# Relative paths start at the directory that contains this file.
# policy = "policy.toml"

# Path to the baseline receipt for ratchet rules
# baseline = ".tokmd/baseline.json"

# For scans, this overrides the default even when you pass --baseline.
preset = "receipt"

# Stop inline rules at the first failed error rule (default: false)
fail_fast = false

# Inline policy rules (alternative to external policy file)
[[gate.rules]]
name = "max_tokens"
pointer = "/derived/totals/tokens"
op = "lte"
value = 500000
level = "error"
message = "Codebase exceeds token budget"

[[gate.rules]]
name = "min_doc_density"
pointer = "/derived/doc_density/total/ratio"
op = "gte"
value = 0.1
level = "warn"
message = "Documentation below 10%"

# Ratchet rules for gradual improvement
[[gate.ratchet]]
pointer = "/complexity/avg_cyclomatic"
max_increase_pct = 0.0
level = "error"
description = "Complexity regression detected"

# =============================================================================
# Named Profiles (view profiles)
# =============================================================================
# Profiles allow you to save sets of options for different use cases.
# Use with: tokmd --profile <name> or tokmd --view <name>

[view.llm]
# Optimized for LLM context generation
format = "jsonl"
redact = "paths"
min_code = 10
max_rows = 500

[view.ci]
# Optimized for CI pipelines
format = "json"
preset = "health"

[view.audit]
# Optimized for security audits
format = "json"
preset = "security"
redact = "all"
```

### Using Named Profiles

Profiles (also called views) let you save common option combinations:

```bash
# Use a named profile with a compatible command
tokmd --profile llm export
tokmd --view ci

# Profile specified via environment variable
export TOKMD_PROFILE=llm
tokmd export  # Uses llm profile settings
```

Profile settings are merged with command-line arguments, with CLI taking precedence:

```bash
# Profile sets format=jsonl, but CLI overrides to csv
tokmd --profile llm export --format csv
```

`tokmd export` and `tokmd run` check `--redact` first, then the selected TOML
view, `[export]` and finally the selected legacy `config.json` profile. The
first setting wins. Only the effective TOML value is validated. It accepts
`none`, `paths` and `all` case-insensitively (for example, `ALL`). Any other
effective TOML value makes the command exit with code `2` before scanning
or writing output. The command also exits with code `2` if a profile is
selected, neither `--redact` nor TOML sets a mode, and `config.json` cannot be
read or parsed, or its directory cannot be searched. The `paths` and `all` modes
hash file paths.

When a `paths` or `all` mode applies to `tokmd run` without `--analysis`, the
command exits with code `1` if the output directory holds an older
`analysis.json` or `analysis.md`. This also happens when a configured mode newly
applies to an existing directory. Use a fresh output directory, or pass
`--analysis` to replace both reports.

`tokmd run` uses no other profile or `[export]` setting. Other commands have
no `--redact` option and do not apply a configured mode, so their output can
contain real paths and module names.

### Configuration Examples

**Monorepo with multiple package roots**:
```toml
[module]
roots = ["packages", "apps", "libs"]
depth = 2
```

**Rust project with strict filtering**:
```toml
[export]
min_code = 20
redact = "paths"

[analyze]
preset = "risk"
max_commits = 500
```

**LLM context workflow**:
```toml
[context]
budget = "100k"
strategy = "spread"
compress = true

[view.claude]
budget = "200k"
strategy = "spread"
output = "bundle"
compress = true
```

### Replacing a local context or handoff bundle

An output directory with existing entries requires `--force`. Both commands
reserve `.tokmd-bundle-stage` inside the output directory, render there, and
check the manifest inventory, byte lengths and BLAKE3 hashes before switching.
Context bundles require `manifest.json`, `receipt.json` and `bundle.txt`.
The manifest lists itself with a byte count of zero and no hash. Verify the
length and digest of every other listed file before use. A failed read,
missing manifest, or digest mismatch during a refresh calls for a fresh read.

During replacement the writer moves the old manifest into staging first and
installs the new manifest last. Ordinary failures roll back the moves in reverse
order. Extra files, including optional outputs absent from the new inventory,
stay in place. Read-only and multiply-linked artifacts block replacement. The
writer keeps private backups of prior bytes and reuses each withdrawn file
object, preserving ownership and access-control rules. Windows uses the system
`icacls` utility to restrict its new empty staging directory before writing.
A context log may live alongside bundle files. Its path must be distinct from
the directory itself, its public members and the staging reservation.
On Windows and macOS, give new files names that differ by more than case.
On macOS, use distinct names even after Unicode normalization. Windows
output names must avoid trailing dots, trailing spaces and alternate streams.

Handoff refuses to overwrite explicit input files or linked
evidence, including a review packet’s manifest. Choose a separate output
directory to preserve the packet. Linked evidence paths must be valid UTF-8.
On Unix a backslash is part of the filename, including in the saved links.

Both commands exclude the resolved output directory from their scan. If
it contains a requested scan root, they exclude only their own artifact paths.
In a shared directory, handoff skips recognized receipts at inactive link
paths. This requires a regular file of at most 1 MiB with the matching
schema and external link metadata. Other files keep their original bytes.
An explicit input file remains eligible when that output is unused.
Directories and symlinks at unused link paths do not hide source files.
Files with the same name elsewhere remain eligible, and characters such
as brackets in an output path are literal.

Only listed artifacts belong to the current generation. A live writer
holding the staging name blocks a new refresh. The next writer to the same
directory removes the staging of a writer that was killed before it began to
replace files. This also applies to `run`, `analyze` and `packet generate`.
It needs file locks that work across all hosts sharing the directory.
Windows and WSL do not see each other's locks, so do not write to one
directory from both at the same time.
If a writer stops before its locked marker becomes visible, later commands
cannot establish ownership of the staging directory. That case, an interruption
during replacement, or any unknown file in staging requires manual recovery.
First confirm that no writer on any host is using the directory. Move the
entire staging directory aside and keep it intact, including `original-*`,
`previous-*` and any files you do not recognize. Inspect the saved files
alongside the public reports. Restore old payloads before their matching
manifest and verify the hashes before retrying. Keep the saved copy until
you have verified recovery. These filesystem moves do not guarantee power-loss
durability. Automatic cleanup removes only known writer-owned files.
