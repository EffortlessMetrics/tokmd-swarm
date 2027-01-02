//! W61 depth tests for `analysis fun module`.
//!
//! Exercises eco-label edge cases, boundary transitions, notes formatting,
//! FunReport/EcoLabel serde contracts, determinism, property-based invariants,
//! and structural guarantees across all grade bands.

use crate::fun::build_fun_report;
use anyhow::Context;
use proptest::prelude::*;
use tokmd_analysis_types::{
    BoilerplateReport, DerivedReport, DerivedTotals, DistributionReport, EcoLabel, FileStatRow,
    FunReport, IntegrityReport, LangPurityReport, MaxFileReport, NestingReport, PolyglotReport,
    RateReport, RateRow, RatioReport, RatioRow, ReadingTimeReport, TestDensityReport, TodoReport,
    TopOffenders,
};

// ---------------------------------------------------------------------------
// Helper: build a DerivedReport with configurable parameters
// ---------------------------------------------------------------------------

fn derived_with(bytes: usize, files: usize, code: usize) -> DerivedReport {
    let row = FileStatRow {
        path: "main.rs".to_string(),
        module: "src".to_string(),
        lang: "Rust".to_string(),
        code: 0,
        comments: 0,
        blanks: 0,
        lines: 0,
        bytes,
        tokens: 0,
        doc_pct: Some(0.0),
        bytes_per_line: Some(0.0),
        depth: 0,
    };

    DerivedReport {
        totals: DerivedTotals {
            files,
            code,
            comments: 0,
            blanks: 0,
            lines: code,
            bytes,
            tokens: code,
        },
        doc_density: RatioReport {
            total: RatioRow {
                key: "All".into(),
                numerator: 0,
                denominator: 1,
                ratio: 0.0,
            },
            by_lang: vec![],
            by_module: vec![],
        },
        whitespace: RatioReport {
            total: RatioRow {
                key: "All".into(),
                numerator: 0,
                denominator: 1,
                ratio: 0.0,
            },
            by_lang: vec![],
            by_module: vec![],
        },
        verbosity: RateReport {
            total: RateRow {
                key: "All".into(),
                numerator: 0,
                denominator: 1,
                rate: 0.0,
            },
            by_lang: vec![],
            by_module: vec![],
        },
        max_file: MaxFileReport {
            overall: row.clone(),
            by_lang: vec![],
            by_module: vec![],
        },
        lang_purity: LangPurityReport { rows: vec![] },
        nesting: NestingReport {
            max: 0,
            avg: 0.0,
            by_module: vec![],
        },
        test_density: TestDensityReport {
            test_lines: 0,
            prod_lines: 0,
            test_files: 0,
            prod_files: 0,
            ratio: 0.0,
        },
        boilerplate: BoilerplateReport {
            infra_lines: 0,
            logic_lines: 0,
            ratio: 0.0,
            infra_langs: vec![],
        },
        polyglot: PolyglotReport {
            lang_count: 1,
            entropy: 0.0,
            dominant_lang: "Rust".to_string(),
            dominant_lines: code,
            dominant_pct: 100.0,
        },
        distribution: DistributionReport {
            count: files,
            min: 1,
            max: 1,
            mean: 0.0,
            median: 0.0,
            p90: 0.0,
            p99: 0.0,
            gini: 0.0,
        },
        histogram: Vec::new(),
        top: TopOffenders {
            largest_lines: vec![row.clone()],
            largest_tokens: vec![row.clone()],
            largest_bytes: vec![row.clone()],
            least_documented: vec![row.clone()],
            most_dense: vec![row],
        },
        tree: None,
        reading_time: ReadingTimeReport {
            minutes: 0.0,
            lines_per_minute: 0,
            basis_lines: 0,
        },
        context_window: None,
        cocomo: None,
        todo: Some(TodoReport {
            total: 0,
            density_per_kloc: 0.0,
            tags: vec![],
        }),
        integrity: IntegrityReport {
            algo: "sha1".to_string(),
            hash: "placeholder".to_string(),
            entries: 0,
        },
    }
}

fn derived_bytes(bytes: usize) -> DerivedReport {
    derived_with(bytes, 1, 1)
}

// ===========================================================================
// 1. Zero bytes → grade A with 95.0 score
// ===========================================================================
#[test]
fn zero_bytes_grade_a() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(0))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "A");
    assert_eq!(eco.score, 95.0);
    assert_eq!(eco.bytes, 0);
    Ok(())
}

