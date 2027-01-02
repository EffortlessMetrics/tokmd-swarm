//! Semantic no-panic checker (rail B of the panic-safety policy stack).
//!
//! This task parses every workspace `.rs` file with `syn`, finds panic-family
//! expressions, and matches them against `policy/no-panic-allowlist.toml`.
//! In strict mode, findings without an allowlist entry, stale entries
//! (entries that no longer match a finding), and expired entries all fail the
//! gate. The default advisory mode treats unallowlisted findings as
//! reportable-but-non-blocking while panic-family debt is being burned down,
//! and only fails on schema/shape errors, expired entries, and stale entries.
//!
//! Allowlist identity is `path + family + selector`, where `selector` is the
//! tuple `(kind, container, callee, receiver_fingerprint)`. Line/column are
//! advisory and never used for matching, so reformatting source files does not
//! invalidate entries.
//!
//! See `docs/NO_PANIC_POLICY.md` for the policy contract.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::dates;
use anyhow::{Context, Result, bail};
use cargo_metadata::MetadataCommand;
use proc_macro2::Span;
use serde::{Deserialize, Serialize};
use syn::spanned::Spanned;
use syn::visit::Visit;
use walkdir::WalkDir;

use crate::cli::{NoPanicArgs, NoPanicBaselineArgs, NoPanicProposeArgs};

mod ledger;

const SCHEMA_VERSION: &str = "0.3";
const ALLOWLIST_PATH: &str = "policy/no-panic-allowlist.toml";

const ALLOWED_CLASSIFICATIONS: &[&str] =
    &["production", "test_helper", "fixture", "tooling", "ffi"];

// ---------------------------------------------------------------------------
// Public entry points
// ---------------------------------------------------------------------------

pub fn run_check(args: NoPanicArgs) -> Result<()> {
    let root = workspace_root()?;
    let findings = scan_workspace(&root)?;
    let allowlist_path = root.join(ALLOWLIST_PATH);
    let allowlist = if args.strict {
        read_allowlist_strict(&allowlist_path)?
    } else {
        read_allowlist(&allowlist_path)?
    };

    let report = evaluate(&findings, &allowlist)?;

    if let Some(path) = &args.json_output {
        ledger::output::external(&root, path)?;
        write_json_output(path, &report)?;
    }

    if args.json {
        let json = serde_json::to_string_pretty(&report)?;
        println!("{json}");
    } else {
        println!("{}", report.summary());
        if !args.strict && !report.unallowlisted.is_empty() {
            println!(
                "no-panic policy: advisory mode (re-run with --strict to fail on \
                 unallowlisted findings; staged behind workspace lint inheritance)."
            );
        }
    }

    let blocking = if args.strict {
        report.has_errors()
    } else {
        report.has_blocking_errors()
    };

    if blocking {
        let iter: Box<dyn Iterator<Item = String>> = if args.strict {
            Box::new(report.errors_iter())
        } else {
            Box::new(report.blocking_errors_iter())
        };
        for err in iter {
            eprintln!("no-panic policy error: {err}");
        }
        let count = if args.strict {
            report.error_count()
        } else {
            report.blocking_error_count()
        };
        bail!("no-panic policy check failed with {count} error(s)");
    }

    Ok(())
}

fn write_json_output(path: &Path, report: &Report) -> Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("create directory {}", parent.display()))?;
    }
    fs::write(path, serde_json::to_string_pretty(report)?)
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

pub fn run_propose(args: NoPanicProposeArgs) -> Result<()> {
    let root = workspace_root()?;
    let findings = scan_workspace(&root)?;
    let allowlist = read_allowlist(&root.join(ALLOWLIST_PATH))?;

    let (buf, count) = proposed_entries(&findings, &allowlist)?;

    let output = if args.output.is_absolute() {
        args.output.clone()
    } else {
        root.join(&args.output)
    };
    ledger::output::external(&root, &output)?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create directory {}", parent.display()))?;
    }
    fs::write(&output, buf).with_context(|| format!("write {}", output.display()))?;

    println!(
        "no-panic-propose: wrote {} proposed entr{} to {}",
        count,
        if count == 1 { "y" } else { "ies" },
        output.display()
    );
    Ok(())
}

fn proposed_entries(findings: &[Finding], allowlist: &AllowlistFile) -> Result<(String, usize)> {
    let mut seen: BTreeSet<_> = allowlist.allow.iter().map(AllowEntry::identity).collect();

    let next_id = next_id(allowlist)?;
    let mut buf = String::new();
    buf.push_str("# Proposed no-panic allowlist entries.\n");
    buf.push_str(
        "# Fill in owner, classification, explanation, and a future expires date.\n\
         # Flat 0.3 ledger: add the reviewed blocks to policy/no-panic-allowlist.toml.\n\
         # Indexed 0.4 ledger: use a listed package page under policy/no-panic/.\n\
         # Put blocks on a separate page if the file already uses an inline array.\n\
         # See docs/NO_PANIC_POLICY.md and run check-no-panic-family --strict.\n\n",
    );
    buf.push_str(&format!("schema_version = \"{SCHEMA_VERSION}\"\n\n"));

    let mut count = 0usize;
    for finding in findings {
        if !seen.insert(finding.identity()) {
            continue;
        }
        let id = next_id.checked_add(count).context("panic ID overflow")?;
        write_proposed_entry(&mut buf, finding, id);
        count += 1;
    }
    Ok((buf, count))
}

fn validate_baseline_expiry(value: &str, today: time::Date) -> Result<()> {
    let expiry = dates::parse_date(value)
        .with_context(|| format!("parse baseline --expires {value:?} as YYYY-MM-DD"))?;
    // The shared ledger reader accepts a signed year. New receipts promise
    // exactly YYYY-MM-DD and preserve the supplied string verbatim.
    if value.len() != 10 || expiry.to_string() != value {
        bail!("baseline --expires must use YYYY-MM-DD, got {value:?}");
    }
    if expiry <= today {
        bail!("baseline --expires must be after {today} UTC, got {value}");
    }
    Ok(())
}

pub fn run_baseline(args: NoPanicBaselineArgs) -> Result<()> {
    validate_baseline_expiry(&args.expires, dates::today())?;
    let root = workspace_root()?;
    let findings = scan_workspace(&root)?;

    let mut unique_findings: BTreeMap<Identity, Finding> = BTreeMap::new();
    for finding in findings {
        unique_findings.entry(finding.identity()).or_insert(finding);
    }

    let mut by_classification: BTreeMap<String, usize> = BTreeMap::new();
    let output = root.join(&args.write);
    let receipt_path = args.receipt_output.as_ref().map(|path| root.join(path));
    if let Some(path) = &receipt_path {
        ledger::output::receipt(&root, &output, path)?;
    }
    let mut baseline = ledger::Baseline::new(&root, &output)?;

    for (index, finding) in unique_findings.values().enumerate() {
        let (classification, owner, explanation) = classify_finding(finding);
        *by_classification
            .entry(classification.to_string())
            .or_default() += 1;
        write_receipted_entry(
            baseline.buffer(&finding.path)?,
            finding,
            index + 1,
            classification,
            &owner,
            explanation,
            &args.expires,
        );
    }

    baseline.write(&output)?;

    let receipt = BaselineReceipt {
        schema: "tokmd.no_panic_baseline.v1",
        generated_at: dates::timestamp()?,
        allowlist_path: normalize_path(output.strip_prefix(&root).unwrap_or(&output)),
        finding_count: unique_findings.len(),
        entry_count: unique_findings.len(),
        expires: args.expires.clone(),
        by_classification,
        command: "cargo xtask no-panic-baseline".to_string(),
    };

    if let Some(receipt_path) = receipt_path {
        // A new file can reveal case or short-name aliases that did not
        // exist during preflight. Compare its real identity before writing.
        ledger::output::receipt(&root, &output, &receipt_path)?;
        if let Some(parent) = receipt_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create directory {}", parent.display()))?;
        }
        fs::write(
            &receipt_path,
            serde_json::to_string_pretty(&receipt).context("serialize baseline receipt")?,
        )
        .with_context(|| format!("write {}", receipt_path.display()))?;
        println!(
            "no-panic-baseline: wrote receipt to {}",
            receipt_path.display()
        );
    }

    println!(
        "no-panic-baseline: wrote {} receipted entr{} to {}",
        receipt.entry_count,
        if receipt.entry_count == 1 { "y" } else { "ies" },
        output.display()
    );
    Ok(())
}

