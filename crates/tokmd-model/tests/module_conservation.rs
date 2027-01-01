//! Module totals must include embedded code exactly once per parent row.

use std::path::Path;

use tokei::{Config, Languages};
use tokmd_model::{
    InMemoryRowInput, collect_in_memory_file_rows, create_lang_report_from_rows,
    create_module_report, create_module_report_from_rows,
};
use tokmd_types::{ChildIncludeMode, ChildrenMode, FileKind};

const MIXED: &[u8] = b"<html>\n<script>\nconst answer = 42;\n</script>\n<style>\nbody { color: red; }\n</style>\n</html>\n";

#[test]
fn embedded_module_totals_match_language_and_parent_only_totals() -> serde_json::Result<()> {
    let rows = collect_in_memory_file_rows(
        &[
            InMemoryRowInput::new(Path::new("web/index.html"), MIXED),
            InMemoryRowInput::new(Path::new("src/lib.rs"), b"fn library() {}\n"),
        ],
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );
    assert!(rows.iter().any(|r| r.kind == FileKind::Child && r.code > 0));
    let parents: Vec<_> = rows
        .iter()
        .filter(|r| r.kind == FileKind::Parent)
        .cloned()
        .collect();
    let expected =
        create_module_report_from_rows(&parents, &[], 1, ChildIncludeMode::ParentsOnly, 0);
    let collapsed = create_lang_report_from_rows(&rows, 0, true, ChildrenMode::Collapse);
    let separated = create_lang_report_from_rows(&rows, 0, true, ChildrenMode::Separate);
    assert_eq!(
        serde_json::to_value(&collapsed.total)?,
        serde_json::to_value(&expected.total)?
    );
    assert_eq!(
        serde_json::to_value(&separated.total)?,
        serde_json::to_value(&expected.total)?
    );

    for top in [0, 1] {
        for input in [rows.clone(), rows.iter().rev().cloned().collect()] {
            let actual =
                create_module_report_from_rows(&input, &[], 1, ChildIncludeMode::Separate, top);
            assert_eq!(actual.total.code, 9);
            assert_eq!(actual.total.lines, 9);
            assert_eq!(actual.total.files, 2);
            assert_eq!(
                serde_json::to_value(&actual.total)?,
                serde_json::to_value(&expected.total)?
            );
            assert_eq!(
                actual.rows.iter().map(|r| r.code).sum::<usize>(),
                expected.total.code
            );
            assert_eq!(
                actual.rows.iter().map(|r| r.lines).sum::<usize>(),
                expected.total.lines
            );
            assert_eq!(
                actual.rows.iter().map(|r| r.files).sum::<usize>(),
                expected.total.files
            );
            assert_eq!(
                actual.rows.iter().map(|r| r.bytes).sum::<usize>(),
                expected.total.bytes
            );
            assert_eq!(
                actual.rows.iter().map(|r| r.tokens).sum::<usize>(),
                expected.total.tokens
            );
            if top == 0 {
                assert_eq!(
                    serde_json::to_value(&actual.rows)?,
                    serde_json::to_value(&expected.rows)?
                );
            }
        }
    }
    Ok(())
}

#[test]
fn filesystem_module_totals_are_independent_of_child_detail() -> std::io::Result<()> {
    let temp = tempfile::tempdir()?;
    std::fs::write(temp.path().join("index.html"), MIXED)?;
    let mut languages = Languages::new();
    languages.get_statistics(&[temp.path()], &[], &Config::default());
    assert!(languages.values().any(|lang| !lang.children.is_empty()));
    let parents = create_module_report(&languages, &[], 1, ChildIncludeMode::ParentsOnly, 0);
    let separate = create_module_report(&languages, &[], 1, ChildIncludeMode::Separate, 0);
    assert_eq!(separate.total.code, 8);
    assert_eq!(separate.total.lines, 8);
    assert_eq!(separate.total.files, 1);
    assert_eq!(
        serde_json::to_value(&separate.total)?,
        serde_json::to_value(&parents.total)?
    );
    assert_eq!(
        serde_json::to_value(&separate.rows)?,
        serde_json::to_value(&parents.rows)?
    );
    Ok(())
}

