use crate::complexity::details::extract_function_details;
use crate::content::complexity::{estimate_cognitive_complexity, estimate_cyclomatic_complexity};

use super::count_functions;

fn check(language: &str, source: &str, expected: &[(&str, usize, usize)]) {
    let longest = expected
        .iter()
        .map(|(_, a, b)| b - a + 1)
        .max()
        .unwrap_or(0);
    assert_eq!(
        count_functions(language, source),
        (expected.len(), longest, 0),
        "{source}"
    );
    let details = extract_function_details(language, source);
    let spans: Vec<_> = details
        .iter()
        .map(|row| (row.name.as_str(), row.line_start, row.line_end))
        .collect();
    assert_eq!(spans, expected, "{source}");
    assert_eq!(
        estimate_cyclomatic_complexity(source, language).function_count,
        expected.len(),
        "{source}"
    );
    assert_eq!(
        estimate_cognitive_complexity(source, language).function_count,
        expected.len(),
        "{source}"
    );
}

#[test]
fn typed_exports_contribute_to_the_file_total() {
    check(
        "TypeScript",
        "export function pick(): string {\n  return 'key';\n}\nexport async function fetchKey(\n  id: number\n): Promise<string> {\n  return String(id);\n}",
        &[("pick", 1, 3), ("fetchKey", 4, 8)],
    );
}

#[test]
fn object_types_and_defaults_are_outside_the_body() {
    check(
        "TypeScript",
        "export function selected(\n  n: number\n): Extract<Reply<string>, { kind: 'ok' | 'retry' }> {\n  if (n) return { kind: 'ok' };\n  return { kind: 'retry' };\n}",
        &[("selected", 1, 6)],
    );
    check(
        "TypeScript",
        "export function pick({ key }: { key: string } = { key: 'id' }): {\n  name: string;\n} {\n  return { name: key };\n}",
        &[("pick", 1, 5)],
    );
    check(
        "TypeScript",
        "export function pick<T extends { id: string }>(arg: T): T {\n  return arg;\n}",
        &[("pick", 1, 3)],
    );
}

#[test]
fn overload_signatures_do_not_borrow_another_function_body() {
    check(
        "TypeScript",
        "export function tag(x: number): number;\nexport function tag(x: string): string\nexport function tag(x: string | number): string | number {\n  return x;\n}",
        &[("tag", 3, 5)],
    );
    check(
        "TypeScript",
        "export function next(): { id: number };\nfunction actual() { return 1; }",
        &[("actual", 2, 2)],
    );
    check(
        "TypeScript",
        "export function pending(): { ok: true };",
        &[],
    );
    check(
        "TypeScript",
        "export function cut(): boolean {\n  return true;",
        &[],
    );
}

#[test]
fn comments_strings_and_nested_functions_do_not_close_an_export() {
    check(
        "JavaScript",
        "export function wrap(value = '}') {\n  // }\n  const key = '{';\n  function inner() { return key; }\n  return inner();\n}",
        &[("wrap", 1, 6)],
    );
    check(
        "TypeScript",
        "export function later(\n  fn: (n: number) => number /* ) { */\n): () => number {\n  return () => fn(42);\n}",
        &[("later", 1, 5)],
    );
}

#[test]
fn export_examples_in_comments_and_templates_are_not_implementations() {
    check(
        "TypeScript",
        "export function first(): string { return 'hello'; } /*\nexport function decoy(): never { throw Error(); }\n*/\nconst example = \x60Example:\nexport function fake(): number { return 0; }\n\x60;\nexport function last(): number { return 42; }",
        &[("first", 1, 1), ("last", 7, 7)],
    );
}

#[test]
fn expression_patterns_and_division_keep_their_own_delimiters() {
    check(
        "JavaScript",
        "export function clean(raw) {\n    if (/[}]/.test(raw)) return false;\n    return raw.replace(/\\{/g, '');\n}\nexport function ratio(n, d) {\n    return n / d;\n}",
        &[("clean", 1, 4), ("ratio", 5, 7)],
    );
}

#[test]
fn type_predicates_generators_and_exported_defaults_have_named_bodies() {
    check(
        "TypeScript",
        "export function valid(value: unknown): value is {\n  kind: 'ok';\n} {\n  return !!value;\n}\nexport default async function load(): Promise<boolean> {\n  return true;\n}\nexport function* values(): Generator<number> {\n  yield 1;\n}",
        &[("valid", 1, 5), ("load", 6, 8), ("values", 9, 11)],
    );
}

