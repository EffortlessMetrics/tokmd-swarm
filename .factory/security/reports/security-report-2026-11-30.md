# Security Scan Report

**Generated:** 2026-11-30
**Scan Type:** Weekly Scheduled
**Repository:** EffortlessMetrics/tokmd-swarm
**Severity Threshold:** medium
**Intended Window:** 2026-11-23 → 2026-11-30
**Observed Scope:** Checked-out commit `07d878be` (`origin/main`, 2026-10-26).
`git log --since="7 days ago"` returned **zero** commits for the intended
window in this checkout. The most recent commit reachable from `origin/main`
is dated 2026-10-26, 35 days before the scan date, so the repository had no
new commits during the intended window.

Because the strict window is empty, the review scope was widened to the
**adjacent interval since the previous scheduled scan** (2026-08-31 →
2026-10-26): 46 commits touching 121 unique paths. Those commits are the
change set this report covers, and the one confirmed finding below was
introduced within them.

**History completeness:** The checkout arrived as a **shallow clone (depth 1)**
containing a single squashed commit. The commits named in prior reports
(`c8c3aa1`, `f3cfd24`, `7d192f0`, `c2f77f0`) were not reachable locally.
`git fetch --unshallow origin main` was run to recover 2,325 commits before
scope was established. The review scope is therefore the full reachable
history from `origin/main`, not a bounded window.

## Executive Summary

| Severity | Count | Auto-fixed | Manual Required |
|----------|-------|------------|-----------------|
| CRITICAL | 0     | 0          | 0               |
| HIGH     | 0     | 0          | 0               |
| MEDIUM   | 1     | 1          | 0               |
| LOW      | 0     | 0          | 0               |

**Total Findings:** 1
**Auto-fixed:** 1
**Manual Review Required:** 0

**Evidence limitation:** No automated vulnerability scanner (Semgrep, CodeQL,
cargo-audit on new advisories beyond the committed `deny.toml`) was executed
in this environment. The finding below was identified by manual STRIDE
review and then **confirmed by an executable end-to-end proof** against the
public FFI entrypoint. The zero-finding tallies are a manual-review result,
not a security pass.

**Summary:** The 46 commits in the review interval are overwhelmingly
defensive hardening rather than new attack surface. The archive ingestion
engine (`crates/tokmd-io-port/src/archive.rs`), the local-path recovery hints
(`crates/tokmd/src/error_hints.rs`), the git child lifecycle
(`crates/tokmd-git/src/lib.rs`), the HeadTail memory bound
(`crates/tokmd/src/context_pack/render/head_tail*.rs`), and the new CI control
scripts (`scripts/ci_budget.py`, `scripts/ci_qualification.py`) were all
reviewed in place and found to fail closed.

One **MEDIUM** Denial of Service finding was confirmed: the byte-mode FFI
entrypoint `tokmd_core::ffi::run_json_bytes` accepted an `archive_limits`
options object whose values were used as raw `u64` values with no upper
bound, so a caller could raise the archive ingestion caps above the
conservative engine defaults and disable the decompression-bomb guard. The
finding is **patched** in this branch and covered by new regression tests.

## Critical Findings

*None.*

## High Findings

*None.*

## Medium Findings

### VULN-001: Caller-supplied `archive_limits` can disable the archive ingestion caps, including the decompression-bomb guard

