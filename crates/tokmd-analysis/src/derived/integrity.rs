use tokmd_analysis_types::IntegrityReport;
use tokmd_types::FileRow;

pub(super) fn build_integrity_report(rows: &[&FileRow]) -> IntegrityReport {
    let mut sorted_rows = rows.to_vec();
    sorted_rows.sort_unstable_by(|&a, &b| compare_integrity_rows(a, b));

    let mut hasher = blake3::Hasher::new();
    // 0xff cannot occur in a UTF-8 path. For newline-bearing names it both
    // distinguishes this encoding from legacy records and frames each record.
    let (algo, separator): (&str, &[u8]) = if sorted_rows.iter().any(|row| row.path.contains('\n'))
    {
        hasher.update(&[0xff]);
        ("blake3-ff-v1", &[0xff])
    } else {
        ("blake3", b"\n")
    };
    let mut first = true;
    for row in sorted_rows {
        if !first {
            hasher.update(separator);
        }
        first = false;
        hasher.update(row.path.as_bytes());
        hasher.update(b":");
        hasher.update(row.bytes.to_string().as_bytes());
        hasher.update(b":");
        hasher.update(row.lines.to_string().as_bytes());
    }

    IntegrityReport {
        algo: algo.to_owned(),
        hash: hasher.finalize().to_hex().to_string(),
        entries: rows.len(),
    }
}

fn compare_integrity_rows(a: &FileRow, b: &FileRow) -> std::cmp::Ordering {
    let a_path = a.path.as_bytes();
    let Some((b_head, b_rest)) = b.path.as_bytes().split_at_checked(a_path.len()) else {
        // `b` has the shorter path, so compare from its side.
        return compare_integrity_rows(b, a).reverse();
    };

    a_path.cmp(b_head).then_with(|| match b_rest.first() {
        None => compare_usize_pair_ascii(a.bytes, a.lines, b.bytes, b.lines),
        // A colon in the longer path matches the shorter path's record delimiter.
        // The remaining path bytes must still be compared with the numeric fields;
        // distinct complete records must not compare equal at that boundary.
        Some(next) => b':'.cmp(next).then_with(|| {
            format!("{}:{}:{}", a.path, a.bytes, a.lines)
                .cmp(&format!("{}:{}:{}", b.path, b.bytes, b.lines))
        }),
    })
}

fn compare_usize_pair_ascii(
    a_bytes: usize,
    a_lines: usize,
    b_bytes: usize,
    b_lines: usize,
) -> std::cmp::Ordering {
    // Unused bytes stay zero, below every digit and ':', so comparing whole
    // buffers orders the records exactly like comparing the encoded text.
    encode_usize_pair_ascii(a_bytes, a_lines).cmp(&encode_usize_pair_ascii(b_bytes, b_lines))
}

/// Encode `bytes:lines` at the start of a zeroed buffer. The longest 64-bit
/// pair takes 41 bytes.
fn encode_usize_pair_ascii(bytes: usize, lines: usize) -> [u8; 64] {
    let mut buf = [0_u8; 64];
    let mut slots = buf.iter_mut();
    write_usize_ascii(&mut slots, bytes);
    if let Some(slot) = slots.next() {
        *slot = b':';
    }
    write_usize_ascii(&mut slots, lines);
    buf
}

