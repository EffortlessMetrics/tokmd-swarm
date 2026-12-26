//! Rule value comparison helpers for gate policy evaluation.

use serde_json::Value;
use std::cmp::Ordering;

#[derive(Clone, Copy)]
enum Numeric {
    Integer(i128),
    Float(f64),
}

fn numeric(value: &Value) -> Option<Numeric> {
    // JSON stores integers as i64 or u64. Keep both domains, and signed
    // integer strings, exact instead of rounding adjacent values above 2^53.
    if let Some(i) = value.as_i64() {
        return Some(Numeric::Integer(i.into()));
    }
    if let Some(u) = value.as_u64() {
        return Some(Numeric::Integer(u.into()));
    }
    let float = match value.as_str() {
        Some(s) if !s.contains(['.', 'e', 'E']) => return s.parse().ok().map(Numeric::Integer),
        Some(s) => s.parse::<f64>().ok()?,
        None => value.as_f64()?,
    };
    float.is_finite().then_some(Numeric::Float(float))
}

fn integer_float_order(integer: i128, float: f64) -> Ordering {
    // Both powers of two are exact. Guard the saturating cast at +2^127
    // and below -2^127 before comparing the signed fractional remainder.
    if float >= -(i128::MIN as f64) {
        return Ordering::Less;
    }
    if float < i128::MIN as f64 {
        return Ordering::Greater;
    }
    integer.cmp(&(float as i128)).then_with(|| {
        if float.fract() > 0.0 {
            Ordering::Less
        } else if float.fract() < 0.0 {
            Ordering::Greater
        } else {
            Ordering::Equal
        }
    })
}

impl Numeric {
    fn order(self, other: Self) -> Ordering {
        use Numeric::*;
        match (self, other) {
            (Integer(a), Integer(b)) => a.cmp(&b),
            (Integer(i), Float(f)) => integer_float_order(i, f),
            (Float(f), Integer(i)) => integer_float_order(i, f).reverse(),
            (Float(a), Float(b)) if a == b => Ordering::Equal, // includes -0.0 and 0.0
            (Float(a), Float(b)) => a.total_cmp(&b),
        }
    }

    fn equal(self, other: Self) -> bool {
        use Numeric::*;
        match (self, other) {
            (Float(a), Float(b)) => (a - b).abs() < f64::EPSILON,
            // A finite float with a fraction is below 2^52 in magnitude.
            // An integer within EPSILON can always be represented exactly.
            (Integer(i), Float(f)) | (Float(f), Integer(i)) if f.fract() != 0.0 => {
                ((i as f64) - f).abs() < f64::EPSILON
            }
            _ => self.order(other).is_eq(),
        }
    }
}

/// Compare two values numerically.
pub(super) fn compare_numeric<F>(
    actual: &Value,
    expected: Option<&Value>,
    cmp: F,
) -> Result<bool, &'static str>
where
    F: Fn(Ordering) -> bool,
{
    let actual_num = numeric(actual).ok_or("actual value is not numeric")?;
    let expected_num = expected
        .and_then(numeric)
        .ok_or("expected value is missing or not numeric")?;
    Ok(cmp(actual_num.order(expected_num)))
}

// Ordered rules reject integer text outside i128. A mixed equality
// comparison can still match a finite float exactly. At this magnitude
// every representable float is integral. Fixed precision prints its full
// integer (at most 309 digits), without rounding the supplied text.
fn matches_wide_integer(value: &Value, float: f64) -> bool {
    let Some(text) = value.as_str() else {
        return false;
    };
    if float.abs() < -(i128::MIN as f64) {
        return false;
    }
    let digits = if float.is_sign_negative() {
        let Some(rest) = text.strip_prefix('-') else {
            return false;
        };
        rest
    } else {
        text.strip_prefix('+').unwrap_or(text)
    };
    digits.trim_start_matches('0') == format!("{:.0}", float.abs())
}

/// Compare two values for equality.
pub(super) fn compare_equal(
    actual: &Value,
    expected: Option<&Value>,
) -> Result<bool, &'static str> {
    let expected = expected.ok_or("expected value is missing")?;

    // For strings, compare case-sensitively before numeric coercion to avoid
    // treating special strings like "inf" and "nan" as numbers.
    if let (Some(a), Some(b)) = (actual.as_str(), expected.as_str()) {
        return Ok(a == b);
    }

    Ok(match (numeric(actual), numeric(expected)) {
        (Some(a), Some(b)) => a.equal(b),
        (None, Some(Numeric::Float(f))) => matches_wide_integer(actual, f),
        (Some(Numeric::Float(f)), None) => matches_wide_integer(expected, f),
        _ => actual == expected,
    })
}

