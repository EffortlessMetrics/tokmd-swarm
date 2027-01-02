//! Deep tests for analysis fun module – wave 45.
//!
//! Fills coverage gaps: JSON round-trip serialization, exact boundary byte
//! values, notes MB formatting precision, snapshot at exact thresholds, and
//! additional property tests for `round_to_two` behavior.
//!
//! Run with: `cargo test -p tokmd-analysis --features fun deep_w45`

use crate::fun::build_fun_report;
use anyhow::Context;
use tokmd_analysis_types::{
    BoilerplateReport, DerivedReport, DerivedTotals, DistributionReport, FileStatRow,
    IntegrityReport, LangPurityReport, MaxFileReport, NestingReport, PolyglotReport, RateReport,
    RateRow, RatioReport, RatioRow, ReadingTimeReport, TestDensityReport, TodoReport, TopOffenders,
};

// ---------------------------------------------------------------------------
// Helper
// ---------------------------------------------------------------------------

fn derived_with_bytes(bytes: usize) -> DerivedReport {
    let zero_row = FileStatRow {
        path: "f.rs".to_string(),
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
            files: 1,
            code: 1,
            comments: 0,
            blanks: 0,
            lines: 1,
            bytes,
            tokens: 1,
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
            overall: zero_row.clone(),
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
            lang_count: 0,
            entropy: 0.0,
            dominant_lang: "unknown".to_string(),
            dominant_lines: 0,
            dominant_pct: 0.0,
        },
        distribution: DistributionReport {
            count: 1,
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
            largest_lines: vec![zero_row.clone()],
            largest_tokens: vec![zero_row.clone()],
            largest_bytes: vec![zero_row.clone()],
            least_documented: vec![zero_row.clone()],
            most_dense: vec![zero_row],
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

// =========================================================================
// JSON round-trip: serialize then deserialize produces equivalent report
// =========================================================================

#[test]
fn json_round_trip_preserves_eco_label() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_with_bytes(5_000_000));
    let json = serde_json::to_string(&report)?;
    let deserialized: tokmd_analysis_types::FunReport = serde_json::from_str(&json)?;

    let orig = report.eco_label.context("missing eco label")?;
    let rt = deserialized.eco_label.context("missing eco label")?;
    assert_eq!(orig.label, rt.label);
    assert_eq!(orig.score, rt.score);
    assert_eq!(orig.bytes, rt.bytes);
    assert_eq!(orig.notes, rt.notes);
    Ok(())
}

#[test]
fn json_round_trip_for_each_grade() -> anyhow::Result<()> {
    let sizes = [
        0usize,
        500_000,           // A
        5 * 1024 * 1024,   // B
        25 * 1024 * 1024,  // C
        100 * 1024 * 1024, // D
        300 * 1024 * 1024, // E
    ];
    for &bytes in &sizes {
        let report = build_fun_report(&derived_with_bytes(bytes));
        let json = serde_json::to_string_pretty(&report)?;
        let rt: tokmd_analysis_types::FunReport = serde_json::from_str(&json)?;
        assert_eq!(
            report
                .eco_label
                .as_ref()
                .context("missing eco label")?
                .label,
            rt.eco_label.as_ref().context("missing eco label")?.label,
            "round-trip label mismatch for {bytes} bytes"
        );
    }
    Ok(())
}

// =========================================================================
// Exact byte-boundary tests: verify band transitions at precise thresholds
// =========================================================================

#[test]
fn given_exactly_1mb_minus_1_byte_then_grade_a() -> anyhow::Result<()> {
    let bytes = 1024 * 1024 - 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "A");
    Ok(())
}

#[test]
fn given_exactly_1mb_then_grade_a() -> anyhow::Result<()> {
    let bytes = 1024 * 1024;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "A");
    Ok(())
}

#[test]
fn given_exactly_1mb_plus_1_byte_then_grade_b() -> anyhow::Result<()> {
    let bytes = 1024 * 1024 + 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "B");
    Ok(())
}

