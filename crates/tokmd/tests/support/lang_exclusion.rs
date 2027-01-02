// These fixture comparisons require a visible row for every parent language.
//! Compare complete lang receipts on the same fixture before and after exclusion.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::collections::BTreeMap;

fn rows(receipt: &Value) -> Result<BTreeMap<&str, &Value>> {
    ensure!(
        receipt.get("mode").and_then(Value::as_str) == Some("lang"),
        "expected lang receipt"
    );
    let rows = receipt
        .get("rows")
        .and_then(Value::as_array)
        .context("missing language rows")?;
    let mut by_language = BTreeMap::new();
    for row in rows {
        let lang = row
            .get("lang")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .context("missing lang")?;
        ensure!(
            by_language.insert(lang, row).is_none(),
            "duplicate {lang} row"
        );
    }
    ensure!(
        !by_language.is_empty(),
        "expected a nonempty language fixture"
    );
    for field in ["code", "files"] {
        let total = receipt
            .get("total")
            .and_then(|total| total.get(field))
            .and_then(Value::as_u64)
            .with_context(|| format!("missing total.{field}"))?;
        let mut sum = 0_u64;
        for (lang, row) in &by_language {
            let count = row
                .get(field)
                .and_then(Value::as_u64)
                .with_context(|| format!("missing {field} for {lang}"))?;
            sum = sum.checked_add(count).context("row sum overflow")?;
        }
        ensure!(total == sum, "total.{field} is {total}, expected {sum}");
    }
    Ok(by_language)
}

pub(super) fn check(before: &Value, after: &Value, excluded: &str) -> Result<()> {
    let mut expected = rows(before)?;
    let removed = expected
        .remove(excluded)
        .with_context(|| format!("fixture did not contain {excluded}"))?;
    for field in ["code", "files"] {
        ensure!(
            removed
                .get(field)
                .and_then(Value::as_u64)
                .is_some_and(|n| n > 0),
            "expected a positive {field} contribution from {excluded}"
        );
    }
    let actual = rows(after)?;
    ensure!(
        actual == expected,
        "excluding {excluded} changed the wrong rows. Expected {expected:?}, got {actual:?}"
    );
    Ok(())
}
