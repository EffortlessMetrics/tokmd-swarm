# Threat Model — tokmd-swarm

**Generated:** 2026-11-30
**Scope:** Repository-wide STRIDE analysis for `EffortlessMetrics/tokmd-swarm`
**Methodology:** STRIDE (Microsoft Threat Modeling)
**Last Reviewed:** 2026-11-30
**Previous Review:** 2026-08-02 (120 days — regenerated, past the 90-day window)

## 1. System Overview

**tokmd** is a Rust workspace that wraps the `tokei` library to generate
"inventory receipts" and analytics of code repositories. It produces:

- Human-readable summaries (Markdown, TSV)
- Machine-friendly datasets (JSON, JSONL, CSV, CycloneDX SBOM)
- Library facades for Python, Node.js, and WASM consumers
- A CLI binary (`tokmd`) and library API (`tokmd-core`)

**Distribution surfaces:**

| Surface | Mechanism | Trust boundary |
|---------|-----------|----------------|
| CLI binary `tokmd` | Local execution, package managers (cargo, brew, AUR, Docker) | User → tool |
| `tokmd-core` Rust library | Crates.io, source builds | Library user → tool |
| `tokmd-core` byte FFI (`run_json_bytes`) | Library/WASM callers | Caller options + untrusted archive bytes → tool |
| `tokmd-python` (PyO3) | PyPI | Python user → tool |
| `tokmd-node` (napi-rs) | npm | JS user → tool |
| `tokmd-wasm` (wasm-bindgen) | npm (browser/worker) | Web user → tool |
| `tokmd-wasm` byte binding (`runJsonBytes`) | npm (browser/worker) | Browser options + uploaded ZIP → tool |
| GitHub Action `action.yml` | GitHub Marketplace | CI pipeline → tool |
| Sensor envelope output | CI artifact consumption | CI → downstream consumers |

## 2. Trust Boundaries

| ID | Boundary | Crossed by |
|----|----------|------------|
| TB-1 | User shell → CLI argv | CLI flags, paths, globs |
| TB-2 | Untrusted repository contents → tokmd file walker | Filesystem, symlinks, `.gitignore` |
| TB-3 | tokmd → external `git` binary | `git log`, `git diff`, `git rev-parse` (via `std::process::Command`) |
| TB-4 | tokmd → external `cargo` binary | `cargo audit` (cockpit supply-chain gate) |
| TB-5 | Python/Node → tokmd FFI | JSON-string args to `run_json()` |
| TB-6 | CI workflow → repository secrets | `secrets.*` (e.g., `MINIMAX_API_KEY`, `FACTORY_API_KEY`) |
| TB-7 | Scanner → output destination | User-specified `--output`, `--bundle-dir`, `--log` paths |
| TB-8 | Untrusted inputs (paths) → inclusion policy | `--paths`, `--include`, in-memory `inputs[]` |
| TB-9 | In-memory mode → boundary path canonicalization | ReDoS on path normalization |
| TB-10 | WASM host → in-memory filesystem | Sandboxed JS environment |
| TB-11 | **Untrusted archive bytes → archive admission engine** | ZIP central directory, entry names, deflate streams |
| TB-12 | **Caller-supplied options → archive ingestion limits** | `archive_limits` object in the byte FFI |
| TB-13 | **CI workflow → Python CI control scripts** | `scripts/ci_budget.py`, `scripts/ci_qualification.py` |
| TB-14 | **CI qualification request → privileged proof lanes** | `ci:qualify` label manifest, `GITHUB_EVENT_PATH` |

## 3. STRIDE Analysis

### Spoofing (S)

