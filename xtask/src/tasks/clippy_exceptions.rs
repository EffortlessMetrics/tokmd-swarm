//! AST-backed Clippy exception ledger checker.
//!
//! Validates `policy/clippy-exceptions.toml` and walks
//! source files to verify that every `#[expect(clippy::<lint>, reason =
//! "policy:clippy-NNNN ...")]` attribute corresponds to an entry in the
//! ledger for the same source path and lint. Bare allow attributes are
//! outside this checker’s scope.
//!
//! Advisory by default; --strict makes findings blocking.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::dates;
use anyhow::{Context, Result, bail};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use serde::Deserialize;
use syn::{Meta, Token, ext::IdentExt, punctuated::Punctuated};
use walkdir::WalkDir;

use crate::cli::ClippyExceptionsArgs;

const SKIP_DIRS: &[&str] = &[".git", "target", "node_modules", "run-artifacts"];

#[derive(Debug, Deserialize)]
struct ExceptionsFile {
    schema_version: String,
    #[serde(default)]
    policy: Option<String>,
    #[serde(default)]
    owner: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    updated: Option<String>,
    #[serde(default)]
    exception: Vec<Exception>,
}

#[derive(Debug, Deserialize)]
struct Exception {
    id: String,
    lint: String,
    path: String,
    #[serde(default)]
    classification: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    expires: Option<String>,
    #[serde(default)]
    selector: Option<Selector>,
    #[serde(default)]
    last_seen: Option<LastSeen>,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct Selector {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    container: String,
    #[serde(default)]
    text_contains: String,
}

#[derive(Debug, Deserialize)]
#[allow(dead_code)]
struct LastSeen {
    #[serde(default)]
    line: Option<u64>,
    #[serde(default)]
    column: Option<u64>,
}

pub fn run(args: ClippyExceptionsArgs) -> Result<()> {
    let root = workspace_root()?;
    let path = root.join(&args.policy);
    let file = parse(&path)?;

    let mut hard_errors = Vec::new();
    if file.schema_version != "1.0" {
        hard_errors.push(format!(
            "{}: unsupported schema_version {:?}",
            path.display(),
            file.schema_version
        ));
    }

    let mut findings = Vec::new();
    validate_entries(&file.exception, &mut findings);

    let scope = scan_source(&root, &file.exception, &mut findings)?;
    findings.sort_unstable();
    println!(
        "clippy-exceptions: inspected {} Rust files and checked {} Clippy lint expectations",
        scope.files, scope.checked
    );

    if let Some(report_dir) = &args.report_dir {
        let dir = root.join(report_dir);
        fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
        let out = dir.join("clippy-exceptions-report.txt");
        let body = render_report(&file, &scope, &findings, &hard_errors);
        fs::write(&out, &body).with_context(|| format!("write {}", out.display()))?;
        println!("clippy-exceptions report written to {}", out.display());
    }

    if !hard_errors.is_empty() {
        for err in &hard_errors {
            eprintln!("error: {err}");
        }
        bail!("clippy-exceptions: {} hard error(s)", hard_errors.len());
    }

    if findings.is_empty() {
        println!(
            "clippy-exceptions OK: {} entries, schema {}",
            file.exception.len(),
            file.schema_version
        );
        return Ok(());
    }

    println!("clippy-exceptions findings ({}):", findings.len());
    for finding in findings.iter().take(50) {
        println!("  - {finding}");
    }
    if findings.len() > 50 {
        println!("  ... ({} more, see report)", findings.len() - 50);
    }

    if args.strict {
        bail!("clippy-exceptions: {} finding(s) (strict)", findings.len());
    }
    println!("(advisory mode; rerun with --strict to fail on findings)");
    Ok(())
}

fn validate_entries(entries: &[Exception], findings: &mut Vec<String>) {
    let today = dates::today();
    let mut seen_ids: BTreeMap<&str, usize> = BTreeMap::new();
    for (i, e) in entries.iter().enumerate() {
        if let Some(prev) = seen_ids.insert(e.id.as_str(), i) {
            findings.push(format!(
                "duplicate id {:?} at index {} (previous index {})",
                e.id, i, prev
            ));
        }
        if !e.id.starts_with("clippy-") {
            findings.push(format!("entry {:?}: id must start with 'clippy-'", e.id));
        }
        if !e.lint.starts_with("clippy::") {
            findings.push(format!("entry {:?}: lint must start with 'clippy::'", e.id));
        }
        if e.path.is_empty() {
            findings.push(format!("entry {:?}: missing path", e.id));
        }
        if e.classification.is_empty() {
            findings.push(format!("entry {:?}: missing classification", e.id));
        }
        if e.owner.is_empty() {
            findings.push(format!("entry {:?}: missing owner", e.id));
        }
        if e.reason.is_empty() {
            findings.push(format!("entry {:?}: missing reason", e.id));
        }
        match &e.expires {
            None => findings.push(format!("entry {:?}: missing expires", e.id)),
            Some(date) => match dates::parse_date(date) {
                Ok(parsed) if parsed < today => {
                    findings.push(format!("entry {:?}: expired on {date}", e.id));
                }
                Ok(_) => {}
                Err(err) => findings.push(format!(
                    "entry {:?}: expires {:?} is not YYYY-MM-DD ({err})",
                    e.id, date
                )),
            },
        }
        if e.selector.is_none() {
            // Selector is optional but recommended.
        }
    }
}

/// Count distinct Clippy lints per attribute. One ledger row can cover
/// the same lint in multiple attributes in its file.
#[derive(Default)]
struct Scope {
    files: usize,
    checked: usize,
}

fn scan_source(root: &Path, ledger: &[Exception], findings: &mut Vec<String>) -> Result<Scope> {
    let mut scope = Scope::default();
    for entry in WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .filter_entry(|e| !is_skipped(e.path(), root))
    {
        let entry = entry.context("walk Clippy exception sources")?;
        let path = entry.path();
        if !entry.file_type().is_file() || path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let body = fs::read_to_string(path)
            .with_context(|| format!("read Clippy exception source {}", path.display()))?;
        let rel = receipt_path(root, path)?;
        scope.files += 1;
        scope.checked += scan_body(&rel, &body, ledger, findings);
    }
    Ok(scope)
}

// Only native separators delimit path components. On Unix a
// backslash is part of a name, and must not bind a different file.
fn receipt_path(root: &Path, path: &Path) -> Result<String> {
    Ok(path
        .strip_prefix(root)?
        .iter()
        .map(|part| part.to_str())
        .collect::<Option<Vec<_>>>()
        .with_context(|| format!("non-UTF-8 Clippy source path {path:?}"))?
        .join("/"))
}

/// Walk token groups so literal attributes passed to macros such as proptest!
/// are visible. Rust comments and string contents cannot supply an attribute.
/// This inspects written attributes without running a macro or evaluating cfg.
fn scan_body(path: &str, body: &str, ledger: &[Exception], findings: &mut Vec<String>) -> usize {
    if !body.contains("expect") || !body.contains("clippy") {
        return 0;
    }
    let tokens = match body.trim_start_matches('\u{feff}').parse::<TokenStream>() {
        Ok(tokens) => tokens,
        Err(error) => {
            findings.push(format!(
                "{path}: cannot tokenize Clippy expectations: {error}"
            ));
            return 0;
        }
    };
    let mut checked = 0;
    for (line, tokens) in expectation_attributes(tokens) {
        let at = format!("{path}:{line}");
        match syn::parse2::<Meta>(tokens)
            .and_then(|meta| inspect_attribute(&meta, path, &at, ledger, findings))
        {
            Ok(count) => checked += count,
            Err(err) => findings.push(format!("{at}: invalid attribute: {err}")),
        }
    }
    checked
}

fn expectation_attributes(tokens: TokenStream) -> Vec<(usize, TokenStream)> {
    let mut pending = vec![tokens];
    let mut attributes = Vec::new();
    while let Some(stream) = pending.pop() {
        let mut prefix = None;
        for token in stream {
            let TokenTree::Group(group) = token else {
                prefix = attribute_prefix(token, prefix);
                continue;
            };
            if let Some(at) = attribute_line(prefix.take(), &group) {
                attributes.push((at, group.stream()));
            }
            // An opaque attribute argument can itself contain literal
            // attributes. Bare nested cfg_attr metas have no # prefix
            // and are handled separately by inspect_attribute.
            pending.push(group.stream());
        }
    }
    attributes
}

struct AttributePrefix {
    line: usize,
    inner: bool,
}

fn attribute_prefix(
    token: TokenTree,
    previous: Option<AttributePrefix>,
) -> Option<AttributePrefix> {
    let TokenTree::Punct(p) = token else {
        return None;
    };
    match (p.as_char(), previous) {
        ('#', _) => Some(AttributePrefix {
            line: p.span().start().line,
            inner: false,
        }),
        ('!', Some(prefix)) if !prefix.inner => Some(AttributePrefix {
            inner: true,
            ..prefix
        }),
        _ => None,
    }
}

// A leading # or #! distinguishes attributes from plain array expressions.
fn attribute_line(prefix: Option<AttributePrefix>, group: &proc_macro2::Group) -> Option<usize> {
    let line = prefix?.line;
    if group.delimiter() != Delimiter::Bracket {
        return None;
    }
    let TokenTree::Ident(name) = group.stream().into_iter().next()? else {
        return None;
    };
    let name = name.unraw();
    (name == "expect" || name == "cfg_attr").then_some(line)
}

// A cfg_attr predicate can be a boolean literal. Only the remaining
// arguments are attributes. Inspect those regardless of the predicate.
fn cfg_attributes(input: syn::parse::ParseStream<'_>) -> syn::Result<Punctuated<Meta, Token![,]>> {
    if input.peek(syn::LitBool) {
        input.parse::<syn::LitBool>()?;
    } else {
        input.parse::<Meta>()?;
    }
    input.parse::<Token![,]>()?;
    Punctuated::parse_terminated(input)
}

fn inspect_attribute(
    meta: &Meta,
    path: &str,
    at: &str,
    ledger: &[Exception],
    findings: &mut Vec<String>,
) -> syn::Result<usize> {
    let Some(name) = meta.path().get_ident().map(IdentExt::unraw) else {
        return Ok(0);
    };
    if name != "expect" && name != "cfg_attr" {
        return Ok(0);
    }
    let list = meta.require_list()?;
    if name == "cfg_attr" {
        let mut count = 0;
        for nested in list.parse_args_with(cfg_attributes)? {
            count += inspect_attribute(&nested, path, at, ledger, findings)?;
        }
        return Ok(count);
    }

    let args = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)?;
    let lints: BTreeSet<_> = args.iter().filter_map(clippy_lint).collect();
    if !lints.is_empty() {
        let reason = args.iter().find_map(extract_reason);
        validate_links(path, at, &lints, reason.as_deref(), ledger, findings);
    }
    Ok(lints.len())
}