// ===========================================================================
// 2. One byte → still grade A
// ===========================================================================
#[test]
fn one_byte_grade_a() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(1))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "A");
    Ok(())
}

// ===========================================================================
// 3. Boundary: exactly 1 MB → grade A
// ===========================================================================
#[test]
fn exactly_1mb_grade_a() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(1_048_576))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "A");
    assert_eq!(eco.score, 95.0);
    Ok(())
}

// ===========================================================================
// 4. Boundary: 1 MB + 1 → grade B
// ===========================================================================
#[test]
fn one_byte_past_1mb_grade_b() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(1_048_577))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "B");
    assert_eq!(eco.score, 80.0);
    Ok(())
}

// ===========================================================================
// 5. Boundary: exactly 10 MB → grade B
// ===========================================================================
#[test]
fn exactly_10mb_grade_b() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(10_485_760))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "B");
    assert_eq!(eco.score, 80.0);
    Ok(())
}

// ===========================================================================
// 6. Boundary: 10 MB + 1 → grade C
// ===========================================================================
#[test]
fn one_byte_past_10mb_grade_c() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(10_485_761))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "C");
    assert_eq!(eco.score, 65.0);
    Ok(())
}

// ===========================================================================
// 7. Boundary: exactly 50 MB → grade C
// ===========================================================================
#[test]
fn exactly_50mb_grade_c() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(52_428_800))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "C");
    assert_eq!(eco.score, 65.0);
    Ok(())
}

// ===========================================================================
// 8. Boundary: 50 MB + 1 → grade D
// ===========================================================================
#[test]
fn one_byte_past_50mb_grade_d() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(52_428_801))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "D");
    assert_eq!(eco.score, 45.0);
    Ok(())
}

// ===========================================================================
// 9. Boundary: exactly 200 MB → grade D
// ===========================================================================
#[test]
fn exactly_200mb_grade_d() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(209_715_200))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "D");
    assert_eq!(eco.score, 45.0);
    Ok(())
}

// ===========================================================================
// 10. Boundary: 200 MB + 1 → grade E
// ===========================================================================
#[test]
fn one_byte_past_200mb_grade_e() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(209_715_201))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "E");
    assert_eq!(eco.score, 30.0);
    Ok(())
}

// ===========================================================================
// 11. Very large: 2 GB → grade E
// ===========================================================================
#[test]
fn two_gb_grade_e() -> anyhow::Result<()> {
    let bytes = 2 * 1024 * 1024 * 1024;
    let eco = build_fun_report(&derived_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "E");
    assert_eq!(eco.score, 30.0);
    Ok(())
}

// ===========================================================================
// 12. Eco label bytes field always matches input bytes
// ===========================================================================
#[test]
fn bytes_field_echoes_input() -> anyhow::Result<()> {
    for bytes in [0, 1, 999, 1_048_576, 52_428_800, 209_715_200, 500_000_000] {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert_eq!(eco.bytes, bytes as u64, "mismatch for {bytes}");
    }
    Ok(())
}

// ===========================================================================
// 13. Notes prefix is always "Size-based eco label ("
// ===========================================================================
#[test]
fn notes_prefix_stable() -> anyhow::Result<()> {
    for bytes in [0, 1024, 10_000_000, 999_999_999] {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert!(
            eco.notes.starts_with("Size-based eco label ("),
            "bad prefix for {bytes}: {}",
            eco.notes
        );
    }
    Ok(())
}

// ===========================================================================
// 14. Notes suffix is always " MB)"
// ===========================================================================
#[test]
fn notes_suffix_stable() -> anyhow::Result<()> {
    for bytes in [0, 1024, 10_000_000, 999_999_999] {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert!(
            eco.notes.ends_with(" MB)"),
            "bad suffix for {bytes}: {}",
            eco.notes
        );
    }
    Ok(())
}

// ===========================================================================
// 15. Notes MB value matches manual computation
// ===========================================================================
#[test]
fn notes_mb_value_correct() -> anyhow::Result<()> {
    for bytes in [0, 524_288, 1_048_576, 10_485_760, 104_857_600] {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        let mb = bytes as f64 / (1024.0 * 1024.0);
        let rounded = (mb * 100.0).round() / 100.0;
        let expected = format!("Size-based eco label ({rounded} MB)");
        assert_eq!(eco.notes, expected, "mismatch for {bytes}");
    }
    Ok(())
}

