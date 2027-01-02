//! Property-based tests for topic-cloud extraction.

use crate::topics::build_topic_clouds;
use proptest::prelude::*;
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── strategies ───────────────────────────────────────────────────────

fn arb_segment() -> impl Strategy<Value = String> {
    let suffix = ('a'..='z')
        .chain('0'..='9')
        .chain(['_'])
        .collect::<Vec<_>>();
    (
        prop::char::range('a', 'z'),
        prop::collection::vec(prop::sample::select(suffix), 0..=11),
    )
        .prop_map(|(first, rest)| std::iter::once(first).chain(rest).collect())
}

fn arb_path() -> impl Strategy<Value = String> {
    prop::collection::vec(arb_segment(), 1..=5).prop_map(|mut segs| {
        let file = segs.pop().unwrap_or_default();
        let dir = segs.join("/");
        if dir.is_empty() {
            format!("{file}.rs")
        } else {
            format!("{dir}/{file}.rs")
        }
    })
}

fn arb_file_row() -> impl Strategy<Value = FileRow> {
    (arb_path(), 1..1000usize, 1..5000usize).prop_map(|(path, code, tokens)| {
        let module = path.split('/').next().unwrap_or("root").to_string();
        FileRow {
            path,
            module,
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code,
            comments: 0,
            blanks: 0,
            lines: code,
            bytes: code * 10,
            tokens,
        }
    })
}

fn arb_export() -> impl Strategy<Value = ExportData> {
    prop::collection::vec(arb_file_row(), 0..=30).prop_map(|rows| ExportData {
        rows,
        module_roots: vec![],
        module_depth: 2,
        children: ChildIncludeMode::Separate,
    })
}

// ── properties ───────────────────────────────────────────────────────

proptest! {
    #[test]
    fn overall_len_at_most_top_k(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        prop_assert!(clouds.overall.len() <= 8,
            "overall length {} exceeds TOP_K=8", clouds.overall.len());
    }

    #[test]
    fn per_module_len_at_most_top_k(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        for (module, terms) in &clouds.per_module {
            prop_assert!(terms.len() <= 8,
                "module '{}' has {} terms, exceeds TOP_K=8", module, terms.len());
        }
    }

    #[test]
    fn all_scores_are_non_negative(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        for term in &clouds.overall {
            prop_assert!(term.score >= 0.0,
                "overall term '{}' has negative score {}", term.term, term.score);
        }
        for terms in clouds.per_module.values() {
            for term in terms {
                prop_assert!(term.score >= 0.0,
                    "term '{}' has negative score {}", term.term, term.score);
            }
        }
    }

    #[test]
    fn overall_topics_are_invariant_to_module_grouping(mut data in arb_export()) {
        let ranking = |data: &ExportData| {
            build_topic_clouds(data).overall.into_iter()
                .map(|t| (t.term, t.tf, t.df, t.score))
                .collect::<Vec<_>>()
        };
        let expected = ranking(&data);
        for file in &mut data.rows {
            file.module = String::from("group");
        }
        prop_assert_eq!(ranking(&data), expected);
    }

    #[test]
    fn all_scores_are_finite(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        for term in &clouds.overall {
            prop_assert!(term.score.is_finite(),
                "overall term '{}' has non-finite score {}", term.term, term.score);
        }
        for terms in clouds.per_module.values() {
            for term in terms {
                prop_assert!(term.score.is_finite(),
                    "term '{}' has non-finite score {}", term.term, term.score);
            }
        }
    }

    #[test]
    fn all_terms_are_lowercase(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        for term in &clouds.overall {
            prop_assert_eq!(&term.term, &term.term.to_lowercase(),
                "term '{}' should be lowercase", term.term);
        }
    }

    #[test]
    fn overall_sorted_descending_by_score(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        for [prev, next] in clouds.overall.array_windows() {
            prop_assert!(prev.score >= next.score,
                "overall not sorted: {} ({}) < {} ({})",
                prev.term, prev.score,
                next.term, next.score);
        }
    }

    #[test]
    fn per_module_sorted_descending_by_score(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        for (module, terms) in &clouds.per_module {
            for [prev, next] in terms.array_windows() {
                prop_assert!(prev.score >= next.score,
                    "module '{}' not sorted: {} ({}) < {} ({})",
                    module,
                    prev.term, prev.score,
                    next.term, next.score);
            }
        }
    }

    #[test]
    fn empty_rows_produce_empty_clouds(
        roots in prop::collection::vec(arb_segment(), 0..3)
    ) {
        let export = ExportData {
            rows: vec![],
            module_roots: roots,
            module_depth: 2,
            children: ChildIncludeMode::Separate,
        };
        let clouds = build_topic_clouds(&export);
        prop_assert!(clouds.overall.is_empty());
        prop_assert!(clouds.per_module.is_empty());
    }

    #[test]
    fn child_rows_are_ignored(
        rows in prop::collection::vec(arb_file_row(), 1..10)
    ) {
        let child_rows: Vec<FileRow> = rows.into_iter().map(|mut r| {
            r.kind = FileKind::Child;
            r
        }).collect();
        let export = ExportData {
            rows: child_rows,
            module_roots: vec![],
            module_depth: 2,
            children: ChildIncludeMode::Separate,
        };
        let clouds = build_topic_clouds(&export);
        prop_assert!(clouds.overall.is_empty());
        prop_assert!(clouds.per_module.is_empty());
    }

    #[test]
    fn tf_is_positive_for_every_term(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        for term in &clouds.overall {
            prop_assert!(term.tf > 0, "tf should be > 0 for term '{}'", term.term);
        }
        for terms in clouds.per_module.values() {
            for term in terms {
                prop_assert!(term.tf > 0, "tf should be > 0 for term '{}'", term.term);
            }
        }
    }

    #[test]
    fn df_is_positive_and_bounded_by_parent_row_count(export in arb_export()) {
        let clouds = build_topic_clouds(&export);
        let parent_count = export.rows.iter()
            .filter(|r| r.kind == FileKind::Parent)
            .count() as u32;
        for term in &clouds.overall {
            prop_assert!(term.df > 0, "df should be > 0 for '{}'", term.term);
            prop_assert!(term.df <= parent_count,
                "df {} exceeds parent row count {} for '{}'",
                term.df, parent_count, term.term);
        }
    }

    #[test]
    fn deterministic_across_runs(export in arb_export()) {
        let a = build_topic_clouds(&export);
        let b = build_topic_clouds(&export);
        prop_assert_eq!(a.overall.len(), b.overall.len());
        for (ta, tb) in a.overall.iter().zip(b.overall.iter()) {
            prop_assert_eq!(&ta.term, &tb.term);
            prop_assert_eq!(ta.tf, tb.tf);
            prop_assert_eq!(ta.df, tb.df);
            prop_assert!((ta.score - tb.score).abs() < f64::EPSILON);
        }
    }
}