fn clippy_lint(arg: &Meta) -> Option<String> {
    let mut segments = arg.path().segments.iter();
    if segments.next()?.ident.unraw() != "clippy" {
        return None;
    }
    Some(
        arg.path()
            .segments
            .iter()
            .map(|s| s.ident.unraw().to_string())
            .collect::<Vec<_>>()
            .join("::"),
    )
}

fn validate_links(
    path: &str,
    at: &str,
    lints: &BTreeSet<String>,
    reason: Option<&str>,
    ledger: &[Exception],
    findings: &mut Vec<String>,
) {
    let Some(reason) = reason else {
        findings.push(format!(
            "{at}: #[expect(clippy::...)] without reason = \"...\""
        ));
        return;
    };
    let mut receipts = policy_ids(reason)
        .filter(|id| id.starts_with("clippy-"))
        .peekable();
    if receipts.peek().is_none() {
        findings.push(format!("{at}: reason missing policy:clippy-NNNN link"));
        return;
    }
    let mut missing = lints.clone();
    for id in receipts {
        match linked_lint(id, ledger, path, lints) {
            Ok(lint) => {
                missing.remove(lint);
            }
            Err(message) => findings.push(format!("{at}: {message}")),
        }
    }
    // If every link was invalid, the specific diagnostics above explain why.
    if missing.len() < lints.len() {
        for lint in missing {
            findings.push(format!("{at}: no matching receipt for {lint}"));
        }
    }
}

