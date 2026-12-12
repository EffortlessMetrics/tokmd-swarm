# tokmd-model

Deterministic aggregation and receipt modeling for tokmd.

## Problem
Raw scan results are not stable enough yet for output, diffing, or receipt generation.

## What it gives you
- `collect_file_rows`
- `create_lang_report`
- `create_module_report`
- `create_export_data`
- `unique_parent_file_count`
- `normalize_path`
- `module_key`

## API / usage notes
- This crate owns aggregation, sorting, filtering, and path normalization.
- It turns `tokei::Languages` plus optional in-memory inputs into tokmd receipts.
- For native input use `try_collect_file_rows`, `try_collect_in_memory_file_rows`,
  `try_create_lang_report`, `try_create_module_report` or `try_create_export_data`.
  Propagate the error before publishing a receipt. These builders reject
  unsupported encodings and ambiguous labels before filtering or capping rows.
- The original infallible builders expect UTF-8 names and unambiguous prefixes.
  They cannot report validation failures. Distinct native inputs can otherwise
  yield rows with identical labels.
- Use `native_report_path` for a native filename. `normalize_path` accepts
  portable text where either slash may denote a separator.
- `src/lib.rs` shows the exact report-building helpers and invariants.

## Go deeper
- Tutorial: [tokmd README](../../README.md)
- How-to: [Recipes](../../docs/recipes.md)
- Reference: [src/lib.rs](src/lib.rs)
- Explanation: [Architecture](../../docs/architecture.md)
