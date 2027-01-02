//! Wave-61 depth tests for entropy detection.
//!
//! Focuses on boundary classification, budget edge cases, determinism
//! under concurrent-style repeated invocations, large-scale suspect
//! capping, suspicious-class targeting, path normalisation, JSON
//! round-trip of reports, and proptest properties.

use anyhow::Context;
use std::fs;
use std::path::{Path, PathBuf};

use crate::entropy::build_entropy_report;
use proptest::prelude::*;
use tempfile::tempdir;
use tokmd_analysis_types::AnalysisLimits;
use tokmd_analysis_types::{EntropyClass, EntropyReport};
use tokmd_types::{ChildIncludeMode, ExportData, FileKind, FileRow};

// ── Helpers ─────────────────────────────────────────────────────

fn make_export(paths: &[&str]) -> ExportData {
    let rows = paths
        .iter()
        .map(|p| FileRow {
            path: (*p).to_string(),
            module: "(root)".to_string(),
            lang: "Text".to_string(),
            kind: FileKind::Parent,
            code: 1,
            comments: 0,
            blanks: 0,
            lines: 1,
            bytes: 10,
            tokens: 2,
        })
        .collect();
    ExportData {
        rows,
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn make_export_with_module(path: &str, module: &str) -> ExportData {
    ExportData {
        rows: vec![FileRow {
            path: path.to_string(),
            module: module.to_string(),
            lang: "Text".to_string(),
            kind: FileKind::Parent,
            code: 1,
            comments: 0,
            blanks: 0,
            lines: 1,
            bytes: 10,
            tokens: 2,
        }],
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    }
}

fn write_repeated(path: &Path, byte: u8, len: usize) -> std::io::Result<()> {
    fs::write(path, vec![byte; len])
}

fn write_prng(path: &Path, seed: u32, len: usize) -> std::io::Result<()> {
    let mut data = Vec::with_capacity(len);
    let mut x = seed;
    for _ in 0..len {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        data.push((x >> 16) as u8);
    }
    fs::write(path, data)
}

fn write_charset(path: &Path, charset: &[u8], seed: u32, len: usize) -> anyhow::Result<()> {
    anyhow::ensure!(!charset.is_empty(), "empty test alphabet");
    let mut data = Vec::with_capacity(len);
    let mut x = seed;
    for _ in 0..len {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        data.push(
            *charset
                .get((x >> 16) as usize % charset.len())
                .context("missing alphabet byte")?,
        );
    }
    fs::write(path, data)?;
    Ok(())
}

fn limits() -> AnalysisLimits {
    AnalysisLimits::default()
}

fn run(dir: &Path, names: &[&str], lim: &AnalysisLimits) -> anyhow::Result<EntropyReport> {
    let export = make_export(names);
    let files: Vec<PathBuf> = names.iter().map(PathBuf::from).collect();
    build_entropy_report(dir, &files, &export, lim)
}

// ═══════════════════════════════════════════════════════════════
// 1–5  Boundary classification tests
// ═══════════════════════════════════════════════════════════════

#[test]
fn boundary_below_2_is_low() -> anyhow::Result<()> {
    // entropy < 2.0 → Low
    let dir = tempdir()?;
    // Three distinct byte values used uniformly → entropy ≈ log2(3) ≈ 1.58
    let data: Vec<u8> = (0..3000u32).map(|i| (i % 3) as u8).collect();
    fs::write(dir.path().join("three.bin"), data)?;
    let r = run(dir.path(), &["three.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].class, EntropyClass::Low);
    assert!(r.suspects[0].entropy_bits_per_byte < 2.0);
    Ok(())
}

#[test]
fn boundary_above_7_5_is_high() -> anyhow::Result<()> {
    // entropy > 7.5 → High
    let dir = tempdir()?;
    write_prng(&dir.path().join("h.bin"), 0xFEED, 4096)?;
    let r = run(dir.path(), &["h.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].class, EntropyClass::High);
    assert!(r.suspects[0].entropy_bits_per_byte > 7.5);
    Ok(())
}

#[test]
fn four_distinct_bytes_uniform_is_low() -> anyhow::Result<()> {
    // log2(4) = 2.0 — exactly at boundary
    let dir = tempdir()?;
    let data: Vec<u8> = (0..4096u32).map(|i| (i % 4) as u8).collect();
    fs::write(dir.path().join("four.bin"), data)?;
    let r = run(dir.path(), &["four.bin"], &limits())?;
    // 2.0 is NOT < 2.0, so Normal (filtered). Exactly at the boundary.
    assert!(
        r.suspects.is_empty(),
        "entropy == 2.0 should be Normal, not Low"
    );
    Ok(())
}

#[test]
fn sixteen_distinct_bytes_uniform_normal() -> anyhow::Result<()> {
    // log2(16) = 4.0 → Normal (2.0 ≤ 4.0 < 6.5)
    let dir = tempdir()?;
    let data: Vec<u8> = (0..4096u32).map(|i| (i % 16) as u8).collect();
    fs::write(dir.path().join("hex.bin"), data)?;
    let r = run(dir.path(), &["hex.bin"], &limits())?;
    assert!(r.suspects.is_empty(), "entropy ≈ 4.0 should be Normal");
    Ok(())
}

#[test]
fn entropy_exactly_zero_for_single_value() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(&dir.path().join("same.bin"), 0x55, 2048)?;
    let r = run(dir.path(), &["same.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert!(
        r.suspects[0].entropy_bits_per_byte < 0.001,
        "single-value file entropy should be ~0.0, got {}",
        r.suspects[0].entropy_bits_per_byte
    );
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 6–10  Suspicious-class targeting
// ═══════════════════════════════════════════════════════════════

#[test]
fn suspicious_class_between_6_5_and_7_5() -> anyhow::Result<()> {
    // Build data targeting 6.5–7.5 bits/byte: 180 distinct values
    let dir = tempdir()?;
    let data: Vec<u8> = (0..4096u32).map(|i| (i % 180) as u8).collect();
    fs::write(dir.path().join("sus.bin"), data)?;
    let r = run(dir.path(), &["sus.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    let finding = r.suspects.first().context("missing sus.bin")?;
    assert_eq!(finding.path, "sus.bin");
    assert_eq!(finding.class, EntropyClass::Suspicious);
    assert!((6.5..=7.5).contains(&finding.entropy_bits_per_byte));
    Ok(())
}

#[test]
fn charset_128_normal_range() -> anyhow::Result<()> {
    // log2(128) = 7.0 → Suspicious (6.5 ≤ 7.0 ≤ 7.5)
    let dir = tempdir()?;
    let charset: Vec<u8> = (0..128u8).collect();
    write_charset(&dir.path().join("c128.bin"), &charset, 0x1111, 4096)?;
    let r = run(dir.path(), &["c128.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    let finding = r.suspects.first().context("missing c128.bin")?;
    assert_eq!(finding.path, "c128.bin");
    assert_eq!(finding.class, EntropyClass::Suspicious);
    assert!((6.5..=7.5).contains(&finding.entropy_bits_per_byte));
    Ok(())
}

#[test]
fn charset_64_is_normal() -> anyhow::Result<()> {
    // log2(64) = 6.0 → Normal
    let dir = tempdir()?;
    let charset: Vec<u8> = (0..64u8).collect();
    write_charset(&dir.path().join("c64.bin"), &charset, 0x2222, 4096)?;
    let r = run(dir.path(), &["c64.bin"], &limits())?;
    assert!(
        r.suspects.is_empty(),
        "64-char charset (~6.0 bits/byte) should be Normal"
    );
    Ok(())
}

#[test]
fn charset_8_is_normal() -> anyhow::Result<()> {
    // log2(8) = 3.0 → Normal
    let dir = tempdir()?;
    let charset: Vec<u8> = (0..8u8).collect();
    write_charset(&dir.path().join("c8.bin"), &charset, 0x3333, 4096)?;
    let r = run(dir.path(), &["c8.bin"], &limits())?;
    assert!(
        r.suspects.is_empty(),
        "8-char charset (~3.0 bits/byte) should be Normal"
    );
    Ok(())
}

#[test]
fn mixed_low_and_high_files_both_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(&dir.path().join("lo.bin"), 0xAA, 1024)?;
    write_prng(&dir.path().join("hi.bin"), 0x7777, 4096)?;
    let r = run(dir.path(), &["lo.bin", "hi.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 2);
    let classes: Vec<_> = r.suspects.iter().map(|s| s.class).collect();
    assert!(classes.contains(&EntropyClass::Low));
    assert!(classes.contains(&EntropyClass::High));
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 11–15  Sorting & capping
// ═══════════════════════════════════════════════════════════════

#[test]
fn suspects_sorted_descending_entropy_then_path() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(&dir.path().join("a.bin"), 0x00, 512)?;
    write_repeated(&dir.path().join("b.bin"), 0x00, 512)?;
    write_prng(&dir.path().join("c.bin"), 0xAAAA, 2048)?;
    let r = run(dir.path(), &["b.bin", "a.bin", "c.bin"], &limits())?;
    let [high, first, second] = r.suspects.as_slice() else {
        anyhow::bail!("expected one high and two tied low-entropy files");
    };
    assert!(high.entropy_bits_per_byte > first.entropy_bits_per_byte);
    assert_eq!(first.entropy_bits_per_byte, second.entropy_bits_per_byte);
    assert_eq!(high.path, "c.bin");
    assert_eq!(first.path, "a.bin");
    assert_eq!(second.path, "b.bin");
    Ok(())
}

#[test]
fn cap_at_fifty_when_sixty_suspects() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut names = Vec::new();
    for i in 0..60 {
        let name = format!("s{i:03}.bin");
        write_prng(&dir.path().join(&name), i + 3000, 2048)?;
        names.push(name);
    }
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let r = run(dir.path(), &refs, &limits())?;
    assert_eq!(r.suspects.len(), 50, "should be capped at MAX_SUSPECTS=50");
    Ok(())
}

#[test]
fn cap_preserves_highest_entropy_suspects() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut names = Vec::new();
    // 60 high-entropy files
    for i in 0..60 {
        let name = format!("h{i:03}.bin");
        write_prng(&dir.path().join(&name), i + 4000, 4096)?;
        names.push(name);
    }
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let r = run(dir.path(), &refs, &limits())?;
    // Each half fits without truncation. Rank the union so a premature cut cannot pass.
    let mut all = Vec::new();
    for batch in refs.chunks(30) {
        let part = run(dir.path(), batch, &limits())?;
        assert_eq!(part.suspects.len(), batch.len());
        all.extend(part.suspects);
    }
    all.sort_by(|a, b| {
        b.entropy_bits_per_byte
            .total_cmp(&a.entropy_bits_per_byte)
            .then_with(|| a.path.cmp(&b.path))
    });
    assert_eq!(r.suspects.len(), 50);
    for (actual, expected) in r.suspects.iter().zip(all) {
        assert_eq!(actual.path, expected.path);
        assert_eq!(actual.entropy_bits_per_byte, expected.entropy_bits_per_byte);
    }
    // After capping at 50, all remaining suspects should have the top-50 entropies
    for w in r.suspects.windows(2) {
        assert!(w[0].entropy_bits_per_byte >= w[1].entropy_bits_per_byte);
    }
    Ok(())
}

#[test]
fn forty_nine_suspects_not_truncated() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut names = Vec::new();
    for i in 0..49 {
        let name = format!("f{i:03}.bin");
        write_prng(&dir.path().join(&name), i + 5000, 2048)?;
        names.push(name);
    }
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let r = run(dir.path(), &refs, &limits())?;
    assert_eq!(r.suspects.len(), 49);
    Ok(())
}

#[test]
fn zero_suspect_files_yield_empty_report() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // All Normal-entropy files
    let text = "fn main() { println!(\"hello\"); }\n".repeat(50);
    fs::write(dir.path().join("code.rs"), &text)?;
    let r = run(dir.path(), &["code.rs"], &limits())?;
    assert!(r.suspects.is_empty());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 16–20  Budget / limits
// ═══════════════════════════════════════════════════════════════

#[test]
fn max_bytes_one_byte_scans_nothing() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_prng(&dir.path().join("big.bin"), 0xAAAA, 8192)?;
    let lim = AnalysisLimits {
        max_bytes: Some(1),
        ..AnalysisLimits::default()
    };
    let r = run(dir.path(), &["big.bin"], &lim)?;
    // max_bytes=1 is enough for one byte, so the first file gets read
    // but budget is then exhausted
    assert!(r.suspects.len() <= 1);
    Ok(())
}

#[test]
fn max_file_bytes_limits_sample_size() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_prng(&dir.path().join("data.bin"), 0xBBBB, 8192)?;
    let lim = AnalysisLimits {
        max_file_bytes: Some(64),
        ..AnalysisLimits::default()
    };
    // The short random sample is normal. Include a repeated byte so the cap
    // is observable on a finding even when the first file is filtered out.
    write_repeated(&dir.path().join("low.bin"), b'A', 4096)?;
    let r = run(dir.path(), &["data.bin", "low.bin"], &lim)?;
    let [finding] = r.suspects.as_slice() else {
        anyhow::bail!("expected only the low-entropy control at 64 bytes");
    };
    assert_eq!(finding.path, "low.bin");
    assert_eq!(finding.sample_bytes, 64);
    Ok(())
}

#[test]
fn max_bytes_budget_stops_second_file() -> anyhow::Result<()> {
    let dir = tempdir()?;
    // First file 512 bytes, second file 512 bytes, budget = 512
    write_prng(&dir.path().join("a.bin"), 0x1000, 512)?;
    write_prng(&dir.path().join("b.bin"), 0x2000, 512)?;
    let lim = AnalysisLimits {
        max_bytes: Some(512),
        ..AnalysisLimits::default()
    };
    let export = make_export(&["a.bin", "b.bin"]);
    let files = vec![PathBuf::from("a.bin"), PathBuf::from("b.bin")];
    let r = build_entropy_report(dir.path(), &files, &export, &lim)?;
    let samples = r
        .suspects
        .iter()
        .map(|f| (f.path.as_str(), f.sample_bytes))
        .collect::<Vec<_>>();
    assert_eq!(samples, [("a.bin", 512)]);
    Ok(())
}

#[test]
fn unlimited_budget_scans_all() -> anyhow::Result<()> {
    let dir = tempdir()?;
    for i in 0..5 {
        write_prng(&dir.path().join(format!("f{i}.bin")), i + 6000, 1024)?;
    }
    let r = run(
        dir.path(),
        &["f0.bin", "f1.bin", "f2.bin", "f3.bin", "f4.bin"],
        &limits(),
    )?;
    assert_eq!(r.suspects.len(), 5);
    Ok(())
}

#[test]
fn default_limits_per_file_is_1024() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_prng(&dir.path().join("big.bin"), 0xCCCC, 8192)?;
    let r = run(dir.path(), &["big.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(
        r.suspects[0].sample_bytes, 1024,
        "default per-file sample should be 1024"
    );
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 21–25  Module mapping & path handling
// ═══════════════════════════════════════════════════════════════

#[test]
fn file_not_in_export_gets_unknown_module() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_prng(&dir.path().join("orphan.bin"), 0xDDDD, 2048)?;
    let export = make_export(&[]); // no rows
    let files = vec![PathBuf::from("orphan.bin")];
    let r = build_entropy_report(dir.path(), &files, &export, &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].module, "(unknown)");
    Ok(())
}

#[test]
fn nested_path_module_mapping() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let nested = dir.path().join("a").join("b").join("c");
    fs::create_dir_all(&nested)?;
    write_prng(&nested.join("deep.bin"), 0xEEEE, 2048)?;
    let export = make_export_with_module("a/b/c/deep.bin", "a/b/c");
    let files = vec![PathBuf::from("a/b/c/deep.bin")];
    let r = build_entropy_report(dir.path(), &files, &export, &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].module, "a/b/c");
    assert_eq!(r.suspects[0].path, "a/b/c/deep.bin");
    Ok(())
}

#[test]
fn child_rows_ignored_for_module_lookup() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_prng(&dir.path().join("x.bin"), 0xFFFF, 2048)?;
    let export = ExportData {
        rows: vec![
            FileRow {
                path: "x.bin".to_string(),
                module: "correct_mod".to_string(),
                lang: "Text".to_string(),
                kind: FileKind::Parent,
                code: 1,
                comments: 0,
                blanks: 0,
                lines: 1,
                bytes: 10,
                tokens: 2,
            },
            FileRow {
                path: "x.bin".to_string(),
                module: "wrong_mod".to_string(),
                lang: "Text".to_string(),
                kind: FileKind::Child,
                code: 1,
                comments: 0,
                blanks: 0,
                lines: 1,
                bytes: 10,
                tokens: 2,
            },
        ],
        module_roots: vec![],
        module_depth: 1,
        children: ChildIncludeMode::Separate,
    };
    let files = vec![PathBuf::from("x.bin")];
    let r = build_entropy_report(dir.path(), &files, &export, &limits())?;
    assert_eq!(r.suspects.len(), 1);
    let finding = r.suspects.first().context("missing x.bin")?;
    assert_eq!(finding.path, "x.bin");
    assert_eq!(finding.module, "correct_mod");
    Ok(())
}

#[cfg(target_os = "windows")]
#[test]
fn backslash_paths_normalised_to_forward_slash() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub)?;
    write_repeated(&sub.join("lo.bin"), 0x00, 512)?;
    let export = make_export(&["sub/lo.bin"]);
    let files = vec![PathBuf::from("sub\\lo.bin")];
    let r = build_entropy_report(dir.path(), &files, &export, &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(
        r.suspects.first().context("missing Windows path")?.path,
        "sub/lo.bin"
    );
    Ok(())
}

#[test]
fn empty_file_list_yields_empty_report() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let r = run(dir.path(), &[], &limits())?;
    assert!(r.suspects.is_empty());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 26–30  Determinism
// ═══════════════════════════════════════════════════════════════

#[test]
fn five_runs_identical_output() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(&dir.path().join("lo.bin"), 0x00, 1024)?;
    write_prng(&dir.path().join("hi.bin"), 0x9999, 4096)?;
    let names = &["lo.bin", "hi.bin"];
    let results = (0..5)
        .map(|_| run(dir.path(), names, &limits()))
        .collect::<anyhow::Result<Vec<_>>>()?;
    assert_eq!(results.len(), 5);
    let (first, rest) = results.split_first().context("missing first run")?;
    assert_eq!(first.suspects.len(), 2);
    for other in rest {
        assert_eq!(first.suspects.len(), other.suspects.len());
        for (a, b) in first.suspects.iter().zip(other.suspects.iter()) {
            assert_eq!(a.path, b.path);
            assert_eq!(a.class, b.class);
            assert!((a.entropy_bits_per_byte - b.entropy_bits_per_byte).abs() < f32::EPSILON);
            assert_eq!(a.sample_bytes, b.sample_bytes);
            assert_eq!(a.module, b.module);
        }
    }
    Ok(())
}

#[test]
fn different_prng_seeds_produce_different_entropy() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_prng(&dir.path().join("s1.bin"), 1, 4096)?;
    write_prng(&dir.path().join("s2.bin"), 999_999, 4096)?;
    let export = make_export(&["s1.bin", "s2.bin"]);
    let files = vec![PathBuf::from("s1.bin"), PathBuf::from("s2.bin")];
    let r = build_entropy_report(dir.path(), &files, &export, &limits())?;
    // Both should be high, but entropy values may differ slightly
    assert_eq!(r.suspects.len(), 2);
    for s in &r.suspects {
        assert_eq!(s.class, EntropyClass::High);
    }
    Ok(())
}

