//! Literal lexical ownership oracle v1 for the opt-in syntax receipt.
//! A scope path belongs to this fixture. It is not a type-resolved identifier.

use anyhow::{Result, ensure};
use tokmd_analysis::ast::{
    SyntaxParseOptions, SyntaxParseStatus, SyntaxSpan, parse_syntax_receipt,
};

// Lexical identity, kind, 1-based line and byte columns (exclusive end),
// exported surface. Expectations are listed in source order.
type Fact = (&'static str, &'static str, [usize; 4], bool);

const TYPESCRIPT: &[Fact] = &[
    ("collect", "function", [1, 8, 5, 2], true),
    ("collect.repeat", "function", [2, 5, 2, 46], false),
    ("collect.local", "variable", [3, 11, 3, 38], false),
    ("glyph", "variable", [6, 14, 6, 26], true),
    ("size", "variable", [6, 28, 6, 47], true),
    ("bundle", "variable", [7, 14, 7, 56], true),
    ("bundle.repeat", "member", [7, 25, 7, 54], false),
    ("First", "class", [8, 8, 14, 2], true),
    ("First.label", "member", [9, 5, 9, 18], true),
    ("First.repeat", "member", [10, 5, 10, 55], true),
    ("First.repeat.text", "variable", [10, 22, 10, 39], false),
    ("First.hidden", "member", [11, 5, 11, 35], false),
    ("First.helper", "member", [12, 5, 12, 25], false),
    ("First.#count", "member", [13, 5, 13, 15], false),
    ("Second", "class", [15, 16, 15, 66], true),
    ("Second.repeat", "member", [15, 31, 15, 64], true),
    ("Local", "class", [16, 1, 16, 45], false),
    ("Local.repeat", "member", [16, 15, 16, 43], false),
];

const TSX: &[Fact] = &[
    ("NativeButton", "function", [8, 8, 11, 2], true),
    ("NativeButton.handle", "variable", [9, 9, 9, 45], false),
    ("App", "function", [13, 16, 15, 2], true),
];

const PYTHON: &[Fact] = &[
    ("wrap", "function", [1, 1, 2, 14], true),
    ("collect", "function", [6, 1, 14, 25], true),
    ("collect.repeat", "function", [7, 5, 8, 20], false),
    ("collect.Inner", "class", [10, 5, 12, 24], false),
    ("collect.Inner.repeat", "function", [11, 9, 12, 24], false),
    ("First", "class", [17, 1, 23, 17], true),
    ("First.repeat", "function", [19, 5, 20, 21], true),
    ("First._hidden", "function", [22, 5, 23, 17], false),
    ("Second", "class", [26, 1, 28, 21], true),
    ("Second.repeat", "function", [27, 5, 28, 21], true),
    ("_Local", "class", [31, 1, 33, 23], false),
    ("_Local.repeat", "function", [32, 5, 33, 23], false),
];

fn range(span: SyntaxSpan) -> [usize; 4] {
    [
        span.start_line,
        span.start_column,
        span.end_line,
        span.end_column,
    ]
}

