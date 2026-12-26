# tokmd-cockpit

Compute PR metrics, evidence gates, and review plans from git diffs.

## Problem

Review needs a compact evidence trail, not just changed files.

## What it gives you

- `compute_cockpit` for git-backed PR receipts
- `load_and_compute_trend` for baseline comparisons
- `compute_composition`, `compute_code_health`, `compute_risk`, `generate_review_plan`
- `render_json`, `render_markdown`, `render_comment_md`, `write_artifacts`

## Quick use / integration notes

The default `git` feature lets the crate walk `base..head`, hash file sets, and populate evidence gates before rendering.

For the complexity gate, run in a clean checkout of the requested head.
The diff selects relevant Rust paths and the gate reads their working-tree
files. Only regular files at the requested head containing UTF-8 text without NUL bytes count in
`scope.tested`. A deleted path stays in `scope.relevant`. If the two lists
differ, the gate stays pending unless four files already exceed the complexity
threshold. With zero measured files, ignore the numeric average and maximum.
The baseline comparison omits the complexity trend if either scope is partial.
Regenerate older packets if `files_analyzed` is smaller than the number of
tested paths. Rerendering an old receipt cannot reconstruct which files were read.

Without `git`, the pure render helpers stay available for prebuilt cockpit receipts.

## Example

```rust
use std::path::PathBuf;
use tokmd_cockpit::{compute_cockpit, render_comment_md};
use tokmd_git::GitRangeMode;

let repo_root = PathBuf::from(".");
let receipt = compute_cockpit(
    &repo_root,
    "origin/main",
    "HEAD",
    GitRangeMode::ThreeDot,
    None,
)?;

let comment_markdown = render_comment_md(&receipt);
```

## Go deeper

### How-to

- `../../docs/reference-cli.md`

### Reference

- `src/lib.rs`
- `src/render.rs`

### Explanation

- `../../docs/explanation.md`
