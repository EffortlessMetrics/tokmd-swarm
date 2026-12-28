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

fn check_rust(source: &str, expected: &[Fact], ffi: &[&str]) -> Result<()> {
    let path = "exports.rs";
    for input in [source.to_owned(), source.replace('\n', "\r\n")] {
        check(path, &input, "tree_sitter_rust", expected)?;
        let receipt = parse_syntax_receipt(path, &input, SyntaxParseOptions::default());
        let mut entries = receipt
            .facts
            .symbols
            .iter()
            .filter(|s| s.ffi_entry)
            .collect::<Vec<_>>();
        entries.sort_by_key(|s| s.span);
        ensure!(
            entries
                .iter()
                .map(|s| s.name.as_str())
                .eq(ffi.iter().copied()),
            "unexpected Rust FFI entries: {entries:?}"
        );
    }
    Ok(())
}

#[test]
fn rust_body_text_fields_and_callback_types_do_not_export_the_owner() -> Result<()> {
    let source = r##"#[test]
fn example() {
    let _ = r#"pub fn café() {} extern "C" #[no_mangle]"#;
}
fn hidden() { /* pub(crate) extern "system" #[export_name = "x"] */ }
struct Wrapper { pub callback: extern "C" fn() }
enum Choice { Callback(extern "C" fn()) }
trait Hooks { fn run() { let _ = "pub "; } }
fn accepts(_: extern "C" fn()) {}
fn factory() { pub fn nested() {} }
#[doc = "#[no_mangle]"]
#[cfg_attr(any(), unsafe(export_name = "ignored"))]
fn plain() {}
"##;
    check_rust(
        source,
        &[
            ("example", "function", [2, 1, 4, 2], false),
            ("hidden", "function", [5, 1, 5, 70], false),
            ("Wrapper", "struct", [6, 1, 6, 49], false),
            ("Choice", "enum", [7, 1, 7, 42], false),
            ("Hooks", "trait", [8, 1, 8, 45], false),
            ("Hooks.run", "function", [8, 15, 8, 43], false),
            ("accepts", "function", [9, 1, 9, 34], false),
            ("factory", "function", [10, 1, 10, 36], false),
            ("factory.nested", "function", [10, 16, 10, 34], true),
            ("plain", "function", [13, 1, 13, 14], false),
        ],
        &[],
    )
}

#[test]
fn rust_visibility_abis_and_linkage_attributes_belong_to_one_declaration() -> Result<()> {
    let source = r##"pub
fn visible() {}
pub(crate) struct Restricted;
pub(self) enum Color { Blue }
pub /* note */ trait Api {}
extern fn implicit() {}
unsafe extern /* abi */ "system" fn windows() {}
extern "C" fn c() {}
extern "Rust" fn rust() {}
#[unsafe(no_mangle)]
#[inline(never)]
// ABI name is fixed
fn named() {}
fn neighbor() {}
#[unsafe(/* attached */ export_name = "wire")]
fn wire() {}
#[no_mangle] fn legacy() {}
#[export_name = "link"] fn link() {}
#[r#export_name = "raw"] fn raw() {}
#[unsafe(r#no_mangle)] fn raw2() {}
#[unsafe(export_name = "constant")] static EXAMPLE: usize = 0;
fn after_static() {}
"##;
    check_rust(
        source,
        &[
            ("visible", "function", [1, 1, 2, 16], true),
            ("Restricted", "struct", [3, 1, 3, 30], true),
            ("Color", "enum", [4, 1, 4, 30], true),
            ("Api", "trait", [5, 1, 5, 28], true),
            ("implicit", "function", [6, 1, 6, 24], true),
            ("windows", "function", [7, 1, 7, 49], true),
            ("c", "function", [8, 1, 8, 21], true),
            ("rust", "function", [9, 1, 9, 27], true),
            ("named", "function", [13, 1, 13, 14], true),
            ("neighbor", "function", [14, 1, 14, 17], false),
            ("wire", "function", [16, 1, 16, 13], true),
            ("legacy", "function", [17, 14, 17, 28], true),
            ("link", "function", [18, 25, 18, 37], true),
            ("raw", "function", [19, 26, 19, 37], true),
            ("raw2", "function", [20, 24, 20, 36], true),
            ("after_static", "function", [22, 1, 22, 21], false),
        ],
        &[
            "implicit", "windows", "c", "named", "wire", "legacy", "link", "raw", "raw2",
        ],
    )
}

#[test]
fn rust_inner_linkage_attributes_stay_on_their_function() -> Result<()> {
    let source = r#"fn hidden(){ /*x*/ #![unsafe(no_mangle)] }
fn second(){#![unsafe(export_name="exact_symbol")]}
fn parent() { fn child() { #![unsafe(no_mangle)] } }
"#;
    check_rust(
        source,
        &[
            ("hidden", "function", [1, 1, 1, 43], true),
            ("second", "function", [2, 1, 2, 52], true),
            ("parent", "function", [3, 1, 3, 53], false),
            ("parent.child", "function", [3, 15, 3, 51], true),
        ],
        &["hidden", "second", "child"],
    )
}

#[test]
fn rust_assertion_hints_follow_the_enclosing_span_on_shared_lines() -> Result<()> {
    let source = r#"fn local(k: usize) { assert!(k > 1); } #[unsafe(no_mangle)] fn wire(n: usize) { if n > 0 { assert!(n > 2); } }
pub fn outer(v: usize) { fn inner(n: usize) { assert!(n > 3); } assert!(v > 4); }
#[unsafe(no_mangle)] fn front(x: usize) { assert!(x > 5); } fn behind(y: usize) { assert!(y > 6); }
fn outside(p: usize) { if p > 7 { fn inside(q: usize) { assert!(q > 7); } assert!(p > 8); } }
"#;
    let expected = [
        ("local", "k", false, "parameter", "unguarded"),
        ("wire", "n", true, "js_arg_suspect", "guarded"),
        ("inner", "n", false, "parameter", "unguarded"),
        ("outer", "v", true, "parameter", "unguarded"),
        ("front", "x", true, "js_arg_suspect", "unguarded"),
        ("behind", "y", false, "parameter", "unguarded"),
        ("inside", "q", false, "parameter", "unguarded"),
        ("outside", "p", false, "parameter", "guarded"),
    ];
    for input in [source.to_owned(), source.replace('\n', "\r\n")] {
        let receipt = parse_syntax_receipt("owners.rs", &input, SyntaxParseOptions::default());
        ensure!(receipt.status == SyntaxParseStatus::Complete && !receipt.has_error);
        let value = receipt.to_value();
        let Some(entries) = value
            .pointer("/panic_seam_summary/entries")
            .and_then(serde_json::Value::as_array)
        else {
            anyhow::bail!("missing assertions");
        };
        ensure!(entries.len() == expected.len());
        for (entry, (name, hint, public, origin, guard)) in entries.iter().zip(expected) {
            let field = |key: &str| entry.get(key).and_then(serde_json::Value::as_str);
            ensure!(
                field("entry_symbol") == Some(name)
                    && entry
                        .get("public_surface")
                        .and_then(serde_json::Value::as_bool)
                        == Some(public)
                    && entry.get("input_hints") == Some(&serde_json::json!([hint]))
                    && field("input_source") == Some(origin)
                    && field("guard_status") == Some(guard),
                "wrong hints for {name}: {entry}"
            );
        }
        let counts = serde_json::json!({
            "total": 8, "guarded": 2, "unguarded": 6, "public_surface": 3, "js_arg_suspect": 2
        });
        ensure!(value.pointer("/panic_seam_summary/counts") == Some(&counts));
    }
    Ok(())
}
