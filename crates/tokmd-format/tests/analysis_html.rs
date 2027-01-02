#[path = "analysis_html/bdd.rs"]
mod bdd;
#[path = "analysis_html/deep_v3.rs"]
mod deep_v3;
#[path = "analysis_html/deep_w66.rs"]
mod deep_w66;
#[path = "analysis_html/deep_w69.rs"]
mod deep_w69;
#[path = "analysis_html/edge_cases.rs"]
mod edge_cases;
#[path = "analysis_html/html_depth_w57.rs"]
mod html_depth_w57;
#[path = "analysis_html/html_depth_w62.rs"]
mod html_depth_w62;
#[path = "analysis_html/html_rendering_w55.rs"]
mod html_rendering_w55;
#[path = "analysis_html/property.rs"]
mod property;
#[path = "analysis_html/proptest_w56.rs"]
mod proptest_w56;
#[path = "analysis_html/snapshots.rs"]
mod snapshots;

/// The template starts its script with the entire assignment on one line.
/// A semicolon inside a JSON string belongs to the data.
fn report_json(html: &str) -> anyhow::Result<&str> {
    use anyhow::Context as _;
    let (_, rest) = html
        .split_once("<script>")
        .context("missing report script")?;
    let (script, _) = rest
        .split_once("</script>")
        .context("unterminated report script")?;
    let data = script
        .trim_start()
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("const REPORT_DATA = "))
        .and_then(|data| data.trim_end().strip_suffix(';'))
        .context("missing complete REPORT_DATA assignment")?
        .trim();
    let value: serde_json::Value =
        serde_json::from_str(data).context("invalid REPORT_DATA JSON")?;
    anyhow::ensure!(
        value.get("files").is_some_and(serde_json::Value::is_array),
        "expected REPORT_DATA files array"
    );
    Ok(data)
}

#[test]
fn report_json_requires_complete_data_and_a_files_array() -> anyhow::Result<()> {
    assert!(report_json(r#"const REPORT_DATA = {"files":[]};"#).is_err());
    for assignment in [
        "",
        "const REPORT_DATA = {bad};",
        r#"const REPORT_DATA = {"files":[]}"#,
        r#"// const REPORT_DATA = {"files":[]};"#,
        r#"const REPORT_DATA = {"files":{"0":{}}};"#,
        "const REPORT_DATA = {};",
    ] {
        let html = format!("<script>\n{assignment}\n</script>");
        assert!(
            report_json(&html).is_err(),
            "unexpectedly accepted {assignment:?}"
        );
    }
    let data = r#"{"files":[{"path":"a;b.rs"}]}"#;
    let html = format!("<script>\r\n    const REPORT_DATA = {data};\r\n</script>");
    assert_eq!(report_json(&html)?, data);
    Ok(())
}

/// Check the full grid between adjacent report sections, including its own close.
fn check_metrics(html: &str, expected: &[(&str, &str)]) -> anyhow::Result<()> {
    use anyhow::Context as _;
    let (_, grid) = html
        .split_once(r#"<div class="metrics-grid">"#)
        .context("missing metrics grid")?;
    let (grid, _) = grid
        .split_once(r#"<div class="section">"#)
        .context("missing section after metrics")?;
    let cards = grid
        .trim_end()
        .strip_suffix("</div>")
        .context("missing metrics grid close")?;
    let expected: String = expected.iter().map(|(label, value)| {
        format!(r#"<div class="metric-card"><span class="value">{value}</span><span class="label">{label}</span></div>"#)
    }).collect();
    anyhow::ensure!(cards.trim() == expected, "unexpected metric cards: {cards}");
    Ok(())
}

#[test]
fn metrics_require_the_rendered_grid_and_its_closing_tag() -> anyhow::Result<()> {
    let grid = r#"<div class="metrics-grid">"#;
    let next = r#"<div class="section">"#;
    for body in ["", ".metrics-grid {}", grid] {
        assert!(check_metrics(&format!("{body}{next}"), &[]).is_err());
    }
    let empty = format!("{grid}</div>{next}");
    check_metrics(&empty, &[])?;
    assert!(check_metrics(&empty, &[("Files", "1")]).is_err());
    Ok(())
}