// ===========================================================================
// 16. Notes for 0 bytes shows "0 MB"
// ===========================================================================
#[test]
fn notes_zero_bytes_shows_zero_mb() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(0))
        .eco_label
        .context("missing eco label")?;
    assert!(eco.notes.contains("0 MB"), "got: {}", eco.notes);
    Ok(())
}

// ===========================================================================
// 17. Notes for 1.5 MB shows "1.5 MB"
// ===========================================================================
#[test]
fn notes_fractional_mb() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(1_572_864))
        .eco_label
        .context("missing eco label")?;
    assert!(eco.notes.contains("1.5 MB"), "got: {}", eco.notes);
    Ok(())
}

// ===========================================================================
// 18. Score monotonically decreases across all bands
// ===========================================================================
#[test]
fn score_monotone_across_bands() -> anyhow::Result<()> {
    let sizes = [
        0,
        1_048_577,   // B
        10_485_761,  // C
        52_428_801,  // D
        209_715_201, // E
    ];
    let scores: Vec<f64> = sizes
        .iter()
        .map(|&b| {
            let eco = build_fun_report(&derived_bytes(b))
                .eco_label
                .context("missing eco label")?;
            Ok(eco.score)
        })
        .collect::<anyhow::Result<_>>()?;
    for w in scores.windows(2) {
        assert!(w[0] > w[1], "not strictly decreasing: {} -> {}", w[0], w[1]);
    }
    Ok(())
}

// ===========================================================================
// 19. All five bands produce distinct labels
// ===========================================================================
#[test]
fn five_bands_distinct_labels() -> anyhow::Result<()> {
    let band_bytes = [0, 5_000_000, 25_000_000, 100_000_000, 500_000_000];
    let labels: Vec<String> = band_bytes
        .iter()
        .map(|&b| {
            let eco = build_fun_report(&derived_bytes(b))
                .eco_label
                .context("missing eco label")?;
            Ok(eco.label)
        })
        .collect::<anyhow::Result<_>>()?;
    assert_eq!(labels, vec!["A", "B", "C", "D", "E"]);
    Ok(())
}

// ===========================================================================
// 20. All five bands produce distinct scores
// ===========================================================================
#[test]
fn five_bands_distinct_scores() -> anyhow::Result<()> {
    let band_bytes = [0, 5_000_000, 25_000_000, 100_000_000, 500_000_000];
    let scores: Vec<f64> = band_bytes
        .iter()
        .map(|&b| {
            let eco = build_fun_report(&derived_bytes(b))
                .eco_label
                .context("missing eco label")?;
            Ok(eco.score)
        })
        .collect::<anyhow::Result<_>>()?;
    for i in 0..scores.len() {
        for j in (i + 1)..scores.len() {
            assert_ne!(scores[i], scores[j], "scores {i} and {j} collide");
        }
    }
    Ok(())
}

// ===========================================================================
// 21. Changing files/code but same bytes → same eco label
// ===========================================================================
#[test]
fn files_code_dont_affect_label() -> anyhow::Result<()> {
    let bytes = 20 * 1024 * 1024;
    let e1 = build_fun_report(&derived_with(bytes, 1, 10))
        .eco_label
        .context("missing eco label")?;
    let e2 = build_fun_report(&derived_with(bytes, 10_000, 500_000))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(e1.label, e2.label);
    assert_eq!(e1.score, e2.score);
    assert_eq!(e1.bytes, e2.bytes);
    assert_eq!(e1.notes, e2.notes);
    Ok(())
}

// ===========================================================================
// 22. FunReport serde roundtrip (with eco_label)
// ===========================================================================
#[test]
fn fun_report_serde_roundtrip() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_bytes(7 * 1024 * 1024));
    let json = serde_json::to_string(&report)?;
    let rt: FunReport = serde_json::from_str(&json)?;
    let orig = report.eco_label.context("missing eco label")?;
    let back = rt.eco_label.context("missing eco label")?;
    assert_eq!(orig.label, back.label);
    assert_eq!(orig.score, back.score);
    assert_eq!(orig.bytes, back.bytes);
    assert_eq!(orig.notes, back.notes);
    Ok(())
}

// ===========================================================================
// 23. FunReport serde roundtrip (None eco_label)
// ===========================================================================
#[test]
fn fun_report_none_roundtrip() -> anyhow::Result<()> {
    let report = FunReport { eco_label: None };
    let json = serde_json::to_string(&report)?;
    let rt: FunReport = serde_json::from_str(&json)?;
    assert!(rt.eco_label.is_none());
    Ok(())
}