| Attribute | Value |
|-----------|-------|
| **Severity** | MEDIUM |
| **STRIDE Category** | Denial of Service |
| **CWE** | CWE-770 (Allocation of Resources Without Limits or Throttling), CWE-400 (Uncontrolled Resource Consumption) |
| **File** | `crates/tokmd-core/src/ffi/byte_mode.rs:119` (and `crates/tokmd-io-port/src/archive.rs:34`) |
| **Status** | Patched |
| **Introduced by** | `0aa2dd06` (fix(deps): upgrade ZIP to 9.0.5 with archive regressions (#735)) — the byte-mode FFI and its `archive_limits` option |

**Description:**

The archive admission engine in `crates/tokmd-io-port/src/archive.rs` defends
against decompression bombs with four caps, defaulting to conservative
values: `max_entry_size` 64 MiB, `max_total_size` 1 GiB, `max_entries`
65,536, and `max_ratio` 100x. `snapshot_from_zip_bytes` additionally inflates
each entry through a reader capped at `max_entry_size + 1` bytes so an
oversized entry is detected without materializing its full declared payload.

The byte-mode FFI entrypoint `tokmd_core::ffi::run_json_bytes` exposes these
caps to the caller through an `archive_limits` JSON object. Before this fix,
`parse_archive_limits` used the supplied values **verbatim**:

```rust
Ok(ArchiveLimits {
    max_entry_size: parse_optional_u64(obj, "max_entry_size")?
        .unwrap_or(defaults.max_entry_size),
    max_total_size: parse_optional_u64(obj, "max_total_size")?
        .unwrap_or(defaults.max_total_size),
    max_entries: parse_optional_usize(obj, "max_entries")?.unwrap_or(defaults.max_entries),
    max_ratio: parse_optional_u64(obj, "max_ratio")?.unwrap_or(defaults.max_ratio),
})
```

Any `u64` was accepted, including `u64::MAX`. Two consequences followed:

1. `max_ratio = u64::MAX` disables the compression-ratio guard entirely, so
   a highly compressible entry is admitted regardless of how far its
   uncompressed size exceeds its compressed size.
2. `max_entry_size = u64::MAX` makes the decode read ceiling
   `max_entry_size.saturating_add(1)` equal `u64::MAX`, i.e. effectively
   unbounded, so the per-entry inflation bound no longer limits how much is
   materialized during decode.

The byte mode is the surface where archive bytes are **untrusted by
construction** — it exists so a host can hand raw ZIP bytes to tokmd for
in-memory scanning. The `archive_limits` option was therefore a
defense-weakening channel on the exact trust boundary the caps exist to
defend.

**Evidence (pre-fix, executed against the public FFI):**

A ZIP containing one deflated entry of 8 MiB of zeros (8,271 bytes on the
wire, ratio 1028x) was submitted to `run_json_bytes`:

```
[probe] compressed archive size = 8271 bytes
[probe] default limits ok=false
[probe] default limits error = {"code":"internal_error","message":"Internal error: entry 'bomb.bin' compression ratio (8388608/8157) exceeds limit 100"}
[probe] overridden limits ok=true
[probe] ADMITTED: receipt produced from a bomb archive.
```

With default limits the bomb is correctly rejected by the ratio guard. With
`archive_limits` set to `{max_entry_size: u64::MAX, max_total_size: u64::MAX,
max_entries: 1000000, max_ratio: u64::MAX}` the same archive is **admitted and
produces a receipt**, with the 8 MiB payload materialized in the host process.
A companion probe confirmed that relaxing only `max_ratio` admits a 64 MiB
entry compressed to 65,347 bytes (ratio 1028x).

**Reachability:**

- `tokmd_core::ffi::run_json_bytes` is public and reachable by any library
  consumer of `tokmd-core` built with the `archive-zip` feature.
- `tokmd_wasm::runJsonBytes` forwards `options_json` verbatim to it.
- The option requires no special privilege; it is ordinary JSON in the
  options object.
- The browser runner (`web/runner`) is **not** affected: its
  `isArchiveRunArgsForMode` key allowlist (`web/runner/messages.js:202`) does
  not include `archive_limits`, so the UI path rejects an injected
  `archive_limits` before the message reaches the worker.

**Exploitability:** Trivial. One JSON key with a large integer value.

**Impact:** Denial of service via uncontrolled memory allocation in the
hosting process. An attacker who controls the archive bytes (and, in a
wrapper deployment, the options) can force tokmd to inflate a
highly-compressible entry far past the intended 64 MiB per-entry and 1 GiB
total ceilings, exhausting memory in the process that embeds tokmd. This
does not yield code execution, data disclosure, or a filesystem write: the
admission engine still rejects traversal names, non-regular entries, and
absolute paths, and staged bytes never touch the host filesystem.

**Mitigating factors considered during validation:**

- In the direct library/FFI usage, the party supplying `archive_limits` is
  usually the same party supplying the archive bytes, so the primitive is
  self-DoS rather than cross-party. The cross-party case is a service that
  wraps tokmd and forwards user-controllable options alongside an
  attacker-supplied archive.
- The `archive-zip` feature is opt-in. It is **not** in the default feature
  set of the `tokmd` CLI, and the Python and Node bindings do not expose the
  byte-mode entrypoint at all. The surface is limited to `tokmd-core` and
  `tokmd-wasm` consumers that opt in.
- The browser runner's key allowlist already blocks the injection.

These factors keep the finding at MEDIUM rather than HIGH: exploitation
requires a specific deployment condition, and the impact is limited to
resource exhaustion in the embedding process.

**Fix Applied:**

The root cause is that the caps had no floor. The fix makes the conservative
engine defaults a **floor** rather than merely a starting point, so a
caller-supplied value can only tighten a cap. This is applied at the type
boundary in `crates/tokmd-io-port/src/archive.rs` so every consumer of
caller-supplied limits benefits, not only the FFI layer.

`crates/tokmd-io-port/src/archive.rs` — new clamping constructor:

```diff
+impl ArchiveLimits {
+    /// Clamp caller-supplied limits so they can only tighten the defaults.
+    ///
+    /// Each field is taken as the minimum of the requested value and the
+    /// default for that field. A caller that forwards untrusted limit values
+    /// therefore cannot raise a cap above the conservative default, which
+    /// would otherwise disable the per-entry inflation bound and the
+    /// compression-ratio guard that defends against decompression bombs.
+    pub fn tightened(
+        max_entry_size: u64,
+        max_total_size: u64,
+        max_entries: usize,
+        max_ratio: u64,
+    ) -> Self {
+        let defaults = Self::default();
+        Self {
+            max_entry_size: max_entry_size.min(defaults.max_entry_size).max(1),
+            max_total_size: max_total_size.min(defaults.max_total_size),
+            max_entries: max_entries.min(defaults.max_entries),
+            max_ratio: max_ratio.min(defaults.max_ratio),
+        }
+    }
+}
```

`crates/tokmd-core/src/ffi/byte_mode.rs` — the FFI now clamps instead of
trusting the supplied value:

```diff
-    Ok(ArchiveLimits {
-        max_entry_size: parse_optional_u64(obj, "max_entry_size")?
-            .unwrap_or(defaults.max_entry_size),
-        max_total_size: parse_optional_u64(obj, "max_total_size")?
-            .unwrap_or(defaults.max_total_size),
-        max_entries: parse_optional_usize(obj, "max_entries")?.unwrap_or(defaults.max_entries),
-        max_ratio: parse_optional_u64(obj, "max_ratio")?.unwrap_or(defaults.max_ratio),
-    })
+    // Clamp every requested value to the conservative engine default so a
+    // supplied limit can only tighten a cap. Raising a cap through caller
+    // options would disable the per-entry inflation bound and the
+    // compression-ratio guard, defeating the zip-bomb defense for an
+    // untrusted archive.
+    Ok(ArchiveLimits::tightened(
+        parse_optional_u64(obj, "max_entry_size")?.unwrap_or(defaults.max_entry_size),
+        parse_optional_u64(obj, "max_total_size")?.unwrap_or(defaults.max_total_size),
+        parse_optional_usize(obj, "max_entries")?.unwrap_or(defaults.max_entries),
+        parse_optional_u64(obj, "max_ratio")?.unwrap_or(defaults.max_ratio),
+    ))
```

**Post-fix verification (same payload, same options):**

```
[verify] ok=false (want false)
[verify] error = {"code":"internal_error","message":"Internal error: entry 'bomb.bin' compression ratio (8388608/8157) exceeds limit 100"}
```

The exact payload and options that previously produced a receipt now fail
closed with the ratio guard active.

**Regression tests added:**

- `crates/tokmd-core/tests/archive_zip_ffi_bytemode.rs`:
  - `byte_mode_archive_limits_cannot_relax_the_ratio_guard` — the full
    `u64::MAX` override must not admit a decompression bomb.
  - `byte_mode_archive_limits_cannot_relax_the_ratio_guard_alone` — relaxing
    only `max_ratio` must not admit a decompression bomb.
  - `byte_mode_archive_limits_may_tighten_the_entry_cap` — tightening remains
    supported and still fails closed.
- `crates/tokmd-io-port/src/archive.rs`:
  - `tightened_clamps_every_field_to_the_default`
  - `tightened_keeps_a_smaller_requested_value`
  - `tightened_never_yields_a_zero_entry_ceiling`

**Behavioral change to note for maintainers:** a caller that previously
raised a cap above the default via `archive_limits` will now be silently
clamped to the default rather than honored. This is the intended security
behavior. A caller that genuinely needs a larger cap should construct an
explicit `ArchiveLimits` value in-process and call the engine directly,
which remains possible because `ArchiveLimits` fields are public.

## Low Findings

*None reported as findings.* Low-severity items are recorded in the
Observations section below for traceability.

## Observations (Below Threshold — Not Reported As Findings)

### OBS-001 (carried): FFI JSON payload size not bounded

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) |
| **STRIDE Category** | Denial of Service |
| **File** | `crates/tokmd-core/src/ffi/mod.rs` |
| **Status** | Not patched — design choice |

The `run_json(mode, args_json)` FFI entrypoint accepts a JSON string of
arbitrary size. Individual in-memory `inputs[].path` is bounded to 4096
bytes (`MAX_IN_MEMORY_INPUT_PATH_BYTES`), but the outer JSON envelope is not.
`serde_json::from_str` allocates predictably with no algorithmic blowup, and
the caller controls the input, so there is no `medium` reachability. No
change in this scan's commits.

### OBS-002 (carried): Transitive `RUSTSEC-2020-0163` advisory

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (transitive) |
| **STRIDE Category** | Elevation of Privilege |
| **File** | `Cargo.lock` (transitive `term_size` via `tokei`) |
| **Status** | Documented in `deny.toml` |

`term_size` is a transitive dependency of `tokei` with an unmaintained
advisory. Already documented in `deny.toml` with rationale. No change in this
scan's commits. The `zip` codec added in `0aa2dd06` is pinned at 9.0.5 with
`default-features = false, features = ["deflate"]`, so no AES/bzip2/lzma/xz/
zstd/ppmd codec entered the trust surface, and no advisory applies to it.

### OBS-003 (carried): GitHub Actions pinning is still mixed (tag + SHA)

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) |
| **STRIDE Category** | Spoofing / Tampering |
| **File** | `.github/workflows/*.yml` |
| **Status** | Not patched — mixed strategy |