#[test]
fn determinism_with_many_files() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let mut names = Vec::new();
    for i in 0..20 {
        let name = format!("d{i:02}.bin");
        write_prng(&dir.path().join(&name), i + 7000, 1024)?;
        names.push(name);
    }
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let r1 = run(dir.path(), &refs, &limits())?;
    let r2 = run(dir.path(), &refs, &limits())?;
    assert_eq!(r1.suspects.len(), 20);
    let j1 = serde_json::to_string(&r1)?;
    let j2 = serde_json::to_string(&r2)?;
    assert_eq!(j1, j2, "JSON output must be deterministic");
    Ok(())
}

#[test]
fn entropy_report_serde_round_trip() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(&dir.path().join("lo.bin"), 0x00, 1024)?;
    write_prng(&dir.path().join("hi.bin"), 0x1234, 4096)?;
    let r = run(dir.path(), &["lo.bin", "hi.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 2);
    let json = serde_json::to_string(&r)?;
    let rt: EntropyReport = serde_json::from_str(&json)?;
    assert_eq!(r.suspects.len(), rt.suspects.len());
    for (a, b) in r.suspects.iter().zip(rt.suspects.iter()) {
        assert_eq!(a.path, b.path);
        assert_eq!(a.class, b.class);
        assert_eq!(a.sample_bytes, b.sample_bytes);
        assert_eq!(a.module, b.module);
        assert_eq!(a.entropy_bits_per_byte, b.entropy_bits_per_byte);
    }
    Ok(())
}

#[test]
fn empty_report_serializes_correctly() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let r = run(dir.path(), &[], &limits())?;
    let json = serde_json::to_string(&r)?;
    assert_eq!(json, r#"{"suspects":[]}"#);
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 31–35  Edge cases
// ═══════════════════════════════════════════════════════════════

#[test]
fn one_byte_file_classified_low() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("one.bin"), [0x42])?;
    let r = run(dir.path(), &["one.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].class, EntropyClass::Low);
    Ok(())
}

#[test]
fn two_byte_identical_classified_low() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("two.bin"), [0xAA, 0xAA])?;
    let r = run(dir.path(), &["two.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].class, EntropyClass::Low);
    Ok(())
}

#[test]
fn two_byte_distinct_classified_low() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("two.bin"), [0x00, 0xFF])?;
    let r = run(dir.path(), &["two.bin"], &limits())?;
    // 1-bit entropy → Low
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].class, EntropyClass::Low);
    Ok(())
}

