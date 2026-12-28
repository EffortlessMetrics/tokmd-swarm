# @tokmd/core

Async Node.js bindings for tokmd.

## Problem

Use tokmd from JavaScript without blocking the event loop or hand-parsing JSON envelopes.

## What it gives you

- Promise-based helpers: `lang`, `module`, `export`, `analyze`, `cockpit`, and `diff`
- Low-level access: `run` and `runJson`
- Sync metadata helpers: `version` and `schemaVersion`
- Async Rust bridge built on `napi-rs` and `spawn_blocking`

## Quick use / integration notes

```javascript
import { lang, analyze, diff } from '@tokmd/core';

const summary = await lang({ paths: ['src'], top: 5 });
const analysis = await analyze({ paths: ['.'], preset: 'estimate' });
const delta = await diff({ from: '.runs/base/lang.json', to: '.runs/current/lang.json' });
```

The experimental package is `@tokmd/core`. The wrapper supports both
`diff({ from, to })` and `diff(from, to)`. For in-memory scans, pass `inputs`
instead of `paths`. Each input has a relative path and either text or base64
content. Explicit inputs bypass filesystem configuration, exclusions and
hidden-file rules. Git-based effort ranges require a filesystem scan and
both references. See `index.d.ts` for the types.

For integer limits and seeds, pass nonnegative safe integers (through
`Number.MAX_SAFE_INTEGER`). To supply a larger unsigned 64-bit value,
use `runJson` with an exact integer literal in the JSON string.

```javascript
const result = await lang({ inputs: [{ path: 'lib.rs', text: 'fn sample() {}' }] });
```

## Test the native addon

With Rust and Node.js 20 or newer, run these commands in `crates/tokmd-node`.

```sh
npm install --include=dev --omit=optional --no-package-lock
npm run build:debug
npm test
npm run test:types
```

The build keeps the checked-in JavaScript and TypeScript wrappers intact.
The tests require a compiled addon and exercise CommonJS and ES module
imports for both package layouts.

## Go deeper

### Tutorial

- `../../docs/tutorial.md`

### How-to

- `../../docs/reference-cli.md`

### Reference

- `index.d.ts`
- `src/lib.rs`