| Threat | Severity | Mitigation | Residual risk |
|--------|----------|------------|---------------|
| Fake git history impersonation | LOW | Git is invoked as a subprocess; tokmd reads stdout, not metadata. No trust placed in commit author fields beyond display. | Author field displayed in receipts; do not gate on it. |
| Impersonation via FFI arg fields | LOW | Strict JSON parsing with explicit type validation in `tokmd-core/src/ffi/parse.rs` rejects type mismatches. | Low — caller controls input. |
| GitHub Action impersonation | LOW | Actions pinned by SHA where they are security-relevant (`actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1`, custom `EffortlessMetrics/droid-action-safe@7c1377ccbacddc95560d1570547a5baa51de01ec`). | **MEDIUM — pinning is still mixed.** Several references remain tag-pinned (`actions/upload-artifact@v7.0.1`, `Swatinem/rust-cache@v2`, `taiki-e/install-action@v2`, `actions/setup-node@v7`, `dtolnay/rust-toolchain@stable`). See OBS-003. |
| Spoofed CI qualification request | LOW | `scripts/ci_qualification.py` binds the request to the native event: the repository must be one of two allowlisted shared repositories, the PR must be open and target `main`, and `head_sha`/`base_sha`/`merge_sha` must be full lowercase 40-hex SHAs that match the live `git ls-remote` refs and the native `GITHUB_SHA`/`GITHUB_WORKFLOW_SHA`. | LOW — the validator is strict and fail-closed. |

**Result:** One `medium` residual risk from mixed action pinning (OBS-003). All other spoofing vectors are mitigated.

### Tampering (T)

| Threat | Severity | Mitigation | Residual risk |
|--------|----------|------------|------------|
| Unsanitized git refs becoming shell args | HIGH (if reached) → MITIGATED | `tokmd-git/src/command.rs` uses `Command::new("git").arg()` (not shell). `tokmd-git/src/refs.rs::env_base_ref_is_safe` rejects `--`, whitespace, control, and `\\` in refs. `--end-of-options` separator used. `GIT_REPO_SHAPING_ENV` is `env_remove`'d. | LOW — defense in depth applied. |
| Path traversal via scan roots | HIGH (if reached) → MITIGATED | `tokmd-scan/src/path/bounded_path.rs` rejects empty paths, `..` segments, absolute paths. `ValidatedRoot` requires canonicalization. `BoundedPath::existing_relative` enforces `ensure_under_root`. | LOW — tested. |
| Path traversal via FFI in-memory inputs | HIGH (if reached) → MITIGATED | `tokmd-core/src/ffi/inputs.rs::validate_in_memory_input_path` rejects: empty, >4096 bytes, control chars, leading `/` or `\\`, Windows drive prefixes, `..` segments, all-`.` paths. | LOW — exhaustive rejection. |
| Path traversal via archive entry names | HIGH (if reached) → MITIGATED | `tokmd-io-port/src/archive.rs::validate_and_normalize_name` rejects empty/NUL names, leading `/` or `\\`, drive prefixes, and `..` components after unifying separators. Non-regular entries (symlink, device, FIFO, socket) are rejected by `classify_zip_entry` → `EntryKind::Other`. Case-insensitive duplicate paths are rejected. | LOW — extraction never touches the host filesystem; entries are staged in `MemFs`. |
| Archive symlink escape to host files | HIGH (if reached) → MITIGATED | ZIP entries with unix type bits other than `S_IFREG`/`S_IFDIR` are classified `Other` and rejected. Verified by `rejects_outside_symlinks_without_touching_host_files`, which asserts the host file is untouched and that no host path is created. | LOW. |
| File content write at attacker-chosen path | MEDIUM (if reached) → MITIGATED | `tokmd/src/commands/run.rs` writes to user-provided `--output-dir` or `.runs/tokmd/<id>/` (no traversal). `--output`, `--bundle-dir`, `--log` are added to exclude patterns to prevent recursive read. | LOW — output dirs are user-chosen. |
| Cargo lockfile tampering | MEDIUM | `tokmd-cockpit/src/supply_chain.rs` invokes `cargo audit --json` and parses structured output. `parse_audit_output` tolerates malformed JSON by returning `Pending`, never `Pass`. | LOW — supply-chain evidence is informational. |
| Workspace lint bypass via file mutation | LOW | `cargo xtask lint-fix` and `cargo xtask gate --check` run as pre-push hooks. CI requires both. `policy/no-panic-allowlist.toml` is a large explicit allowlist. | LOW. |
| Injection into .tokeignore / config files | LOW | `.tokeignore` patterns are passed to `tokei`/`ignore` crate, not eval'd. `ConfigMode::Auto` reads tokei config files; `ConfigMode::None` skips. | LOW. |
| **Command injection in the new CI Python scripts** | HIGH (if reached) → MITIGATED | `scripts/ci_budget.py` and `scripts/ci_qualification.py` never use `shell=True`; `subprocess.Popen`/`subprocess.run` receive argument lists. `ci_qualification.py` validates `pull_request` against `^[1-9][0-9]*$` and the repository against a two-entry allowlist before interpolating into the `git ls-remote` argument list. `ci_budget.py` runs commands under `start_new_session=True` and drives an owned process group with `os.killpg`, so it can bound and reap a whole child tree. | LOW. |
| **Tampering with CI qualification admission** | MEDIUM | `scripts/ci_qualification.py` refuses malformed, stale, expired, wrong-repository, and wrong-source requests before any heavyweight proof lane runs. `ci_qualification.py` writes to `GITHUB_OUTPUT`/`GITHUB_ENV` only after admission succeeds. The shared deadline is re-validated locally and can only be tightened (`min`), never loosened. | LOW — fail-closed by construction. |