fn write_usize_ascii(slots: &mut std::slice::IterMut<'_, u8>, value: usize) {
    let mut divisor = 1;
    while value / divisor >= 10 {
        divisor *= 10;
    }
    while divisor > 0 {
        if let Some(slot) = slots.next() {
            *slot = b'0' + (value / divisor % 10) as u8;
        }
        divisor /= 10;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokmd_types::FileKind;

    fn make_row(path: &str, bytes: usize, lines: usize) -> FileRow {
        FileRow {
            path: path.to_string(),
            module: "mod".to_string(),
            lang: "rust".to_string(),
            kind: FileKind::Parent,
            code: 0,
            comments: 0,
            blanks: 0,
            lines,
            bytes,
            tokens: 0,
        }
    }

    #[test]
    fn compare_integrity_rows_matches_string_sort() {
        let cases = vec![
            ("a", 10, 10, "b", 10, 10),
            ("a", 10, 10, "a", 10, 10),
            ("a", 10, 10, "a", 20, 10),
            ("a", 100, 10, "a", 20, 10),
            ("a", 10, 10, "a.b", 10, 10),
            ("a.b", 10, 10, "a", 10, 10),
            ("foo", 10, 10, "foo.bar", 10, 10),
            ("foo.bar", 10, 10, "foo", 10, 10),
            ("foo", 10, 10, "foo_bar", 10, 10),
            ("a", usize::MAX, 0, "a", 9, usize::MAX),
            ("a", 0, usize::MAX, "a", 0, 9),
            ("a", 999, 0, "a", 1000, 0),
            ("a", 10, 2, "a", 10, 10),
            ("a.rs", 10, 1, "a.rs:x.rs", 30, 3),
            ("a.rs:x.rs", 30, 3, "a.rs", 10, 1),
            ("a.rs", 10, 1, "a.rs:0.rs", 20, 2),
            ("a.rs:0.rs", 20, 2, "a.rs", 10, 1),
            ("a.rs", 10, 1, "a.rs:10.rs", 20, 2),
            ("a.rs:10.rs", 20, 2, "a.rs", 10, 1),
            ("a.rs", 10, 1, "a.rs::x.rs", 20, 2),
            ("a.rs::x.rs", 20, 2, "a.rs", 10, 1),
            ("a.rs", 10, 1, "a.rs!", 20, 2),
            ("a.rs", 10, 1, "a.rs;", 20, 2),
            ("a.rs", 10, 1, "a.rsé", 20, 2),
            ("é.rs", 10, 1, "é.rs:x.rs", 20, 2),
            ("", 0, 0, ":x.rs", 20, 2),
            (":x.rs", 20, 2, "", 0, 0),
            ("", 0, 0, "", 0, 0),
            ("a.rs", 10, 1, "a.rs:", 20, 2),
            ("a.rs:", 20, 2, "a.rs", 10, 1),
            ("a.rs!", 20, 2, "a.rs", 10, 1),
            ("a.rs;", 20, 2, "a.rs", 10, 1),
            ("b", 10, 1, "a.rs", 20, 2),
            ("a.rs", 20, 2, "b", 10, 1),
        ];

        for (p1, b1, l1, p2, b2, l2) in cases {
            let r1 = make_row(p1, b1, l1);
            let r2 = make_row(p2, b2, l2);

            let s1 = format!("{p1}:{b1}:{l1}");
            let s2 = format!("{p2}:{b2}:{l2}");
            let expected = s1.cmp(&s2);
            let actual = compare_integrity_rows(&r1, &r2);

            assert_eq!(actual, expected, "Failed for {s1} vs {s2}");
        }
    }

    #[test]
    fn integrity_hash_matches_literal_stream_for_delimiter_prefix_permutations() {
        let rows = [
            make_row("a.rs", 10, 1),
            make_row("a.rs:0.rs", 20, 2),
            make_row("a.rs:x.rs", 30, 3),
        ];
        // Order complete serialized records, including the path/bytes delimiter:
        // after "a.rs:", '0' < '1' < 'x'. This literal oracle is independent
        // of compare_integrity_rows and deliberately differs from path order.
        let expected_stream = b"a.rs:0.rs:20:2\na.rs:10:1\na.rs:x.rs:30:3";
        let expected_hash = "295a9dc9e5b394a4219b539427a8a1554d436ad3d215d18d3ec7cf130890cbc5";
        assert_eq!(
            blake3::hash(expected_stream).to_hex().as_str(),
            expected_hash
        );
        let [a, b, c] = &rows;
        for input in [
            [a, b, c],
            [a, c, b],
            [b, a, c],
            [b, c, a],
            [c, a, b],
            [c, b, a],
        ] {
            let report = build_integrity_report(&input);
            assert_eq!(report.algo, "blake3");
            assert_eq!(report.entries, 3);
            assert_eq!(report.hash, expected_hash, "input permutation {input:?}");
        }
    }

    #[test]
    fn integrity_hash_includes_distinct_literal_backslash_and_nested_rows() {
        let literal = make_row(r"literal\name.rs", 40, 1);
        let nested = make_row("literal/name.rs", 40, 1);
        let expected = blake3::hash(b"literal/name.rs:40:1\nliteral\\name.rs:40:1");
        for order in [[&literal, &nested], [&nested, &literal]] {
            let report = build_integrity_report(&order);
            assert_eq!(report.entries, 2);
            assert_eq!(report.hash, expected.to_hex().as_str());
        }
    }

    #[test]
    fn integrity_frames_records_with_newline_bearing_names() {
        let plain = make_row("a.rs", 10, 1);
        let multiline = make_row("b\ninside.rs", 20, 2);
        let expected = blake3::hash(b"\xffa.rs:10:1\xffb\ninside.rs:20:2");
        for rows in [[&plain, &multiline], [&multiline, &plain]] {
            let report = build_integrity_report(&rows);
            assert_eq!(report.algo, "blake3-ff-v1");
            assert_eq!(report.hash, expected.to_hex().as_str());
        }
    }

    #[test]
    fn integrity_hash_handles_empty_input_and_identical_records() {
        let empty = build_integrity_report(&[]);
        assert_eq!(empty.entries, 0);
        assert_eq!(empty.hash, blake3::hash(b"").to_hex().to_string());

        let row = make_row("a.rs", 10, 1);
        let duplicate = build_integrity_report(&[&row, &row]);
        assert_eq!(duplicate.entries, 2);
        assert_eq!(
            duplicate.hash,
            blake3::hash(b"a.rs:10:1\na.rs:10:1").to_hex().to_string()
        );
    }
}