// ===========================================================================
// 24. EcoLabel standalone serde roundtrip
// ===========================================================================
#[test]
fn eco_label_standalone_roundtrip() -> anyhow::Result<()> {
    let label = EcoLabel {
        score: 65.0,
        label: "C".to_string(),
        bytes: 30_000_000,
        notes: "Size-based eco label (28.61 MB)".to_string(),
    };
    let json = serde_json::to_string(&label)?;
    let rt: EcoLabel = serde_json::from_str(&json)?;
    assert_eq!(rt.label, "C");
    assert_eq!(rt.score, 65.0);
    assert_eq!(rt.bytes, 30_000_000);
    Ok(())
}

// ===========================================================================
// 25. JSON pretty-print roundtrips identically
// ===========================================================================
#[test]
fn json_pretty_roundtrip_stable() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_bytes(42 * 1024 * 1024));
    let pretty = serde_json::to_string_pretty(&report)?;
    let rt: FunReport = serde_json::from_str(&pretty)?;
    let repretty = serde_json::to_string_pretty(&rt)?;
    assert_eq!(pretty, repretty);
    Ok(())
}

// ===========================================================================
// 26. JSON contains expected keys
// ===========================================================================
#[test]
fn json_has_expected_keys() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_bytes(1024));
    let val: serde_json::Value = serde_json::to_value(&report)?;
    assert!(val.get("eco_label").is_some());
    let eco = val.get("eco_label").context("missing eco label")?;
    assert!(eco.get("score").is_some());
    assert!(eco.get("label").is_some());
    assert!(eco.get("bytes").is_some());
    assert!(eco.get("notes").is_some());
    Ok(())
}

// ===========================================================================
// 27. JSON null for None eco_label
// ===========================================================================
#[test]
fn json_null_eco_label() -> anyhow::Result<()> {
    let val: serde_json::Value = serde_json::to_value(FunReport { eco_label: None })?;
    assert!(val["eco_label"].is_null());
    Ok(())
}

// ===========================================================================
// 28. Deterministic: same input twice → identical JSON
// ===========================================================================
#[test]
fn deterministic_json() -> anyhow::Result<()> {
    let d = derived_bytes(12_345_678);
    let j1 = serde_json::to_string(&build_fun_report(&d))?;
    let j2 = serde_json::to_string(&build_fun_report(&d))?;
    assert_eq!(j1, j2);
    Ok(())
}

// ===========================================================================
// 29. Label is always a single uppercase ASCII letter
// ===========================================================================
#[test]
fn label_single_uppercase() -> anyhow::Result<()> {
    for bytes in [0, 1_000_000, 10_000_001, 60_000_000, 300_000_000] {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert_eq!(eco.label.len(), 1);
        assert!(
            eco.label
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_uppercase())
        );
    }
    Ok(())
}

// ===========================================================================
// 30. Label is always one of A–E
// ===========================================================================
#[test]
fn label_in_known_set() -> anyhow::Result<()> {
    for bytes in [0, 500_000, 5_000_000, 30_000_000, 100_000_000, 500_000_000] {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert!(
            ["A", "B", "C", "D", "E"].contains(&eco.label.as_str()),
            "unexpected: {}",
            eco.label
        );
    }
    Ok(())
}

// ===========================================================================
// 31. Score always in [0, 100] range
// ===========================================================================
#[test]
fn score_in_range() -> anyhow::Result<()> {
    for bytes in [0, 1, 1_000_000, 100_000_000, 1_000_000_000] {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert!(
            (0.0..=100.0).contains(&eco.score),
            "out of range: {}",
            eco.score
        );
    }
    Ok(())
}

// ===========================================================================
// 32. eco_label always present (never None from build_fun_report)
// ===========================================================================
#[test]
fn eco_label_always_some() {
    for bytes in [0, 1, 100, 1_000_000, 1_000_000_000] {
        assert!(build_fun_report(&derived_bytes(bytes)).eco_label.is_some());
    }
}

// ===========================================================================
// 33. Notes for 1 GB shows "1024 MB"
// ===========================================================================
#[test]
fn notes_1gb() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(1024 * 1024 * 1024))
        .eco_label
        .context("missing eco label")?;
    assert!(eco.notes.contains("1024 MB"), "got: {}", eco.notes);
    Ok(())
}

// ===========================================================================
// 34. Mid-band B: 5 MB
// ===========================================================================
#[test]
fn mid_band_b() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(5 * 1024 * 1024))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "B");
    assert_eq!(eco.score, 80.0);
    Ok(())
}