#[test]
fn module_preserves_children_without_a_matching_parent() {
    let mut rows = collect_in_memory_file_rows(
        &[InMemoryRowInput::new(Path::new("web/index.html"), MIXED)],
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );
    rows.retain(|r| r.kind == FileKind::Child);
    assert!(!rows.is_empty());
    let actual = create_module_report_from_rows(&rows, &[], 1, ChildIncludeMode::Separate, 0);
    assert_eq!(actual.total.code, 2);
    assert_eq!(actual.total.lines, 2);
    assert_eq!(
        actual.total.code,
        rows.iter().map(|r| r.code).sum::<usize>()
    );
    assert_eq!(
        actual.total.lines,
        rows.iter().map(|r| r.lines).sum::<usize>()
    );
    assert_eq!(actual.total.files, 0);
}

#[test]
fn folded_module_rows_keep_real_names_and_keyed_totals() {
    let rows = collect_in_memory_file_rows(
        &[
            InMemoryRowInput::new(Path::new("Other/a.html"), MIXED),
            InMemoryRowInput::new(
                Path::new("Other (remaining)/b.rs"),
                b"fn b() {}\nfn c() {}\n",
            ),
            InMemoryRowInput::new(Path::new("Other (remaining 2)/c.rs"), b"fn d() {}\n"),
            InMemoryRowInput::new(Path::new("lower/d.rs"), b"fn e() {}\n"),
        ],
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );
    let report = |inputs: &[_], top| {
        create_module_report_from_rows(inputs, &[], 1, ChildIncludeMode::Separate, top)
    };
    let all = report(&rows, 0);
    assert_eq!(all.rows.len(), 4);
    assert_eq!(all.total.lines, 12);
    for input in [rows.clone(), rows.iter().rev().cloned().collect()] {
        for top in [1, 2, 3, 4, 5] {
            let actual = report(&input, top);
            let keyed: std::collections::BTreeMap<_, _> = actual
                .rows
                .iter()
                .map(|row| (row.module.as_str(), row))
                .collect();
            assert_eq!(keyed.len(), actual.rows.len());
            assert_eq!(actual.total, all.total);
            let keep = top.min(all.rows.len());
            assert_eq!(actual.rows.get(..keep), all.rows.get(..keep));
            if top < all.rows.len() {
                assert_eq!(actual.rows.len(), top + 1);
                assert_eq!(
                    actual.rows.last().map(|r| r.module.as_str()),
                    Some("Other (remaining 3)")
                );
            } else {
                assert_eq!(actual.rows.len(), all.rows.len());
            }
            assert_eq!(
                keyed.values().map(|r| r.code).sum::<usize>(),
                all.total.code
            );
            assert_eq!(
                keyed.values().map(|r| r.lines).sum::<usize>(),
                all.total.lines
            );
            assert_eq!(
                keyed.values().map(|r| r.files).sum::<usize>(),
                all.total.files
            );
            assert_eq!(
                keyed.values().map(|r| r.bytes).sum::<usize>(),
                all.total.bytes
            );
            assert_eq!(
                keyed.values().map(|r| r.tokens).sum::<usize>(),
                all.total.tokens
            );
        }
    }
}

#[test]
fn folded_module_row_avoids_hidden_real_names_but_keeps_the_standard_label() {
    for (dir, expected) in [("Other", "Other (remaining)"), ("other", "Other")] {
        let path = format!("{dir}/d.rs");
        let rows = collect_in_memory_file_rows(
            &[
                InMemoryRowInput::new(Path::new("first/a.html"), MIXED),
                InMemoryRowInput::new(Path::new(&path), b"fn e() {}\n"),
            ],
            &[],
            1,
            ChildIncludeMode::Separate,
            &Config::default(),
        );
        let result = create_module_report_from_rows(&rows, &[], 1, ChildIncludeMode::Separate, 1);
        assert_eq!(
            result
                .rows
                .iter()
                .map(|r| r.module.as_str())
                .collect::<Vec<_>>(),
            ["first", expected]
        );
    }
}

