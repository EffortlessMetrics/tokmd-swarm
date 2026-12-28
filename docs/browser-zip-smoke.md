# Check ZIP uploads in the browser

Run this check to see whether the browser can load a ZIP, pass its bytes to
the WASM worker and download the result. Use three small files with known
languages so you can verify the contents as well as the file count.

This exercise covers a local build with `archive-zip`. Record the source
commit, bundle digest, browser version and downloaded receipts. For release
evidence, repeat the browser steps with the exact release bundle and record
its digest separately. Keep streaming, large archives and tar files outside
this check. See the [browser capability matrix](browser-capability-matrix.md).

## Prerequisites

From the repository root:

- Rust stable with the `wasm32-unknown-unknown` target:
  `rustup target add wasm32-unknown-unknown`
- [`wasm-pack`](https://rustwasm.github.io/wasm-pack/installer/) on `PATH`
- Node.js 20+ for the runner checks
- Python 3 for the local server below
- `zip` on Bash or `Compress-Archive` on PowerShell

## 1. Build the `archive-zip` WASM bundle

Run the build from a full checkout. Cargo uses the workspace's
[patched copy of `home`](specs/dependency-maintenance.md#vendored-home-patch).
If a standalone build of the packaged `tokmd-wasm` fails with E0425 for
`home_dir_inner`, switch to the checkout at the version you want to test.
Keep its `Cargo.lock` and `vendor/home-0.5.12` directory together.

The default `build:wasm` script builds analysis support **without**
decompression dependencies. ZIP upload requires the explicit feature gate:

```bash
npm --prefix web/runner run build:wasm:archive-zip
```

This writes the browser bundle to `web/runner/vendor/tokmd-wasm/` (same layout
expected by `worker.js`).

Optional pre-check (does not replace manual browser smoke):

```bash
npm --prefix web/runner test
cargo test --locked -p tokmd-wasm --features analysis,archive-zip run_json_bytes
```

## 2. Create a ZIP fixture

The repo does not commit binary `.zip` files. Build a small fixture locally.
The entries below mirror `tokmd-wasm` archive parity tests (`src/lib.rs`,
`src/main.rs`, `tests/basic.py`) so a successful `lang` run should report
**3 files** and include Rust plus Python rows.

### Bash / macOS / Linux

```bash
ROOT="$(mktemp -d)/tokmd-smoke"
mkdir -p "${ROOT}/src" "${ROOT}/tests"
printf 'pub fn alpha() -> usize { 1 }\n' > "${ROOT}/src/lib.rs"
printf 'fn main() {}\n' > "${ROOT}/src/main.rs"
printf '# TODO: keep smoke\nprint('"'"'ok'"'"')\n' > "${ROOT}/tests/basic.py"
( cd "${ROOT}" && zip -r ../tokmd-smoke.zip . )
echo "fixture: ${ROOT%/tokmd-smoke}/tokmd-smoke.zip"
```

### PowerShell (Windows)

```powershell
$root = Join-Path $env:TEMP ("tokmd-smoke-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path "$root\src", "$root\tests" | Out-Null
Set-Content -NoNewline -Encoding ascii "$root\src\lib.rs" "pub fn alpha() -> usize { 1 }`n"
Set-Content -NoNewline -Encoding ascii "$root\src\main.rs" "fn main() {}`n"
Set-Content -NoNewline -Encoding ascii "$root/tests/basic.py" "# TODO: keep smoke`nprint('ok')`n"
$zip = "$root.zip"
Compress-Archive -Path "$root\*" -DestinationPath $zip
Write-Host "fixture: $zip"
```

## 3. Serve the browser runner

From the repository root, serve only the runner on the loopback interface.

```bash
python3 -m http.server 8080 --bind 127.0.0.1 --directory web/runner
```

Open `http://127.0.0.1:8080/` in a current Chromium, Firefox or Safari build.
Use HTTP so the browser can load the worker and WASM module.

## 4. Manual browser steps

1. Wait for `worker ready with tokmd-wasm` and check the version.
2. Look for `zipball: yes` under **Worker Capabilities**. If it says
   `zipball: no`, check the bundle from step 1.
3. Under **ZIP Archive**, choose the fixture from step 2.
4. Click **Load ZIP Archive**. Look for the archive size and the
   `zip-archive-bytes` strategy under **Latest Repo Ingest**. Loading
   the bytes does not check the ZIP contents yet.
5. Set **Mode** to `lang`. **Args JSON** should have no `inputs` or
   `paths` keys.
6. Click **Send Run** and wait for completion.
7. Under **Latest Result**, check the receipt directly. The runner unwraps
   the WASM response before displaying it.
   - `mode` is `lang` and `status` is `complete`.
   - `total.files` is `3`.
   - The Rust row in `rows` counts two files and the Python row counts one.
8. Click **Download JSON** and compare `tokmd-lang.json` with the displayed
   receipt. Both use the same top-level fields.
9. Switch to `export` and click **Send Run** again. Check the three paths in
   `rows`, then download `tokmd-export.json`. Expect `src/lib.rs`,
   `src/main.rs` and `tests/basic.py`, each exactly once.

## 5. Failure signals

| Symptom | Likely cause |
| --- | --- |
| ZIP controls disabled | WASM bundle lacks `runJsonBytes`; rebuild with `archive-zip` |
| `loaded wasm bundle does not expose runJsonBytes` | Same as above |
| `ZIP load failed` / decode error in run | corrupt fixture or unsupported compression; recreate fixture |
| `archive runs require byte-mode options without inputs or paths` | args JSON still contains `inputs`/`paths`; reload ZIP to reset args |
| Worker init error / blank page | served over `file://` or missing `vendor/tokmd-wasm` build output |

## 6. Optional native parity check

The Rust test below builds its own ZIP with the same three file paths and
contents. It compares the full language response against inline input after
removing the timestamp. Check that one test passes. This test does not
read your downloaded receipt or run a browser.

```bash
cargo test --locked -p tokmd-wasm --features analysis,archive-zip core_run_json_bytes_lang_matches_inline_inputs -- --nocapture
```

## See also

- [`browser-capability-matrix.md`](browser-capability-matrix.md) — capability
  honesty map including ZIP upload status.
- [`browser.md`](browser.md) — browser runner overview and native boundaries.
- [`specs/wasm-ffi-byte-mode.md`](specs/wasm-ffi-byte-mode.md) — FFI byte-mode
  contract.
- [`web/runner/README.md`](../web/runner/README.md) — runner integration notes.
