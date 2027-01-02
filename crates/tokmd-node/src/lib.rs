//! Node.js bindings for tokmd.
//!
//! This module provides napi-rs based Node.js bindings for the tokmd code analysis library.
//! All functions are async and return Promises.

#![deny(clippy::all)]

use napi::bindgen_prelude::*;
#[cfg(not(test))]
use napi_derive::napi;
use serde::Serialize;

/// Get the tokmd version string.
///
/// @returns The version of tokmd (e.g., "1.3.1")
///
/// @example
/// ```javascript
/// import { version } from '@tokmd/core';
/// console.log(version()); // "1.3.1"
/// ```
#[cfg_attr(not(test), napi)]
pub fn version() -> String {
    tokmd_core::ffi::version().to_string()
}

/// Get the JSON schema version.
///
/// @returns The current schema version for receipts
///
/// @example
/// ```javascript
/// import { schemaVersion } from '@tokmd/core';
/// console.log(schemaVersion()); // 2
/// ```
#[cfg_attr(not(test), napi)]
pub fn schema_version() -> u32 {
    tokmd_core::ffi::schema_version()
}

/// Run a tokmd operation with JSON arguments, returning a JSON string.
///
/// This is the low-level API that accepts and returns JSON strings.
/// For most use cases, prefer the convenience functions.
///
/// @param mode - The operation mode ("lang", "module", "export", "analyze", "diff", "version")
/// @param argsJson - JSON string containing the arguments
/// @returns Promise resolving to JSON string containing the result or error
///
/// @example
/// ```javascript
/// import { runJson } from '@tokmd/core';
/// const result = await runJson("lang", JSON.stringify({ paths: ["."] }));
/// const data = JSON.parse(result);
/// ```
fn encode_args<T: Serialize>(args: &T) -> Result<String> {
    serde_json::to_string(args).map_err(|e| Error::from_reason(format!("JSON error: {}", e)))
}

// N-API can represent an integral JS Number above u32::MAX as an f64.
// Restore its JSON integer representation before the core validates types.
// The object API accepts flat options and one level of per-mode settings.
// Avoid traversing file payloads or changing runJson's exact JSON input.
fn normalize_settings(args: &mut serde_json::Value) {
    if let Some(fields) = args.as_object_mut() {
        for field in fields.values_mut() {
            if let Some(group) = field.as_object_mut() {
                for entry in group.values_mut() {
                    normalize_unsigned(entry);
                }
            } else {
                normalize_unsigned(field);
            }
        }
    }
}

fn normalize_unsigned(value: &mut serde_json::Value) {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    if value.is_f64()
        && let Some(number) = value.as_f64()
        && (0.0..=MAX_SAFE_INTEGER).contains(&number)
        && number.fract() == 0.0
    {
        *value = serde_json::Value::from(number as u64);
    }
}

fn map_envelope_error(err: tokmd_envelope::ffi::EnvelopeExtractError) -> Error {
    Error::from_reason(err.to_string())
}

#[cfg(test)]
fn parse_envelope(result_json: &str) -> Result<serde_json::Value> {
    tokmd_envelope::ffi::parse_envelope(result_json).map_err(map_envelope_error)
}

async fn run_blocking<F>(f: F) -> Result<String>
where
    F: FnOnce() -> String + Send + 'static,
{
    // Run in a blocking task to not block the event loop
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::from_reason(format!("Task join error: {}", e)))
}

#[cfg_attr(not(test), napi)]
pub async fn run_json(mode: String, args_json: String) -> Result<String> {
    run_blocking(move || tokmd_core::ffi::run_json(&mode, &args_json)).await
}

fn parse_and_extract(result_json: Result<String>) -> Result<serde_json::Value> {
    let result_json = result_json?;
    tokmd_envelope::ffi::extract_data_from_json(&result_json).map_err(map_envelope_error)
}

async fn run_with_args_json(mode: String, args_json: Result<String>) -> Result<serde_json::Value> {
    let args_json = args_json?;
    let result_json = run_blocking(move || tokmd_core::ffi::run_json(&mode, &args_json)).await;
    parse_and_extract(result_json)
}

fn options_or_empty(options: Option<serde_json::Value>) -> serde_json::Value {
    options.unwrap_or_else(|| serde_json::json!({}))
}

