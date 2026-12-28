//! Winnowing fingerprint construction for near-duplicate detection.

use std::hash::{Hash, Hasher};
use std::io::{self, Read};

use rustc_hash::FxHasher;

/// Default k-gram size (number of tokens per shingle).
pub(super) const K: usize = 25;
/// Winnowing window size.
pub(super) const W: usize = 4;
/// Skip fingerprints appearing in more than this many files (common boilerplate).
pub(super) const MAX_POSTINGS: usize = 50;

/// Read a file and compute its Winnowing fingerprints.
pub(super) fn read_and_fingerprint(reader: &mut dyn Read) -> io::Result<Vec<u64>> {
    let mut content = String::new();
    reader.read_to_string(&mut content)?;
    if content.as_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "non-text source",
        ));
    }
    Ok(winnow(&content))
}

/// Tokenize text by splitting on non-alphanumeric/underscore boundaries.
#[inline]
pub(super) fn tokenize(text: &str) -> Vec<&str> {
    text.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .filter(|token| !token.is_empty())
        .collect()
}

/// Hash a k-gram (slice of tokens) using FxHash.
#[inline]
fn hash_kgram(tokens: &[&str]) -> u64 {
    let mut hasher = FxHasher::default();
    for t in tokens {
        t.hash(&mut hasher);
    }
    hasher.finish()
}

/// Apply the Winnowing algorithm to extract fingerprints from text.
#[inline]
pub(super) fn winnow(text: &str) -> Vec<u64> {
    let tokens = tokenize(text);
    let hashes: Vec<u64> = tokens.windows(K).map(hash_kgram).collect();

    if hashes.len() < W {
        return hashes;
    }

    let mut fingerprints = Vec::new();
    let mut prev_min_idx: Option<usize> = None;

    for (window_start, window) in hashes.windows(W).enumerate() {
        let mut min_val = u64::MAX;
        let mut min_idx = window_start;
        for (offset, &h) in window.iter().enumerate() {
            if h <= min_val {
                min_val = h;
                min_idx = window_start + offset;
            }
        }

        if prev_min_idx != Some(min_idx) {
            fingerprints.push(min_val);
            prev_min_idx = Some(min_idx);
        }
    }

    fingerprints
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Reverse;

    #[test]
    fn tokenize_splits_on_every_non_ascii_word_character() {
        for (text, expected) in [
            ("", vec![]),
            (" →é", vec![]),
            ("a", vec!["a"]),
            ("_a9", vec!["_a9"]),
            ("éa1é𝄞b_→", vec!["a1", "b_"]),
            ("..a\0b\nc", vec!["a", "b", "c"]),
        ] {
            assert_eq!(tokenize(text), expected, "{text:?}");
        }
    }

    #[test]
    fn winnow_keeps_the_rightmost_minimum_of_each_window() {
        // Tokens that repeat every W - 1 put the minimum at both ends of some
        // windows. Whatever its phase, taking the leftmost one changes the
        // number of fingerprints at K + W or K + W + 1 tokens.
        for modulus in [1, 2, W - 1, 7, 1000] {
            for count in [0, 1, K - 1, K, K + W - 2, K + W - 1, K + W, K + W + 1, 200] {
                let words: Vec<String> = (0..count)
                    .map(|i| format!("t{}", i * i % modulus))
                    .collect();
                let tokens: Vec<&str> = words.iter().map(String::as_str).collect();
                let hashes: Vec<(usize, u64)> =
                    tokens.windows(K).map(hash_kgram).enumerate().collect();
                let expected: Vec<u64> = if hashes.len() < W {
                    hashes.iter().map(|&(_, hash)| hash).collect()
                } else {
                    let mut minima: Vec<(usize, u64)> = hashes
                        .windows(W)
                        .filter_map(|window| {
                            window
                                .iter()
                                .copied()
                                .min_by_key(|&(index, hash)| (hash, Reverse(index)))
                        })
                        .collect();
                    minima.dedup_by_key(|&mut (index, _)| index);
                    minima.into_iter().map(|(_, hash)| hash).collect()
                };
                assert_eq!(
                    winnow(&words.join(" ")),
                    expected,
                    "{count} tokens modulo {modulus}"
                );
            }
        }
    }
}