fn linked_lint<'a>(
    id: &str,
    ledger: &'a [Exception],
    path: &str,
    lints: &BTreeSet<String>,
) -> Result<&'a str> {
    let row = ledger
        .iter()
        .find(|e| e.id == id)
        .with_context(|| format!("references unknown policy id {id}"))?;
    if row.path != path || !lints.contains(&row.lint) {
        bail!("{id} covers {} in {}", row.lint, row.path);
    }
    Ok(&row.lint)
}

fn extract_reason(arg: &Meta) -> Option<String> {
    if let Meta::NameValue(pair) = arg
        && pair.path.is_ident("reason")
        && let syn::Expr::Lit(value) = &pair.value
        && let syn::Lit::Str(text) = &value.lit
    {
        Some(text.value())
    } else {
        None
    }
}

fn policy_ids(reason: &str) -> impl Iterator<Item = &str> {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    reason
        .match_indices("policy:")
        .filter_map(move |(pos, marker)| {
            if reason.get(..pos)?.ends_with(is_word) {
                return None;
            }
            let rest = reason.get(pos + marker.len()..)?;
            let id = rest.split(|c: char| !is_word(c)).next()?;
            (!id.is_empty()).then_some(id)
        })
}

fn is_skipped(path: &Path, root: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return false;
    };
    let Some(first) = rel.iter().next().and_then(|s| s.to_str()) else {
        return false;
    };
    SKIP_DIRS.contains(&first)
}