#[test]
fn outliers_keep_the_export_name_and_score_the_implementation() {
    let branches = "    if (!key) return false;\n".repeat(17);
    let body =
        format!("export\tfunction\t$check<T>(key: T): boolean {{\n{branches}    return true;\n}}");
    check("TypeScript", &body, &[("$check", 1, 20)]);
    let cc = estimate_cyclomatic_complexity(&body, "typescript");
    let cognitive = estimate_cognitive_complexity(&body, "typescript");
    assert_eq!(
        cc.high_complexity_functions
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["$check"]
    );
    assert_eq!(
        cognitive
            .high_complexity_functions
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["$check"]
    );
}

#[test]
fn tsx_uses_the_typescript_export_and_signature_rules() {
    use crate::complexity::language::is_complexity_lang;

    assert!(is_complexity_lang("TSX"));
    check(
        "TSX",
        "export function Card(props: { amount: number }): JSX.Element {\n  return <span>{props.amount}</span>;\n}",
        &[("Card", 1, 3)],
    );
}

#[test]
fn jsx_counts_the_component_and_uses_javascript_fallback_scores() {
    use crate::complexity::{language::is_complexity_lang, risk::estimate_cyclomatic};

    let text = "export function Badge({ title }) {\n  if (!title) return null;\n  return <b>{title}</b>;\n}";
    assert!(is_complexity_lang("JSX"));
    check("JSX", text, &[("Badge", 1, 4)]);
    assert_eq!(estimate_cyclomatic("JSX", text), 2);
    assert_eq!(estimate_cyclomatic("TSX", text), 2);
    assert!(!is_complexity_lang("JSON"));
}

#[test]
fn postfix_assertions_do_not_turn_division_into_patterns() {
    check(
        "TypeScript",
        "export function half(n?: number) { return n! / 2; }\nfunction keep() { return 1; }",
        &[("half", 1, 1), ("keep", 2, 2)],
    );
    check(
        "TypeScript",
        "export function divided(n?: number) { return n! / 2; } // trailing\nexport function matchClosing(text: string) {\n  return !/[}]/.test(text);\n}",
        &[("divided", 1, 1), ("matchClosing", 2, 4)],
    );
}

#[test]
fn readonly_array_literals_are_part_of_the_return_type() {
    check(
        "TypeScript",
        "export function rows(x: number): readonly {id: number}[];\nexport function rows(x: number): readonly {id: number}[] {\n  return [{id:x}];\n}",
        &[("rows", 2, 4)],
    );
}

#[test]
fn apostrophes_in_jsx_text_do_not_hide_exports() {
    check(
        "TSX",
        "export function Banner() { return <b>Don't</b>; }\nexport function Next() { return null; }",
        &[("Banner", 1, 1), ("Next", 2, 2)],
    );
    check(
        "JSX",
        "const message = <b>Don't</b>;\nexport function Next() {\n  return <b>You're {name}</b>;\n}",
        &[("Next", 2, 4)],
    );
}

#[test]
fn examples_do_not_swallow_the_enclosing_function_end() {
    for text in [
        "function show() { /*\nexport function sample() {} */ }\nfunction after() {}",
        "function show() { return \x60\nexport function sample() {}\x60; }\nfunction after() {}",
    ] {
        check("JavaScript", text, &[("show", 1, 2), ("after", 3, 3)]);
    }
}

#[test]
fn repeated_jsx_apostrophes_and_continued_strings_keep_their_boundaries() {
    let text = "\\'".repeat(8_192);
    let body = format!(
        "export function Banner() {{ return <b>{text}</b>; }}\nexport function sample() {{\n  return 'line\\\n  }} still quoted';\n}}"
    );
    check("JSX", &body, &[("Banner", 1, 1), ("sample", 2, 5)]);
}

#[test]
fn patterns_follow_prefix_operators_and_yield() {
    check(
        "JavaScript",
        "export function* flags(s) {\n  yield !/[{]/.test(s);\n}\nfunction keep() { return 1; }",
        &[("flags", 1, 3), ("keep", 4, 4)],
    );
    for prefix in [
        "+!", "-!", "~!", "void !", "typeof !", "await !", "1 * !", "1 / !", "1 % !", "1 ^ !",
        "0 < !", "0 > !", "1 << !", "1 >> !",
    ] {
        let body = format!(
            "export async function sample(s: string) {{\n  return {prefix}/[{{]/.test(s);\n}}\nfunction keep() {{ return 1; }}"
        );
        check("TypeScript", &body, &[("sample", 1, 3), ("keep", 4, 4)]);
    }
}