// ===========================================================================
// 35. Mid-band C: 30 MB
// ===========================================================================
#[test]
fn mid_band_c() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(30 * 1024 * 1024))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "C");
    assert_eq!(eco.score, 65.0);
    Ok(())
}

// ===========================================================================
// 36. Mid-band D: 100 MB
// ===========================================================================
#[test]
fn mid_band_d() -> anyhow::Result<()> {
    let eco = build_fun_report(&derived_bytes(100 * 1024 * 1024))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "D");
    assert_eq!(eco.score, 45.0);
    Ok(())
}

// ===========================================================================
// 37. Score exact values for all bands
// ===========================================================================
#[test]
fn score_exact_values_all_bands() -> anyhow::Result<()> {
    let cases: Vec<(usize, f64)> = vec![
        (0, 95.0),
        (5_000_000, 80.0),
        (25_000_000, 65.0),
        (100_000_000, 45.0),
        (500_000_000, 30.0),
    ];
    for (bytes, expected_score) in cases {
        let eco = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert!(
            (eco.score - expected_score).abs() < f64::EPSILON,
            "score for {} bytes: expected {}, got {}",
            bytes,
            expected_score,
            eco.score
        );
    }
    Ok(())
}

// ===========================================================================
// 38. Grade A has highest score of all grades
// ===========================================================================
#[test]
fn grade_a_highest_score() -> anyhow::Result<()> {
    let a_score = build_fun_report(&derived_bytes(0))
        .eco_label
        .context("missing eco label")?
        .score;
    for bytes in [5_000_000, 25_000_000, 100_000_000, 500_000_000] {
        let s = build_fun_report(&derived_bytes(bytes))
            .eco_label
            .context("missing eco label")?
            .score;
        assert!(a_score > s);
    }
    Ok(())
}

// ===========================================================================
// Property-based tests
// ===========================================================================

mod properties {
    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(50))]

        /// eco_label is always present.
        #[test]
        fn eco_label_always_present(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            prop_assert!(build_fun_report(&derived_bytes(bytes)).eco_label.is_some());
        }

        /// bytes field always matches input.
        #[test]
        fn bytes_matches_input(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert_eq!(eco.bytes, bytes as u64);
        }

        /// Score in [0, 100].
        #[test]
        fn score_in_valid_range(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert!(eco.score >= 0.0 && eco.score <= 100.0);
        }

        /// Label is one of A–E.
        #[test]
        fn label_known_grade(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert!(["A", "B", "C", "D", "E"].contains(&eco.label.as_str()));
        }

        /// Notes always contain "MB".
        #[test]
        fn notes_contain_mb(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert!(eco.notes.contains("MB"));
        }

        /// Deterministic: same input → same output.
        #[test]
        fn deterministic(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            let d = derived_bytes(bytes);
            let e1 = build_fun_report(&d).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            let e2 = build_fun_report(&d).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert_eq!(&e1.label, &e2.label);
            prop_assert_eq!(e1.score, e2.score);
            prop_assert_eq!(e1.bytes, e2.bytes);
            prop_assert_eq!(&e1.notes, &e2.notes);
        }

        /// Monotonicity: smaller bytes → higher or equal score.
        #[test]
        fn monotone_score(
            a in 0usize..=(1024 * 1024 * 1024),
            b in 0usize..=(1024 * 1024 * 1024),
        ) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            let s_lo = build_fun_report(&derived_bytes(lo)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?.score;
            let s_hi = build_fun_report(&derived_bytes(hi)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?.score;
            prop_assert!(s_lo >= s_hi);
        }

        /// Serde roundtrip preserves all fields.
        #[test]
        fn serde_roundtrip(bytes in 0usize..=(1024 * 1024 * 1024)) {
            let report = build_fun_report(&derived_bytes(bytes));
            let json = serde_json::to_string(&report)?;
            let rt: FunReport = serde_json::from_str(&json)?;
            let o = report.eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            let r = rt.eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert_eq!(&o.label, &r.label);
            prop_assert_eq!(o.score, r.score);
            prop_assert_eq!(o.bytes, r.bytes);
            prop_assert_eq!(&o.notes, &r.notes);
        }

        /// Notes always start with fixed prefix.
        #[test]
        fn notes_prefix(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert!(eco.notes.starts_with("Size-based eco label ("));
        }

        /// Notes always end with " MB)".
        #[test]
        fn notes_suffix(bytes in 0usize..=(2 * 1024 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert!(eco.notes.ends_with(" MB)"));
        }
    }
}