fn check(path: &str, source: &str, grammar: &str, expected: &[Fact]) -> Result<()> {
    let parse = || parse_syntax_receipt(path, source, SyntaxParseOptions::default());
    let receipt = parse();
    ensure!(
        receipt.status == SyntaxParseStatus::Complete && !receipt.has_error,
        "{path} did not parse cleanly"
    );
    ensure!(
        receipt.path == path && receipt.grammar_symbol == Some(grammar),
        "wrong source or grammar for {path}"
    );
    ensure!(
        receipt.source_bytes == source.len(),
        "wrong byte count for {path}"
    );
    ensure!(
        serde_json::to_vec(&receipt.to_value())? == serde_json::to_vec(&parse().to_value())?,
        "unstable receipt for {path}"
    );
    let mut symbols: Vec<_> = receipt
        .facts
        .symbols
        .iter()
        .filter(|s| s.kind != "module")
        .collect();
    let module_count = usize::from(grammar == "tree_sitter_python");
    ensure!(
        receipt.facts.symbols.len() == symbols.len() + module_count,
        "unexpected module count for {path}"
    );
    symbols.sort_by_key(|s| s.span);
    ensure!(
        symbols.len() == expected.len(),
        "unexpected symbol count in {path}"
    );
    let mut owners: Vec<((usize, usize), String)> = Vec::new();
    for (symbol, &(identity, kind, span, exported)) in symbols.iter().zip(expected) {
        let start = (symbol.span.start_line, symbol.span.start_column);
        let end = (symbol.span.end_line, symbol.span.end_column);
        while owners.last().is_some_and(|(limit, _)| start >= *limit) {
            owners.pop();
        }
        let qualified = if let Some((limit, owner)) = owners.last() {
            ensure!(end <= *limit, "overlapping declarations in {path}");
            format!("{owner}.{}", symbol.name)
        } else {
            symbol.name.clone()
        };
        ensure!(
            qualified == identity && symbol.kind == kind && range(symbol.span) == span,
            "identity or range mismatch at {identity} in {path}"
        );
        ensure!(
            symbol.exported == exported && symbol.public_surface == exported,
            "visibility mismatch at {identity} in {path}"
        );
        owners.push((end, qualified));
    }
    // Compare the emitted exports independently, including repeated method names.
    let mut exports = receipt
        .facts
        .exports
        .iter()
        .map(|e| (e.name.as_str(), e.kind.as_str(), range(e.span)))
        .collect::<Vec<_>>();
    let mut truth = expected
        .iter()
        .filter(|e| e.3)
        .map(|&(id, kind, span, _)| (id.rsplit('.').next().unwrap_or(id), kind, span))
        .collect::<Vec<_>>();
    exports.sort_unstable();
    truth.sort_unstable();
    ensure!(exports == truth, "export list mismatch for {path}");
    Ok(())
}

#[test]
fn exported_declarations_retain_lexical_owners_and_utf8_columns() -> Result<()> {
    for (path, source, grammar, facts) in [
        (
            "fixtures/syntax/typescript/export_scope.ts",
            include_str!("../../fixtures/syntax/typescript/export_scope.ts"),
            "tree_sitter_typescript",
            TYPESCRIPT,
        ),
        (
            "fixtures/syntax/typescript/component.tsx",
            include_str!("../../fixtures/syntax/typescript/component.tsx"),
            "tree_sitter_tsx",
            TSX,
        ),
        (
            "fixtures/syntax/python/export_scope.py",
            include_str!("../../fixtures/syntax/python/export_scope.py"),
            "tree_sitter_python",
            PYTHON,
        ),
    ] {
        let lf = source.replace("\r\n", "\n");
        check(path, &lf, grammar, facts)?;
        check(path, &lf.replace('\n', "\r\n"), grammar, facts)?;
    }
    Ok(())
}

#[test]
fn same_name_and_count_cannot_hide_a_changed_owner_or_visibility() {
    let path = "fixtures/syntax/typescript/export_scope.ts";
    let source = include_str!("../../fixtures/syntax/typescript/export_scope.ts");
    let mut wrong_owners = TYPESCRIPT.to_vec();
    for fact in &mut wrong_owners {
        fact.0 = match fact.0 {
            "First.repeat" => "Local.repeat",
            "Local.repeat" => "First.repeat",
            identity => identity,
        };
    }
    assert!(
        matches!(check(path, source, "tree_sitter_typescript", &wrong_owners), Err(error) if error.to_string().contains("identity or range mismatch at Local.repeat"))
    );
    let changed = source.replace("private hidden", "public  hidden");
    assert!(
        matches!(check(path, &changed, "tree_sitter_typescript", TYPESCRIPT), Err(error) if error.to_string().contains("visibility mismatch at First.hidden"))
    );
}