fn parse(path: &Path) -> Result<ExceptionsFile> {
    let body = fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    toml::from_str(&body).with_context(|| format!("parse {}", path.display()))
}

fn render_report(
    file: &ExceptionsFile,
    scope: &Scope,
    findings: &[String],
    hard_errors: &[String],
) -> String {
    let mut out = String::new();
    out.push_str("# Clippy exceptions report\n\n");
    if let Some(name) = &file.policy {
        out.push_str(&format!("- policy: {name}\n"));
    }
    if let Some(owner) = &file.owner {
        out.push_str(&format!("- owner: {owner}\n"));
    }
    if let Some(status) = &file.status {
        out.push_str(&format!("- status: {status}\n"));
    }
    if let Some(updated) = &file.updated {
        out.push_str(&format!("- updated: {updated}\n"));
    }
    let with_selector = file
        .exception
        .iter()
        .filter(|e| e.selector.is_some())
        .count();
    let with_last_seen = file
        .exception
        .iter()
        .filter(|e| e.last_seen.is_some())
        .count();
    out.push_str(&format!("- Rust files inspected: {}\n", scope.files));
    out.push_str(&format!(
        "- Clippy lint expectations checked: {}\n",
        scope.checked
    ));
    out.push_str(&format!("- entries: {}\n", file.exception.len()));
    out.push_str(&format!("- entries with selector: {with_selector}\n"));
    out.push_str(&format!("- entries with last_seen: {with_last_seen}\n"));
    out.push_str(&format!("- findings: {}\n", findings.len()));
    out.push_str(&format!("- hard errors: {}\n\n", hard_errors.len()));

    if !findings.is_empty() {
        out.push_str("## Findings\n\n");
        for f in findings {
            out.push_str(&format!("- {f}\n"));
        }
    }

    if !hard_errors.is_empty() {
        out.push_str("\n## Hard errors\n\n");
        for f in hard_errors {
            out.push_str(&format!("- {f}\n"));
        }
    }

    out
}

