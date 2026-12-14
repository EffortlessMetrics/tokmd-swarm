# tokmd

Python bindings for tokmd.

## Problem

Use tokmd from Python without rebuilding the Rust workflow layer yourself.

## What it gives you

- High-level helpers include `lang`, `module`, `export`, `analyze`, `cockpit`, and `diff`.
- For low-level access, use `run`, `run_json`, `version`, and `schema_version`.
- Python dict results extracted from the shared JSON envelope

## Quick use / integration notes

```python
import tokmd

receipt = tokmd.lang(paths=["src"], top=5)
analysis = tokmd.analyze(paths=["."], preset="estimate")
```

For valid JSON input, `run_json` returns a JSON string. Parse it with
`json.loads` and check `ok` before reading `data` or `error`. Malformed JSON
raises `ValueError` before dispatch. Higher-level helpers return Python dicts
and raise `TokmdError` on operation failures.

In a Git checkout with at least two commits, call
`tokmd.cockpit(base="HEAD~1", head="HEAD")` to inspect the latest change.
The returned dictionary includes `change_surface`, `code_health` and `risk`.

Long scans release the GIL while Rust is doing the work.

## Go deeper

### Tutorial

- `../../docs/tutorial.md`

### How-to

- `../../docs/reference-cli.md`

### Reference

- `src/lib.rs`
- `pyproject.toml`