#[test]
fn native_hints_survive_without_turning_locals_into_exports() -> Result<()> {
    for (path, source) in [
        (
            "example.py",
            "def outer():\n    def _native():\n        pass\n",
        ),
        (
            "example.ts",
            "export function outer() { function _native() {} }",
        ),
    ] {
        let receipt = parse_syntax_receipt(path, source, SyntaxParseOptions::default());
        ensure!(receipt.status == SyntaxParseStatus::Complete);
        ensure!(
            receipt
                .facts
                .symbols
                .iter()
                .any(|s| s.name == "_native" && !s.exported && s.public_surface),
            "lost the local boundary hint for {path}"
        );
        ensure!(
            receipt
                .facts
                .exports
                .iter()
                .map(|s| s.name.as_str())
                .eq(["outer"])
        );
    }
    Ok(())
}

#[test]
fn namespace_members_need_an_exported_path_to_the_module() -> Result<()> {
    let source = r#"
        namespace Local { export function internal() {} }
        export namespace Api {
            function helper() {}
            export function visible() {}
            namespace Hidden { export const hidden = 42; }
            export namespace Open { export const shown = 42; }
        }
        export const top = true;
    "#;
    let receipt = parse_syntax_receipt("example.ts", source, SyntaxParseOptions::default());
    ensure!(receipt.status == SyntaxParseStatus::Complete);
    for (name, expected) in [
        ("internal", false),
        ("helper", false),
        ("visible", true),
        ("hidden", false),
        ("shown", true),
        ("top", true),
    ] {
        ensure!(
            receipt
                .facts
                .symbols
                .iter()
                .any(|s| s.name == name && s.exported == expected),
            "wrong namespace visibility for {name}"
        );
        ensure!(
            receipt.facts.exports.iter().any(|s| s.name == name) == expected,
            "wrong export list for {name}"
        );
    }
    Ok(())
}

#[test]
fn grouping_preserves_default_class_exports_without_leaking_initializers() -> Result<()> {
    for (path, grammar) in [
        ("group.ts", "tree_sitter_typescript"),
        ("group.tsx", "tree_sitter_tsx"),
    ] {
        check(
            path,
            "export default ((class Api { run() {} private hide() {} }));\nexport const Local = (class { init() {} });",
            grammar,
            &[
                ("run", "member", [1, 30, 1, 38], true),
                ("hide", "member", [1, 39, 1, 56], false),
                ("Local", "variable", [2, 14, 2, 43], true),
                ("Local.init", "member", [2, 31, 2, 40], false),
            ],
        )?;
        check(
            path,
            "export default ({ inside() {} });",
            grammar,
            &[("inside", "member", [1, 19, 1, 30], false)],
        )?;
    }
    Ok(())
}

#[test]
fn default_class_wrappers_keep_members_only_on_the_exported_value() -> Result<()> {
    for path in ["wrapped.ts", "wrapped.tsx"] {
        for expr in [
            "((VALUE) satisfies object)",
            "((VALUE) as unknown)",
            "(VALUE)!",
            "(((VALUE) as unknown)!)",
            "((VALUE) /* before */ satisfies /* after */ object)",
            "(VALUE)<string>",
            "(<unknown>(VALUE))",
        ] {
            if path.ends_with(".tsx") && expr.starts_with("(<") {
                continue; // Angle-bracket assertions are TS-only.
            }
            let value = expr.replace("VALUE", "class Api<T> { run() {} private hide() {} }");
            let init = expr.replace("VALUE", "class Local<T> { init() {} }");
            let source = format!("export default {value};\nexport const Bound = {init};");
            let receipt = parse_syntax_receipt(path, &source, SyntaxParseOptions::default());
            ensure!(
                receipt.status == SyntaxParseStatus::Complete,
                "{path} failed to parse {source}"
            );
            for (name, expected) in [
                ("run", true),
                ("hide", false),
                ("init", false),
                ("Bound", true),
            ] {
                let facts = &receipt.facts;
                ensure!(
                    facts
                        .symbols
                        .iter()
                        .any(|symbol| symbol.name == name && symbol.exported == expected)
                        && facts.exports.iter().any(|item| item.name == name) == expected,
                    "{path} exposed the wrong surface for {name} in {source}"
                );
            }
        }
    }
    Ok(())
}