fn workspace_root() -> Result<PathBuf> {
    let metadata = cargo_metadata::MetadataCommand::new()
        .no_deps()
        .exec()
        .context("locate workspace root")?;
    Ok(metadata.workspace_root.into_std_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> Exception {
        Exception {
            id: id.into(),
            lint: "clippy::indexing_slicing".into(),
            path: "crates/x/src/lib.rs".into(),
            classification: "generated_table".into(),
            owner: "model".into(),
            reason: "test".into(),
            expires: Some("2099-12-31".into()),
            selector: None,
            last_seen: None,
        }
    }

    #[test]
    fn duplicate_id_is_finding() {
        let entries = vec![entry("clippy-0001"), entry("clippy-0001")];
        let mut findings = Vec::new();
        validate_entries(&entries, &mut findings);
        assert!(
            findings.iter().any(|f| f.contains("duplicate id")),
            "{findings:?}"
        );
    }

    #[test]
    fn expired_is_finding() {
        let mut e = entry("clippy-0002");
        e.expires = Some("2020-01-01".into());
        let mut findings = Vec::new();
        validate_entries(&[e], &mut findings);
        assert!(
            findings.iter().any(|f| f.contains("expired on 2020-01-01")),
            "{findings:?}"
        );
    }

    #[test]
    fn id_must_start_with_clippy_prefix() {
        let mut e = entry("foo-0003");
        e.id = "foo-0003".into();
        let mut findings = Vec::new();
        validate_entries(&[e], &mut findings);
        assert!(
            findings
                .iter()
                .any(|f| f.contains("must start with 'clippy-'")),
            "{findings:?}"
        );
    }

    #[test]
    fn extract_reason_finds_quoted_value() -> Result<()> {
        let field = syn::parse_str::<Meta>(r#"reason = "policy:clippy-0001 generated table""#)?;
        assert_eq!(
            extract_reason(&field).as_deref(),
            Some("policy:clippy-0001 generated table"),
        );
        Ok(())
    }

    #[test]
    fn extract_policy_id_takes_alphanumerics() {
        assert_eq!(
            policy_ids("policy:clippy-0001 generated table").next(),
            Some("clippy-0001"),
        );
    }

    #[test]
    fn extract_reason_handles_boundaries() {
        for (line, expected) in [
            ("", None),
            ("reason", None),
            ("reason =", None),
            ("reason = \"open", None),
            ("reason=\"\"", Some("")),
            ("reason = \"é\"", Some("é")),
            ("é reason = \"é\" reason = \"later\"", None),
            ("reasons, reason = \"x\"", None),
            ("reasons = \"x\"", None),
            ("reason = 123", None),
        ] {
            let parsed = syn::parse_str::<Meta>(line).ok();
            assert_eq!(
                parsed.as_ref().and_then(extract_reason).as_deref(),
                expected,
                "{line:?}"
            );
        }
    }

    #[test]
    fn extract_policy_id_handles_boundaries() {
        for (reason, expected) in [
            ("", None),
            ("clippy-0001", None),
            ("policy:", None),
            ("policy: clippy-0001", None),
            ("policy:\u{e9}", None),
            ("policy:clippy-0001", Some("clippy-0001")),
            ("\u{e9} policy:a_1\u{e9} policy:b", Some("a_1")),
        ] {
            assert_eq!(policy_ids(reason).next(), expected, "{reason:?}");
        }
    }

    #[test]
    fn scan_body_flags_missing_reason() {
        let body = "#[expect(clippy::indexing_slicing)]\nfn x() {}\n";
        let known = [entry("clippy-0001")];
        let mut findings = Vec::new();
        scan_body("crates/x/src/lib.rs", body, &known, &mut findings);
        assert!(
            findings.iter().any(|f| f.contains("without reason")),
            "{findings:?}"
        );
    }

    #[test]
    fn scan_body_flags_unknown_policy_id() {
        let body =
            "#[expect(clippy::indexing_slicing, reason = \"policy:clippy-9999 oh\")]\nfn x() {}\n";
        let known = [entry("clippy-0001")];
        let mut findings = Vec::new();
        scan_body("crates/x/src/lib.rs", body, &known, &mut findings);
        assert!(
            findings
                .iter()
                .any(|f| f.contains("unknown policy id clippy-9999")),
            "{findings:?}"
        );
    }

    fn boolean_cfg_attr(predicate: &str) {
        let path = "crates/x/src/lib.rs";
        let source = format!(
            r#"#[cfg_attr({predicate}, expect(
                clippy::indexing_slicing, reason = "policy:clippy-0001"
            ))] fn a() {{}}"#
        );
        let mut findings = Vec::new();
        let count = scan_body(path, &source, &[entry("clippy-0001")], &mut findings);
        assert_eq!((count, findings), (1, Vec::new()));
    }

    #[test]
    fn scan_body_checks_true_cfg_attr() {
        boolean_cfg_attr("true");
    }

    #[test]
    fn scan_body_checks_false_cfg_attr() {
        boolean_cfg_attr("false");
    }

    #[test]
    fn scan_body_checks_inactive_nested_expectations() {
        let body = "#[cfg_attr(test, cfg_attr(false, expect(clippy::indexing_slicing)))]";
        let findings = issues("a.rs", body);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert!(
            findings.iter().any(|f| f.contains("without reason")),
            "{findings:?}"
        );
    }

    #[test]
    fn scan_body_rejects_a_missing_predicate_separator() {
        let body = "#[cfg_attr(false expect(clippy::indexing_slicing))]";
        let findings = issues("a.rs", body);
        assert!(
            findings.iter().any(|f| f.contains("invalid attribute")),
            "{findings:?}"
        );
    }

    #[test]
    fn scan_body_ignores_repeated_bangs_but_keeps_the_next_attribute() {
        let body = r#"
macro_rules! discard { ($($t:tt)*) => {}; }
discard! {
    #!![expect(clippy::too_many_arguments)]
    # ! ! ! [expect(clippy::too_many_arguments)]
    #![expect(clippy::indexing_slicing)]
    #[expect(clippy::indexing_slicing)]
}
"#;
        let findings = issues("a.rs", body);
        assert_eq!(findings.len(), 2, "{findings:?}");
        for location in ["a.rs:6:", "a.rs:7:"] {
            assert!(
                findings
                    .iter()
                    .any(|f| f.starts_with(location) && f.contains("without reason")),
                "{findings:?}"
            );
        }
    }

    #[test]
    fn scan_body_accepts_known_id() {
        let body =
            "#[expect(clippy::indexing_slicing, reason = \"policy:clippy-0001 ok\")]\nfn x() {}\n";
        let known = [entry("clippy-0001")];
        let mut findings = Vec::new();
        scan_body("crates/x/src/lib.rs", body, &known, &mut findings);
        assert!(findings.is_empty(), "{findings:?}");
    }

    fn issues(path: &str, body: &str) -> Vec<String> {
        let known = [entry("clippy-0001")];
        let mut findings = Vec::new();
        scan_body(path, body, &known, &mut findings);
        findings
    }

    #[test]
    fn scan_body_preserves_multiline_and_inner_locations() {
        let body = r#"
#![expect(clippy::indexing_slicing)]
#[test]
#[expect(
    clippy::assertions_on_constants,
    reason = "test failure path when build_complexity_report returns Err"
)]
fn sample() {}
"#;
        let findings = issues("a.rs", body);
        assert_eq!(findings.len(), 2, "{findings:?}");
        assert!(
            findings
                .iter()
                .any(|s| s.starts_with("a.rs:2:") && s.contains("without reason"))
        );
        assert!(
            findings
                .iter()
                .any(|s| s.starts_with("a.rs:4:") && s.contains("missing policy"))
        );
    }

    #[test]
    fn scan_body_binds_both_path_and_lint() {
        let path = "crates/x/src/lib.rs";
        let body =
            r#"#[expect(clippy::indexing_slicing, reason = "policy:clippy-0001 ok")] fn a() {}"#;
        assert!(issues(path, body).is_empty());
        for findings in [
            issues("crates/y/src/lib.rs", body),
            issues(
                path,
                &body.replace("indexing_slicing", "too_many_arguments"),
            ),
            issues(
                path,
                &body.replace(
                    "clippy::indexing_slicing",
                    "clippy::indexing_slicing, clippy::too_many_arguments",
                ),
            ),
            issues(path, &body.replace("policy:", "notpolicy:")),
        ] {
            assert!(!findings.is_empty(), "{findings:?}");
        }
    }

    #[test]
    fn scan_body_includes_macro_inputs_and_nested_cfg_attr() {
        let body = r#"
proptest! {
    #[expect(
        clippy::indexing_slicing,
        reason = "policy:clippy-9999 unknown"
    )]
    fn example(i in 0..10) {}
}
#[cfg_attr(any(), inline, cfg_attr(test, expect(clippy::indexing_slicing)))]
fn example() {}
"#;
        let findings = issues("a.rs", body);
        assert_eq!(findings.len(), 2, "{findings:?}");
        assert!(
            findings
                .iter()
                .any(|s| s.contains("unknown policy id clippy-9999"))
        );
        assert!(findings.iter().any(|s| s.contains("without reason")));
    }

    #[test]
    fn scan_body_ignores_examples_in_literals_and_comments() {
        let body = r##"
const EXAMPLE: &str = r#"
#[expect(clippy::indexing_slicing)]
"#;
/*
#[expect(clippy::indexing_slicing)]
*/
// #[expect(clippy::indexing_slicing)]
#[expect(dead_code, reason = "clippy::indexing_slicing")]
fn example() {}
"##;
        let findings = issues("a.rs", body);
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn scan_body_handles_raw_strings_escapes_and_trailing_commas() {
        let body = r##"
#[expect(clippy::indexing_slicing, reason = r#"policy:clippy-0001 table"#,)]
#[expect(clippy::indexing_slicing, reason = "see \"table\" (policy:clippy-0001)")]
fn sample() {}
"##;
        let findings = issues("crates/x/src/lib.rs", body);
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn scan_body_binds_each_lint_with_its_own_id() {
        let path = "crates/x/src/lib.rs";
        let mut other = entry("clippy-0002");
        other.lint = "clippy::too_many_arguments".into();
        let ledger = [entry("clippy-0001"), other];
        let body = r#"#[expect(
            clippy::indexing_slicing, clippy::too_many_arguments, unused,
            reason = "policy:no-panic:panic-1001 policy:clippy-0001 and policy:clippy-0002",
        )] fn sample() {}"#;
        let mut results = Vec::new();
        assert_eq!(scan_body(path, body, &ledger, &mut results), 2);
        assert!(results.is_empty(), "{results:?}");
        let stale = body.replace("clippy-0002", "clippy-0001 policy:clippy-9999");
        assert_eq!(scan_body(path, &stale, &ledger, &mut results), 2);
        assert!(
            results
                .iter()
                .any(|s| s.contains("unknown policy id clippy-9999"))
        );
        assert!(
            results
                .iter()
                .any(|s| s.contains("no matching receipt for clippy::too_many_arguments"))
        );
    }

    #[test]
    fn scan_body_keeps_parse_failures_visible() {
        for body in [
            "#[expect(clippy::indexing_slicing",
            "#[expect(clippy::indexing_slicing, reason = )] fn x() {}",
            "#[expect(clippy::indexing_slicing, reason = concat!(\"policy:\", \"clippy-0001\"))]",
            "#[r#expect(r#clippy::r#indexing_slicing)] fn f() {}",
        ] {
            let findings = issues("crates/x/src/lib.rs", body);
            assert!(!findings.is_empty(), "{body:?}");
        }
    }

    #[test]
    fn scan_body_visits_literal_attributes_inside_cfg_attr_arguments_once() {
        let body = r#"
#[cfg_attr(any(), cfg_attr(test, expect(clippy::indexing_slicing)),
    wrapper(#[expect(clippy::too_many_arguments)] fn inner() {}))]
fn outer() {}
"#;
        let findings = issues("a.rs", body);
        assert_eq!(findings.len(), 2, "{findings:?}");
        for location in ["a.rs:2:", "a.rs:3:"] {
            assert!(
                findings
                    .iter()
                    .any(|f| f.starts_with(location) && f.contains("without reason")),
                "{findings:?}"
            );
        }
    }

    #[test]
    fn scan_source_matches_native_components_to_the_ledger() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let ledger = [entry("clippy-0001")];
        let src = temp.path().join("crates").join("x").join("src");
        fs::create_dir_all(&src)?;
        fs::write(
            src.join("lib.rs"),
            r#"#[expect(clippy::indexing_slicing, reason="policy:clippy-0001")] fn f() {}"#,
        )?;
        let mut findings = Vec::new();
        let scope = scan_source(temp.path(), &ledger, &mut findings)?;
        assert_eq!((scope.files, scope.checked), (1, 1));
        assert!(findings.is_empty(), "{findings:?}");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn scan_source_keeps_backslashes_in_unix_file_names() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let ledger = [entry("clippy-0001")];
        let name = r"crates\x\src\lib.rs";
        fs::write(
            temp.path().join(name),
            r#"#[expect(clippy::indexing_slicing, reason="policy:clippy-0001")] fn f() {}"#,
        )?;
        let mut findings = Vec::new();
        let scope = scan_source(temp.path(), &ledger, &mut findings)?;
        assert_eq!((scope.files, scope.checked), (1, 1));
        let [finding] = findings.as_slice() else {
            bail!("expected one file mismatch, got {findings:?}");
        };
        assert!(
            finding.starts_with(name)
                && finding.contains("covers clippy::indexing_slicing in crates/x/src/lib.rs"),
            "{finding}"
        );
        Ok(())
    }

    // APFS may reject the name before a directory walk can encounter it.
    // Exercise the same conversion without relying on filesystem support.
    #[cfg(any(unix, windows))]
    #[test]
    fn receipt_path_rejects_unrepresentable_native_names() -> Result<()> {
        use std::ffi::OsString;
        #[cfg(unix)]
        use std::os::unix::ffi::OsStringExt;
        #[cfg(windows)]
        use std::os::windows::ffi::OsStringExt;

        #[cfg(unix)]
        let name = OsString::from_vec(vec![0xff]);
        #[cfg(windows)]
        let name = OsString::from_wide(&[0xd800]);

        let root = Path::new("root");
        let path = root.join(name).join("lib.rs");
        assert_eq!(
            receipt_path(root, &root.join("\u{fffd}").join("lib.rs"))?,
            "\u{fffd}/lib.rs"
        );
        let Err(error) = receipt_path(root, &path) else {
            bail!("an unrepresentable component must not bind a replacement character");
        };
        assert!(error.to_string().contains("UTF-8"), "{error}");
        Ok(())
    }

    #[cfg(all(unix, not(target_vendor = "apple")))]
    #[test]
    fn scan_source_rejects_non_utf8_names_without_aliasing() -> Result<()> {
        use std::os::unix::ffi::OsStrExt;

        let temp = tempfile::tempdir()?;
        let name = std::ffi::OsStr::from_bytes(b"source-\xff.rs");
        fs::write(temp.path().join(name), "fn f() {}")?;
        let Err(error) = scan_source(temp.path(), &[], &mut Vec::new()) else {
            bail!("non-UTF-8 names cannot be matched to a ledger path");
        };
        assert!(error.to_string().contains("UTF-8"), "{error}");
        Ok(())
    }
}