#[cfg(test)]
fn extract_envelope(envelope: serde_json::Value) -> Result<serde_json::Value> {
    tokmd_envelope::ffi::extract_data(envelope).map_err(map_envelope_error)
}

/// Run a tokmd operation and return the result as a JavaScript object.
///
/// @param mode - The operation mode ("lang", "module", "export", "analyze", "diff", "version")
/// @param args - Object containing the arguments
/// @returns Promise resolving to the result object (the `data` field from the response envelope)
/// @throws Error if the operation fails
///
/// @example
/// ```javascript
/// import { run } from '@tokmd/core';
/// const result = await run("lang", { paths: ["."], top: 10 });
/// console.log(result.rows[0].lang);
/// ```
#[cfg_attr(not(test), napi)]
pub async fn run(mode: String, args: serde_json::Value) -> Result<serde_json::Value> {
    let mut args = args;
    normalize_settings(&mut args);
    run_with_args_json(mode, encode_args(&args)).await
}

/// Scan paths and return a language summary.
///
/// @param options - Scan options
/// @param options.paths - List of paths to scan (default: ["."])
/// @param options.top - Show only top N languages (0 = all, default: 0)
/// @param options.files - Include file counts (default: false)
/// @param options.children - How to handle embedded languages ("collapse" or "separate")
/// @param options.redact - Redaction mode ("none", "paths", "all")
/// @param options.excluded - List of glob patterns to exclude
/// @param options.hidden - Include hidden files (default: false)
/// @returns Promise resolving to language receipt
///
/// @example
/// ```javascript
/// import { lang } from '@tokmd/core';
/// const result = await lang({ paths: ["src"], top: 5 });
/// for (const row of result.rows) {
///   console.log(`${row.lang}: ${row.code} lines`);
/// }
/// ```
#[cfg_attr(not(test), napi(ts_args_type = "options?: LangOptions"))]
pub async fn lang(options: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let args = options_or_empty(options);
    run("lang".to_string(), args).await
}

/// Scan paths and return a module summary.
///
/// @param options - Scan options
/// @param options.paths - List of paths to scan (default: ["."])
/// @param options.top - Show only top N modules (0 = all, default: 0)
/// @param options.module_roots - Top-level directories as module roots
/// @param options.module_depth - Path segments to include for module roots (default: 2)
/// @param options.children - How to handle embedded languages
/// @param options.redact - Redaction mode
/// @returns Promise resolving to module receipt
///
/// @example
/// ```javascript
/// import { module } from '@tokmd/core';
/// const result = await module({ paths: ["."], module_roots: ["crates"] });
/// ```
#[cfg_attr(
    not(test),
    napi(js_name = "module", ts_args_type = "options?: ModuleOptions")
)]
pub async fn module_fn(options: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let args = options_or_empty(options);
    run("module".to_string(), args).await
}

/// Scan paths and return file-level export data.
///
/// @param options - Export options
/// @param options.paths - List of paths to scan
/// @param options.format - Output format ("jsonl", "json", "csv", "cyclonedx")
/// @param options.min_code - Minimum lines of code to include (default: 0)
/// @param options.max_rows - Maximum rows to return (0 = unlimited)
/// @param options.meta - Include a meta record in JSON/JSONL output (default: true)
/// @param options.strip_prefix - Strip this prefix from output paths (optional)
/// @returns Promise resolving to export receipt
///
/// @example
/// ```javascript
/// import { exportData } from '@tokmd/core';
/// const result = await exportData({ paths: ["src"], min_code: 10 });
/// console.log(`Found ${result.rows.length} files`);
/// ```
#[cfg_attr(
    not(test),
    napi(js_name = "export", ts_args_type = "options?: ExportOptions")
)]
pub async fn export_fn(options: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let args = options_or_empty(options);
    run("export".to_string(), args).await
}