**Result:** All `high`/medium tampering vectors are mitigated with defense in depth.

### Repudiation (R)

| Threat | Severity | Mitigation | Residual risk |
|--------|----------|------------|---------------|
| "I never ran that scan" claims | LOW | Receipts include `schema_version`, `generated_at_ms`, scan args, and tool metadata. JSON outputs are signed by inclusion in audit pipelines. | LOW — receipts are not cryptographically signed. |
| Audit log tampering | LOW | `cargo xtask gate --check` is the gate; receipts are deterministic. | LOW. |
| **CI qualification receipt spoofing** | LOW | `scripts/release_consumer_smoke_aggregate.py` aggregates release-consumer receipts fail-closed: a duplicate surface key is forced to `failed` regardless of filesystem enumeration order, a required surface with no receipt is forced to `failed`, and a job that did not complete successfully forces its surfaces to `failed` even if an uploaded receipt claims otherwise. | LOW. |

**Result:** LOW residual risk. Receipts are auditable but not signed.

### Information Disclosure (I)

| Threat | Severity | Mitigation | Residual risk |
|--------|----------|------------|------------|
| Secrets in redacted output | MEDIUM (if reached) → MITIGATED | `tokmd-format/src/redact/mod.rs` uses BLAKE3, 16-char prefix, with extension-preserving allowlist (`tokmd-format/src/redact/extensions.rs`). Reverts to bare hash for unknown/unsafe compound suffixes. | LOW — non-allowlisted extensions get bare hash. |
| Path disclosure via receipts | LOW | `--redact=paths|all` mode available. Receipts do not include file contents by default (only counts). | LOW. |
| File content disclosure via `--content` analysis | MEDIUM (if reached) → MITIGATED | `tokmd-analysis/src/content/mod.rs` uses `ContentLimits` (default `max_file_bytes=128KiB`, total `max_bytes`) to bound read. `is_text_like` check skips binary blobs. | LOW — content is read once into memory. |
| Environment variable leakage into receipts | MEDIUM (if reached) → MITIGATED | `tokmd-git/src/command.rs` strips `GIT_DIR`, `GIT_WORK_TREE`, `GIT_SSH`, `GIT_SSH_COMMAND`, `GIT_ASKPASS`, `GIT_PAGER`, `GIT_EDITOR`, `GIT_PROXY_COMMAND`, `GIT_EXTERNAL_DIFF` before spawning git. | LOW — env is not propagated to receipts. |
| Stderr exposure of repository internals | LOW | `git log` runs with `Stdio::null()` for stderr; only stdout is parsed. | LOW. |
| Information disclosure via error messages | LOW | Errors return `TokmdError` enum with typed codes; internal paths not exposed. | LOW. |
| **Local filesystem paths leaking into "network" recovery advice** | MEDIUM (if reached) → MITIGATED | `crates/tokmd/src/error_hints.rs` classifies a typed local recovery *before* any network-word matching. `classify_recovery` inspects the native `std::io::Error` cause, not the rendered message, so a local pathname containing "timeout", "rate_limit", "http 429", or "network error" cannot produce upstream-service advice. `stable_local_failure` gates the legacy string-only fallback. | LOW — verified by `crates/tokmd/tests/file_path_recovery_w904.rs`, which drives missing/denied/read/create/open/resolve paths under `rate_limit/` and `timeout/` directories and asserts the transient and rate-limit hints are absent, while genuine typed timeouts and real HTTP 429 still produce them. |