The security-relevant actions are SHA-pinned, including the custom
`EffortlessMetrics/droid-action-safe@7c1377ccbacddc95560d1570547a5baa51de01ec`
(highest-privilege third-party surface), `actions/checkout`, `actions/github-script`,
the `docker/*` build actions, `cachix/install-nix-action`, `actions/download-artifact`,
`actions/setup-node`, `Swatinem/rust-cache`, and `taiki-e/install-action`.

The following remain tag-pinned: `actions/upload-artifact@v7.0.1` (26
references), `dtolnay/rust-toolchain@stable` (34), `Swatinem/rust-cache@v2`
(23), `taiki-e/install-action@v2` (5), `actions/setup-node@v7` (2),
`docker/setup-buildx-action@v4`, `docker/login-action@v4`,
`docker/build-push-action@v7`, `docker/metadata-action@v6`,
`actions/cache@v6`, `actions/attest-build-provenance@v4`,
`actions/download-artifact@v8`, `softprops/action-gh-release@v3`,
`peter-evans/create-pull-request@v8`, `EndBug/label-sync@v2`,
`thollander/actions-comment-pull-request@v3`, `codecov/codecov-action@v7`,
and the `DeterminateSystems/*` Nix actions.

`e3323ff8` (Dependabot) bumped `actions/upload-artifact` from 4.6.2 to 7.0.1
and `docker/setup-qemu-action` from 4.2.0 to 4.3.0 in the same group, which
left some references on the new tag while others were pinned by SHA.

Why not a finding: a pin in one job does not establish a repository-wide
contract; the highest-privilege surface is pinned; the residual set is
tag-referenced at a version, not a branch. Below the `medium` threshold.
Flagged for the next threat-model refresh.

### OBS-004 (carried): `web/runner` browser code does not pin GitHub API base URL

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) |
| **STRIDE Category** | Spoofing |
| **File** | `web/runner/ingest.js` |
| **Status** | Not patched — review for future |

The browser-side runner fetches repository content via `fetch()` to
`api.github.com` and the codeload/release endpoints. The token (when
supplied) is stored in `sessionStorage` (not `localStorage`) and used as a
`Bearer` header. There is no Subresource Integrity pinning or origin
allow-list on the client-side fetch surface.

Why not a finding: all sensitive fetches target well-known HTTPS GitHub
hosts; the token lifetime is bounded to a single browser tab; all dynamic
data is rendered via `textContent` with no use of `innerHTML`, `eval`,
`new Function`, or `document.write`; the runner runs entirely in the
user-agent sandbox with no filesystem and no subprocess. Below threshold.

### OBS-005 (carried): `action.yml` install step performs a `curl | sh` style download

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) |
| **STRIDE Category** | Tampering / Information Disclosure |
| **File** | `action.yml` (composite step `Install tokmd`) |
| **Status** | Not patched — verified checksums |

The composite GitHub Action downloads a pre-built `tokmd` binary from
`github.com/EffortlessMetrics/tokmd/releases/...` and verifies it against
`checksums.txt` (sha256). It does not verify a cryptographic signature on the
checksum file, and the download URL is interpolated from a user-supplied
`version` input without shell-unsafe character filtering.