/// Run analysis on paths and return derived metrics.
///
/// @param options - Analysis options
/// @param options.paths - List of paths to scan
/// @param options.preset - Analysis preset ("receipt", "health", "risk", etc.)
/// @param options.window - Context window size in tokens
/// @param options.git - Force enable/disable git metrics
/// @param options.effort_model - Effort model for estimate calculations
/// @param options.effort_layer - Effort report layer
/// @param options.effort_base_ref - Base reference for effort delta computation
/// @param options.effort_head_ref - Head reference for effort delta computation
/// @param options.effort_monte_carlo - Enable Monte Carlo uncertainty for effort estimation
/// @param options.effort_mc_iterations - Monte Carlo iterations for effort estimation
/// @param options.effort_mc_seed - Monte Carlo seed for effort estimation
/// @returns Promise resolving to analysis receipt
///
/// @example
/// ```javascript
/// import { analyze } from '@tokmd/core';
/// const result = await analyze({ paths: ["."], preset: "health" });
/// if (result.derived) {
///   console.log(`Doc density: ${result.derived.doc_density.total.ratio}`);
/// }
/// ```
#[cfg_attr(not(test), napi(ts_args_type = "options?: AnalyzeOptions"))]
pub async fn analyze(options: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let args = options_or_empty(options);
    run("analyze".to_string(), args).await
}

/// Run cockpit PR metrics analysis.
///
/// @param options - Cockpit options
/// @param options.base - Base ref to compare from (default: "main")
/// @param options.head - Head ref to compare to (default: "HEAD")
/// @param options.range_mode - Range mode ("two-dot" or "three-dot")
/// @param options.baseline - Optional baseline file path for trend comparison
/// @returns Promise resolving to cockpit receipt
///
/// @example
/// ```javascript
/// import { cockpit } from '@tokmd/core';
/// const result = await cockpit({ base: "main", head: "HEAD" });
/// console.log(`Health: ${result.code_health.score}`);
/// ```
#[cfg_attr(not(test), napi(ts_args_type = "options?: CockpitOptions"))]
pub async fn cockpit(options: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let args = options_or_empty(options);
    run("cockpit".to_string(), args).await
}

