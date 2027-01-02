//! Test-only function comparisons for the advisory shadow. No semantic lookup.
mod corpus;

use super::{AstShadowCompareArgs, bool_field, read_manifest_paths, run_with_root, string_field};
use anyhow::{Context, Result, ensure};
use corpus::{CASES, RUST, TYPESCRIPT};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use tokmd_analysis::ast::{
    AstLanguage, RustLandmarkKind, SyntaxParseOptions, SyntaxParseStatus, SyntaxSymbol,
    parse_rust_landmarks, parse_syntax_receipt,
};

const MANIFEST: &str = "policy/ast-shadow-corpus.toml";
type LineKey<'a> = (&'a str, usize, usize);

#[derive(Clone, Copy)]
struct Case<'a> {
    path: &'static str,
    language: AstLanguage,
    blake3: &'static str,
    functions: &'a [ExpectedFunction],
    population: Population,
}

#[derive(Clone, Copy)]
enum Population {
    Clean {
        // A pair of indistinguishable occurrences and the heuristic multiplicity.
        ambiguous: Option<(LineKey<'static>, usize)>,
        missing: &'static [LineKey<'static>],
        extra: &'static [LineKey<'static>],
    },
    Degraded {
        broken_line: usize,
    },
}

#[derive(Clone, Copy)]
struct ExpectedFunction {
    identity: &'static str,
    kind: &'static str,
    bytes: [usize; 2],
    span: [usize; 4],
}

impl ExpectedFunction {
    fn name(self) -> &'static str {
        self.identity
            .rsplit(['.', ':'])
            .next()
            .unwrap_or(self.identity)
    }

    fn line_key(self) -> LineKey<'static> {
        let [start, _, end, _] = self.span;
        (self.name(), start, end)
    }

    fn offsets(self, crlf: bool) -> [usize; 2] {
        let [start, _, end, _] = self.span;
        let [a, b] = self.bytes;
        if crlf {
            [a + start - 1, b + end - 1]
        } else {
            [a, b]
        }
    }
}

fn check_fixture_bytes(case: Case<'_>, source: &str) -> Result<()> {
    let observed = blake3::hash(source.as_bytes());
    ensure!(
        observed.to_hex().as_str() == case.blake3,
        "{} source digest mismatch: {observed}; review the literal oracle",
        case.path
    );
    Ok(())
}

// The syntax API exposes byte columns, not absolute offsets. Resolve them
// against the actual input, retaining both bytes of each CRLF.
fn offset(source: &str, line: usize, column: usize) -> Result<usize> {
    let mut lines = source.split_inclusive('\n');
    let preceding: usize = lines
        .by_ref()
        .take(line.checked_sub(1).context("zero line")?)
        .map(str::len)
        .sum();
    let current = lines.next().context("missing line")?;
    let prefix = current
        .get(..column.checked_sub(1).context("zero column")?)
        .context("invalid byte column")?;
    Ok(preceding + prefix.len())
}

// TS/TSX and Python emit the owners used here. For these fixtures the
// enclosing declarations are strictly nested, in source order.
fn qualified(symbol: &SyntaxSymbol, symbols: &[&SyntaxSymbol]) -> String {
    let s = symbol.span;
    symbols
        .iter()
        .filter(|owner| {
            let o = owner.span;
            (o.start_line, o.start_column) < (s.start_line, s.start_column)
                && (s.end_line, s.end_column) <= (o.end_line, o.end_column)
        })
        .map(|owner| owner.name.as_str())
        .chain([symbol.name.as_str()])
        .collect::<Vec<_>>()
        .join(".")
}