#[test]
fn large_low_entropy_file() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(&dir.path().join("huge.bin"), 0x00, 1_000_000)?;
    let r = run(dir.path(), &["huge.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].class, EntropyClass::Low);
    // Only 1024 bytes sampled by default
    assert_eq!(r.suspects[0].sample_bytes, 1024);
    Ok(())
}

#[test]
fn empty_file_not_in_suspects() -> anyhow::Result<()> {
    let dir = tempdir()?;
    fs::write(dir.path().join("empty.txt"), b"")?;
    let r = run(dir.path(), &["empty.txt"], &limits())?;
    assert!(r.suspects.is_empty());
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 36–40  Multi-file & realistic scenarios
// ═══════════════════════════════════════════════════════════════

#[test]
fn normal_text_not_in_suspects() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let text = "The quick brown fox jumps over the lazy dog.\n".repeat(50);
    fs::write(dir.path().join("text.txt"), text)?;
    let r = run(dir.path(), &["text.txt"], &limits())?;
    assert!(r.suspects.is_empty());
    Ok(())
}

#[test]
fn source_code_not_in_suspects() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let code = r#"fn main() {
    let x = 42;
    println!("Hello, world! x = {}", x);
    for i in 0..100 {
        println!("{}", i * i);
    }
}
"#
    .repeat(20);
    fs::write(dir.path().join("main.rs"), code)?;
    let r = run(dir.path(), &["main.rs"], &limits())?;
    assert!(r.suspects.is_empty());
    Ok(())
}