/// Compare two receipts or paths and return a diff.
///
/// @param options - Diff options
/// @param options.from - Base receipt file or path to scan
/// @param options.to - Target receipt file or path to scan
/// @returns Promise resolving to diff receipt
///
/// @example
/// ```javascript
/// import { diff } from '@tokmd/core';
/// const result = await diff({ from: "old_receipt.json", to: "new_receipt.json" });
/// console.log(`Total delta: ${result.totals.delta_code} lines`);
/// ```
#[cfg_attr(not(test), napi(ts_args_type = "options?: DiffOptions"))]
pub async fn diff(options: Option<serde_json::Value>) -> Result<serde_json::Value> {
    let args = options_or_empty(options);
    run("diff".to_string(), args).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io;

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    fn runtime() -> io::Result<tokio::runtime::Runtime> {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .build()
    }

    fn make_repo(contents: &str) -> io::Result<tempfile::TempDir> {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src)?;
        std::fs::write(src.join("lib.rs"), contents)?;
        Ok(dir)
    }

    fn check_error<T>(outcome: Result<T>, expected: &str) -> TestResult {
        let error = outcome.err().ok_or("expected binding error, got success")?;
        let message = error.to_string();
        assert!(
            message.contains(expected),
            "expected {expected:?} in {message:?}"
        );
        Ok(())
    }

    #[test]
    fn version_and_schema_version_are_nonzero() {
        let v = version();
        assert!(!v.is_empty());
        let schema = schema_version();
        assert!(schema > 0);
    }

    #[test]
    fn run_json_version_returns_envelope() -> TestResult {
        let output = runtime()?.block_on(run_json("version".to_string(), "{}".to_string()))?;
        let env: serde_json::Value = serde_json::from_str(&output)?;
        assert!(env["ok"].as_bool().unwrap_or(false));
        assert!(!env["data"]["version"].as_str().unwrap_or("").is_empty());
        assert!(env["data"]["schema_version"].as_u64().unwrap_or(0) > 0);
        Ok(())
    }

    #[test]
    fn run_json_invalid_json_returns_error_envelope() -> TestResult {
        let output = runtime()?.block_on(run_json("lang".to_string(), "{".to_string()))?;
        let env: serde_json::Value = serde_json::from_str(&output)?;
        assert!(!env["ok"].as_bool().unwrap_or(true));
        assert_eq!(env["error"]["code"].as_str().unwrap_or(""), "invalid_json");
        Ok(())
    }

    #[test]
    fn run_invalid_mode_returns_error() -> TestResult {
        check_error(
            runtime()?.block_on(run("nope".to_string(), json!({}))),
            "unknown_mode",
        )
    }

    #[test]
    fn wrappers_scan_small_repo() -> TestResult {
        let repo = make_repo("fn main() { println!(\"hi\"); }\n")?;
        let path = repo.path().to_string_lossy().to_string();

        let lang_result = runtime()?.block_on(lang(Some(json!({
            "paths": [path.clone()],
            "files": true
        }))))?;
        assert_eq!(lang_result["mode"].as_str().unwrap_or(""), "lang");
        assert!(
            lang_result["rows"]
                .as_array()
                .map(|r| !r.is_empty())
                .unwrap_or(false)
        );

        let module_result = runtime()?.block_on(module_fn(Some(json!({
            "paths": [path.clone()],
            "module_roots": ["src"],
            "module_depth": 1
        }))))?;
        assert_eq!(module_result["mode"].as_str().unwrap_or(""), "module");
        assert!(
            module_result["rows"]
                .as_array()
                .map(|r| !r.is_empty())
                .unwrap_or(false)
        );

        let export_result = runtime()?.block_on(export_fn(Some(json!({
            "paths": [path.clone()],
            "format": "json"
        }))))?;
        assert_eq!(export_result["mode"].as_str().unwrap_or(""), "export");
        assert!(
            export_result["rows"]
                .as_array()
                .map(|r| !r.is_empty())
                .unwrap_or(false)
        );
        Ok(())
    }

    #[test]
    fn export_accepts_meta_and_strip_prefix_options() -> TestResult {
        let repo = make_repo("fn main() { println!(\"hi\"); }\n")?;
        let path = repo.path().to_string_lossy().to_string();

        let export_result = runtime()?.block_on(export_fn(Some(json!({
            "paths": [path.clone()],
            "format": "json",
            "meta": false,
            "strip_prefix": path.clone(),
        }))))?;

        assert_eq!(
            export_result["args"]["strip_prefix"].as_str().unwrap_or(""),
            path
        );
        Ok(())
    }

    #[test]
    fn analyze_returns_receipt() -> TestResult {
        let repo = make_repo("fn main() {}\n")?;
        let path = repo.path().to_string_lossy().to_string();
        let result = runtime()?.block_on(analyze(Some(
            json!({ "paths": [path], "preset": "receipt" }),
        )))?;
        assert_eq!(result["mode"].as_str().unwrap_or(""), "analysis");
        Ok(())
    }

    #[test]
    fn diff_compares_two_paths() -> TestResult {
        let repo_a = make_repo("fn main() { println!(\"a\"); }\n")?;
        let repo_b = make_repo("fn main() { println!(\"b\"); }\n")?;
        let path_a = repo_a.path().to_string_lossy().to_string();
        let path_b = repo_b.path().to_string_lossy().to_string();

        let diff_result = runtime()?.block_on(diff(Some(json!({
            "from": path_a,
            "to": path_b
        }))))?;
        assert_eq!(diff_result["mode"].as_str().unwrap_or(""), "diff");
        assert!(diff_result.get("totals").is_some());
        Ok(())
    }

    #[test]
    fn extract_envelope_returns_envelope_when_data_missing() -> TestResult {
        let envelope = json!({
            "ok": true,
            "mode": "version"
        });
        let result = extract_envelope(envelope.clone())?;
        assert_eq!(result, envelope);
        Ok(())
    }

    #[test]
    fn extract_envelope_returns_unknown_error_when_error_missing() -> TestResult {
        check_error(extract_envelope(json!({ "ok": false })), "Unknown error")
    }

    #[derive(Debug)]
    struct BadSerialize;

    impl Serialize for BadSerialize {
        fn serialize<S>(&self, _serializer: S) -> std::result::Result<S::Ok, S::Error>
        where
            S: serde::Serializer,
        {
            Err(serde::ser::Error::custom("boom"))
        }
    }

    #[test]
    fn object_settings_preserve_only_exact_unsigned_integers() {
        let mut fields = json!({
            "max_bytes": 5_368_709_120.0,
            "max_file_bytes": 4_294_967_295.0,
            "analyze": {
                "max_bytes": 4_294_967_296.0,
                "effort_mc_seed": 9_007_199_254_740_991.0,
            },
            "fraction": 4_294_967_296.5,
            "negative": -1.0,
            "unsafe_integer": 9_007_199_254_740_992.0,
            "decimal_text": "4294967296",
            "inputs": [{"text": "123"}]
        });
        normalize_settings(&mut fields);
        let number = |path| fields.pointer(path).and_then(serde_json::Value::as_u64);
        assert_eq!(number("/max_bytes"), Some(5_368_709_120));
        assert_eq!(number("/max_file_bytes"), Some(4_294_967_295));
        assert_eq!(number("/analyze/max_bytes"), Some(4_294_967_296));
        assert_eq!(
            number("/analyze/effort_mc_seed"),
            Some(9_007_199_254_740_991)
        );
        for path in ["/fraction", "/negative", "/unsafe_integer", "/decimal_text"] {
            assert!(number(path).is_none());
        }
        assert_eq!(fields.get("inputs"), Some(&json!([{"text": "123"}])));
    }

    #[test]
    fn encode_args_maps_serde_error() -> TestResult {
        check_error(encode_args(&BadSerialize), "JSON error")
    }

    #[test]
    fn parse_envelope_maps_json_error() -> TestResult {
        check_error(parse_envelope("{"), "JSON parse error")
    }

    #[test]
    fn run_blocking_maps_join_error() -> TestResult {
        // Only the worker should fail. Propagate runtime setup errors separately.
        let error = runtime()?
            .block_on(run_blocking(|| std::panic::resume_unwind(Box::new("boom"))))
            .err()
            .ok_or("expected the worker to fail")?;
        let detail = error
            .reason
            .strip_prefix("Task join error: ")
            .ok_or("missing task join error prefix")?;
        assert!(
            detail.contains("boom"),
            "missing worker payload in {detail:?}"
        );
        Ok(())
    }

    #[test]
    fn options_or_empty_returns_default() {
        assert_eq!(options_or_empty(None), json!({}));
        let value = json!({ "paths": ["src"] });
        assert_eq!(options_or_empty(Some(value.clone())), value);
    }

    #[test]
    fn run_with_args_json_propagates_encode_error() -> TestResult {
        check_error(
            runtime()?.block_on(run_with_args_json(
                "lang".to_string(),
                Err(Error::from_reason("encode fail")),
            )),
            "encode fail",
        )
    }

    #[test]
    fn parse_and_extract_propagates_result_error() -> TestResult {
        check_error(
            parse_and_extract(Err(Error::from_reason("join fail"))),
            "join fail",
        )
    }

    #[test]
    fn parse_and_extract_maps_json_error() -> TestResult {
        check_error(parse_and_extract(Ok("{".to_string())), "JSON parse error")
    }

    // ========================================================================
    // Compile-check stubs: verify the core API surface that bindings depend on
    // ========================================================================

    /// Integration tests for cdylib crates cannot live in `tests/` because
    /// Cargo does not produce an rlib for linking.  These inline stubs verify
    /// that the underlying `tokmd_core` contract is stable.

    #[test]
    fn core_version_matches_binding_version() {
        let core_ver = tokmd_core::ffi::version();
        let binding_ver = version();
        assert_eq!(
            core_ver,
            binding_ver.as_str(),
            "binding must delegate to core"
        );
    }

    #[test]
    fn core_schema_version_matches_binding() {
        let core_sv = tokmd_core::ffi::schema_version();
        let binding_sv = schema_version();
        assert_eq!(core_sv, binding_sv, "binding must delegate to core");
    }

    #[test]
    fn core_run_json_returns_valid_json_for_all_modes() -> TestResult {
        let modes = ["lang", "module", "export", "analyze", "diff", "version"];
        for mode in modes {
            let result = tokmd_core::ffi::run_json(mode, "{}");
            let v: serde_json::Value = serde_json::from_str(&result)?;
            assert!(
                v.get("ok").is_some_and(serde_json::Value::is_boolean),
                "envelope for mode '{mode}' missing boolean 'ok'"
            );
        }
        Ok(())
    }

    #[test]
    fn core_run_json_unknown_mode_returns_error() -> TestResult {
        let result = tokmd_core::ffi::run_json("bogus", "{}");
        let v: serde_json::Value = serde_json::from_str(&result)?;
        assert_eq!(v["ok"], false);
        assert_eq!(v["error"]["code"].as_str(), Some("unknown_mode"));
        Ok(())
    }

    #[test]
    fn map_envelope_error_preserves_message() {
        let err = tokmd_envelope::ffi::EnvelopeExtractError::JsonParse("test error".to_string());
        let napi_err = map_envelope_error(err);
        assert!(napi_err.to_string().contains("test error"));
    }
}