#[test]
fn given_exactly_10mb_minus_1_byte_then_grade_b() -> anyhow::Result<()> {
    let bytes = 10 * 1024 * 1024 - 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "B");
    Ok(())
}

#[test]
fn given_exactly_10mb_then_grade_b() -> anyhow::Result<()> {
    let bytes = 10 * 1024 * 1024;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "B");
    Ok(())
}

#[test]
fn given_exactly_10mb_plus_1_byte_then_grade_c() -> anyhow::Result<()> {
    let bytes = 10 * 1024 * 1024 + 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "C");
    Ok(())
}

#[test]
fn given_exactly_50mb_minus_1_byte_then_grade_c() -> anyhow::Result<()> {
    let bytes = 50 * 1024 * 1024 - 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "C");
    Ok(())
}

#[test]
fn given_exactly_50mb_then_grade_c() -> anyhow::Result<()> {
    let bytes = 50 * 1024 * 1024;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "C");
    Ok(())
}

#[test]
fn given_exactly_50mb_plus_1_byte_then_grade_d() -> anyhow::Result<()> {
    let bytes = 50 * 1024 * 1024 + 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "D");
    Ok(())
}

#[test]
fn given_exactly_200mb_minus_1_byte_then_grade_d() -> anyhow::Result<()> {
    let bytes = 200 * 1024 * 1024 - 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "D");
    Ok(())
}

#[test]
fn given_exactly_200mb_then_grade_d() -> anyhow::Result<()> {
    let bytes = 200 * 1024 * 1024;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "D");
    Ok(())
}

#[test]
fn given_exactly_200mb_plus_1_byte_then_grade_e() -> anyhow::Result<()> {
    let bytes = 200 * 1024 * 1024 + 1;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    assert_eq!(eco.label, "E");
    Ok(())
}

// =========================================================================
// Notes MB formatting precision
// =========================================================================

#[test]
fn notes_format_whole_number_mb_has_no_trailing_decimals() -> anyhow::Result<()> {
    // 2 MB = 2 * 1024 * 1024 = 2_097_152 bytes → 2.0 MB
    let eco = build_fun_report(&derived_with_bytes(2 * 1024 * 1024))
        .eco_label
        .context("missing eco label")?;
    assert!(
        eco.notes.contains("2 MB"),
        "expected '2 MB' in notes, got: {}",
        eco.notes
    );
    Ok(())
}

#[test]
fn notes_format_sub_mb_shows_fractional() -> anyhow::Result<()> {
    // 512 KB = 524_288 bytes → 0.5 MB
    let eco = build_fun_report(&derived_with_bytes(524_288))
        .eco_label
        .context("missing eco label")?;
    assert!(
        eco.notes.contains("0.5 MB"),
        "expected '0.5 MB' in notes, got: {}",
        eco.notes
    );
    Ok(())
}

#[test]
fn notes_format_tiny_bytes_shows_near_zero() -> anyhow::Result<()> {
    // 1 byte → ~0.0000009... MB → rounds to 0.0
    let eco = build_fun_report(&derived_with_bytes(1))
        .eco_label
        .context("missing eco label")?;
    assert!(
        eco.notes.contains("0 MB"),
        "expected '0 MB' in notes, got: {}",
        eco.notes
    );
    Ok(())
}

#[test]
fn notes_format_precise_third_decimal_rounded() -> anyhow::Result<()> {
    // 1.555 MB ≈ 1_630_535 bytes → should round to 1.56 (or 1.55 depending on exact bytes)
    let bytes = 1_630_535;
    let eco = build_fun_report(&derived_with_bytes(bytes))
        .eco_label
        .context("missing eco label")?;
    // The exact MB value is bytes / (1024*1024), rounded to two decimals
    let mb = bytes as f64 / (1024.0 * 1024.0);
    let rounded = (mb * 100.0).round() / 100.0;
    let expected_fragment = format!("{rounded} MB");
    assert!(
        eco.notes.contains(&expected_fragment),
        "expected '{expected_fragment}' in notes, got: {}",
        eco.notes
    );
    Ok(())
}

// =========================================================================
// Snapshot at exact boundary byte values
// =========================================================================