Why not a finding: the action is published and consumers control the version
they pin to; the version string is bounded to a `MAJOR.MINOR.PATCH` shape by
the `${ver#v}` prefix logic; `curl -fsSL` rejects HTTP errors; checksum
verification uses `sha256sum`/`shasum`/`Get-FileHash`; build provenance is
separately attested via `actions/attest-build-provenance@v4` in `release.yml`.
Below threshold.

### OBS-006 (carried): Branch protection review requirements are zero

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational, by policy) |
| **STRIDE Category** | Elevation of Privilege / Repudiation |
| **File** | `.github/settings.yml` |
| **Status** | Not patched — intentional single-maintainer policy |

The checked-in `.github/settings.yml` configures
`required_approving_review_count: 0` and `require_code_owner_reviews: false`
for `main`, declares only `Tokmd Rust Result` as a required status context,
and enables `required_conversation_resolution: true`. Its comments require
independent agentic review in separate lanes as repo process while keeping
bot review statuses advisory.

Why not a finding: the checked-in policy is narrow and explicit
(`enforce_admins: false`, `allow_force_pushes: false`,
`allow_deletions: false`); live enforcement and per-PR execution of the
status context were not independently proven by this scan; the
threat model's contradictory approval text was corrected in this scan's
regeneration. Below threshold; informational only.

### OBS-007 (carried): `taiki-e/install-action` SHA must match the `# v2.85.9` comment

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) |
| **STRIDE Category** | Spoofing / Tampering |
| **File** | `.github/workflows/ci.yml` (typos job) |
| **Status** | Not patched — process control |

The typos job pins the install action with both a SHA
(`91ddec75689c4c78665b598d188dc821c5a43e5c`) and a human-readable comment
(`# v2.85.9`). The contract test
`xtask/tests/proof_plan_w92.rs::typos_install_contract_is_immutable_verified_and_fail_closed`
verifies the SHA pin, the exact `with:` values, and the no-fallback setting,
but does not verify that the trailing comment matches the SHA.

Why not a finding: the SHA is what GitHub resolves and what the contract
test enforces; the comment is a reviewer annotation. Rotation without
comment update is a documented CI review checklist item. Below threshold.

### OBS-008 (carried): `cargo_command_surfaces` proof scope does not cover `--locked` regression in historical surfaces

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) |
| **STRIDE Category** | Tampering / Elevation of Privilege |
| **File** | `xtask/tests/cargo_command_surfaces_w104.rs`, `policy/cargo-command-surfaces.toml` |
| **Status** | Not patched — intentional scope boundary |

The `cargo_command_surfaces` guard classifies `docs/examples` and
`.factory/security/reports` as `historical` surfaces and returns `NotProven`
for them, so a future `--locked` regression in a preserved historical example
will not fail that guard's CI lane. The canonical guidance lanes
(`AGENTS.md`, `agents/shared/repo.md`) are routed through both
`cargo_command_surfaces` and `agent_guidance_docs`, so a regression there
fails both scopes. This is the explicit policy intent, not a security gap.

### OBS-009 (new): `archive_limits` is a caller-controlled defense-weakening option

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) after VULN-001 is patched |
| **STRIDE Category** | Denial of Service |
| **File** | `crates/tokmd-core/src/ffi/byte_mode.rs`, `crates/tokmd-io-port/src/archive.rs` |
| **Status** | Patched by VULN-001 |

After VULN-001's fix, the FFI path can no longer raise a cap above the
conservative default. The residual observation is that
`crates/tokmd-io-port/src/archive.rs` still exposes `ArchiveLimits` fields as
public, so an in-process caller can construct a value with relaxed caps and
pass it directly to `snapshot_from_zip_bytes`. That is an in-process,
same-party decision and is the documented extension point; it is not reachable
from untrusted data. Recorded for the next threat-model refresh.

### OBS-010 (new): `parse_optional_usize` truncates a `u64` to `usize`

| Attribute | Value |
|-----------|-------|
| **Severity** | LOW (informational) |
| **STRIDE Category** | Denial of Service |
| **File** | `crates/tokmd-core/src/ffi/parse.rs:56` |
| **Status** | Not patched — no security impact |

`parse_optional_usize` does `n as usize`, which truncates on 32-bit targets.
It is used for `archive_limits.max_entries`, where a truncated value is
*smaller* than requested and therefore errs toward rejecting entries rather
than admitting them. No security impact; noted only because the pattern
(`as` cast on a widened value) is worth tracking. No change in this scan's
commits.

## Standing Defenses Re-read in the Inspected Tree

The following defenses were re-read in the current source during this scan.
Presence in the inspected tree is recorded here.