**Result:** All `medium`/high I-disclosure vectors mitigated.

### Denial of Service (D)

| Threat | Severity | Mitigation | Residual risk |
|--------|----------|------------|------------|
| Pathological regex via exclude patterns | MEDIUM (if reached) → MITIGATED | `tokmd-scan/src/exclude/` normalizes patterns. `tokmd-scan/src/walk/` uses bounded traversal. `tokmd-scan/src/lib.rs::scan` enforces `max_commits` / `max_commit_files` for git history. | LOW. |
| ReDoS in path normalization | LOW | `tokmd-format/src/redact/mod.rs::clean_path` uses bounded loops with `String::replace` for `/./`. Bounded by input length. | LOW. |
| Resource exhaustion via large git history | MEDIUM (if reached) → MITIGATED | `tokmd-git/src/lib.rs::collect_history` honors `max_commits` and `max_commit_files`. Streaming `BufReader` does not load full history. The direct git child is now terminated and reaped on the limit path and on stdout/read-error paths (`HistoryChild` owns the child; its `Drop` kills and waits when not yet reaped), so no zombie or orphaned `git log` accumulates. | LOW — descendant process trees and abrupt parent termination remain outside the proof. |
| Resource exhaustion via large file read | MEDIUM (if reached) → MITIGATED | `tokmd-analysis/src/content/mod.rs` enforces `DEFAULT_MAX_FILE_BYTES = 128 KiB` and a total `max_bytes` limit. | LOW. |
| **Zip bomb / decompression bomb via archive ingestion** | HIGH (if reached) → MITIGATED, with a caller-override caveat | `tokmd-io-port/src/archive.rs` enforces per-entry (`max_entry_size`, default 64 MiB), total (`max_total_size`, default 1 GiB), entry-count (`max_entries`, default 65,536), and compression-ratio (`max_ratio`, default 100x) caps, fail-closed on the first violation. `snapshot_from_zip_bytes` inflates each entry through a reader capped at `max_entry_size + 1` bytes so an oversized entry is detected without materializing its full declared payload, and a running total guard bounds peak decode memory. | **MEDIUM — see OBS-009.** The `archive_limits` object in the byte FFI accepts any `u64`, including `u64::MAX`, so a caller can relax the caps and disable the zip-bomb defense. The browser runner's `isArchiveRunArgsForMode` key allowlist does not include `archive_limits`, so the browser UI path cannot inject it; the library/FFI path can. |
| Pathological FFI JSON payload | LOW | `serde_json::from_str` is recursive; no DoS-specific bounds. The 4 KiB path limit bounds `inputs[]`; arbitrary JSON `args` size is not bounded by the FFI layer itself. | MEDIUM — large-but-valid JSON could spike memory. Observed but not at severity threshold for a finding. |
| **Unbounded context HeadTail buffering** | MEDIUM (if reached) → MITIGATED | `crates/tokmd/src/context_pack/render/head_tail.rs` and `head_tail_bounds.rs` enforce an actual-byte allowance (`tokens * 4 + BODY_FRAMING_BOUND`) rather than a line-density estimate, so a single giant line cannot escape the bound. UTF-8 boundaries are preserved (no split sequences, no replacement characters) and the bound is enforced on actual emitted bytes. | LOW. |
| **CI job overrun / orphaned CI child trees** | MEDIUM (if reached) → MITIGATED | `scripts/ci_budget.py` refuses a budget above the 20-minute admission maximum, runs children with `start_new_session=True`, observes exit without reaping until the process group is settled, then `os.killpg` with `SIGTERM`, a bounded grace period, and `SIGKILL`. A missing `CI_BUDGET_MONO_NS` anchor raises and fails closed. | LOW. |
| Fuzz target coverage | LOW | 19 fuzz targets in `fuzz/` directory. | LOW. |