fn syntax(case: Case<'_>, source: &str) -> Result<Vec<SyntaxSymbol>> {
    let parse = || parse_syntax_receipt(case.path, source, SyntaxParseOptions::default());
    let receipt = parse();
    let degraded = matches!(case.population, Population::Degraded { .. });
    let status = if degraded {
        SyntaxParseStatus::ParseDegraded
    } else {
        SyntaxParseStatus::Complete
    };
    let (parser, grammar) = match case.language {
        AstLanguage::Rust => ("tree-sitter-rust", "tree_sitter_rust"),
        AstLanguage::TypeScript => ("tree-sitter-typescript", "tree_sitter_typescript"),
        AstLanguage::Tsx => ("tree-sitter-typescript", "tree_sitter_tsx"),
        AstLanguage::Python => ("tree-sitter-python", "tree_sitter_python"),
    };
    ensure!(
        receipt.status == status && receipt.has_error == degraded,
        "wrong parse status"
    );
    ensure!(
        receipt.language == Some(case.language)
            && receipt.path == case.path
            && receipt.source_bytes == source.len()
            && receipt.parser_crate == Some(parser)
            && receipt.grammar_symbol == Some(grammar),
        "source or parser mismatch"
    );
    ensure!(
        serde_json::to_vec(&receipt.to_value())? == serde_json::to_vec(&parse().to_value())?,
        "unstable syntax receipt"
    );

    ensure!(
        receipt.facts.symbols.is_sorted(),
        "unstable syntax symbol order"
    );
    Ok(receipt.facts.symbols)
}

// Rust syntax receipts omit mod and impl owners. Independently verify those
// literal labels with syn on the clean fixture only. Never infer an owner
// from a bare shadow name or use this visitor for production analysis.
fn rust_source_identities(source: &str) -> Result<Vec<String>> {
    use quote::ToTokens;
    use syn::visit::{self, Visit};

    #[derive(Default)]
    struct Names {
        scope: Vec<String>,
        declarations: Vec<String>,
    }

    impl Visit<'_> for Names {
        fn visit_item_mod(&mut self, item: &syn::ItemMod) {
            self.scope.push(item.ident.to_string());
            visit::visit_item_mod(self, item);
            self.scope.pop();
        }

        fn visit_item_impl(&mut self, item: &syn::ItemImpl) {
            self.scope
                .push(format!("<impl {}>", item.self_ty.to_token_stream()));
            visit::visit_item_impl(self, item);
            self.scope.pop();
        }

        fn visit_item_fn(&mut self, item: &syn::ItemFn) {
            self.scope.push(item.sig.ident.to_string());
            self.declarations.push(self.scope.join("::"));
            self.visit_block(&item.block);
            self.scope.pop();
        }

        fn visit_impl_item_fn(&mut self, item: &syn::ImplItemFn) {
            self.scope.push(item.sig.ident.to_string());
            self.declarations.push(self.scope.join("::"));
            self.visit_block(&item.block);
            self.scope.pop();
        }
    }

    let mut names = Names::default();
    names.visit_file(&syn::parse_file(source)?);
    Ok(names.declarations)
}

fn check_functions(case: Case<'_>, source: &str, crlf: bool) -> Result<()> {
    let facts = syntax(case, source)?;
    let mut symbols: Vec<_> = facts
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "class" | "function" | "member"))
        .collect();
    symbols.sort_by_key(|s| s.span);
    let functions = symbols.iter().filter(|s| s.kind != "class");
    ensure!(
        functions.clone().count() == case.functions.len(),
        "syntax function count mismatch"
    );
    for (symbol, truth) in functions.zip(case.functions) {
        // Rust syntax omits mod and impl owners. Those labels are bound to
        // the pinned source, not independently reported by the adapter.
        let same_identity = if case.language == AstLanguage::Rust {
            symbol.name == truth.name()
        } else {
            qualified(symbol, &symbols) == truth.identity
        };
        ensure!(
            same_identity && symbol.kind == truth.kind,
            "identity mismatch for {}",
            truth.identity
        );
        let s = symbol.span;
        let span = [s.start_line, s.start_column, s.end_line, s.end_column];
        let bytes = [
            offset(source, s.start_line, s.start_column)?,
            offset(source, s.end_line, s.end_column)?,
        ];
        ensure!(
            span == truth.span && bytes == truth.offsets(crlf),
            "range mismatch for {}: {span:?} {bytes:?}",
            truth.identity
        );
    }

    // The Rust landmark API additionally reports absolute byte offsets.
    if case.language == AstLanguage::Rust {
        let shadow = parse_rust_landmarks(source)?;
        ensure!(shadow.has_error == matches!(case.population, Population::Degraded { .. }));
        let mut functions = shadow
            .landmarks
            .iter()
            .filter(|fact| fact.kind == RustLandmarkKind::Function);
        for truth in case.functions {
            let fact = functions.next().context("missing Rust landmark")?;
            ensure!(
                (fact.name.as_str(), fact.start_line, fact.end_line) == truth.line_key()
                    && [fact.start_byte, fact.end_byte] == truth.offsets(crlf),
                "shadow name or range mismatch for {}: {fact:?}",
                truth.identity
            );
        }
        ensure!(functions.next().is_none(), "extra Rust landmark");
    }
    Ok(())
}