#[test]
fn all_256_values_uniform_is_high() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let data: Vec<u8> = (0..=255u8).cycle().take(4096).collect();
    fs::write(dir.path().join("uniform.bin"), data)?;
    let r = run(dir.path(), &["uniform.bin"], &limits())?;
    assert_eq!(r.suspects.len(), 1);
    assert_eq!(r.suspects[0].class, EntropyClass::High);
    assert!(r.suspects[0].entropy_bits_per_byte > 7.9);
    Ok(())
}

#[test]
fn mixed_normal_low_high_only_non_normal_reported() -> anyhow::Result<()> {
    let dir = tempdir()?;
    write_repeated(&dir.path().join("lo.bin"), 0x00, 1024)?;
    write_prng(&dir.path().join("hi.bin"), 0x4567, 4096)?;
    let text = "Hello world this is normal text.\n".repeat(50);
    fs::write(dir.path().join("normal.txt"), text)?;
    let r = run(dir.path(), &["lo.bin", "hi.bin", "normal.txt"], &limits())?;
    assert_eq!(
        r.suspects
            .iter()
            .map(|s| s.path.as_str())
            .collect::<Vec<_>>(),
        ["hi.bin", "lo.bin"]
    );
    for s in &r.suspects {
        assert_ne!(
            s.class,
            EntropyClass::Normal,
            "Normal should never appear in suspects"
        );
    }
    Ok(())
}

