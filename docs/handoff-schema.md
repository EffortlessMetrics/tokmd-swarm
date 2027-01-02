# Handoff Schema (manifest.json)

The handoff bundle is a directory of artifacts intended for LLM review and automation.  
The authoritative index is `manifest.json`, validated by `docs/handoff.schema.json`.

## Versioning

- `schema_version` is a single integer for the manifest.
- **Additive changes** (new optional fields) are allowed within a version.
- **Breaking changes** (removed/renamed fields, changed meanings) bump `schema_version`.
- Current manifest version: **5**.

## Required Fields (v5)

The following fields are required in `manifest.json`:

- `schema_version` (const `5`)
- `generated_at_ms`
- `tool` (`name`, `version`)
- `mode` (const `handoff`)
- `inputs` (paths scanned)
- `output_dir` (directory written)
- `budget_tokens`, `used_tokens`, `utilization_pct`
- `strategy`, `rank_by`
- `capabilities`
- `artifacts`
- `included_files`
- `excluded_paths`, `excluded_patterns`
- `smart_excluded_files`
- `total_files`, `bundled_files`
- `intelligence_preset`

## Optional Fields (v5)

- `rank_by_effective` — effective ranking metric if fallback occurred
- `fallback_reason` — reason for fallback if rank_by_effective differs from rank_by
- `excluded_by_policy` — files excluded by per-file cap / classification policy
- `token_estimation` — token estimation envelope with uncertainty bounds
- `code_audit` — post-bundle audit comparing actual code bundle bytes to estimates

## Excluded Path Reason Codes

`excluded_paths[].reason` uses stable reason codes for deterministic filtering:

- `output_dir` — a dedicated handoff output directory
- `output_file` — an individual generated artifact when a scan input is inside the output directory or is the directory itself

Paths are relative to the first scan root, or its parent for a file input. A destination on another Windows volume retains its absolute path. The scanner excludes the exact physical destinations. Names containing glob characters and matching basenames in other directories remain distinct.

If later runs omit optional link flags, a shared-root scan also excludes recognized handoff link receipts left by earlier runs. This check only reads regular files up to 1 MiB at the three link receipt names. It checks the matching schema and external link metadata. Explicitly selected files take precedence. The inactive receipts stay on disk and do not appear as artifacts in the new manifest.

Handoff checks the planned writes against explicitly selected files and linked evidence before it creates any payload. Use a separate output directory when a handoff would overwrite its own inputs, including a linked review packet manifest. Links into the private staging directory are rejected. Output and link paths must be valid UTF-8. A literal backslash in a Unix link path remains part of the filename. The work order only reads regular files for evidence summaries. Missing or non-regular evidence at a distinct path can still be linked without a summary.

## Artifacts

Artifacts listed in `manifest.json`:

- `manifest.json` (self)
- `work-order.md`
- `map.jsonl`
- `intelligence.json`
- `code.txt`
- `review-links.json` when `tokmd handoff` is given `--review-packet-dir` or
  `--review-packet-check`
- `proof-links.json` when `tokmd handoff` is given `--proof-route`,
  `--affected`, or `--proof-plan`, or when `--review-packet-dir` contains
  `proof/proof-pack-route.json`
- `evidence-packet-links.json` when `tokmd handoff` is given
  `--evidence-packet`

Artifacts include size and optional hash. Hashing uses **blake3**.
`work-order.md` is an agent-readable consumption guide generated from the
manifest inputs, selected files, and optional review/proof/evidence-packet link
inputs. It may summarize readable linked receipts for triage, but it does not
verify external receipts and does not replace their source artifacts.

The work order distinguishes three byte counts.

- The renderer counts the bytes it reads from selected `full` and `head_tail`
  files, including line endings, omitted middles and blank lines. Skipped and
  summary rows contribute zero. This count covers the render pass only.
- The size of `code.txt` includes headings, separators and any omission markers
  after excerpting and optional compression. It matches `code_audit.output_bytes`.
- Inventory bytes in `map.jsonl` and the selected-file estimate in
  `manifest.json` at `token_estimation.source_bytes` are estimates. Use the
  work order for measured input and output sizes. The head/tail omission count
  excludes whitespace removed by compression and files outside the selection.
  The `code_audit.overhead_bytes` estimate subtracts the selected-file
  estimate from the output size with a floor of zero. Both it and
  `overhead_pct` can be zero when headings are present.

A `head_tail` policy and its reason describe the selection decision. With a
very small budget the excerpt can contain only a heading and an omission
marker. The CLI summary and work order count bytes omitted by the limits
before compression. They warn when the renderer read nonempty input
but wrote no source lines across the bundle, including when compression
removed all remaining lines. Read the files directly, raise the budget
and per-file cap, or rerun without `--compress`.

The link artifacts are packet-local JSON files that point at external review,
proof, or evidence-packet receipts. They do not copy those external receipts
into the handoff and do not replace the review-packet verifier or the linked
evidence packet manifest.
When the linked proof route comes from `--review-packet-dir`, the route remains
owned by the cockpit review packet and should be verified with the packet
manifest/checker before relying on it.

When you provide an evidence packet, the work order checks the manifest
against the v1 schema. A missing, unreadable or invalid manifest adds a stop
condition. Invalid packets keep readable diagnostic strings in full. The
work order omits their scope, priorities and reproduction commands. Check
the source revision and linked files separately.

For files without a locked Tree-sitter parser, the work order shows the
first five warnings that match the standard message and counts the remaining
matches. A path containing a control character or a colon followed by a space
makes the message ambiguous. The work order keeps those warnings, other
diagnostics and all errors in full. Follow `evidence-packet-links.json` to
the external manifest for the full `warnings` list. A partial packet remains
partial even if every example is expected.

## Related Docs

- `docs/handoff.md` — user-facing overview and CLI usage
- `docs/tokmd-in-cockpit.md` — cockpit integration (separate from handoff)