/// Check if actual value is in a list of expected values.
pub(super) fn compare_in(
    actual: &Value,
    expected: Option<&Vec<Value>>,
) -> Result<bool, &'static str> {
    let list = expected.ok_or("expected values list is missing")?;

    for item in list {
        if compare_equal(actual, Some(item)).unwrap_or(false) {
            return Ok(true);
        }
    }

    Ok(false)
}

/// Check if actual contains expected.
pub(super) fn compare_contains(
    actual: &Value,
    expected: Option<&Value>,
) -> Result<bool, &'static str> {
    let expected = expected.ok_or("expected value is missing")?;

    match actual {
        Value::String(s) => {
            let needle = expected
                .as_str()
                .ok_or("expected value must be a string for string contains checks")?;
            Ok(s.contains(needle))
        }
        Value::Array(arr) => {
            for item in arr {
                if compare_equal(item, Some(expected)).unwrap_or(false) {
                    return Ok(true);
                }
            }
            Ok(false)
        }
        _ => Err("contains is only valid for string or array actual values"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // ── compare_numeric ────────────────────────────────────────────────
    #[test]
    fn compare_numeric_gt_true_when_actual_exceeds_expected() {
        let result = compare_numeric(&json!(10), Some(&json!(5)), Ordering::is_gt);
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn compare_numeric_gt_false_when_actual_equals_expected() {
        let result = compare_numeric(&json!(5), Some(&json!(5)), Ordering::is_gt);
        assert_eq!(result, Ok(false));
    }

    #[test]
    fn compare_numeric_gte_true_at_boundary() {
        let result = compare_numeric(&json!(5), Some(&json!(5)), Ordering::is_ge);
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn compare_numeric_lt_true_when_actual_below_expected() {
        let result = compare_numeric(&json!(3), Some(&json!(5)), Ordering::is_lt);
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn compare_numeric_lte_true_at_boundary() {
        let result = compare_numeric(&json!(5), Some(&json!(5)), Ordering::is_le);
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn compare_numeric_coerces_numeric_strings() {
        let result = compare_numeric(&json!("12.5"), Some(&json!(10)), Ordering::is_gt);
        assert_eq!(result, Ok(true));
    }

    #[test]
    fn compare_numeric_errors_when_actual_not_numeric() {
        let result = compare_numeric(&json!("abc"), Some(&json!(1)), Ordering::is_gt);
        assert_eq!(result, Err("actual value is not numeric"));
    }

    #[test]
    fn compare_numeric_errors_when_expected_missing() {
        let result = compare_numeric(&json!(1), None, Ordering::is_gt);
        assert_eq!(result, Err("expected value is missing or not numeric"));
    }

    #[test]
    fn compare_numeric_errors_when_expected_not_numeric() {
        let result = compare_numeric(&json!(1), Some(&json!(true)), Ordering::is_gt);
        assert_eq!(result, Err("expected value is missing or not numeric"));
    }

    #[test]
    fn compare_numeric_nan_string_errors_in_both_positions() {
        let nan = json!("NaN");
        for op in [Ordering::is_gt, Ordering::is_lt, Ordering::is_eq] {
            assert_eq!(
                compare_numeric(&nan, Some(&json!(1)), op),
                Err("actual value is not numeric")
            );
            assert_eq!(
                compare_numeric(&json!(1), Some(&nan), op),
                Err("expected value is missing or not numeric")
            );
        }
    }

    #[test]
    fn mixed_numbers_preserve_fractions_signed_zero_and_exact_limits() {
        for (a, b) in [
            (json!(0), json!(-0.0)),
            (json!(-0.0), json!(0.0)),
            (json!(i128::MIN.to_string()), json!(i128::MIN as f64)),
            (json!(0), json!(f64::EPSILON / 2.0)),
        ] {
            assert_eq!(compare_equal(&a, Some(&b)), Ok(true));
            assert_eq!(compare_equal(&b, Some(&a)), Ok(true));
        }
        assert_eq!(
            compare_numeric(&json!(-0.0), Some(&json!(0.0)), Ordering::is_lt),
            Ok(false)
        );
        assert_eq!(
            compare_numeric(
                &json!(i128::MAX.to_string()),
                Some(&json!(-(i128::MIN as f64))),
                Ordering::is_lt
            ),
            Ok(true)
        );
        assert_eq!(
            compare_equal(&json!(0), Some(&json!(f64::EPSILON))),
            Ok(false)
        );
    }

    #[test]
    fn wide_integer_text_matches_only_the_exact_float_in_both_directions() {
        let pos = json!(2.0_f64.powi(127));
        let exact = "170141183460469231731687303715884105728";
        let adjacent = "170141183460469231731687303715884105729";
        let negative = json!(-2.0_f64.powi(128));
        let signed = "-340282366920938463463374607431768211456";
        for (text, number, matches) in [
            (exact, &pos, true),
            ("+000170141183460469231731687303715884105728", &pos, true),
            (adjacent, &pos, false),
            ("-170141183460469231731687303715884105728", &pos, false),
            ("170141183460469231731687303715884105728x", &pos, false),
            ("++170141183460469231731687303715884105728", &pos, false),
            (signed, &negative, true),
            (
                "-000340282366920938463463374607431768211456",
                &negative,
                true,
            ),
            ("-340282366920938463463374607431768211455", &negative, false),
            ("340282366920938463463374607431768211456", &negative, false),
        ] {
            let value = json!(text);
            for (left, right) in [(&value, number), (number, &value)] {
                assert_eq!(compare_equal(left, Some(right)), Ok(matches));
                assert_eq!(compare_in(left, Some(&vec![right.clone()])), Ok(matches));
                assert_eq!(compare_contains(&json!([left]), Some(right)), Ok(matches));
            }
        }
        assert_eq!(
            compare_equal(&json!(exact), Some(&json!(format!("+{exact}")))),
            Ok(false)
        );
        assert_eq!(
            compare_numeric(&json!(exact), Some(&pos), Ordering::is_le),
            Err("actual value is not numeric")
        );
    }

    // ── compare_equal ──────────────────────────────────────────────────
    #[test]
    fn compare_equal_strings_match_case_sensitively() {
        assert_eq!(compare_equal(&json!("Foo"), Some(&json!("Foo"))), Ok(true));
        assert_eq!(compare_equal(&json!("Foo"), Some(&json!("foo"))), Ok(false));
    }

    #[test]
    fn compare_equal_special_numeric_strings_compared_as_strings() {
        // "inf" and "nan" must not be coerced to f64 when both sides are strings.
        assert_eq!(compare_equal(&json!("inf"), Some(&json!("inf"))), Ok(true));
        assert_eq!(compare_equal(&json!("nan"), Some(&json!("nan"))), Ok(true));
        assert_eq!(compare_equal(&json!("inf"), Some(&json!("INF"))), Ok(false));
    }

    #[test]
    fn compare_equal_numeric_int_float_mismatch_is_equal() {
        assert_eq!(compare_equal(&json!(42), Some(&json!(42.0))), Ok(true));
    }

    #[test]
    fn compare_equal_numeric_strings_coerce() {
        // Mixed: one side string, one side number — falls through to numeric.
        assert_eq!(compare_equal(&json!("42"), Some(&json!(42))), Ok(true));
    }

    #[test]
    fn compare_equal_epsilon_boundary_is_strict() {
        let a = 1.0_f64;
        let b = a + f64::EPSILON;
        assert_eq!(
            compare_equal(&json!(a), Some(&json!(b))),
            Ok(false),
            "difference of exactly EPSILON must not be treated as equal"
        );
    }

    #[test]
    fn compare_equal_falls_back_to_json_equality_for_arrays() {
        assert_eq!(
            compare_equal(&json!([1, 2, 3]), Some(&json!([1, 2, 3]))),
            Ok(true)
        );
        assert_eq!(
            compare_equal(&json!([1, 2, 3]), Some(&json!([3, 2, 1]))),
            Ok(false)
        );
    }

    #[test]
    fn compare_equal_falls_back_to_json_equality_for_objects() {
        assert_eq!(
            compare_equal(&json!({"a": 1}), Some(&json!({"a": 1}))),
            Ok(true)
        );
        assert_eq!(
            compare_equal(&json!({"a": 1}), Some(&json!({"a": 2}))),
            Ok(false)
        );
    }

    #[test]
    fn compare_equal_booleans_match_via_json_equality() {
        assert_eq!(compare_equal(&json!(true), Some(&json!(true))), Ok(true));
        assert_eq!(compare_equal(&json!(true), Some(&json!(false))), Ok(false));
    }

    #[test]
    fn compare_equal_null_matches_null() {
        assert_eq!(compare_equal(&json!(null), Some(&json!(null))), Ok(true));
    }

    #[test]
    fn compare_equal_type_mismatch_returns_false_not_error() {
        // string vs object — falls through to JSON equality which is false.
        assert_eq!(
            compare_equal(&json!("foo"), Some(&json!({"foo": 1}))),
            Ok(false)
        );
    }

    #[test]
    fn compare_equal_errors_when_expected_missing() {
        assert_eq!(
            compare_equal(&json!(1), None),
            Err("expected value is missing")
        );
    }

    // ── compare_in ─────────────────────────────────────────────────────
    #[test]
    fn compare_in_finds_string_member() {
        let list = vec![json!("MIT"), json!("Apache-2.0")];
        assert_eq!(compare_in(&json!("MIT"), Some(&list)), Ok(true));
    }

    #[test]
    fn compare_in_returns_false_for_non_member() {
        let list = vec![json!("MIT"), json!("Apache-2.0")];
        assert_eq!(compare_in(&json!("GPL"), Some(&list)), Ok(false));
    }

    #[test]
    fn compare_in_empty_list_is_never_member() {
        let list: Vec<Value> = vec![];
        assert_eq!(compare_in(&json!("anything"), Some(&list)), Ok(false));
    }

    #[test]
    fn compare_in_errors_when_list_missing() {
        assert_eq!(
            compare_in(&json!("MIT"), None),
            Err("expected values list is missing")
        );
    }

    #[test]
    fn compare_in_finds_numeric_member_with_coercion() {
        let list = vec![json!(1), json!(2), json!(3)];
        // int vs float should coerce.
        assert_eq!(compare_in(&json!(2.0), Some(&list)), Ok(true));
    }

    #[test]
    fn compare_in_skips_uncomparable_items_without_error() {
        // The unwrap_or(false) inside compare_in must swallow errors mid-iteration.
        // Construct a list where an early item would error against actual but a
        // later one matches via JSON equality.
        let list = vec![json!({"unexpected": "object"}), json!("target")];
        assert_eq!(compare_in(&json!("target"), Some(&list)), Ok(true));
    }

    // ── compare_contains ───────────────────────────────────────────────
    #[test]
    fn compare_contains_substring_in_string() {
        assert_eq!(
            compare_contains(&json!("hello world"), Some(&json!("world"))),
            Ok(true)
        );
    }

    #[test]
    fn compare_contains_string_misses() {
        assert_eq!(
            compare_contains(&json!("hello world"), Some(&json!("nope"))),
            Ok(false)
        );
    }

    #[test]
    fn compare_contains_empty_substring_matches_any_string() {
        // String::contains("") is always true.
        assert_eq!(compare_contains(&json!("abc"), Some(&json!(""))), Ok(true));
    }

    #[test]
    fn compare_contains_array_member_match() {
        let arr = json!(["a", "b", "c"]);
        assert_eq!(compare_contains(&arr, Some(&json!("b"))), Ok(true));
    }

    #[test]
    fn compare_contains_array_member_miss() {
        let arr = json!(["a", "b", "c"]);
        assert_eq!(compare_contains(&arr, Some(&json!("z"))), Ok(false));
    }

    #[test]
    fn compare_contains_string_actual_with_non_string_needle_errors() {
        let result = compare_contains(&json!("abc"), Some(&json!(1)));
        assert_eq!(
            result,
            Err("expected value must be a string for string contains checks")
        );
    }

    #[test]
    fn compare_contains_errors_for_non_string_non_array_actual() {
        let result = compare_contains(&json!(42), Some(&json!(1)));
        assert_eq!(
            result,
            Err("contains is only valid for string or array actual values")
        );
    }

    #[test]
    fn compare_contains_errors_when_expected_missing() {
        assert_eq!(
            compare_contains(&json!("abc"), None),
            Err("expected value is missing")
        );
    }

    #[test]
    fn compare_contains_array_with_mixed_types_uses_compare_equal() {
        // Verify integer/float coercion inside array contains.
        let arr = json!([1, 2, 3]);
        assert_eq!(compare_contains(&arr, Some(&json!(2.0))), Ok(true));
    }
}