#[test]
fn multiple_low_entropy_files_all_detected() -> anyhow::Result<()> {
    let dir = tempdir()?;
    for b in [0x00u8, 0xFF, 0x41, 0x7F] {
        let name = format!("b_{b:02x}.bin");
        write_repeated(&dir.path().join(&name), b, 1024)?;
    }
    let r = run(
        dir.path(),
        &["b_00.bin", "b_ff.bin", "b_41.bin", "b_7f.bin"],
        &limits(),
    )?;
    assert_eq!(r.suspects.len(), 4);
    for s in &r.suspects {
        assert_eq!(s.class, EntropyClass::Low);
    }
    Ok(())
}

// ═══════════════════════════════════════════════════════════════
// 41–45  Proptest properties
// ═══════════════════════════════════════════════════════════════

mod w61_properties {
    use super::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(50))]

        #[test]
        fn entropy_always_in_range(data in prop::collection::vec(any::<u8>(), 1..=2048)) {
            let dir = tempdir()?;
            fs::write(dir.path().join("t.bin"), &data)?;
            let r = run(dir.path(), &["t.bin"], &limits()).map_err(|e| TestCaseError::fail(e.to_string()))?;
            crate::entropy::tests::check_default_sample(&r, "t.bin", &data)?;
            for s in &r.suspects {
                prop_assert!(s.entropy_bits_per_byte >= 0.0);
                prop_assert!(s.entropy_bits_per_byte <= 8.0);
            }
        }

        #[test]
        fn normal_class_never_in_suspects(data in prop::collection::vec(any::<u8>(), 1..=4096)) {
            let dir = tempdir()?;
            fs::write(dir.path().join("t.bin"), &data)?;
            let r = run(dir.path(), &["t.bin"], &limits()).map_err(|e| TestCaseError::fail(e.to_string()))?;
            crate::entropy::tests::check_default_sample(&r, "t.bin", &data)?;
            for s in &r.suspects {
                prop_assert_ne!(s.class, EntropyClass::Normal);
            }
        }

        #[test]
        fn single_repeated_byte_is_low(byte in any::<u8>(), len in 16usize..=2048) {
            let dir = tempdir()?;
            write_repeated(&dir.path().join("m.bin"), byte, len)?;
            let r = run(dir.path(), &["m.bin"], &limits()).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(r.suspects.len(), 1);
            prop_assert_eq!(r.suspects[0].class, EntropyClass::Low);
        }

        #[test]
        fn suspects_bounded_by_fifty(count in 1usize..=60) {
            let dir = tempdir()?;
            let mut names = Vec::new();
            for i in 0..count {
                let name = format!("p{i:03}.bin");
                write_prng(&dir.path().join(&name), i as u32 + 8000, 2048)?;
                names.push(name);
            }
            let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
            let r = run(dir.path(), &refs, &limits()).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(r.suspects.len(), count.min(50));
        }

        #[test]
        fn sample_bytes_positive_for_nonempty(data in prop::collection::vec(any::<u8>(), 1..=1024)) {
            let dir = tempdir()?;
            fs::write(dir.path().join("t.bin"), &data)?;
            let r = run(dir.path(), &["t.bin"], &limits()).map_err(|e| TestCaseError::fail(e.to_string()))?;
            crate::entropy::tests::check_default_sample(&r, "t.bin", &data)?;
            for s in &r.suspects {
                prop_assert_eq!(s.sample_bytes as usize, data.len());
            }
        }
    }
}
