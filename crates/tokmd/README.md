# tokmd

CLI product surface for deterministic repo receipts and analysis.

## Problem

You need the full `tokmd` workflow from the terminal: summaries, saved receipts, analysis presets, diffs, policy gates, and LLM-oriented packing, without composing lower-tier crates by hand.

## What it gives you

- The `tokmd` CLI binary
- Commands such as `lang`, `module`, `export`, `run`, `analyze`, `badge`, `diff`, `context`, `handoff`, `cockpit`, `gate`, `baseline`, `sensor`, and `tools`
- Default feature set for git, walk, content, UI, novelty, topics, and archetype flows
- The `tok` alias binary when `alias-tok` is enabled

## Quick use / integration notes

Install it:

```bash
cargo install tokmd --locked
```

Run the common paths:

```bash
tokmd --format md --top 8
tokmd run --analysis receipt --output-dir .runs/current
tokmd analyze --preset risk --format md
tokmd diff main HEAD
tokmd context --budget 128k --mode bundle --output context.txt
```

The default build enables every feature except `alias-tok`. To install a smaller
set, list the features you need:

```bash
cargo install tokmd --locked --no-default-features --features analysis,git,walk,content
```

When an existing `--output-dir` is inside the scanned tree, TokMD skips that output directory while scanning. If the output directory contains a requested scan root, TokMD skips only its own generated run files, so source files remain in scope.

Use `tokmd-core` instead when you need the same workflows embedded in Rust or FFI without the CLI layer.

## Go deeper

### Tutorial

- [Root README](https://github.com/EffortlessMetrics/tokmd/blob/main/README.md)
- [Tutorial](https://github.com/EffortlessMetrics/tokmd/blob/main/docs/tutorial.md)

### How-to

- [Recipes](https://github.com/EffortlessMetrics/tokmd/blob/main/docs/recipes.md)
- [Troubleshooting](https://github.com/EffortlessMetrics/tokmd/blob/main/docs/troubleshooting.md)

### Reference

- [CLI Reference](https://github.com/EffortlessMetrics/tokmd/blob/main/docs/reference-cli.md)
- [Schema](https://github.com/EffortlessMetrics/tokmd/blob/main/docs/SCHEMA.md)

### Explanation

- [Architecture](https://github.com/EffortlessMetrics/tokmd/blob/main/docs/architecture.md)
- [Design](https://github.com/EffortlessMetrics/tokmd/blob/main/docs/design.md)