#[derive(serde::Deserialize)]
struct Receipt {
    files: Vec<Value>,
}

fn function_keys<'a>(file: &'a Value, field: &str) -> Result<Vec<LineKey<'a>>> {
    let entries = file
        .get(field)
        .and_then(Value::as_array)
        .with_context(|| format!("missing {field}"))?;
    let mut keys = Vec::new();
    for entry in entries {
        if string_field(entry, "kind")? == "function" {
            let line = |key: &str| -> Result<usize> {
                let n = entry
                    .get(key)
                    .and_then(Value::as_u64)
                    .with_context(|| format!("missing or invalid {key}"))?;
                Ok(usize::try_from(n)?)
            };
            keys.push((
                string_field(entry, "name")?,
                line("start_line")?,
                line("end_line")?,
            ));
        }
    }
    ensure!(keys.is_sorted(), "unsorted functions in {field}");
    Ok(keys)
}

// Comparable truth, parser exact, lexical exact/extra/missing, excluded occurrences.
type Counts = [usize; 6];

fn check_shadow(
    case: Case<'_>,
    heuristic: &Value,
    ast: &Value,
    diff: &Value,
) -> Result<Option<Counts>> {
    for file in [heuristic, ast, diff] {
        ensure!(
            string_field(file, "path")? == case.path
                && string_field(file, "language")? == case.language.as_str(),
            "wrong file or language"
        );
    }
    let degraded = matches!(case.population, Population::Degraded { .. });
    ensure!(
        string_field(ast, "parser_status")? == "parser_backed_shadow"
            && bool_field(ast, "has_error")? == degraded
            && !bool_field(diff, "unsupported")?
            && bool_field(diff, "parse_degraded")? == degraded
            && string_field(diff, "status")?
                == if degraded {
                    "parse_degraded"
                } else {
                    "compared"
                },
        "wrong shadow status"
    );

    let mut truth = case
        .functions
        .iter()
        .map(|f| f.line_key())
        .collect::<Vec<_>>();
    truth.sort_unstable();
    let parser = function_keys(ast, "landmarks")?;
    let lexical = function_keys(heuristic, "landmarks")?;
    // Check multiplicity before reproducing the legacy set comparison.
    ensure!(
        parser == truth,
        "parser occurrences {parser:?} differ from {truth:?}"
    );
    let parsed = parser.iter().copied().collect::<BTreeSet<_>>();
    let observed = lexical.iter().copied().collect::<BTreeSet<_>>();
    ensure!(
        observed.len() == lexical.len(),
        "duplicate lexical landmark"
    );
    ensure!(
        parsed
            .intersection(&observed)
            .copied()
            .eq(function_keys(diff, "matches")?)
            && parsed
                .difference(&observed)
                .copied()
                .eq(function_keys(diff, "ast_only")?)
            && observed
                .difference(&parsed)
                .copied()
                .eq(function_keys(diff, "heuristic_only")?),
        "incorrect raw function diff"
    );

    measure(case.population, &truth, parsed, observed)
}

fn measure<'a>(
    population: Population,
    truth: &[LineKey<'a>],
    mut parsed: BTreeSet<LineKey<'a>>,
    mut observed: BTreeSet<LineKey<'a>>,
) -> Result<Option<Counts>> {
    let mut expected = truth.iter().copied().collect::<BTreeSet<_>>();
    match population {
        Population::Degraded { broken_line } => {
            // A raw match on the recovered prefix is not an accuracy observation.
            ensure!(
                observed.remove(&("broken", broken_line, broken_line)) && observed == expected,
                "unexpected recovered input: {observed:?}"
            );
            Ok(None)
        }
        Population::Clean {
            ambiguous,
            missing,
            extra,
        } => {
            if let Some((key, count)) = ambiguous {
                ensure!(
                    truth.iter().filter(|k| **k == key).count() == 2
                        && usize::from(observed.contains(&key)) == count,
                    "wrong collision"
                );
                expected.remove(&key);
                parsed.remove(&key);
                observed.remove(&key);
            }
            let excluded = truth.len() - expected.len();
            ensure!(
                excluded == 2 * usize::from(ambiguous.is_some()),
                "unclassified collision"
            );
            let missed = expected.difference(&observed).copied().collect::<Vec<_>>();
            let added = observed.difference(&expected).copied().collect::<Vec<_>>();
            ensure!(
                missed == missing && added == extra,
                "wrong heuristic differences: {missed:?} missing, {added:?} extra"
            );
            Ok(Some([
                expected.len(),
                parsed.intersection(&expected).count(),
                observed.intersection(&expected).count(),
                added.len(),
                missed.len(),
                excluded,
            ]))
        }
    }
}