#[derive(Debug, Serialize)]
struct BaselineReceipt {
    schema: &'static str,
    generated_at: String,
    allowlist_path: PathBuf,
    finding_count: usize,
    entry_count: usize,
    expires: String,
    by_classification: BTreeMap<String, usize>,
    command: String,
}

fn write_proposed_entry(buf: &mut String, finding: &Finding, id: usize) {
    buf.push_str("[[allow]]\n");
    buf.push_str(&format!("id = \"panic-{:04}\"\n", id));
    buf.push_str(&format!(
        "path = {}\n",
        toml_string(&finding.path.to_string_lossy())
    ));
    buf.push_str(&format!(
        "family = {}\n",
        toml_string(finding.family.as_str())
    ));
    // Only test code is certain enough to suggest. A reviewer picks the rest.
    let classification = match classify_finding(finding) {
        ("test_helper", ..) => "test_helper",
        _ => "TODO",
    };
    buf.push_str(&format!(
        "classification = \"{classification}\"   # production | test_helper | fixture | tooling | ffi\n"
    ));
    buf.push_str("owner = \"TODO\"\n");
    buf.push_str("explanation = \"TODO: why this panic-family debt is acceptable for now\"\n");
    buf.push_str("expires = \"TODO\"          # future UTC date (YYYY-MM-DD)\n\n");

    write_selector_and_last_seen(buf, finding);
}

fn write_receipted_entry(
    buf: &mut String,
    finding: &Finding,
    id: usize,
    classification: &str,
    owner: &str,
    explanation: &str,
    expires: &str,
) {
    buf.push_str("[[allow]]\n");
    buf.push_str(&format!("id = \"panic-{:04}\"\n", id));
    buf.push_str(&format!(
        "path = {}\n",
        toml_string(&finding.path.to_string_lossy())
    ));
    buf.push_str(&format!(
        "family = {}\n",
        toml_string(finding.family.as_str())
    ));
    buf.push_str(&format!(
        "classification = {}\n",
        toml_string(classification)
    ));
    buf.push_str(&format!("owner = {}\n", toml_string(owner)));
    buf.push_str(&format!("explanation = {}\n", toml_string(explanation)));
    buf.push_str(&format!("expires = {}\n\n", toml_string(expires)));
    write_selector_and_last_seen(buf, finding);
}

fn write_selector_and_last_seen(buf: &mut String, finding: &Finding) {
    buf.push_str("[allow.selector]\n");
    buf.push_str(&format!(
        "kind = {}\n",
        toml_string(finding.selector.kind.as_str())
    ));
    buf.push_str(&format!(
        "container = {}\n",
        toml_string(&finding.selector.container)
    ));
    buf.push_str(&format!(
        "callee = {}\n",
        toml_string(&finding.selector.callee)
    ));
    buf.push_str(&format!(
        "receiver_fingerprint = {}\n\n",
        toml_string(&finding.selector.receiver_fingerprint)
    ));

    buf.push_str("[allow.last_seen]\n");
    buf.push_str(&format!("line = {}\n", finding.last_seen.line));
    buf.push_str(&format!("column = {}\n\n", finding.last_seen.column));
}

fn classify_finding(finding: &Finding) -> (&'static str, String, &'static str) {
    let path = finding.path.to_string_lossy();
    let container = finding.selector.container.as_str();

    if path.starts_with("xtask/") {
        return (
            "tooling",
            "xtask".to_string(),
            "xtask helper; migrate to fallible path in follow-up",
        );
    }
    if path.starts_with("fuzz/") {
        return (
            "fixture",
            "fuzz".to_string(),
            "fuzz harness fixture; migrate when harness supports fallible setup",
        );
    }
    if finding.test_only || is_test_surface(&path, container) {
        return (
            "test_helper",
            owner_from_path(&path),
            "test helper; preferred fix is fallible test utilities",
        );
    }
    if is_ffi_crate(&path) {
        return (
            "ffi",
            owner_from_path(&path),
            "FFI/binding surface; migrate to fallible error mapping in follow-up",
        );
    }
    (
        "production",
        owner_from_path(&path),
        "receipted baseline debt; remove or make fallible before expiry",
    )
}

fn is_test_surface(path: &str, container: &str) -> bool {
    path.contains("/tests/")
        || path.contains("/benches/")
        || (path.ends_with("/tests.rs") && (path.starts_with("src/") || path.contains("/src/")))
        || container.starts_with("tests::")
        || container.contains("::tests::")
}

fn is_ffi_crate(path: &str) -> bool {
    path.contains("tokmd-python/") || path.contains("tokmd-node/") || path.contains("tokmd-wasm/")
}

fn owner_from_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("crates/") {
        rest.split('/').next().unwrap_or("workspace").to_string()
    } else if path.starts_with("xtask/") {
        "xtask".to_string()
    } else if path.starts_with("fuzz/") {
        "fuzz".to_string()
    } else {
        "workspace".to_string()
    }
}