**Result:** All `medium`/high DoS vectors mitigated. Two residual `medium` observations: the archive limit override (OBS-009) and the unbounded FFI JSON envelope size (OBS-001, carried).

### Elevation of Privilege (E)

| Threat | Severity | Mitigation | Residual risk |
|--------|----------|------------|------------|
| Code execution via git hooks | MEDIUM (if reached) → MITIGATED | `GIT_REPO_SHAPING_ENV` (`GIT_DIR`, `GIT_WORK_TREE`, `GIT_SSH`, `GIT_SSH_COMMAND`, `GIT_ASKPASS`, `GIT_PAGER`, `GIT_EDITOR`, `GIT_PROXY_COMMAND`, `GIT_EXTERNAL_DIFF`) is `env_remove`'d before every git subprocess. Applied in `tokmd-git/src/command.rs`, `tokmd/src/git_support.rs`, and `tokmd-scan/src/walk/git.rs`. | LOW. |
| Code execution via Python `pyo3` bindings | MEDIUM (if reached) → MITIGATED | `tokmd-python/src/lib.rs` documents FFI safety invariants. `?` operator used for error propagation. `.expect()` prohibited in production. GIL released via `py.detach()` for long scans. | LOW. |
| Code execution via `Command::new` arg construction | HIGH (if reached) → MITIGATED | All `Command::new` invocations use `arg()` (not `args(&[user_string])` with shell metacharacters). No use of `sh -c` or `bash -c` in production code. Verified across `tokmd-git`, `tokmd-cockpit`. | LOW. |
| Privilege escalation via supply chain | MEDIUM | `Cargo.lock` is committed. `deny.toml` enforces advisory check (cargo-deny). `RUSTSEC-2020-0163` (transitive `term_size`) is documented as an upstream limitation. The `zip` codec is pulled in with `default-features = false, features = ["deflate"]` only, so no AES/bzip2/lzma/xz/zstd/ppmd codec is in the trust surface. | MEDIUM — transitive advisory remains. Observed but not at severity threshold for a finding. |
| Code execution via WASM host | MEDIUM (if reached) → MITIGATED | `tokmd-wasm` uses `MemFs` (no host fs). Sandboxed by the WASM runtime. | LOW. |
| **CI proof lane triggered by an untrusted request** | HIGH (if reached) → MITIGATED | The `ci:qualify` lane requires a deliberate label event whose manifest binds the native PR/head/base/merge identity and one shared 20-minute deadline; malformed, stale, expired, and wrong-source requests are refused before heavyweight proof. The shared validator binds exactly the swarm/publication repositories. The lane remains advisory and does not weaken the required `Tokmd Rust Result` context or the Cargo Deny block. | LOW. |

**Result:** All `high` elevation vectors mitigated. One supply-chain observation noted.

## 4. Out-of-Scope