#[test]
fn type_keywords_can_be_property_names() {
    for key in ["readonly", "is", "extends", "keyof"] {
        let body = format!(
            "const flags = {{ {key}: true }};\nexport function get(): typeof flags.{key} {{ return flags.{key}; }}\nfunction keep() {{ return 1; }}"
        );
        check("TypeScript", &body, &[("get", 2, 2), ("keep", 3, 3)]);
    }
}

#[test]
fn jsx_text_is_neither_a_comment_nor_a_literal_in_code() {
    for child in [
        "<b>https://example.org</b>",
        "<b>// text</b>",
        "<b>/* text</b>",
        "<>Don't <b/> // text</>",
        "<b>{name} https://example.org</b>",
        "<b title={name}>{name ? <i>// child</i> : null}</b>",
        "<b>{name /* } */} // text</b>",
    ] {
        let body = format!(
            "export function Link(name: string) {{ return {child}; }}\nfunction keep() {{ return 1; }}"
        );
        check("TSX", &body, &[("Link", 1, 1), ("keep", 2, 2)]);
    }
    check(
        "JSX",
        "export function App() {\n  return <b>\n    https://example.org</b>; }\nfunction keep() {}",
        &[("App", 1, 3), ("keep", 4, 4)],
    );
}

#[test]
fn postfix_division_tags_and_actual_comments_remain_distinct() {
    for value in ["n!", "n++", "n--", "(n!)!", "n!!", "({ n }).n!", "n"] {
        let body = format!(
            "export function half(n: number) {{ return {value} / 2; }} // }}\nfunction keep() {{ return 1; }}"
        );
        check("TypeScript", &body, &[("half", 1, 1), ("keep", 2, 2)]);
    }
    check(
        "TypeScript",
        "export function cast(x: unknown) { return <string>x; }\nexport function where(n: number) {\n  switch(n) { case 1: // }\n    return 1; }\n  return 2;\n}",
        &[("cast", 1, 1), ("where", 2, 6)],
    );
    check(
        "TSX",
        "export function map() { return <T,>(x: T) => x; }\nfunction keep() { return 1; }",
        &[("map", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn tsx_generic_signatures_do_not_open_a_tag() {
    check(
        "TSX",
        "export function apply(fn: <T>(x: T) => T) { return fn(1); }\nfunction keep() {}",
        &[("apply", 1, 1), ("keep", 2, 2)],
    );
    check(
        "TSX",
        "type Identity = <T>(value: T) => T;\nexport function identity(value: Identity) { return value; }",
        &[("identity", 2, 2)],
    );
}

#[test]
fn tsx_component_type_parameters_do_not_end_a_tag() {
    check(
        "TSX",
        "export function Choice() { return <Select<string> value=\"one\" />; }\nfunction keep() {}",
        &[("Choice", 1, 1), ("keep", 2, 2)],
    );
    check(
        "TSX",
        "export function App() { return <b><Select<string> value=\"one\" /> // text</b>; }\nfunction keep() {}",
        &[("App", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn closing_tag_text_in_a_later_literal_cannot_reclassify_a_signature() {
    check(
        "TSX",
        "type Identity = <T>(value: T) => T;\nexport function identity(value: Identity) { return value; }\nconst sample = '</T>';",
        &[("identity", 2, 2)],
    );
    check(
        "TSX",
        "export function wrap(fn: <T>(arg: T) => T) { return fn(1); }\nconst sample = '</T>';\nfunction keep() {}",
        &[("wrap", 1, 1), ("keep", 3, 3)],
    );
    check(
        "TSX",
        "export function Label() { return <UI.Tag>(status) https://example.org</UI.Tag>; }\nfunction keep() {}",
        &[("Label", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn arrow_inside_a_component_type_argument_cannot_close_markup() {
    check(
        "TSX",
        "export function Choice() { return <Select<() => string> value={() => 'x'} />; }\nfunction keep() { return 1; }",
        &[("Choice", 1, 1), ("keep", 2, 2)],
    );
    check(
        "TSX",
        "export function Child() { return <Outer><Select<(n: number) => Array<number>> value={n => [n]} /> // text</Outer>; }\nfunction keep() {}",
        &[("Child", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn a_generic_signature_and_a_component_can_share_the_same_name() {
    check(
        "TSX",
        "type Identity = <T>(value: T) => T;\nexport function identity(value: Identity) { return value; }\nexport function Text() { return <T>Hi</T>; }",
        &[("identity", 2, 2), ("Text", 3, 3)],
    );
    check(
        "TSX",
        "type Handler = <T>(value: Box<T>) => T;\nexport function apply(value: Handler) { return value; }\nexport function Text() { return <T>(label) <b>https://example.org</b></T>; }",
        &[("apply", 2, 2), ("Text", 3, 3)],
    );
}

#[test]
fn type_parameters_can_span_lines_in_tsx() {
    for signature in [
        "<T\n>(value: T) => T",
        "<T\nextends\nobject>(value: T) => T",
        "<T>\n(value: T) => T",
        "<T>\n(\nvalue: T\n) => T",
    ] {
        let source = format!(
            "type Identity = {signature};\nexport function identity(value: Identity) {{ return value; }}"
        );
        let end = source.lines().count();
        check("TSX", &source, &[("identity", end, end)]);
    }
}

#[test]
fn jsx_children_can_begin_with_parentheses_before_nested_markup() {
    check(
        "TSX",
        "export function Label() { return <T\n>\n(status) <B>https://example.org</B> {items.map(i => i)}</T>; }\nfunction keep() {}",
        &[("Label", 1, 3), ("keep", 4, 4)],
    );
}

#[test]
fn generic_call_signatures_in_type_members_can_have_no_arguments() {
    for declaration in [
        "interface Factory { <T>(): T; }",
        "type Factory = { <T>(item: T): T; <T>(): T };",
        "interface Factory {\n  <T>\n  () : T;\n}",
        "type Factory = <T>() => T;",
    ] {
        let source = format!(
            "{declaration}\nexport function create(make: Factory) {{ return make<string>(); }}"
        );
        let end = source.lines().count();
        check("TSX", &source, &[("create", end, end)]);
    }
}

#[test]
fn parenthesized_child_text_with_colons_is_not_a_jsx_signature() {
    check(
        "JSX",
        "export function Label() { return <b>(12:00): https://example.org</b>; }\nfunction keep() {}",
        &[("Label", 1, 1), ("keep", 2, 2)],
    );
    check(
        "JSX",
        "export function Text() { return <b>(date: time): https://example.org</b>; }\nfunction keep() {}",
        &[("Text", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn tsx_text_after_a_return_or_assignment_is_not_an_interface_member() {
    check(
        "TSX",
        "export function Label() { return <b>(12:00): https://example.org</b>; }\nfunction keep() {}",
        &[("Label", 1, 1), ("keep", 2, 2)],
    );
    check(
        "TSX",
        "const label = <T>(date: time): https://example.org</T>;\nexport function Label() { return label; }",
        &[("Label", 2, 2)],
    );
    check(
        "TSX",
        "export function Wall() { return <Panel>{<T>(date: time): https://example.org</T>}</Panel>; }\nfunction keep() {}",
        &[("Wall", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn generic_constructors_and_nested_type_members_stay_in_code() {
    for declaration in [
        "interface Factory { new <T>(initial: T): T; }",
        "type Factory = { new <T>(initial: T): T };",
        "interface Factory extends Base { new <T>(): T; }",
        "type Factory = { tuple: [number, string], new <T>(initial: T): T };",
        "type Factory = { make: { <T>(): T }, <T>(item: T): T };",
    ] {
        let source = format!(
            "{declaration}\nexport function create(make: Factory) {{ return new make(1); }}"
        );
        check("TSX", &source, &[("create", 2, 2)]);
    }
    check(
        "TSX",
        "export function create(make: { new <T>(initial: T): T }) { return new make(1); }\nfunction keep() {}",
        &[("create", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn value_list_separators_do_not_start_type_members() {
    for value in [
        "[null, <b>(UTC): https://example.org</b>]",
        "choose(false, <b>(UTC): https://example.org</b>)",
        "choose({a: [1, 2]}, <b>(UTC): https://example.org</b>)",
        "[[0], <T>(time: now): https://example.org</T>]",
        "wrap([1, <T>(): https://example.org</T>])",
    ] {
        let source = format!("export function Label() {{ return {value}; }}\nfunction keep() {{}}");
        check("TSX", &source, &[("Label", 1, 1), ("keep", 2, 2)]);
    }
}

#[test]
fn a_statement_block_is_not_a_type_member_list() {
    check(
        "TSX",
        "export function Widget() { consume(); <b>(UTC): https://example.org</b>; }\nfunction keep() {}",
        &[("Widget", 1, 1), ("keep", 2, 2)],
    );
    check(
        "TSX",
        "export function Widget(show: boolean) { if (show) { <T>(info): https://example.org</T>; } }\nfunction keep() {}",
        &[("Widget", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn a_render_callback_contains_statements_not_type_members() {
    for expression in [
        "<Box render={() => { return log(), <b>(UTC): https://example.org</b>; }} />",
        "<Box render={(v: Date) => { return log(v), <b>(date): https://example.org</b>; }} />",
        "<Box>{() => { return record(), <T>(state): https://example.org</T>; }}</Box>",
    ] {
        let source =
            format!("export function Page() {{ return {expression}; }}\nfunction keep() {{}}");
        check("TSX", &source, &[("Page", 1, 1), ("keep", 2, 2)]);
    }
}

#[test]
fn a_function_type_can_return_a_generic_member_list() {
    check(
        "TSX",
        "type F = () => { <T>(): T };\nexport function create(fn: F) { return fn(); }",
        &[("create", 2, 2)],
    );
    check(
        "TSX",
        "export function Page() { return <Box render={(fn: () => { <T>(): T }) => fn()} />; }\nfunction keep() {}",
        &[("Page", 1, 1), ("keep", 2, 2)],
    );
}

#[test]
fn a_type_alias_is_not_an_arrow_implementation() {
    for language in ["TypeScript", "TSX"] {
        for alias in [
            "type Mapper<T> = (value: T) => { result: T };",
            "export type Mapper<T> = (value: T) => { result: T };",
            "declare type Mapper<T>=(value:T) => { result: T };",
        ] {
            let source =
                format!("{alias}\nexport function type(value: string) {{ return value; }}");
            check(language, &source, &[("type", 2, 2)]);
        }
    }
    check(
        "JavaScript",
        "export function type(value) { return { result: value }; }",
        &[("type", 1, 1)],
    );
}

#[test]
fn jsx_can_assert_a_function_type_returning_generic_members() {
    for expression in [
        "factory as () => { <T>(): T }",
        "factory satisfies () => { <T>(): T }",
        "factory as (v: string) => { new <T>(arg: T): T }",
        "factory as () => () => { <T>(): T }",
    ] {
        let source = format!(
            "export function Page() {{ return <Box render={{{expression}}} />; }}\nfunction keep() {{}}"
        );
        check("TSX", &source, &[("Page", 1, 1), ("keep", 2, 2)]);
    }
}

#[test]
fn a_jsx_assertion_does_not_change_the_next_callback() {
    for expression in [
        "ok as boolean ? () => { return log(), <b>(UTC): https://example.org</b>; } : undefined",
        "cond ? first as Render : () => { return log(), <b>(UTC): https://example.org</b>; }",
    ] {
        let source = format!(
            "export function Page() {{ return <Box render={{{expression}}} />; }}\nfunction keep() {{}}"
        );
        check("TSX", &source, &[("Page", 1, 1), ("keep", 2, 2)]);
    }
}

#[test]
fn contextual_names_can_be_bare_jsx_callback_parameters() {
    for parameter in ["as", "satisfies", "async as", "satisfies /* name */"] {
        let source = format!(
            "export function Page() {{ return <Box render={{{parameter} => {{ return log(), <b>(UTC): https://example.org</b>; }}}} />; }}\nfunction keep() {{}}"
        );
        check("TSX", &source, &[("Page", 1, 1), ("keep", 2, 2)]);
    }
}

#[test]
fn dialect_lookup_preserves_markup_aliases_and_unknown_names() {
    use crate::complexity::{is_complexity_lang, map_language_for_complexity};

    for (name, canonical) in [
        ("JsX", "jsx"),
        ("TsX", "tsx"),
        ("JavaScript", "javascript"),
        ("TypeScript", "typescript"),
        ("CPP", "c++"),
        ("CSharp", "c#"),
    ] {
        let mapped = map_language_for_complexity(name);
        assert_eq!(mapped, canonical);
        assert!(is_complexity_lang(mapped));
    }
    assert_eq!(map_language_for_complexity("JsExtended"), "JsExtended");
    assert!(!is_complexity_lang("JsExtended"));
}