fn run(root: &Path, paths: Vec<PathBuf>, out: PathBuf) -> Result<()> {
    run_with_root(
        AstShadowCompareArgs {
            paths,
            manifest: None,
            out,
            summary_md: None,
            timing_json: None,
        },
        root,
    )
}

#[test]
fn function_receipts_report_curated_heuristic_errors() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let manifest = read_manifest_paths(Path::new(MANIFEST), &root)?;
    let mut cases = CASES.to_vec();
    cases.sort_by_key(|case| case.path);
    let temp = tempfile::tempdir()?;
    let lf_root = temp.path().join("source-lf");
    let crlf_root = temp.path().join("source-crlf");
    let mut paths = Vec::new();
    for &case in &cases {
        let path = PathBuf::from(case.path);
        ensure!(manifest.contains(&path), "missing {}", case.path);
        let source = fs::read_to_string(root.join(&path))?;
        check_fixture_bytes(case, &source)?;
        let crlf = source.replace('\n', "\r\n");
        // Feed the exact pinned bytes to syntax and both runner backends.
        for (dir, text, windows) in [(&lf_root, &source, false), (&crlf_root, &crlf, true)] {
            check_functions(case, text, windows).context(case.path)?;
            let copy = dir.join(&path);
            fs::create_dir_all(copy.parent().context("fixture directory")?)?;
            fs::write(copy, text)?;
        }
        paths.push(path);
    }
    let out = |name: &str| temp.path().join(name);
    run(&lf_root, paths.clone(), out("lf"))?;
    paths.reverse();
    run(&lf_root, paths.clone(), out("reverse"))?;
    run(&crlf_root, paths, out("crlf"))?;
    let read = |file: &str| -> Result<Vec<Value>> {
        let bytes = fs::read(out("lf").join(file))?;
        for again in ["reverse", "crlf"] {
            ensure!(
                bytes == fs::read(out(again).join(file))?,
                "{file} changed in {again}"
            );
        }
        let receipt: Receipt = serde_json::from_slice(&bytes)?;
        ensure!(
            receipt.files.len() == cases.len(),
            "wrong file count in {file}"
        );
        Ok(receipt.files)
    };
    let heuristic = read("heuristic.json")?;
    let ast = read("ast.json")?;
    let diff = read("diff.json")?;
    let mut counts = BTreeMap::new();
    let mut degraded = BTreeSet::new();
    for (((case, h), a), d) in cases.into_iter().zip(&heuristic).zip(&ast).zip(&diff) {
        if let Some(row) = check_shadow(case, h, a, d).context(case.path)? {
            ensure!(
                counts.insert(case.language.as_str(), row).is_none(),
                "duplicate clean file"
            );
        } else {
            ensure!(
                degraded.insert(case.language.as_str()),
                "duplicate degraded file"
            );
        }
    }
    assert!(
        degraded.into_iter().eq(counts.keys().copied()),
        "missing recovery case"
    );
    // Comparable truth, parser exact, lexical exact/extra/missing, excluded occurrences.
    assert_eq!(
        counts,
        BTreeMap::from([
            ("python", [4, 4, 3, 1, 1, 0]),
            ("rust", [5, 5, 4, 1, 1, 2]),
            ("tsx", [4, 4, 3, 1, 1, 0]),
            ("typescript", [3, 3, 2, 1, 1, 2]),
        ])
    );
    Ok(())
}