| ID | Defense | Location | Verified |
|----|---------|----------|----------|
| D-01 | `unsafe_code = "forbid"` workspace lint | `Cargo.toml` | ✓ |
| D-02 | `unwrap_used`, `expect_used`, `panic`, `unreachable`, `dbg_macro`, `todo`, `unimplemented` lints denied | `Cargo.toml` | ✓ |
| D-03 | Git subprocess env isolation (`GIT_REPO_SHAPING_ENV`) | `crates/tokmd-git/src/command.rs`, `crates/tokmd/src/git_support.rs`, `crates/tokmd-scan/src/walk/git.rs` | ✓ |
| D-04 | Git ref validation (`env_base_ref_is_safe` + `--end-of-options`) | `crates/tokmd-git/src/refs.rs` | ✓ |
| D-05 | Git child lifecycle: direct child killed and reaped on limit and read-error paths (`HistoryChild` with a `Drop` that kills and waits) | `crates/tokmd-git/src/lib.rs` | ✓ |
| D-06 | Bounded path canonicalization under root | `crates/tokmd-scan/src/path/bounded_path.rs` | ✓ |
| D-07 | FFI in-memory input path validation (`MAX_IN_MEMORY_INPUT_PATH_BYTES = 4096`) | `crates/tokmd-core/src/ffi/inputs.rs` | ✓ |
| D-08 | Strict JSON parsing with type validation; top-level JSON must be an object | `crates/tokmd-core/src/ffi/parse.rs`, `crates/tokmd-core/src/ffi/mod.rs` | ✓ |
| D-09 | Per-family schema versioning (`SCHEMA_VERSION=2`, `COCKPIT_SCHEMA_VERSION=3`, `HANDOFF_SCHEMA_VERSION=5`, `CONTEXT_SCHEMA_VERSION=4`, `CONTEXT_BUNDLE_SCHEMA_VERSION=2`, `ANALYSIS_SCHEMA_VERSION=9`) | `crates/tokmd-types/src/`, `crates/tokmd-analysis-types/src/lib.rs` | ✓ |
| D-10 | Mixed action references: security-relevant actions SHA-pinned; residual tag-pinned set recorded in OBS-003 | `.github/workflows/*.yml` | inspected mixed references |
| D-11 | Branch-protection settings for `main` present; live enforcement not independently proven by this scan | `.github/settings.yml` | configured; live enforcement unverified |
| D-12 | `cargo-deny` advisory + license allowlist (`RUSTSEC-2020-0163` ignore for transitive `term_size`) | `deny.toml` | ✓ |
| D-13 | BLAKE3 redaction with extension allowlist | `crates/tokmd-format/src/redact/mod.rs`, `extensions.rs` | ✓ |
| D-14 | Content reads bounded by `ContentLimits` (`DEFAULT_MAX_FILE_BYTES = 128 KiB`) | `crates/tokmd-analysis/src/content/mod.rs` | ✓ |
| D-15 | PyO3 FFI invariants (no panic, GIL release, error translation) | `crates/tokmd-python/src/lib.rs` | ✓ |
| D-16 | WASM uses `MemFs` (no host fs) | `crates/tokmd-wasm/` | ✓ |
| D-17 | `web/runner` browser runner uses `textContent` (no `innerHTML`/`eval`/`new Function`/`document.write`) | `web/runner/main.js` | ✓ |
| D-18 | `web/runner` token stored in `sessionStorage` (not `localStorage`) | `web/runner/auth.js` | ✓ |
| D-19 | `web/runner` archive run args key allowlist excludes `archive_limits` | `web/runner/messages.js::isArchiveRunArgsForMode` | ✓ |
| D-20 | Composite action installs tokmd with sha256 checksum verification; verification-gated tag allowlist for `runtime: container` | `action.yml` | ✓ |
| D-21 | Custom Droid action SHA-pinned across all Droid workflows; explicit `ANTHROPIC_AUTH_TOKEN: ""` / `ANTHROPIC_BASE_URL: ""` to block ambient fallback | `.github/workflows/droid*.yml` | ✓ |
| D-22 | `cargo audit` invoked with structured `--json` output; malformed JSON treated as `Pending`; missing binary yields `Pending`, never `Pass` | `crates/tokmd-cockpit/src/supply_chain.rs` | ✓ |
| D-23 | `Command::new("cargo")` and `Command::new("git")` use `arg()` (not shell); no `sh -c` / `bash -c` in production code | `crates/tokmd-cockpit/src/supply_chain.rs`, `crates/tokmd-cockpit/src/gates/contracts.rs`, `crates/tokmd-git/src/command.rs`, `crates/tokmd-scan/src/walk/git.rs` | ✓ |
| D-24 | Archive admission engine: name validation, non-regular entry rejection, case-insensitive duplicate rejection, per-entry/total/count/ratio caps, fail-closed with no partial snapshot | `crates/tokmd-io-port/src/archive.rs` | ✓ |
| D-25 | Archive ZIP decode bounded by `max_entry_size + 1` read ceiling and a running total guard; deflate-only `zip` with default features off | `crates/tokmd-io-port/src/archive.rs`, `crates/tokmd-io-port/Cargo.toml` | ✓ |
| D-26 | **Archive limits clamping: caller-supplied values can only tighten the conservative defaults** (added by VULN-001's fix) | `crates/tokmd-io-port/src/archive.rs::ArchiveLimits::tightened`, `crates/tokmd-core/src/ffi/byte_mode.rs` | ✓ (new) |
| D-27 | Local-path recovery hints: typed local recovery classified before network-word matching; native IO cause inspected, not the rendered message | `crates/tokmd/src/error_hints.rs`, `crates/tokmd/tests/file_path_recovery_w904.rs` | ✓ |
| D-28 | HeadTail output bounded by actual emitted bytes (`tokens * 4 + BODY_FRAMING_BOUND`), UTF-8 boundaries preserved | `crates/tokmd/src/context_pack/render/head_tail.rs`, `head_tail_bounds.rs` | ✓ |
| D-29 | CI control scripts avoid shell interpretation; repository allowlist; SHA/PR input validation; owned process-group cancellation with bounded grace | `scripts/ci_budget.py`, `scripts/ci_qualification.py` | ✓ |
| D-30 | Release consumer smoke aggregation fails closed on duplicate surface keys, missing required surfaces, and unsuccessful producer jobs | `scripts/release_consumer_smoke_aggregate.py` | ✓ |
| D-31 | No-panic policy enforced via an explicit allowlist | `policy/no-panic-allowlist.toml`, `xtask/` | ✓ |

## Commit-level Analysis

The strict 2026-11-23 → 2026-11-30 window contains **zero** commits in the
observed checkout. The review scope was therefore widened to the 46 commits
between the previous scheduled scan (2026-08-31) and the current head
(2026-10-26).

The most recent commit on `origin/main` at the time of the scan is:

```
07d878beee199568dbfa7698686ca1999addb7c8
Author: Steven Zimmerman, CPA <15812269+EffortlessSteven@users.noreply.github.com>
Date:   Mon Oct 26 13:40:00 -0400
Subject: fix(ci): retain renamed paths in affected selectors (#771)
```

The 46 commits in scope, with the security assessment for each group:

| Commit | Subject | Security assessment |
|--------|---------|---------------------|
| `07d878be` | fix(ci): retain renamed paths in affected selectors (#771) | STRIDE-neutral. Adds `cargo test --locked -p xtask ci_plan --verbose` to a `ci/proof.toml` proof scope and escapes dynamic fields in human affected reports. No trust boundary change. |
| `e79d82d9` | fix(gate): preserve other runs' target directories (#770) | STRIDE-neutral. CI gate target-directory handling. |
| `3e3dc2e0` | docs: clarify same-session review and evidence reuse (#769) | STRIDE-neutral. Documentation. |
| `46b8963c` | fix(ci): require exact qualification requests and share work deadline (#737) | **STRIDE-positive (Tampering / Elevation of Privilege).** Adds `scripts/ci_qualification.py`. The validator binds the request to the native event: allowlisted repository, open PR targeting `main`, full lowercase 40-hex `head_sha`/`base_sha`/`merge_sha` matching live `git ls-remote` refs and `GITHUB_SHA`/`GITHUB_WORKFLOW_SHA`, a `ci:qualify` label event, and a shared 20-minute deadline. Malformed, stale, expired, and wrong-source requests refuse before heavyweight proof. No `shell=True`; the PR number is validated against `^[1-9][0-9]*$` before interpolation into the `git ls-remote` argument list. The shared deadline can only be tightened (`min`), never loosened. |
| `33f6f232` | fix(context): explain empty selections and budget recovery (#732) | STRIDE-neutral. User-facing guidance text. |
| `83078a81` | perf(format): format HTML rows into a preallocated buffer (#733) | STRIDE-positive (DoS, incidental). Preallocation reduces allocation churn in HTML rendering. |
| `0aa2dd06` | fix(deps): upgrade ZIP to 9.0.5 with archive regressions (#735) | **Introduces VULN-001.** Upgrades `zip` to 9.0.5 with `default-features = false, features = ["deflate"]`, adapts the fallible filename API, and adds the `snapshot_from_zip_bytes` codec adapter. The admission engine itself is strong: name validation, non-regular entry rejection, duplicate rejection, four fail-closed caps, a bounded read ceiling, and a running total guard, with tests covering host-file isolation for outside symlinks, privileged mode metadata, under-declared deflated sizes, and UTF-8/CP437 name decoding. The weakness was in the FFI options layer, not the engine. |
| `d35f968e` | fix(gate): propagate JSON stdout I/O failures (#723) | STRIDE-neutral to positive. Fails closed on stdout write errors instead of reporting success. |
| `92122cbf` | fix(git): reap history children on limits and read errors (#724) | **STRIDE-positive (DoS).** `collect_history` previously waited for an unused `git log` on the early-limit path and dropped the `Child` without killing or waiting on the read-error path, leaving an orphaned process and a self-induced broken-pipe failure. `HistoryChild` now owns the child and kills/waits it on every terminal path, including stdout and read errors; reaching the requested limit now succeeds. |
| `f490b40c` | fix(cli): treat explicit command paths as inputs during recovery (#719) | STRIDE-neutral. Recovery classification. |
| `12164b70` | fix(analysis): stabilize integrity hashes for colon-prefixed paths | STRIDE-neutral. Hash stability for a path edge case. |
| `873442d7` | fix(diff): keep Git worktree chatter out of report stdout (#717) | STRIDE-positive (Information Disclosure, incidental). Keeps stderr chatter out of the report payload. |
| `c8c34fe3` | fix(tools): return stdout errors without panicking (#715) | STRIDE-neutral. |
| `10e51f92` | fix(check-ignore): preserve Git unignore decisions (#713) | STRIDE-neutral. |
| `93e1ce27` | fix(config): expose failed legacy JSON sources for recovery (#708) | STRIDE-neutral. |
| `bf4a1f0d` | fix(cli): reject unmatched selected profiles before receipts (#706) | STRIDE-neutral. |
| `6e0122ae` | test(context): preserve required-read path identities on Windows (#704) | STRIDE-neutral (test). |
| `44a3bd6a` | fix(scan): reject incomplete reads before complete receipts (#702) | **STRIDE-positive (Repudiation / Tampering).** A Tokei-marked incomplete scan is now rejected before serializing a complete-looking receipt. |
| `7bc1d669` | perf(scan): skip byte-identical canonical report rebasing (#700) | STRIDE-neutral (performance). Preserves the most-specific/last-equal-depth rebasing logic for alias and mixed roots. |
| `5726ac68` | docs(first-use): gate saved analysis metrics instead of manifest (#701) | STRIDE-neutral. Documentation. |
| `fbf99ed1` | fix(context): bound HeadTail bytes and retained memory (#695) | **STRIDE-positive (DoS).** HeadTail output is now bounded by actual emitted bytes rather than a line-density estimate, so a single giant line cannot escape the allowance. UTF-8 boundaries are preserved without split sequences or replacement characters. |
| `bfb509d7` | fix(ci): write usable observability clock markers (#694) | STRIDE-neutral. CI observability. |
| `33c44b02` | fix(bundle): fail required selected input reads (#693) | **STRIDE-positive (Tampering).** A missing selected input fails closed with no partial manifest or receipt. |
| `40bb56cf` | fix(release): fail closed on contradictory consumer evidence (#683) | **STRIDE-positive (Repudiation).** Contradictory consumer evidence fails closed. |
| `5f5ca66c` | fix(proof): map run_diff into CLI scope (#669) | STRIDE-neutral. Proof scope mapping. |
| `38b58995` | fix(run): exclude retained output artifacts from scans (#666) | STRIDE-neutral. |
| `31f16b7d` | fix(cli): report invalid selected lang profile format (#665) | STRIDE-neutral. |
| `507dc4fa` | fix(cli): recover file-valued handoff output path (#664) | STRIDE-neutral. |
| `f3404c29` | fix(cli): recover export output path errors (#663) | STRIDE-neutral. |
| `89df0882` | fix(cli): align Run and Render analysis feature guards (#662) | STRIDE-neutral. |
| `4c0bd3f9` | fix(cli): select recovery before pathname heuristics (#661) | STRIDE-positive (Information Disclosure, incidental). Recovery selection precedes pathname heuristics. |
| `bd965f97` | fix(cli): recover directory baselines with file-selection guidance (#660) | STRIDE-neutral. |
| `06657cf0` | fix(cli): recover corrupt UTF-8 baselines without keyword advice (#659) | STRIDE-positive (Information Disclosure). |
| `038d017e` | fix(context): preserve head-tail I/O causes (#657) | STRIDE-neutral. |
| `8e734bff` | fix(cli): keep check-ignore path failures local (#656) | STRIDE-positive (Information Disclosure). |
| `fe37ac6a` | fix(proof): require and route CLI recovery evidence (#655) | STRIDE-neutral. |
| `b6cec604` | fix(cli): keep local file paths out of network recovery hints (#654) | **STRIDE-positive (Information Disclosure).** A local file failure is now classified before network-word matching. `classify_recovery` inspects the native `std::io::Error` cause rather than the rendered message, so a local pathname containing "timeout", "rate_limit", "http 429", or "network error" cannot produce upstream-service advice. `crates/tokmd/tests/file_path_recovery_w904.rs` drives missing/denied/read/create/open/resolve paths under `rate_limit/` and `timeout/` directories and asserts the transient and rate-limit hints are absent, while genuine typed timeouts and real HTTP 429 still produce them. |
| `abd89cf5` | fix(cli): preserve parser recovery and gate error causes (#653) | STRIDE-neutral. |
| `652ed4ca` | fix(cli): give missing files and output directories actionable recovery (#652) | STRIDE-neutral. |
| `93dc2b91` | docs(cli): clarify scan and TOML config selectors (#649) | STRIDE-neutral. Documentation. |
| `8358a091` | fix(tokmd): report invalid selected TOML config (#648) | STRIDE-neutral. |
| `4241d838` | docs(security): record August 31 manual scan with bounded coverage (#626) | STRIDE-neutral. Prior scan report. |
| `65eabd79` | docs(security): record August 24 manual review and advisory scope (#623) | STRIDE-neutral. Prior scan report. |
| `7f0d675d` | ci(gate): run the required Cargo proof locked (#625) | **STRIDE-positive (Tampering).** The required Cargo proof runs with `--locked`. |
| `e3323ff8` | chore(deps): bump the github-actions group across 1 directory with 3 updates (#629) | STRIDE-neutral to negative. Dependabot group bump: `actions/upload-artifact` 4.6.2 → 7.0.1, `docker/setup-qemu-action` 4.2.0 → 4.3.0, `cachix/install-nix-action` 31.11.0 → 31.11.1. Left the residual tag-pinned set in OBS-003. |
| `6c5aae9e` | chore(deps): bump the rust-minor-patch group across 1 directory with 14 updates (#628) | STRIDE-neutral. Patch-level Rust dependency bumps, including `pyo3` 0.29.1 → 0.29.2 (fixes a PyPy crash on `pyclass` dealloc and a `free-threaded` `PyType_FromMetaclass` off-by-one), `wasm-bindgen-test` 0.3.76 → 0.3.77, `ignore` 0.4.31 → 0.4.33, `syn` 3.0.3 → 3.0.4. |

**Security-critical files re-read in place:**

- `crates/tokmd-io-port/src/archive.rs` — full admission engine and codec
  adapter reviewed. `validate_and_normalize_name` rejects empty/NUL names,
  leading `/` or `\`, drive prefixes, and `..` components after unifying
  separators. `classify_zip_entry` maps unix type bits other than
  `S_IFREG`/`S_IFDIR` to `EntryKind::Other`, which is rejected. Caps are
  enforced fail-closed on the first violation with no partial snapshot.
- `crates/tokmd-core/src/ffi/byte_mode.rs` — **the VULN-001 site**, now
  patched to clamp caller-supplied limits.
- `crates/tokmd-core/src/ffi/inputs.rs` —
  `validate_in_memory_input_path` covers empty / >4 KiB / control / absolute
  / Windows drive / `..` / all-`.` paths.
- `crates/tokmd-core/src/ffi/parse.rs` — strict field decoders; type mismatch
  → `TokmdError::invalid_field`.
- `crates/tokmd-scan/src/path/bounded_path.rs` — `BoundedPath` enforces the
  canonical under-root invariant; rejects `..` at any position and
  RootDir/Prefix components.
- `crates/tokmd-git/src/command.rs`, `crates/tokmd-git/src/refs.rs`,
  `crates/tokmd-git/src/lib.rs` — env isolation, ref validation, and the
  `HistoryChild` reaping contract all verified in place.
- `crates/tokmd/src/error_hints.rs` — recovery classification order and the
  `stable_local_failure` gate verified in place.
- `crates/tokmd/src/context_pack/render/head_tail.rs`,
  `head_tail_bounds.rs` — actual-byte allowance verified.
- `crates/tokmd/src/context_pack/required_reads.rs` — required-read
  enforcement is fail-closed; the manifest/receipt are not published on a
  failed read.
- `crates/tokmd-format/src/redact/mod.rs` — BLAKE3 short hash with extension
  allowlist.
- `crates/tokmd-analysis/src/content/mod.rs` — `ContentLimits` with
  `DEFAULT_MAX_FILE_BYTES = 128 KiB` plus a total `max_bytes` ceiling.
- `crates/tokmd-cockpit/src/supply_chain.rs` — `parse_audit_output` returns
  `Pending` on malformed JSON; `pending_supply_chain_gate` returns `Pending`
  (never `Pass`) when `cargo audit` is missing.
- `scripts/ci_budget.py`, `scripts/ci_qualification.py`,
  `scripts/release_consumer_smoke_aggregate.py` — no `shell=True`, no
  `os.system`, no `eval`/`exec`, no `pickle`, no unsafe YAML load. Repository
  allowlist, strict SHA/PR validation, fail-closed aggregation.
- `web/runner/messages.js` — `isArchiveRunArgsForMode` key allowlist excludes
  `archive_limits`.
- `deny.toml`, `Cargo.lock` — `RUSTSEC-2020-0163` ignore for transitive
  `term_size` unchanged; license allowlist unchanged; `zip` 9.0.5 with
  deflate-only features.
- `Cargo.toml` — workspace lints unchanged.

## Patches Generated

One patch was generated and applied for VULN-001.

**Files changed by the patch:**

| File | Change |
|------|--------|
| `crates/tokmd-io-port/src/archive.rs` | Added `ArchiveLimits::tightened` (clamps each field to the default; floor of 1 byte on `max_entry_size`); updated the type-level doc to state that the defaults are a floor; added three unit tests. |
| `crates/tokmd-core/src/ffi/byte_mode.rs` | `parse_archive_limits` now uses `ArchiveLimits::tightened`; updated the `archive_limits` option doc to state that a supplied value may only tighten a cap. |
| `crates/tokmd-core/tests/archive_zip_ffi_bytemode.rs` | Added three regression tests locking the clamp behavior through the public FFI. |

**Validation performed on the patch:**

| Check | Result |
|-------|--------|
| `cargo fmt-check` | pass |
| `cargo clippy --locked -p tokmd-io-port -p tokmd-core --all-features --all-targets -- -D warnings` | pass |
| `cargo test --locked --all-features` | pass — 519 test-result groups, exit 0, zero failures |
| `cargo test --locked -p xtask --all-features` | pass — 36 passed, 0 failed |
| `cargo --locked xtask proof-policy --check` | pass — 93 scopes, 1 allowlist, 1 fixture blob rule, 1 dependency boundary rule |
| Pre-fix exploit reproduction (public FFI, 8 MiB deflate bomb) | admitted, `ok=true`, receipt produced |
| Post-fix exploit reproduction (identical payload and options) | rejected, `ok=false`, `compression ratio (8388608/8157) exceeds limit 100` |

## Next Scan

The next scheduled security scan runs Monday, 2026-12-07 via
`.github/workflows/droid-security-scan.yml` (cron `0 8 * * 1`).

## Appendix

### Threat Model

- **Status:** Regenerated this scan.
- **Location:** `.factory/threat-model/threat-model.md`
- **Previous Last Modified:** 2026-08-02 (120 days old — past the 90-day
  regeneration window, so the workflow required regeneration rather than
  reuse)
- **Regenerated:** 2026-11-30
- **Methodology:** STRIDE
- **Next review:** 2027-02-28, or earlier if scope changes
- **Changes folded in:** four new trust boundaries (TB-11 untrusted archive
  bytes → admission engine, TB-12 caller-supplied options → ingestion limits,
  TB-13 CI workflow → Python CI control scripts, TB-14 CI qualification
  request → privileged proof lanes); new STRIDE rows for archive path
  traversal, archive symlink escape, command injection in the CI Python
  scripts, CI qualification tampering and receipt spoofing, local-path
  leakage into network recovery hints, unbounded HeadTail buffering, CI job
  overrun and orphaned child trees, and CI proof lanes triggered by untrusted
  requests; the git child-lifecycle defense added to Standing Defenses; the
  contradictory branch-protection approval text in the prior version
  corrected to match the inspected `.github/settings.yml`; the mixed
  action-pinning inventory reconciled with the current workflow tree.

### Scan Metadata

- **Strict window:** 2026-11-23 → 2026-11-30 — **zero** commits in the
  observed checkout.
- **Review interval:** 2026-08-31 → 2026-10-26 — 46 commits, 121 unique
  changed paths. All 46 are recorded in the commit-level analysis above.
- **Head reviewed:** `07d878beee199568dbfa7698686ca1999addb7c8` (2026-10-26).
- **Checkout history:** arrived as a shallow clone (depth 1, single squashed
  commit). `git fetch --unshallow origin main` recovered 2,325 commits before
  scope was established. The commits named in prior reports were not
  reachable before the fetch.
- **Window completeness:** The strict window is empty because no commits
  landed between 2026-10-26 and the scan date, not because history was
  missing. This is stated as an observed fact about the fetched
  `origin/main`, not as a claim that no other branch or PR exists.
- **Automated scanners:** none executed (no Semgrep, CodeQL, or fresh
  `cargo audit` advisory sweep in this environment). `cargo-deny` configuration
  and the committed `deny.toml` were reviewed by inspection.
- **Scan Duration:** ~55m (fetch, scope establishment, focused diff review,
  exploit reproduction and fix, full test-suite validation)
- **Skills Used:** threat-model-generation (manual, STRIDE),
  commit-security-scan (manual, STRIDE), vulnerability-validation (manual,
  with executable end-to-end exploit reproduction and fix verification),
  security-review (manual, patch generation and validation)
- **Manual Reviewers:** 1 (Droid scheduled security scan)
- **False Positive Filter:** applied — see Observations above. The single
  finding was confirmed by execution before and after the fix rather than by
  inspection alone.

### References

- [CWE Database](https://cwe.mitre.org/)
- [STRIDE Threat Model](https://docs.microsoft.com/en-us/azure/security/develop/threat-modeling-tool-threats)
- [OWASP Top 10](https://owasp.org/www-project-top-ten/)
- [Rust Security Advisory Database](https://rustsec.org/)
- [CII Best Practices](https://www.bestpractices.dev/)
- Repository security policy: `SECURITY.md`
- Repository threat model: `.factory/threat-model/threat-model.md`
- Previous scans: `.factory/security/reports/security-report-2026-06-01.md`,
  `.factory/security/reports/security-report-2026-06-08.md`,
  `.factory/security/reports/security-report-2026-06-29.md`,
  `.factory/security/reports/security-report-2026-07-06.md`,
  `.factory/security/reports/security-report-2026-07-13.md`,
  `.factory/security/reports/security-report-2026-07-20.md`,
  `.factory/security/reports/security-report-2026-07-27.md`,
  `.factory/security/reports/security-report-2026-08-03.md`,
  `.factory/security/reports/security-report-2026-08-10.md`,
  `.factory/security/reports/security-report-2026-08-17.md`,
  `.factory/security/reports/security-report-2026-08-24.md`,
  `.factory/security/reports/security-report-2026-08-31.md`
