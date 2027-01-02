mod assets_deep_w76;
mod assets_depth_w57;
mod assets_depth_w61;
mod assets_enricher_w54;
mod bdd;
mod deep;
mod deep_coverage;
mod deep_w38;
mod deep_w66;
mod deep_w68;
mod properties;

#[test]
fn bounded_top_assets_match_full_sort_across_the_cutoff() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut files = Vec::new();
    let mut expected = Vec::new();
    for i in 0..83 {
        let path = format!("{i:02}.png");
        let size = (i * 17) % 7;
        std::fs::write(dir.path().join(&path), vec![0; size])?;
        files.push(std::path::PathBuf::from(&path));
        expected.push((size as u64, path));
    }
    expected.sort_by(|(a, pa), (b, pb)| b.cmp(a).then_with(|| pa.cmp(pb)));
    expected.truncate(10);
    for _ in 0..2 {
        let report = super::build_assets_report(dir.path(), &files)?;
        let top: Vec<_> = report
            .top_files
            .into_iter()
            .map(|row| (row.bytes, row.path))
            .collect();
        assert_eq!(top, expected);
        assert_eq!(report.total_files, files.len());
        files.reverse();
    }
    Ok(())
}

fn write_file(
    dir: &std::path::Path,
    rel: &str,
    content: &[u8],
) -> std::io::Result<std::path::PathBuf> {
    let full = dir.join(rel);
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(full, content)?;
    Ok(std::path::PathBuf::from(rel))
}

fn first_lockfile(
    report: &tokmd_analysis_types::DependencyReport,
) -> anyhow::Result<&tokmd_analysis_types::LockfileReport> {
    use anyhow::Context as _;
    report.lockfiles.first().context("expected a lockfile")
}