- Issues in third-party crates (report upstream; not actionable here).
- Theoretical attacks without realistic exploitation paths.
- Performance regressions that are not denial-of-service.
- The `home` crate vendored at `vendor/home-0.5.12` (intentional temporary patch — `Cargo.toml` `[patch.crates-io]`).
- Self-DoS where the same caller supplies both the weakening options and the input they then cannot process (see OBS-009 for the cross-party variant that *is* in scope).

## 5. Standing Defenses

These defenses are baked into the workspace and should not regress:

1. **Workspace lints** (`Cargo.toml`): `unsafe_code = "forbid"`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"`, `unreachable = "deny"`, `dbg_macro = "deny"`, `unimplemented = "deny"`, `todo = "deny"`, plus a long list of correctness lints (numerical, file/process/path, async, etc.).
2. **Git subprocess isolation**: `git_cmd()` constructor strips `GIT_REPO_SHAPING_ENV` in all three call sites.
3. **Git child lifecycle**: `HistoryChild` owns the direct `git log` child and kills/waits it on every terminal path, including stdout and read errors.
4. **Git ref validation**: `env_base_ref_is_safe` plus the `--end-of-options` separator.
5. **FFI input validation**: `validate_in_memory_input_path` rejects every known bypass path; `MAX_IN_MEMORY_INPUT_PATH_BYTES = 4096`.
6. **Bounded path handling**: `BoundedPath` enforces the canonical under-root invariant.
7. **Strict JSON parsing**: `parse.rs` rejects type mismatches (no silent fallback to defaults); `run_json`/`run_json_bytes` require a top-level JSON object.
8. **Archive admission engine**: `tokmd-io-port/src/archive.rs` validates every entry name, rejects non-regular entries and duplicates, and enforces per-entry / total / count / ratio caps fail-closed. Decoding is bounded by a `max_entry_size + 1` read ceiling and a running total guard.
9. **Receipt schema versioning**: Per-family constants in `tokmd-types` (`SCHEMA_VERSION`, `COCKPIT_SCHEMA_VERSION`, `HANDOFF_SCHEMA_VERSION`, `CONTEXT_SCHEMA_VERSION`, `CONTEXT_BUNDLE_SCHEMA_VERSION`, and `ANALYSIS_SCHEMA_VERSION` in `tokmd-analysis-types`).
10. **Pinned GitHub Actions**: the security-relevant third-party actions (checkout, the custom Droid action, `actions/github-script`, `docker/setup-buildx-action`, `docker/login-action`, `docker/build-push-action`, `docker/setup-qemu-action`, `cachix/install-nix-action`, `actions/download-artifact`, `actions/setup-node`, `Swatinem/rust-cache`, `taiki-e/install-action`) are SHA-pinned. A residual set of tag-pinned references remains (OBS-003).
11. **License allowlist + advisory check**: `deny.toml` configures `cargo-deny`.
12. **Branch protection policy**: the checked-in settings require a PR approval with CODEOWNERS review and the `Tokmd Rust Result` status check. Live protection is repository-specific control-plane state and must be queried separately; the settings file is not proof that public `main` is currently protected.
13. **Constrained merge policy**: normal swarm and public development PRs use squash merges; the publication repository also permits deliberate two-parent merge commits for swarm imports so the shared graph is preserved. Direct pushes, unrelated merge commits, and force-pushes remain prohibited by operating policy and branch controls.
14. **CI control scripts**: `scripts/ci_budget.py` and `scripts/ci_qualification.py` avoid shell interpretation, allowlist the repository, validate SHA/PR inputs, and fail closed.
15. **No-panic policy**: `policy/no-panic-allowlist.toml` is an explicit allowlist enforced by the `no-panic-policy` lane.

## 6. Review Cadence

- **Regenerate when:** architecture changes, new external surface added, new subprocess invocation, or 90 days since last review.
- **Source:** weekly `droid-security-scan` workflow (`.github/workflows/droid-security-scan.yml`).
- **Owner:** EffortlessMetrics/tokmd-swarm maintainers.
- **Next review:** 2027-02-28, or earlier if scope changes.