#[test]
fn caller_provided_language_names_cannot_collide_with_the_folded_row() {
    let mut rows = collect_in_memory_file_rows(
        &[
            InMemoryRowInput::new(Path::new("one.rs"), b"fn a() {}\nfn b() {}\n"),
            InMemoryRowInput::new(Path::new("two.rs"), b"fn c() {}\n"),
        ],
        &[],
        1,
        ChildIncludeMode::ParentsOnly,
        &Config::default(),
    );
    for row in &mut rows {
        if row.path == "one.rs" {
            row.lang = "Other".to_owned();
        }
    }
    for mode in [ChildrenMode::Collapse, ChildrenMode::Separate] {
        let result = create_lang_report_from_rows(&rows, 1, true, mode);
        assert_eq!(result.total.code, 3);
        assert_eq!(
            result
                .rows
                .iter()
                .map(|r| r.lang.as_str())
                .collect::<Vec<_>>(),
            ["Other", "Other (remaining)"]
        );
    }
}

#[test]
fn separate_keeps_suppressed_doc_lines_on_the_parent() -> serde_json::Result<()> {
    let rows = collect_in_memory_file_rows(
        &[
            InMemoryRowInput::new(
                Path::new("src/lib.rs"),
                b"//! Crate overview.\n//! More docs.\npub fn run() {}\n",
            ),
            InMemoryRowInput::new(Path::new("web/index.html"), MIXED),
        ],
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );
    assert!(
        rows.iter().any(|r| r.kind == FileKind::Child
            && r.lang == "Markdown"
            && r.code == 0
            && r.lines == 2)
    );
    let collapsed = create_lang_report_from_rows(&rows, 0, true, ChildrenMode::Collapse);
    assert_eq!(collapsed.total.lines, 11);
    for input in [rows.clone(), rows.into_iter().rev().collect()] {
        for top in [0, 1] {
            let separate = create_lang_report_from_rows(&input, top, true, ChildrenMode::Separate);
            assert_eq!(
                serde_json::to_value(&separate.total)?,
                serde_json::to_value(&collapsed.total)?
            );
            assert_eq!(separate.rows.iter().map(|r| r.lines).sum::<usize>(), 11);
            assert!(separate.rows.iter().all(|r| r.code > 0));
            if top == 0 {
                assert!(
                    separate
                        .rows
                        .iter()
                        .any(|r| r.lang == "Rust" && r.lines == 3)
                );
                assert!(
                    separate
                        .rows
                        .iter()
                        .any(|r| r.lang == "JavaScript (embedded)" && r.lines == 1)
                );
            }
        }
    }
    Ok(())
}

#[test]
fn separate_counts_comments_in_an_embedded_language_with_code_elsewhere() {
    let rows = collect_in_memory_file_rows(
        &[
            InMemoryRowInput::new(
                Path::new("web/docs.html"),
                b"<html>\n<script>\n// Documentation\n</script>\n</html>\n",
            ),
            InMemoryRowInput::new(Path::new("web/code.html"), MIXED),
        ],
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );
    assert!(rows.iter().any(|r| r.kind == FileKind::Child
        && r.lang == "JavaScript"
        && r.code == 0
        && r.lines == 1));
    for input in [rows.clone(), rows.into_iter().rev().collect()] {
        let report = create_lang_report_from_rows(&input, 0, true, ChildrenMode::Separate);
        assert!(report.rows.iter().any(|r| r.lang == "JavaScript (embedded)"
            && r.code == 1
            && r.lines == 2
            && r.files == 2));
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.lang == "HTML" && r.lines == 10)
        );
        assert_eq!(report.total.lines, 13);
    }
}

#[test]
fn standalone_code_does_not_make_a_hidden_child_group_visible() {
    let rows = collect_in_memory_file_rows(
        &[
            InMemoryRowInput::new(
                Path::new("web/docs.html"),
                b"<html>\n<script>\n// Documentation\n</script>\n<style>\nbody { color: red; }\n</style>\n</html>\n",
            ),
            InMemoryRowInput::new(Path::new("web/main.js"), b"const ready = true;\n"),
        ],
        &[],
        1,
        ChildIncludeMode::Separate,
        &Config::default(),
    );
    assert!(rows.iter().any(|r| r.kind == FileKind::Child
        && r.lang == "JavaScript"
        && r.code == 0
        && r.lines == 1));
    let report = create_lang_report_from_rows(&rows, 0, true, ChildrenMode::Separate);
    assert_eq!(report.total.lines, 9);
    assert_eq!(report.rows.len(), 3);
    for (lang, lines) in [("HTML", 7), ("CSS (embedded)", 1), ("JavaScript", 1)] {
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.lang == lang && r.lines == lines)
        );
    }
}
