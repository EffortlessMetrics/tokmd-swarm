//! Boundary cases for the content readers, byte classification and tag counters.

use crate::content::io::{
    count_tags, entropy_bits_per_byte, hash_bytes, hash_file, is_text_like, read_head,
    read_head_tail, read_lines, read_text_capped,
};
use anyhow::Result;
use std::io::Write;
use tempfile::NamedTempFile;

#[test]
fn entropy_empty_slice_returns_zero() {
    assert_eq!(entropy_bits_per_byte(&[]), 0.0);
}

#[test]
fn entropy_single_byte_returns_zero() {
    assert_eq!(entropy_bits_per_byte(&[42]), 0.0);
}

#[test]
fn entropy_uniform_bytes_returns_zero() {
    let data = vec![0xAA; 1024];
    assert_eq!(entropy_bits_per_byte(&data), 0.0);
}

#[test]
fn entropy_two_values_equal_distribution_near_one_bit() {
    let mut data = vec![0u8; 1000];
    for item in data.iter_mut().take(500) {
        *item = 1;
    }
    let e = entropy_bits_per_byte(&data);
    assert!((e - 1.0).abs() < 0.01, "expected ~1.0, got {e}");
}

#[test]
fn entropy_all_256_values_near_eight_bits() {
    let data: Vec<u8> = (0..=255).collect();
    let e = entropy_bits_per_byte(&data);
    assert!((e - 8.0).abs() < 0.01, "expected ~8.0, got {e}");
}

#[test]
fn entropy_bounded_between_zero_and_eight() {
    let data = b"Hello, world! This is a test of entropy calculation.";
    let e = entropy_bits_per_byte(data);
    assert!((0.0..=8.0).contains(&e), "entropy out of range: {e}");
}

#[test]
fn count_tags_empty_text_returns_zeros() {
    let result = count_tags("", &["TODO", "FIXME"]);
    assert_eq!(result.len(), 2);
    for (_, count) in &result {
        assert_eq!(*count, 0);
    }
}

#[test]
fn count_tags_case_insensitive() {
    let text = "todo: fix this\nTODO: and this\nToDo: also this";
    let result = count_tags(text, &["TODO"]);
    assert_eq!(result, [("TODO".to_owned(), 3)]);
}

#[test]
fn count_tags_multiple_tags() {
    let text = "TODO: fix this\nFIXME: broken\nHACK: workaround\nTODO: another";
    let result = count_tags(text, &["TODO", "FIXME", "HACK"]);
    assert_eq!(
        result,
        [
            ("TODO".to_owned(), 2),
            ("FIXME".to_owned(), 1),
            ("HACK".to_owned(), 1)
        ]
    );
}

#[test]
fn count_tags_no_matches() {
    let text = "fn main() { println!(\"hello\"); }";
    let result = count_tags(text, &["TODO", "FIXME"]);
    assert!(result.iter().all(|(_, c)| *c == 0));
}

#[test]
fn count_tags_empty_tag_list() {
    let result = count_tags("TODO: something", &[]);
    assert!(result.is_empty());
}

#[test]
fn is_text_like_empty_is_text() {
    assert!(is_text_like(&[]), "empty content should be text-like");
}

#[test]
fn is_text_like_valid_utf8_is_text() {
    assert!(is_text_like(b"Hello, world!"));
}

#[test]
fn is_text_like_null_bytes_is_binary() {
    let data = b"Hello\x00World";
    assert!(
        !is_text_like(data),
        "null bytes should be detected as binary"
    );
}

#[test]
fn is_text_like_pure_ascii_is_text() {
    let data: Vec<u8> = (32..127).collect();
    assert!(is_text_like(&data));
}

#[test]
fn read_head_empty_file() -> Result<()> {
    let f = NamedTempFile::new()?;
    let data = read_head(f.path(), 1024)?;
    assert!(data.is_empty());
    Ok(())
}

#[test]
fn read_head_caps_at_max_bytes() -> Result<()> {
    let mut f = NamedTempFile::new()?;
    f.write_all(&[b'A'; 1000])?;
    f.flush()?;
    let data = read_head(f.path(), 100)?;
    assert_eq!(data, [b'A'; 100]);
    Ok(())
}

#[test]
fn read_head_nonexistent_path_returns_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let result = read_head(&dir.path().join("absent"), 1024);
    assert!(result.is_err());
    Ok(())
}

#[test]
fn read_head_tail_empty_file() -> Result<()> {
    let f = NamedTempFile::new()?;
    let data = read_head_tail(f.path(), 1024)?;
    assert!(data.is_empty());
    Ok(())
}

#[test]
fn read_head_tail_small_file_returns_all() -> Result<()> {
    let mut f = NamedTempFile::new()?;
    f.write_all(b"short")?;
    f.flush()?;
    let data = read_head_tail(f.path(), 1024)?;
    assert_eq!(data, b"short");
    Ok(())
}

#[test]
fn read_lines_empty_file() -> Result<()> {
    let f = NamedTempFile::new()?;
    let lines = read_lines(f.path(), 100, 4096)?;
    assert!(lines.is_empty());
    Ok(())
}

#[test]
fn read_lines_respects_max_lines() -> Result<()> {
    let mut f = NamedTempFile::new()?;
    for i in 0..20 {
        writeln!(f, "line {i}")?;
    }
    f.flush()?;
    let lines = read_lines(f.path(), 5, 4096)?;
    assert_eq!(lines, ["line 0", "line 1", "line 2", "line 3", "line 4"]);
    Ok(())
}

#[test]
fn read_text_capped_empty_file() -> Result<()> {
    let f = NamedTempFile::new()?;
    let text = read_text_capped(f.path(), 4096)?;
    assert!(text.is_empty());
    Ok(())
}

#[test]
fn hash_bytes_deterministic() {
    let h1 = hash_bytes(b"hello");
    let h2 = hash_bytes(b"hello");
    assert_eq!(h1, h2);
    assert_eq!(h1, blake3::hash(b"hello").to_hex().as_str());
}

#[test]
fn hash_bytes_different_content_different_hash() {
    let h1 = hash_bytes(b"hello");
    let h2 = hash_bytes(b"world");
    assert_ne!(h1, h2);
}

#[test]
fn hash_bytes_empty_input() {
    let h = hash_bytes(b"");
    assert_eq!(h, blake3::hash(b"").to_hex().as_str());
}

#[test]
fn hash_file_nonexistent_returns_error() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let result = hash_file(&dir.path().join("absent"), 4096);
    assert!(result.is_err());
    Ok(())
}

#[test]
fn hash_file_empty_file() -> Result<()> {
    let f = NamedTempFile::new()?;
    let h = hash_file(f.path(), 4096)?;
    assert_eq!(h, hash_bytes(b""));
    Ok(())
}