#[test]
fn function_oracle_rejects_wrong_owners_names_and_ranges() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let rust = fs::read_to_string(root.join(RUST.path))?;
    // The adapter does not report Rust modules. A same-width enclosing-name
    // edit leaves all emitted names and ranges unchanged but invalidates the pin.
    let renamed = rust.replacen("mod left", "mod lost", 1);
    check_functions(RUST, &renamed, false)?;
    assert!(
        matches!(check_fixture_bytes(RUST, &renamed), Err(error) if error.to_string().contains("source digest mismatch"))
    );

    let names = RUST
        .functions
        .iter()
        .map(|f| f.identity)
        .collect::<Vec<_>>();
    assert_eq!(rust_source_identities(&rust)?, names);
    assert_ne!(rust_source_identities(&renamed)?, names);

    let reject = |case: Case<'_>, facts: &[ExpectedFunction], reason: &str| -> Result<()> {
        let source = fs::read_to_string(root.join(case.path))?;
        let wrong = Case {
            functions: facts,
            ..case
        };
        let Err(error) = check_functions(wrong, &source, false) else {
            anyhow::bail!("accepted wrong oracle: {reason}")
        };
        ensure!(
            error.to_string().contains(reason),
            "unexpected failure: {error}"
        );
        Ok(())
    };
    let mut wrong = RUST.functions.to_vec();
    wrong.last_mut().context("Unicode function")?.identity = "outer::other";
    reject(RUST, &wrong, "identity mismatch for outer::other")?;
    wrong.clone_from_slice(RUST.functions);
    let [start, _] = &mut wrong.last_mut().context("Unicode function")?.bytes;
    *start -= 1;
    reject(RUST, &wrong, "range mismatch for outer::éclair")?;

    let mut wrong = TYPESCRIPT.functions.to_vec();
    let [first, second, ..] = wrong.as_mut_slice() else {
        anyhow::bail!("missing methods")
    };
    std::mem::swap(&mut first.identity, &mut second.identity);
    reject(TYPESCRIPT, &wrong, "identity mismatch for Other.repeat")?;
    wrong.clone_from_slice(TYPESCRIPT.functions);
    let [.., column] = &mut wrong.last_mut().context("Unicode function")?.span;
    *column -= 1;
    reject(TYPESCRIPT, &wrong, "range mismatch for outer.éclair")
}

#[test]
fn unsupported_source_cannot_produce_an_empty_match() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = "unsupported.txt";
    let source = "function f() {}";
    fs::write(root.path().join(path), source)?;
    let receipt = parse_syntax_receipt(path, source, SyntaxParseOptions::default());
    assert_eq!(receipt.status, SyntaxParseStatus::UnsupportedLanguage);
    assert!(receipt.language.is_none() && receipt.facts.symbols.is_empty());
    let out = root.path().join("out");
    assert!(
        matches!(run(root.path(), vec![path.into()], out.clone()), Err(error) if error.to_string().contains("parser-backed shadow extensions"))
    );
    assert!(!out.exists());
    Ok(())
}

#[test]
fn function_oracle_pins_parser_versions() -> Result<()> {
    let lock: toml::Value = toml::from_str(include_str!("../../../../Cargo.lock"))?;
    let packages = lock
        .get("package")
        .and_then(toml::Value::as_array)
        .context("no lockfile packages")?;
    let xtask_deps = packages
        .iter()
        .find(|p| p.get("name").and_then(toml::Value::as_str) == Some("xtask"))
        .and_then(|p| p.get("dependencies"))
        .and_then(toml::Value::as_array)
        .context("no xtask dependencies")?;
    ensure!(
        xtask_deps.iter().any(|d| d.as_str() == Some("syn 3.0.4")),
        "review the independent Rust source check"
    );
    for (name, expected) in [
        ("tree-sitter", "0.26.11"),
        ("tree-sitter-rust", "0.24.2"),
        ("tree-sitter-typescript", "0.23.2"),
        ("tree-sitter-python", "0.25.0"),
    ] {
        let versions: Vec<_> = packages
            .iter()
            .filter(|package| package.get("name").and_then(toml::Value::as_str) == Some(name))
            .map(|package| package.get("version").and_then(toml::Value::as_str))
            .collect();
        assert_eq!(
            versions,
            [Some(expected)],
            "review the function qualification corpus for {name}"
        );
    }
    Ok(())
}
