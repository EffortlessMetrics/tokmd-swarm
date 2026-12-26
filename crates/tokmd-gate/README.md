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
op = "<="
value = 500000
level = "error"
```

Supported operators: `>`, `>=`, `<`, `<=`, `==`, `!=`, `in`, `contains`, and `exists`.

Ordered comparisons keep JSON integers and signed decimal integer strings
exact through the `i128` range. An out-of-range integer string or nonfinite
number fails an ordered comparison even under negation. Missing JSON pointers
still follow `allow_missing`. Decimal points and exponents select `f64`
semantics. Equality between two strings is case sensitive. A wider integer
string can still equal a finite float if it spells the exact integer represented by that float. An adjacent
integer that rounds to the same float remains distinct. The same equality
rules apply to `in` and array `contains`. Ratchet percentages are separate.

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
