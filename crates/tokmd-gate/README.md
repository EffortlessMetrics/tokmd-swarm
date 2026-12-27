# tokmd-gate

Evaluate JSON Pointer policies against tokmd receipts.

## Problem

CI needs explicit pass/fail rules over structured receipts, not ad hoc scripts.

## What it gives you

- `PolicyConfig`, `PolicyRule`, `RuleOperator`, `RuleLevel`
- `evaluate_policy` for receipt checks
- `evaluate_ratchet_policy` for trend gates
- `resolve_pointer` for JSON Pointer lookup

## Quick use / integration notes

```toml
[[rules]]
name = "max_tokens"
pointer = "/derived/totals/tokens"
op = "lte"
value = 500000
level = "error"
```

Supported operators: `gt`, `gte`, `lt`, `lte`, `eq`, `ne`, `in`, `contains`, and `exists`.

Ordered comparisons preserve JSON integers from `i64::MIN` through
`u64::MAX`. The receipt parser can round larger magnitudes to `f64` before
a rule sees them. For exact ordering outside those bounds, use decimal
integer strings that fit in `i128`. For example, write
`"18446744073709551617"` in a JSON receipt. Decimal points and exponents
use `f64` semantics.

An integer string outside `i128` or a nonfinite number fails an ordered
comparison even under negation. Missing pointers still follow `allow_missing`.
Two strings compare for equality case sensitively. A wider integer string can
equal a finite float if it spells the exact integer represented by that float.
An adjacent integer that rounds to the same float remains distinct. The same
equality rules apply to `in` and array `contains`.

Ratchet rules use `f64` for both `max_value` and `max_increase_pct`. Integers
above 2^53 can round. A `"NaN"` string in the receipt passes `max_value`, and
also passes `max_increase_pct` when the baseline is a nonzero number.
A rule without `max_increase_pct` does not compare against the baseline.

## Example

```rust
use serde_json::json;
use tokmd_gate::{evaluate_policy, PolicyConfig};

let receipt = json!({
    "derived": {
        "totals": {
            "tokens": 42_000
        }
    }
});

let policy = PolicyConfig::from_toml(r#"
[[rules]]
name = "max_tokens"
pointer = "/derived/totals/tokens"
op = "lte"
value = 500000
level = "error"
"#)?;

let result = evaluate_policy(&receipt, &policy);
assert!(result.passed);
```

## Go deeper

### How-to

- `../../docs/reference-cli.md`

### Reference

- `src/lib.rs`

### Explanation

- `../../docs/explanation.md`
