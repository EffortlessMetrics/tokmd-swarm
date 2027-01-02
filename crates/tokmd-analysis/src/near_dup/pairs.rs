//! Pair scoring for near-duplicate detection.

use std::collections::BTreeMap;

use tokmd_analysis_types::NearDupPairRow;
use tokmd_types::FileRow;

use super::fingerprint::MAX_POSTINGS;

pub(super) struct PairingResult {
    pub(super) pairs: Vec<NearDupPairRow>,
    pub(super) pairing_ms: u64,
}

/// Build thresholded near-duplicate pairs from partitioned file fingerprints.
pub(super) fn build_pairs(
    partition_fps: &[Vec<(usize, Vec<u64>)>],
    files: &[&FileRow],
    threshold: f64,
) -> PairingResult {
    let pair_start = std::time::Instant::now();
    let mut pairs = Vec::new();

    for file_fingerprints in partition_fps {
        if file_fingerprints.len() < 2 {
            continue;
        }

        let inverted = inverted_index(file_fingerprints);
        let pair_shared = shared_fingerprint_counts(&inverted);

        for ((a, b), shared) in pair_shared {
            let (Some((idx_a, fps_a)), Some((idx_b, fps_b))) =
                (file_fingerprints.get(a), file_fingerprints.get(b))
            else {
                continue;
            };
            let fp_a = fps_a.len();
            let fp_b = fps_b.len();
            let union = fp_a + fp_b - shared;
            if union == 0 {
                continue;
            }

            let similarity = shared as f64 / union as f64;
            if similarity >= threshold {
                let (Some(left), Some(right)) = (files.get(*idx_a), files.get(*idx_b)) else {
                    continue;
                };
                pairs.push(NearDupPairRow {
                    left: left.path.clone(),
                    right: right.path.clone(),
                    similarity: round4(similarity),
                    shared_fingerprints: shared,
                    left_fingerprints: fp_a,
                    right_fingerprints: fp_b,
                });
            }
        }
    }

    sort_pairs(&mut pairs);

    PairingResult {
        pairs,
        pairing_ms: pair_start.elapsed().as_millis() as u64,
    }
}

fn inverted_index(file_fingerprints: &[(usize, Vec<u64>)]) -> BTreeMap<u64, Vec<usize>> {
    let mut inverted: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (local_idx, (_, fps)) in file_fingerprints.iter().enumerate() {
        for &fp in fps {
            inverted.entry(fp).or_default().push(local_idx);
        }
    }
    inverted
}

fn shared_fingerprint_counts(
    inverted: &BTreeMap<u64, Vec<usize>>,
) -> BTreeMap<(usize, usize), usize> {
    let mut pair_shared: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for posting_list in inverted.values() {
        if posting_list.len() > MAX_POSTINGS {
            continue;
        }
        for (i, &a) in posting_list.iter().enumerate() {
            for &b in posting_list.iter().skip(i + 1) {
                if a == b {
                    continue;
                }
                let key = if a <= b { (a, b) } else { (b, a) };
                *pair_shared.entry(key).or_insert(0) += 1;
            }
        }
    }
    pair_shared
}

fn sort_pairs(pairs: &mut [NearDupPairRow]) {
    pairs.sort_by(|a, b| {
        b.similarity
            .partial_cmp(&a.similarity)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.left.cmp(&b.left))
            .then_with(|| a.right.cmp(&b.right))
    });
}

fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokmd_types::FileKind;

    fn row(path: &str) -> FileRow {
        FileRow {
            path: path.to_string(),
            module: "src".to_string(),
            lang: "Rust".to_string(),
            kind: FileKind::Parent,
            code: 10,
            comments: 0,
            blanks: 0,
            lines: 10,
            bytes: 100,
            tokens: 10,
        }
    }

    #[test]
    fn build_pairs_filters_by_threshold() {
        let files = [row("a.rs"), row("b.rs"), row("c.rs")];
        let file_refs = files.iter().collect::<Vec<_>>();
        let partition_fps = vec![vec![
            (0, vec![1, 2, 3, 4]),
            (1, vec![1, 2, 3, 5]),
            (2, vec![10, 11, 12, 13]),
        ]];

        let result = build_pairs(&partition_fps, &file_refs, 0.5);

        assert_eq!(result.pairs.len(), 1);
        assert_eq!(result.pairs[0].left, "a.rs");
        assert_eq!(result.pairs[0].right, "b.rs");
        assert_eq!(result.pairs[0].similarity, 0.6);
        assert_eq!(result.pairs[0].shared_fingerprints, 3);
    }

    #[test]
    fn pair_sort_deterministic_with_right_tiebreak() {
        let mut pairs = [
            NearDupPairRow {
                left: "a.rs".to_string(),
                right: "c.rs".to_string(),
                similarity: 0.90,
                shared_fingerprints: 10,
                left_fingerprints: 20,
                right_fingerprints: 20,
            },
            NearDupPairRow {
                left: "a.rs".to_string(),
                right: "b.rs".to_string(),
                similarity: 0.90,
                shared_fingerprints: 10,
                left_fingerprints: 20,
                right_fingerprints: 20,
            },
        ];

        sort_pairs(&mut pairs);

        assert_eq!(pairs[0].right, "b.rs");
        assert_eq!(pairs[1].right, "c.rs");
    }

    #[test]
    fn self_pair_guard_skips_same_index() {
        let mut inverted = BTreeMap::new();
        inverted.insert(1, vec![0, 0, 1]);

        let pair_shared = shared_fingerprint_counts(&inverted);

        assert_eq!(pair_shared.get(&(0, 1)), Some(&2));
    }

    #[test]
    fn posting_lists_count_every_pair_up_to_the_limit() {
        let inverted = BTreeMap::from([
            (1, vec![]),
            (2, vec![0]),
            (3, vec![2, 0, 1]),
            (4, vec![1, 2]),
            (5, (0..=MAX_POSTINGS).collect()),
        ]);

        assert_eq!(
            shared_fingerprint_counts(&inverted),
            BTreeMap::from([((0, 1), 1), ((0, 2), 1), ((1, 2), 2)])
        );
    }
}