// ---------------------------------------------------------------------------
// Allowlist file parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowlistFile {
    schema_version: String,
    #[serde(default)]
    allow: Vec<AllowEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowEntry {
    id: String,
    path: String,
    family: String,
    classification: String,
    owner: String,
    explanation: String,
    expires: String,
    selector: SelectorTable,
    #[serde(default)]
    #[allow(dead_code)] // last_seen is advisory; never used for matching.
    last_seen: Option<LastSeenTable>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SelectorTable {
    kind: String,
    container: String,
    callee: String,
    receiver_fingerprint: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LastSeenTable {
    #[allow(dead_code)]
    line: usize,
    #[allow(dead_code)]
    column: usize,
}

impl AllowEntry {
    fn identity(&self) -> Identity {
        Identity {
            path: normalize_path(&PathBuf::from(&self.path)),
            family: Family::from_str(&self.family).unwrap_or(Family::Unknown),
            kind: SelectorKind::from_str(&self.selector.kind).unwrap_or(SelectorKind::Unknown),
            container: self.selector.container.clone(),
            callee: self.selector.callee.clone(),
            receiver_fingerprint: self.selector.receiver_fingerprint.clone(),
        }
    }
}

fn read_allowlist(path: &Path) -> Result<AllowlistFile> {
    read_allowlist_inner(path, /* require_present = */ false)
}

fn read_allowlist_strict(path: &Path) -> Result<AllowlistFile> {
    read_allowlist_inner(path, /* require_present = */ true)
}

fn read_allowlist_inner(path: &Path, require_present: bool) -> Result<AllowlistFile> {
    if ledger::missing(path)? {
        if require_present {
            bail!(
                "{} does not exist; refusing to run --strict against a missing ledger",
                path.display()
            );
        }
        return Ok(AllowlistFile {
            schema_version: SCHEMA_VERSION.to_string(),
            allow: Vec::new(),
        });
    }
    ledger::read(path)
}

fn next_id(allowlist: &AllowlistFile) -> Result<usize> {
    allowlist
        .allow
        .iter()
        .filter_map(|entry| ledger::numeric_id(&entry.id))
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .context("panic ID overflow")
}

// ---------------------------------------------------------------------------
// Identity / family / selector kinds
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum Family {
    Unwrap,
    Expect,
    GetUnwrap,
    PanicMacro,
    Todo,
    Unimplemented,
    Unreachable,
    ElementIndexing,
    RangeIndexing,
    Unknown,
}

impl Family {
    fn as_str(self) -> &'static str {
        match self {
            Family::Unwrap => "unwrap",
            Family::Expect => "expect",
            Family::GetUnwrap => "get_unwrap",
            Family::PanicMacro => "panic_macro",
            Family::Todo => "todo",
            Family::Unimplemented => "unimplemented",
            Family::Unreachable => "unreachable",
            Family::ElementIndexing => "element_indexing",
            Family::RangeIndexing => "range_indexing",
            Family::Unknown => "unknown",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "unwrap" => Family::Unwrap,
            "expect" => Family::Expect,
            "get_unwrap" => Family::GetUnwrap,
            "panic_macro" => Family::PanicMacro,
            "todo" => Family::Todo,
            "unimplemented" => Family::Unimplemented,
            "unreachable" => Family::Unreachable,
            "element_indexing" => Family::ElementIndexing,
            "range_indexing" => Family::RangeIndexing,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum SelectorKind {
    MethodCall,
    MacroInvocation,
    Indexing,
    Unknown,
}

impl SelectorKind {
    fn as_str(self) -> &'static str {
        match self {
            SelectorKind::MethodCall => "method_call",
            SelectorKind::MacroInvocation => "macro_invocation",
            SelectorKind::Indexing => "indexing",
            SelectorKind::Unknown => "unknown",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        Some(match s {
            "method_call" => SelectorKind::MethodCall,
            "macro_invocation" => SelectorKind::MacroInvocation,
            "indexing" => SelectorKind::Indexing,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Identity {
    path: PathBuf,
    family: Family,
    kind: SelectorKind,
    container: String,
    callee: String,
    receiver_fingerprint: String,
}

#[derive(Debug, Clone, Serialize)]
struct Selector {
    kind: SelectorKind,
    container: String,
    callee: String,
    receiver_fingerprint: String,
}

#[derive(Debug, Clone, Serialize)]
struct LastSeen {
    line: usize,
    column: usize,
}

#[derive(Debug, Clone, Serialize)]
struct Finding {
    path: PathBuf,
    family: Family,
    selector: Selector,
    last_seen: LastSeen,
    /// Compiled only for tests. Guides classification and is not part of the
    /// identity or the JSON report.
    #[serde(skip)]
    test_only: bool,
}

impl Finding {
    fn identity(&self) -> Identity {
        Identity {
            path: self.path.clone(),
            family: self.family,
            kind: self.selector.kind,
            container: self.selector.container.clone(),
            callee: self.selector.callee.clone(),
            receiver_fingerprint: self.selector.receiver_fingerprint.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------

fn workspace_root() -> Result<PathBuf> {
    let mut command = MetadataCommand::new();
    command.no_deps();
    let metadata = command.exec().context("load cargo metadata")?;
    Ok(metadata.workspace_root.into_std_path_buf())
}

fn workspace_member_roots(root: &Path) -> Result<Vec<PathBuf>> {
    let mut command = MetadataCommand::new();
    command.no_deps();
    let metadata = command.exec().context("load cargo metadata")?;
    let mut roots = Vec::new();
    for package in metadata.workspace_packages() {
        let manifest_path = package.manifest_path.clone().into_std_path_buf();
        if let Some(parent) = manifest_path.parent() {
            let canonical = parent.to_path_buf();
            if canonical.starts_with(root) {
                roots.push(canonical);
            }
        }
    }
    roots.sort();
    roots.dedup();
    Ok(roots)
}

fn scan_workspace(root: &Path) -> Result<Vec<Finding>> {
    let crate_roots = workspace_member_roots(root)?;
    let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut findings = Vec::new();
    let mut modules = Vec::new();
    let mut seen_files: BTreeSet<PathBuf> = BTreeSet::new();
    let mut scanned = BTreeSet::new();

    for crate_root in &crate_roots {
        for entry in WalkDir::new(crate_root)
            .into_iter()
            .filter_entry(|e| !is_excluded_dir(e.file_name()))
        {
            let entry = entry.with_context(|| format!("walk {}", crate_root.display()))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("rs") {
                continue;
            }
            let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
            if !seen_files.insert(canonical.clone()) {
                continue;
            }
            // Build the identity-stable relative path. We canonicalize both
            // ends so cargo metadata's UNC-style `\\?\C:\…` workspace_root on
            // Windows lines up with WalkDir's raw entries, then normalize
            // separators to `/` so an allowlist authored on one OS still
            // matches on another.
            let rel = canonical
                .strip_prefix(&canonical_root)
                .ok()
                .map(PathBuf::from)
                .or_else(|| path.strip_prefix(root).ok().map(PathBuf::from))
                .unwrap_or_else(|| path.to_path_buf());
            let normalized = normalize_path(&rel);
            scan_file(&normalized, path, &mut findings, &mut modules)?;
            scanned.insert(normalized);
        }
    }
    mark_test_only(&mut findings, &modules, &scanned);
    findings.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then(a.last_seen.line.cmp(&b.last_seen.line))
            .then(a.last_seen.column.cmp(&b.last_seen.column))
            .then(a.family.cmp(&b.family))
    });
    Ok(findings)
}

fn normalize_path(p: &Path) -> PathBuf {
    // Identity is stored as a forward-slash relative path. This keeps a
    // Linux-authored allowlist matching on Windows and avoids `\\?\` UNC
    // prefixes leaking into `path = "..."` entries.
    let mut s = String::new();
    let mut first = true;
    for comp in p.components() {
        use std::path::Component;
        let part = match comp {
            Component::Prefix(_) | Component::RootDir => continue,
            Component::CurDir => continue,
            Component::ParentDir => "..",
            Component::Normal(os) => {
                if !first {
                    s.push('/');
                }
                first = false;
                s.push_str(&os.to_string_lossy());
                continue;
            }
        };
        if !first {
            s.push('/');
        }
        first = false;
        s.push_str(part);
    }
    PathBuf::from(s)
}

fn is_excluded_dir(name: &std::ffi::OsStr) -> bool {
    matches!(
        name.to_string_lossy().as_ref(),
        "target" | ".git" | "node_modules" | "vendor"
    )
}

fn scan_file(
    rel_path: &Path,
    abs_path: &Path,
    findings: &mut Vec<Finding>,
    modules: &mut Vec<ModuleFile>,
) -> Result<()> {
    let source = fs::read_to_string(abs_path)
        .with_context(|| format!("read source file {}", abs_path.display()))?;
    let syntax = match syn::parse_file(&source) {
        Ok(syntax) => syntax,
        Err(_) => return Ok(()),
    };

    let mut visitor = PanicVisitor {
        rel_path: rel_path.to_path_buf(),
        test_only: has_test_cfg(&syntax.attrs),
        ..PanicVisitor::default()
    };
    visitor.visit_file(&syntax);
    findings.append(&mut visitor.findings);
    modules.append(&mut visitor.modules);
    Ok(())
}

/// A `mod name;` item, with the files that may hold its body in lookup order.
struct ModuleFile {
    parent: PathBuf,
    candidates: Vec<PathBuf>,
    test_only: bool,
}

/// Marks findings in files that are reachable only through test-only modules.
///
/// A file or an identity that is also built outside tests stays unmarked.
fn mark_test_only(findings: &mut [Finding], modules: &[ModuleFile], files: &BTreeSet<PathBuf>) {
    let mut declared = BTreeSet::new();
    let mut children: BTreeMap<&PathBuf, Vec<&PathBuf>> = BTreeMap::new();
    for module in modules {
        let Some(file) = module.candidates.iter().find(|path| files.contains(*path)) else {
            continue;
        };
        declared.insert(file);
        if !module.test_only {
            children.entry(&module.parent).or_default().push(file);
        }
    }

    // Start from the files that no module declares, such as crate roots.
    let mut pending: Vec<_> = files
        .iter()
        .filter(|file| !declared.contains(file))
        .collect();
    let mut live = BTreeSet::new();
    while let Some(file) = pending.pop() {
        if live.insert(file) {
            pending.extend(children.get(file).into_iter().flatten());
        }
    }

    for finding in findings.iter_mut() {
        finding.test_only |= !live.contains(&finding.path);
    }
    let production: BTreeSet<_> = findings
        .iter()
        .filter(|finding| !finding.test_only)
        .map(Finding::identity)
        .collect();
    for finding in findings {
        finding.test_only &= !production.contains(&finding.identity());
    }
}

fn has_test_cfg(attrs: &[syn::Attribute]) -> bool {
    attrs.iter().any(|attr| {
        attr.path().is_ident("cfg")
            && attr
                .parse_args::<syn::Meta>()
                .is_ok_and(|predicate| requires_test(&predicate))
    })
}

/// Whether a `cfg` predicate can hold only in a test build.
fn requires_test(predicate: &syn::Meta) -> bool {
    let syn::Meta::List(list) = predicate else {
        return matches!(predicate, syn::Meta::Path(path) if path.is_ident("test"));
    };
    let Ok(nested) = list.parse_args_with(
        syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
    ) else {
        return false;
    };
    if list.path.is_ident("all") {
        nested.iter().any(requires_test)
    } else {
        list.path.is_ident("any") && !nested.is_empty() && nested.iter().all(requires_test)
    }
}

#[derive(Default)]
struct PanicVisitor {
    rel_path: PathBuf,
    container_stack: Vec<String>,
    /// Per-fn counter that hands out stable indices to closures and async
    /// blocks so two distinct closures inside the same function produce
    /// different identities.
    closure_counter: Vec<u32>,
    findings: Vec<Finding>,
    /// Inside a module or file that only test builds compile.
    test_only: bool,
    /// Names of the enclosing inline modules, which select child folders.
    inline_modules: Vec<String>,
    modules: Vec<ModuleFile>,
}

impl PanicVisitor {
    fn current_container(&self) -> String {
        if self.container_stack.is_empty() {
            "<top>".to_string()
        } else {
            self.container_stack.join("::")
        }
    }

    fn record(&mut self, family: Family, selector: Selector, span: Span) {
        let start = span.start();
        self.findings.push(Finding {
            path: self.rel_path.clone(),
            family,
            selector,
            last_seen: LastSeen {
                line: start.line,
                column: start.column,
            },
            test_only: self.test_only,
        });
    }

    /// Files that may hold the body of `mod name;`, following rustc's lookup.
    fn module_candidates(&self, item: &syn::ItemMod) -> Vec<PathBuf> {
        let source_dir = self.rel_path.parent().unwrap_or(Path::new(""));
        // Crate roots and `mod.rs` keep children beside them. Other modules use
        // a folder with their own name. A root such as `src/bin/tool.rs` looks
        // like the latter, so its own folder is the second choice.
        let mut folders = vec![source_dir.to_path_buf()];
        if let Some(stem) = self.rel_path.file_stem()
            && !["lib", "main", "mod"].iter().any(|name| stem == *name)
        {
            folders.insert(0, source_dir.join(stem));
        }
        for folder in &mut folders {
            folder.extend(&self.inline_modules);
        }

        let explicit = item.attrs.iter().find_map(|attr| match &attr.meta {
            syn::Meta::NameValue(syn::MetaNameValue {
                path,
                value:
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(value),
                        ..
                    }),
                ..
            }) if path.is_ident("path") => Some(value.value()),
            _ => None,
        });
        let Some(explicit) = explicit else {
            let name = item.ident.to_string();
            return folders
                .iter()
                .flat_map(|folder| {
                    [
                        folder.join(format!("{name}.rs")),
                        folder.join(&name).join("mod.rs"),
                    ]
                })
                .collect();
        };
        if self.inline_modules.is_empty() {
            folders = vec![source_dir.to_path_buf()];
        }
        for folder in &mut folders {
            for component in Path::new(&explicit).components() {
                match component {
                    std::path::Component::ParentDir => {
                        folder.pop();
                    }
                    std::path::Component::Normal(name) => folder.push(name),
                    _ => {}
                }
            }
        }
        folders
    }
}

impl PanicVisitor {
    fn enter_fn(&mut self, name: &str) {
        self.container_stack.push(name.to_string());
        self.closure_counter.push(0);
    }

    fn leave_fn(&mut self) {
        self.container_stack.pop();
        self.closure_counter.pop();
    }

    /// Allocate the next per-fn closure/async-block index. Two distinct
    /// closures inside the same function get distinct indices, so their
    /// findings do not collide on identity.
    fn next_closure_index(&mut self) -> u32 {
        if let Some(top) = self.closure_counter.last_mut() {
            let idx = *top;
            *top = top.saturating_add(1);
            idx
        } else {
            0
        }
    }
}

impl<'ast> Visit<'ast> for PanicVisitor {
    fn visit_item_fn(&mut self, item: &'ast syn::ItemFn) {
        self.enter_fn(&item.sig.ident.to_string());
        syn::visit::visit_item_fn(self, item);
        self.leave_fn();
    }

    fn visit_impl_item_fn(&mut self, item: &'ast syn::ImplItemFn) {
        self.enter_fn(&item.sig.ident.to_string());
        syn::visit::visit_impl_item_fn(self, item);
        self.leave_fn();
    }

    fn visit_trait_item_fn(&mut self, item: &'ast syn::TraitItemFn) {
        self.enter_fn(&item.sig.ident.to_string());
        syn::visit::visit_trait_item_fn(self, item);
        self.leave_fn();
    }

    fn visit_expr_closure(&mut self, expr: &'ast syn::ExprClosure) {
        let idx = self.next_closure_index();
        self.container_stack.push(format!("<closure-{}>", idx));
        syn::visit::visit_expr_closure(self, expr);
        self.container_stack.pop();
    }

    fn visit_expr_async(&mut self, expr: &'ast syn::ExprAsync) {
        let idx = self.next_closure_index();
        self.container_stack.push(format!("<async-{}>", idx));
        syn::visit::visit_expr_async(self, expr);
        self.container_stack.pop();
    }

    fn visit_item_impl(&mut self, item: &'ast syn::ItemImpl) {
        let type_name = type_name_of(&item.self_ty);
        // For trait impls, encode the trait so that `impl Display for Foo`
        // and `impl Debug for Foo` produce different containers for methods
        // with the same name (e.g. `fmt`).
        let segment = if let Some((trait_path, _)) = &item.trait_ {
            format!("<{} as {}>", type_name, path_string(trait_path))
        } else {
            type_name
        };
        self.container_stack.push(segment);
        syn::visit::visit_item_impl(self, item);
        self.container_stack.pop();
    }

    fn visit_item_mod(&mut self, item: &'ast syn::ItemMod) {
        // Push inline module names so that `mod a { fn f() {…} }` and
        // `mod b { fn f() {…} }` produce distinct identities even when their
        // function names collide. File-level module structure is recovered
        // via the path component, but inline modules require explicit
        // tracking.
        let outer_test_only = self.test_only;
        self.test_only |= has_test_cfg(&item.attrs);
        if item.content.is_some() {
            self.container_stack.push(item.ident.to_string());
            self.inline_modules.push(item.ident.to_string());
            syn::visit::visit_item_mod(self, item);
            self.inline_modules.pop();
            self.container_stack.pop();
        } else {
            self.modules.push(ModuleFile {
                parent: self.rel_path.clone(),
                candidates: self.module_candidates(item),
                test_only: self.test_only,
            });
            syn::visit::visit_item_mod(self, item);
        }
        self.test_only = outer_test_only;
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        let method = call.method.to_string();
        let family = match method.as_str() {
            "unwrap" => Some(Family::Unwrap),
            "expect" => Some(Family::Expect),
            "get_unwrap" => Some(Family::GetUnwrap),
            _ => None,
        };
        if let Some(family) = family {
            let receiver = fingerprint_expr(&call.receiver);
            let selector = Selector {
                kind: SelectorKind::MethodCall,
                container: self.current_container(),
                callee: method,
                receiver_fingerprint: receiver,
            };
            self.record(family, selector, call.span());
        }
        syn::visit::visit_expr_method_call(self, call);
    }

    fn visit_expr_macro(&mut self, mac: &'ast syn::ExprMacro) {
        if let Some(family) = panic_macro_family(&mac.mac.path) {
            let callee = path_string(&mac.mac.path);
            let fingerprint = truncate_fingerprint(&mac.mac.tokens.to_string());
            let selector = Selector {
                kind: SelectorKind::MacroInvocation,
                container: self.current_container(),
                callee,
                receiver_fingerprint: fingerprint,
            };
            self.record(family, selector, mac.span());
        }
        syn::visit::visit_expr_macro(self, mac);
    }

    fn visit_stmt_macro(&mut self, mac: &'ast syn::StmtMacro) {
        if let Some(family) = panic_macro_family(&mac.mac.path) {
            let callee = path_string(&mac.mac.path);
            let fingerprint = truncate_fingerprint(&mac.mac.tokens.to_string());
            let selector = Selector {
                kind: SelectorKind::MacroInvocation,
                container: self.current_container(),
                callee,
                receiver_fingerprint: fingerprint,
            };
            self.record(family, selector, mac.span());
        }
        syn::visit::visit_stmt_macro(self, mac);
    }

    fn visit_expr_index(&mut self, idx: &'ast syn::ExprIndex) {
        let receiver = fingerprint_expr(&idx.expr);
        let index = fingerprint_expr(&idx.index);
        // Without type info we cannot prove a slice is on `&str`/`String`, so
        // we report range indexing as a separate family from element indexing
        // and leave Clippy's `string_slice` (which has type info) to do the
        // type-narrowed call.
        let family = if matches!(idx.index.as_ref(), syn::Expr::Range(_)) {
            Family::RangeIndexing
        } else {
            Family::ElementIndexing
        };
        let selector = Selector {
            kind: SelectorKind::Indexing,
            container: self.current_container(),
            callee: "[]".to_string(),
            receiver_fingerprint: format!("{}[{}]", receiver, index),
        };
        self.record(family, selector, idx.span());
        syn::visit::visit_expr_index(self, idx);
    }
}

fn panic_macro_family(path: &syn::Path) -> Option<Family> {
    let last = path.segments.last()?;
    match last.ident.to_string().as_str() {
        "panic" => Some(Family::PanicMacro),
        "todo" => Some(Family::Todo),
        "unimplemented" => Some(Family::Unimplemented),
        "unreachable" => Some(Family::Unreachable),
        _ => None,
    }
}

fn path_string(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn type_name_of(ty: &syn::Type) -> String {
    match ty {
        syn::Type::Path(p) => path_string(&p.path),
        other => collapse_whitespace(&quote_to_string(other)),
    }
}

fn quote_to_string<T: quote::ToTokens>(item: &T) -> String {
    let mut tokens = proc_macro2::TokenStream::new();
    item.to_tokens(&mut tokens);
    tokens.to_string()
}

fn fingerprint_expr(expr: &syn::Expr) -> String {
    let raw = quote_to_string(expr);
    truncate_fingerprint(&raw)
}

fn truncate_fingerprint(raw: &str) -> String {
    let collapsed = collapse_whitespace(raw);
    const MAX: usize = 160;
    if collapsed.chars().count() <= MAX {
        collapsed
    } else {
        // Long expressions (chained builders, large match arms, formatted
        // strings) often share a common prefix, so a naive head-truncation
        // would collapse two distinct expressions onto the same identity.
        // Append a deterministic FNV-1a hash of the full collapsed form so
        // that distinct tails yield distinct fingerprints.
        let head: String = collapsed.chars().take(MAX).collect();
        let digest = fnv1a_hex(collapsed.as_bytes());
        format!("{head}…#{digest}")
    }
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Stable 64-bit FNV-1a hash, hex-encoded. Deterministic and dependency-free
/// (no need for `ahash` / `siphasher`); used purely for identity disambiguation
/// of long fingerprints.
fn fnv1a_hex(bytes: &[u8]) -> String {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut h: u64 = OFFSET;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(PRIME);
    }
    format!("{h:016x}")
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Serialize)]
struct Report {
    finding_count: usize,
    matched_count: usize,
    #[serde(rename = "unallowlisted_findings")]
    unallowlisted: Vec<Finding>,
    #[serde(rename = "stale_entries")]
    stale: Vec<String>,
    #[serde(rename = "expired_entries")]
    expired: Vec<String>,
    #[serde(rename = "shape_errors")]
    shape: Vec<String>,
}

impl Report {
    fn errors_iter(&self) -> impl Iterator<Item = String> + '_ {
        let unalloc = self.unallowlisted.iter().map(|f| {
            format!(
                "unallowlisted {} at {}:{}:{} ({} {} via {})",
                f.family.as_str(),
                f.path.display(),
                f.last_seen.line,
                f.last_seen.column,
                f.selector.kind.as_str(),
                f.selector.callee,
                f.selector.container,
            )
        });
        let stale = self.stale.iter().map(|s| format!("stale entry: {s}"));
        let expired = self.expired.iter().map(|s| format!("expired entry: {s}"));
        let shape = self.shape.iter().cloned();
        unalloc.chain(stale).chain(expired).chain(shape)
    }

    fn error_count(&self) -> usize {
        self.unallowlisted.len() + self.stale.len() + self.expired.len() + self.shape.len()
    }

    fn has_errors(&self) -> bool {
        self.error_count() > 0
    }

    /// Errors that block the gate even outside `--strict` mode: schema/shape
    /// problems, expired entries, and stale entries. Unallowlisted findings
    /// are intentionally advisory until panic-family debt is burned down.
    fn blocking_errors_iter(&self) -> impl Iterator<Item = String> + '_ {
        let stale = self.stale.iter().map(|s| format!("stale entry: {s}"));
        let expired = self.expired.iter().map(|s| format!("expired entry: {s}"));
        let shape = self.shape.iter().cloned();
        stale.chain(expired).chain(shape)
    }

    fn blocking_error_count(&self) -> usize {
        self.stale.len() + self.expired.len() + self.shape.len()
    }

    fn has_blocking_errors(&self) -> bool {
        self.blocking_error_count() > 0
    }

    fn summary(&self) -> String {
        format!(
            "no-panic policy: {} finding(s), {} matched, {} unallowlisted, {} stale, {} expired, {} shape error(s)",
            self.finding_count,
            self.matched_count,
            self.unallowlisted.len(),
            self.stale.len(),
            self.expired.len(),
            self.shape.len(),
        )
    }
}

fn evaluate(findings: &[Finding], allowlist: &AllowlistFile) -> Result<Report> {
    evaluate_on(findings, allowlist, dates::today())
}

fn evaluate_on(
    findings: &[Finding],
    allowlist: &AllowlistFile,
    today: time::Date,
) -> Result<Report> {
    let mut report = Report {
        finding_count: findings.len(),
        ..Report::default()
    };

    // Shape validation -------------------------------------------------------
    let mut seen_ids: BTreeSet<&str> = BTreeSet::new();
    let mut entry_index: BTreeMap<Identity, &AllowEntry> = BTreeMap::new();
    for entry in &allowlist.allow {
        if !seen_ids.insert(entry.id.as_str()) {
            report.shape.push(format!("duplicate id {}", entry.id));
        }
        if entry.id.is_empty() {
            report.shape.push("entry with empty id".to_string());
        }
        if entry.path.is_empty() {
            report
                .shape
                .push(format!("entry {} has empty path", entry.id));
        }
        if Family::from_str(&entry.family).is_none() {
            report.shape.push(format!(
                "entry {} has unknown family {:?}",
                entry.id, entry.family
            ));
        }
        if SelectorKind::from_str(&entry.selector.kind).is_none() {
            report.shape.push(format!(
                "entry {} selector.kind must be one of method_call|macro_invocation|indexing, got {:?}",
                entry.id, entry.selector.kind
            ));
        }
        if entry.selector.container.is_empty() {
            report.shape.push(format!(
                "entry {} selector.container is empty (use \"<top>\" for module scope)",
                entry.id
            ));
        }
        if entry.selector.callee.is_empty() {
            report
                .shape
                .push(format!("entry {} selector.callee is empty", entry.id));
        }
        if entry.owner.is_empty() {
            report
                .shape
                .push(format!("entry {} has empty owner", entry.id));
        }
        if entry.explanation.is_empty() {
            report
                .shape
                .push(format!("entry {} has empty explanation", entry.id));
        }
        if !ALLOWED_CLASSIFICATIONS.contains(&entry.classification.as_str()) {
            report.shape.push(format!(
                "entry {} classification must be one of {:?}, got {:?}",
                entry.id, ALLOWED_CLASSIFICATIONS, entry.classification
            ));
        }
        match dates::parse_date(&entry.expires) {
            Ok(date) => {
                if date < today {
                    report.expired.push(format!(
                        "{} expired on {} ({})",
                        entry.id, entry.expires, entry.path
                    ));
                }
            }
            Err(err) => {
                report.shape.push(format!(
                    "entry {} has invalid expires {:?}: {err}",
                    entry.id, entry.expires
                ));
            }
        }
        let identity = entry.identity();
        if entry_index.insert(identity, entry).is_some() {
            report.shape.push(format!(
                "entry {} has the same identity as another entry",
                entry.id
            ));
        }
    }

    // Match findings against allowlist --------------------------------------
    let mut matched_identities: BTreeSet<Identity> = BTreeSet::new();
    for finding in findings {
        let identity = finding.identity();
        if entry_index.contains_key(&identity) {
            matched_identities.insert(identity);
            report.matched_count += 1;
        } else {
            report.unallowlisted.push(finding.clone());
        }
    }

    // Detect stale entries (allowlist entries with no matching finding) ----
    for (identity, entry) in &entry_index {
        if !matched_identities.contains(identity) {
            report.stale.push(format!(
                "{} (path={} family={} container={} callee={}) no longer matches any finding",
                entry.id, entry.path, entry.family, entry.selector.container, entry.selector.callee,
            ));
        }
    }

    Ok(report)
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn toml_string(s: &str) -> String {
    // Render a TOML basic string with required escaping.
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_ascii_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(source: &str) -> Result<Vec<Finding>> {
        let syntax = syn::parse_file(source).context("parse test source")?;
        let mut visitor = PanicVisitor {
            rel_path: PathBuf::from("test.rs"),
            ..PanicVisitor::default()
        };
        visitor.visit_file(&syntax);
        Ok(visitor.findings)
    }

    #[test]
    fn proposals_assign_one_id_per_unapproved_identity() -> Result<()> {
        let findings = parse("fn f() { x.unwrap(); x.unwrap(); y.unwrap(); }")?;
        assert_eq!(findings.len(), 3);
        let empty: AllowlistFile = toml::from_str("schema_version = \"0.3\"")?;
        let (text, count) = proposed_entries(&findings, &empty)?;
        let proposed: AllowlistFile = toml::from_str(&text)?;
        assert_eq!(count, 2);
        assert_eq!(proposed.allow.len(), 2);
        assert_eq!(next_id(&proposed)?, 3);
        let more = parse("fn f() { x.unwrap(); z.unwrap(); }")?;
        let (text, count) = proposed_entries(&more, &proposed)?;
        let added: AllowlistFile = toml::from_str(&text)?;
        assert_eq!(count, 1);
        let entry = added.allow.first().context("missing proposal")?;
        assert_eq!(entry.id, "panic-0003");
        assert_eq!(entry.selector.receiver_fingerprint, "z");
        Ok(())
    }

    #[test]
    fn detects_unwrap_in_function() -> Result<()> {
        let findings = parse(
            r#"
            fn read_thing(path: &str) -> String {
                std::fs::read_to_string(path).unwrap()
            }
            "#,
        )?;
        assert_eq!(findings.len(), 1, "{findings:?}");
        let f = findings.first().context("expected a method-call finding")?;
        assert_eq!(f.family, Family::Unwrap);
        assert_eq!(f.selector.kind, SelectorKind::MethodCall);
        assert_eq!(f.selector.callee, "unwrap");
        assert_eq!(f.selector.container, "read_thing");
        assert!(f.selector.receiver_fingerprint.contains("read_to_string"));
        Ok(())
    }

    #[test]
    fn detects_panic_macro_in_impl_method() -> Result<()> {
        let findings = parse(
            r#"
            struct Thing;
            impl Thing {
                fn boom(&self) {
                    panic!("nope");
                }
            }
            "#,
        )?;
        assert_eq!(findings.len(), 1);
        let f = findings.first().context("expected a macro finding")?;
        assert_eq!(f.family, Family::PanicMacro);
        assert_eq!(f.selector.kind, SelectorKind::MacroInvocation);
        assert_eq!(f.selector.container, "Thing::boom");
        Ok(())
    }

    #[test]
    fn trait_impl_containers_disambiguate_same_named_methods() -> Result<()> {
        // Pins the `visit_item_impl` container naming across the syn 3
        // `ItemImpl::trait_` tuple change. The dropped element was the `!` of
        // a negative impl, so every case below must name the trait exactly as
        // it did under syn 2.
        let findings = parse(
            r#"
            struct Thing;
            impl std::fmt::Display for Thing {
                fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    panic!("display");
                }
            }
            impl std::fmt::Debug for Thing {
                fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    panic!("debug");
                }
            }
            impl Thing {
                fn fmt(&self) {
                    panic!("inherent");
                }
            }
            "#,
        )?;

        let containers: Vec<&str> = findings
            .iter()
            .map(|finding| finding.selector.container.as_str())
            .collect();

        // Three same-named `fmt` methods must produce three distinct
        // identities, or allowlist entries would collide.
        assert_eq!(
            containers,
            vec![
                "<Thing as std::fmt::Display>::fmt",
                "<Thing as std::fmt::Debug>::fmt",
                "Thing::fmt",
            ],
            "{findings:?}"
        );
        Ok(())
    }

    #[test]
    fn negative_impl_is_traversed_without_disturbing_later_containers() -> Result<()> {
        // syn 2 carried the negative-impl `!` as a leading `Option<Not>` in
        // `ItemImpl::trait_`; syn 3 drops it from the tuple. A negative impl
        // has an empty body, so it contributes no findings of its own — what
        // this pins is that the visitor still traverses one cleanly and
        // leaves the container stack balanced for the impls around it.
        let source = r#"
            struct Thing;
            impl Thing {
                fn helper(&self) {
                    panic!("inherent");
                }
            }
            impl !Send for Thing {}
            impl PartialEq for Thing {
                fn eq(&self, other: &Self) -> bool {
                    panic!("eq");
                }
            }
            "#;

        // Assert the fixture's shape before asserting behavior over it. Without
        // this the test would pass vacuously if a future syn stopped parsing
        // `impl !Send for Thing {}` as an `ItemImpl`: the negative impl would
        // simply vanish, and the surrounding containers would still line up.
        let syntax = syn::parse_file(source);
        assert!(syntax.is_ok(), "fixture must parse under the current syn");
        let impls: Vec<&syn::ItemImpl> = syntax
            .iter()
            .flat_map(|file| &file.items)
            .filter_map(|item| match item {
                syn::Item::Impl(item) => Some(item),
                _ => None,
            })
            .collect();
        assert_eq!(impls.len(), 3, "fixture must contribute three impl blocks");
        let negative_trait = impls
            .get(1)
            .and_then(|item| item.trait_.as_ref())
            .map(|(trait_path, _)| path_string(trait_path));
        assert_eq!(
            negative_trait.as_deref(),
            Some("Send"),
            "the negative impl must still parse with its trait path"
        );

        let findings = parse(source)?;

        let containers: Vec<&str> = findings
            .iter()
            .map(|finding| finding.selector.container.as_str())
            .collect();
        assert_eq!(
            containers,
            vec!["Thing::helper", "<Thing as PartialEq>::eq"],
            "{findings:?}"
        );
        Ok(())
    }

    #[test]
    fn detects_element_and_range_indexing() -> Result<()> {
        let findings = parse(
            r#"
            fn split(s: &str) -> &str {
                let _ = s.as_bytes()[0];
                &s[1..3]
            }
            "#,
        )?;
        let families: Vec<Family> = findings.iter().map(|f| f.family).collect();
        assert!(families.contains(&Family::ElementIndexing), "{families:?}");
        assert!(families.contains(&Family::RangeIndexing), "{families:?}");
        Ok(())
    }

    #[test]
    fn nested_modules_disambiguate_container() -> Result<()> {
        let findings = parse(
            r#"
            mod a {
                pub fn boom() { panic!("a"); }
            }
            mod b {
                pub fn boom() { panic!("b"); }
            }
            "#,
        )?;
        assert_eq!(findings.len(), 2);
        let containers: Vec<&str> = findings
            .iter()
            .map(|f| f.selector.container.as_str())
            .collect();
        assert!(containers.contains(&"a::boom"), "{containers:?}");
        assert!(containers.contains(&"b::boom"), "{containers:?}");
        Ok(())
    }

    #[test]
    fn trait_impls_disambiguate_container() -> Result<()> {
        let findings = parse(
            r#"
            use std::fmt;
            struct Foo;
            impl fmt::Display for Foo {
                fn fmt(&self, _f: &mut fmt::Formatter) -> fmt::Result {
                    panic!("display");
                }
            }
            impl fmt::Debug for Foo {
                fn fmt(&self, _f: &mut fmt::Formatter) -> fmt::Result {
                    panic!("debug");
                }
            }
            "#,
        )?;
        assert_eq!(findings.len(), 2);
        let containers: Vec<&str> = findings
            .iter()
            .map(|f| f.selector.container.as_str())
            .collect();
        assert!(
            containers
                .iter()
                .any(|c| c.contains("Display") && c.contains("fmt")),
            "{containers:?}"
        );
        assert!(
            containers
                .iter()
                .any(|c| c.contains("Debug") && c.contains("fmt")),
            "{containers:?}"
        );
        Ok(())
    }

    #[test]
    fn normalize_path_uses_forward_slashes() {
        // Mirror what scan_workspace stores: relative path with forward
        // slashes, no current-dir or root-dir components, no UNC prefixes.
        let normalized = normalize_path(Path::new("crates/foo/src/lib.rs"));
        assert_eq!(normalized, PathBuf::from("crates/foo/src/lib.rs"));

        let with_curdir = normalize_path(Path::new("./crates/foo/src/lib.rs"));
        assert_eq!(with_curdir, PathBuf::from("crates/foo/src/lib.rs"));
    }

    #[test]
    fn closures_disambiguate_within_a_function() -> Result<()> {
        let findings = parse(
            r#"
            fn run() {
                let _ = (|| { panic!("first"); })();
                let _ = (|| { panic!("second"); })();
            }
            "#,
        )?;
        let containers: Vec<&str> = findings
            .iter()
            .map(|f| f.selector.container.as_str())
            .collect();
        assert!(containers.contains(&"run::<closure-0>"), "{containers:?}");
        assert!(containers.contains(&"run::<closure-1>"), "{containers:?}");
        Ok(())
    }

    #[test]
    fn long_fingerprints_get_stable_hash_suffix() {
        let long: String = "a".repeat(500);
        let fp = truncate_fingerprint(&long);
        assert!(fp.contains('…'), "{fp}");
        assert!(fp.contains('#'), "{fp}");
        // Same input → same hash (determinism).
        assert_eq!(fp, truncate_fingerprint(&long));
        // A distinct tail produces a distinct hash even when the head matches.
        let other: String = format!("{}b", "a".repeat(499));
        let fp_other = truncate_fingerprint(&other);
        assert_ne!(
            fp, fp_other,
            "head-collision must not yield same fingerprint"
        );
    }

    #[test]
    fn fnv1a_hex_is_deterministic() {
        let a = fnv1a_hex(b"hello");
        let b = fnv1a_hex(b"hello");
        assert_eq!(a, b);
        assert_ne!(a, fnv1a_hex(b"hellp"));
        assert_eq!(a.len(), 16);
    }

    #[test]
    fn ignores_safe_code() -> Result<()> {
        let findings = parse(
            r#"
            fn ok(x: Option<i32>) -> Option<i32> {
                x.map(|v| v + 1)
            }
            "#,
        )?;
        assert!(findings.is_empty(), "{findings:?}");
        Ok(())
    }

    #[test]
    fn matches_allowlist_by_selector_not_line() -> Result<()> {
        let source = r#"
            fn fixture() -> String {
                std::fs::read_to_string("x").unwrap()
            }
        "#;
        let findings = parse(source)?;
        let finding = findings
            .into_iter()
            .next()
            .context("expected the fixture finding")?;

        let allowlist_toml = format!(
            r#"
schema_version = "0.3"
[[allow]]
id = "panic-0001"
path = "test.rs"
family = "unwrap"
classification = "test_helper"
owner = "self"
explanation = "fixture builder"
expires = "2999-01-01"

[allow.selector]
kind = "method_call"
container = "fixture"
callee = "unwrap"
receiver_fingerprint = {receiver}
"#,
            receiver = toml_string(&finding.selector.receiver_fingerprint),
        );
        let allowlist: AllowlistFile = toml::from_str(&allowlist_toml)?;
        let report = evaluate(&[finding], &allowlist)?;
        assert_eq!(report.unallowlisted.len(), 0, "{report:?}");
        assert_eq!(report.matched_count, 1);
        assert!(report.stale.is_empty(), "{report:?}");
        Ok(())
    }

    #[test]
    fn flags_stale_entry() -> Result<()> {
        let allowlist_toml = r#"
schema_version = "0.3"
[[allow]]
id = "panic-0002"
path = "missing.rs"
family = "unwrap"
classification = "tooling"
owner = "self"
explanation = "no longer used"
expires = "2999-01-01"

[allow.selector]
kind = "method_call"
container = "gone"
callee = "unwrap"
receiver_fingerprint = "no::longer::here()"
"#;
        let allowlist: AllowlistFile = toml::from_str(allowlist_toml)?;
        let report = evaluate(&[], &allowlist)?;
        assert_eq!(report.stale.len(), 1, "{report:?}");
        assert!(report.has_errors());
        Ok(())
    }

    #[test]
    fn baseline_requires_a_real_future_day() -> Result<()> {
        let today = time::macros::date!(2026 - 12 - 31);
        for invalid in [
            "",
            "2026-12-30",
            "2026-12-31",
            "2027-02-29",
            "2027-01-01T00:00:00Z",
            "+2028-02-29",
        ] {
            assert!(
                validate_baseline_expiry(invalid, today).is_err(),
                "{invalid}"
            );
        }
        validate_baseline_expiry("2027-01-01", today)?;
        validate_baseline_expiry("2028-02-29", today)
    }

    #[test]
    fn saved_entry_is_valid_through_its_last_utc_day_in_both_modes() -> Result<()> {
        let findings = parse("fn f() { x.unwrap(); }")?;
        let allowlist: AllowlistFile = toml::from_str(
            r#"
schema_version = "0.3"
[[allow]]
id = "panic-0003"
path = "test.rs"
family = "unwrap"
classification = "test_helper"
owner = "xtask"
explanation = "Isolated fixture for the year boundary"
expires = "2026-12-31"

[allow.selector]
kind = "method_call"
container = "f"
callee = "unwrap"
receiver_fingerprint = "x"
"#,
        )?;
        let last = evaluate_on(&findings, &allowlist, time::macros::date!(2026 - 12 - 31))?;
        assert_eq!(last.matched_count, 1);
        assert!(
            !last.has_errors() && !last.has_blocking_errors(),
            "{last:?}"
        );

        let next = evaluate_on(&findings, &allowlist, time::macros::date!(2027 - 01 - 01))?;
        assert_eq!(next.matched_count, 1);
        assert_eq!(next.expired.len(), 1);
        assert_eq!(next.error_count(), 1);
        assert_eq!(next.blocking_error_count(), 1);
        assert!(next.has_errors() && next.has_blocking_errors(), "{next:?}");
        Ok(())
    }

    #[test]
    fn flags_expired_entry() -> Result<()> {
        let allowlist_toml = r#"
schema_version = "0.3"
[[allow]]
id = "panic-0003"
path = "test.rs"
family = "unwrap"
classification = "tooling"
owner = "self"
explanation = "old"
expires = "2000-01-01"

[allow.selector]
kind = "method_call"
container = "f"
callee = "unwrap"
receiver_fingerprint = "x"
"#;
        let allowlist: AllowlistFile = toml::from_str(allowlist_toml)?;
        let report = evaluate(&[], &allowlist)?;
        // Stale + expired both fire (selector is unmatched and date is past).
        assert!(!report.expired.is_empty(), "{report:?}");
        Ok(())
    }

    #[test]
    fn flags_unallowlisted_finding() -> Result<()> {
        let findings = parse(
            r#"
            fn boom() { panic!("x"); }
            "#,
        )?;
        let allowlist = AllowlistFile {
            schema_version: SCHEMA_VERSION.to_string(),
            allow: Vec::new(),
        };
        let report = evaluate(&findings, &allowlist)?;
        assert_eq!(report.unallowlisted.len(), 1);
        assert!(report.has_errors());
        Ok(())
    }

    #[test]
    fn rejects_unknown_classification() -> Result<()> {
        let allowlist_toml = r#"
schema_version = "0.3"
[[allow]]
id = "panic-0004"
path = "test.rs"
family = "unwrap"
classification = "wrong_value"
owner = "self"
explanation = "x"
expires = "2999-01-01"

[allow.selector]
kind = "method_call"
container = "f"
callee = "unwrap"
receiver_fingerprint = "x"
"#;
        let allowlist: AllowlistFile = toml::from_str(allowlist_toml)?;
        let report = evaluate(&[], &allowlist)?;
        assert!(
            report
                .shape
                .iter()
                .any(|s| s.contains("classification must be one of")),
            "{report:?}"
        );
        Ok(())
    }

    #[test]
    fn rejects_unknown_allowlist_fields() {
        let allowlist_toml = r#"
schema_version = "0.3"
unknown = "ignored would hide typos"
"#;
        let err = toml::from_str::<AllowlistFile>(allowlist_toml).expect_err("unknown key");
        assert!(
            err.to_string().contains("unknown field"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn next_id_picks_next_available() -> Result<()> {
        let allowlist = AllowlistFile {
            schema_version: SCHEMA_VERSION.to_string(),
            allow: vec![AllowEntry {
                id: "panic-0007".into(),
                path: "x".into(),
                family: "unwrap".into(),
                classification: "tooling".into(),
                owner: "x".into(),
                explanation: "x".into(),
                expires: "2999-01-01".into(),
                selector: SelectorTable {
                    kind: "method_call".into(),
                    container: "f".into(),
                    callee: "unwrap".into(),
                    receiver_fingerprint: "x".into(),
                },
                last_seen: None,
            }],
        };
        assert_eq!(next_id(&allowlist)?, 8);
        Ok(())
    }

    fn sample_finding(path: &str, container: &str) -> Finding {
        Finding {
            path: PathBuf::from(path),
            family: Family::Unwrap,
            selector: Selector {
                kind: SelectorKind::MethodCall,
                container: container.to_string(),
                callee: "unwrap".to_string(),
                receiver_fingerprint: "x".to_string(),
            },
            last_seen: LastSeen { line: 1, column: 1 },
            test_only: false,
        }
    }

    #[test]
    fn classify_finding_routes_test_and_production_surfaces() {
        let (class, owner, _) =
            classify_finding(&sample_finding("crates/tokmd/tests/cli.rs", "runs_help"));
        assert_eq!(class, "test_helper");
        assert_eq!(owner, "tokmd");

        let (class, owner, _) =
            classify_finding(&sample_finding("crates/tokmd/src/lib.rs", "tests::smoke"));
        assert_eq!(class, "test_helper");
        assert_eq!(owner, "tokmd");

        let (class, owner, _) =
            classify_finding(&sample_finding("crates/tokmd-core/src/ffi.rs", "run"));
        assert_eq!(class, "production");
        assert_eq!(owner, "tokmd-core");

        let (class, owner, _) =
            classify_finding(&sample_finding("xtask/src/tasks/no_panic.rs", "run_check"));
        assert_eq!(class, "tooling");
        assert_eq!(owner, "xtask");
    }
}
