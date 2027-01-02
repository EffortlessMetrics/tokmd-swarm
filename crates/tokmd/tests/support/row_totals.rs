// Summing file counts assumes one visible, collapsed language per parent.
//! Require a sum of actual numeric fields, including explicit zeroes.
use anyhow::{Context, Result};
use serde_json::Value;

pub(super) fn check_total(json: &Value, field: &str) -> Result<()> {
    let rows = json
        .get("rows")
        .and_then(Value::as_array)
        .context("missing rows")?;
    assert!(!rows.is_empty(), "fixture should produce rows");
    let mut sum = 0_u64;
    for row in rows {
        let count = row
            .get(field)
            .and_then(Value::as_u64)
            .with_context(|| format!("missing {field} in {row}"))?;
        sum = sum.checked_add(count).context("row sum overflow")?;
    }
    let total = json
        .get("total")
        .and_then(|total| total.get(field))
        .and_then(Value::as_u64)
        .with_context(|| format!("missing total.{field}"))?;
    assert_eq!(sum, total, "total.{field} must equal sum of row values");
    Ok(())
}