#[test]
fn snapshot_eco_exact_1mb_boundary() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_with_bytes(1024 * 1024));
    let json = serde_json::to_string_pretty(&report)?;
    insta::assert_snapshot!("eco_exact_1mb", json);
    Ok(())
}

#[test]
fn snapshot_eco_exact_10mb_boundary() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_with_bytes(10 * 1024 * 1024));
    let json = serde_json::to_string_pretty(&report)?;
    insta::assert_snapshot!("eco_exact_10mb", json);
    Ok(())
}

#[test]
fn snapshot_eco_exact_50mb_boundary() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_with_bytes(50 * 1024 * 1024));
    let json = serde_json::to_string_pretty(&report)?;
    insta::assert_snapshot!("eco_exact_50mb", json);
    Ok(())
}

#[test]
fn snapshot_eco_exact_200mb_boundary() -> anyhow::Result<()> {
    let report = build_fun_report(&derived_with_bytes(200 * 1024 * 1024));
    let json = serde_json::to_string_pretty(&report)?;
    insta::assert_snapshot!("eco_exact_200mb", json);
    Ok(())
}

// =========================================================================
// Score–label consistency: known score values per label
// =========================================================================

#[test]
fn score_label_pairs_are_consistent() -> anyhow::Result<()> {
    let cases: Vec<(usize, &str, f64)> = vec![
        (0, "A", 95.0),
        (500_000, "A", 95.0),
        (2 * 1024 * 1024, "B", 80.0),
        (20 * 1024 * 1024, "C", 65.0),
        (100 * 1024 * 1024, "D", 45.0),
        (300 * 1024 * 1024, "E", 30.0),
    ];
    for (bytes, expected_label, expected_score) in cases {
        let eco = build_fun_report(&derived_with_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert_eq!(
            eco.label, expected_label,
            "label mismatch for {bytes} bytes"
        );
        assert_eq!(
            eco.score, expected_score,
            "score mismatch for {bytes} bytes"
        );
    }
    Ok(())
}

// =========================================================================
// Grade labels form a known finite set
// =========================================================================

#[test]
fn all_grade_labels_are_in_known_set() -> anyhow::Result<()> {
    let samples = [
        0,
        1,
        1_000_000,
        5_000_000,
        30_000_000,
        100_000_000,
        500_000_000,
    ];
    let known = ["A", "B", "C", "D", "E"];
    for &bytes in &samples {
        let eco = build_fun_report(&derived_with_bytes(bytes))
            .eco_label
            .context("missing eco label")?;
        assert!(
            known.contains(&eco.label.as_str()),
            "unknown label '{}' for {bytes} bytes",
            eco.label
        );
    }
    Ok(())
}

// =========================================================================
// Property: notes field always matches expected format
// =========================================================================

mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        /// Notes always match the pattern "Size-based eco label (X MB)"
        /// where X is a number with at most 2 decimal places.
        #[test]
        fn notes_match_expected_format(bytes in 0usize..=(512 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_with_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            prop_assert!(eco.notes.starts_with("Size-based eco label ("));
            prop_assert!(eco.notes.ends_with(" MB)"));
        }

        /// Score is always one of the five known values.
        #[test]
        fn score_is_one_of_five_values(bytes in 0usize..=(512 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_with_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            let known_scores = [95.0, 80.0, 65.0, 45.0, 30.0];
            prop_assert!(
                known_scores.contains(&eco.score),
                "score {} not in known set",
                eco.score
            );
        }

        /// For each label there is exactly one associated score.
        #[test]
        fn label_score_bijection(bytes in 0usize..=(512 * 1024 * 1024)) {
            let eco = build_fun_report(&derived_with_bytes(bytes)).eco_label.ok_or_else(|| TestCaseError::fail("missing eco label"))?;
            let expected_score = match eco.label.as_str() {
                "A" => 95.0,
                "B" => 80.0,
                "C" => 65.0,
                "D" => 45.0,
                "E" => 30.0,
                other => panic!("unknown label: {other}"),
            };
            prop_assert_eq!(eco.score, expected_score);
        }
    }
}
