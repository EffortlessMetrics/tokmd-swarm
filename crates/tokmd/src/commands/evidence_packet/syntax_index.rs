//! Read one syntax receipt at a time. The packet indexes signals only.
//! Keep the original receipt order for ties, malformed-row diagnostics and refs.

use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek};

use serde::de::{DeserializeSeed, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use tokmd_types::EvidencePacketReviewPriorityItem;

use super::{
    Artifact, collect_receipt_priority, display_path, encoding_error, rank_review_priority,
};

// Sort batches of candidates instead of re-sorting the top ten on each signal.
const PRIORITY_BATCH: usize = 256;

#[derive(Default)]
pub(super) struct SyntaxIndex {
    pub header: Value,
    pub rows: Option<Rows>,
}

#[derive(Default)]
pub(super) struct Rows {
    pub warnings: Vec<String>,
    pub priority: Vec<EvidencePacketReviewPriorityItem>,
}

pub(super) fn read(path: &Artifact, reference: &str) -> Result<SyntaxIndex, String> {
    let name = display_path(&path.label);
    let read_error = |err| format!("failed to read syntax_json {name}: {err}");
    let mut input = BufReader::new(File::open(&path.source).map_err(read_error)?);
    let err = match parse(&mut input, reference) {
        Ok(index) => return Ok(index),
        Err(err) if err.is_io() => return Err(format!("failed to read syntax_json {name}: {err}")),
        Err(err) => err,
    };

    // Preserve PowerShell and invalid UTF-8 diagnostics even if a JSON error
    // occurs first. Only malformed input needs a second pass on the same file.
    input.rewind().map_err(read_error)?;
    let prefix = input.fill_buf().map_err(read_error)?;
    if prefix.starts_with(&[0xff, 0xfe]) || prefix.starts_with(&[0xfe, 0xff]) {
        return Err(encoding_error("syntax_json", path, prefix));
    }
    if !valid_utf8(input).map_err(read_error)? {
        return Err(encoding_error("syntax_json", path, &[]));
    }
    Err(format!("failed to parse syntax_json {name}: {err}"))
}

// Minified JSON can be one very long line. Carry at most three bytes of
// an unfinished code point across blocks, including after a JSON syntax error.
fn valid_utf8(mut input: impl Read) -> std::io::Result<bool> {
    let mut bytes = Vec::with_capacity(8192 + 3);
    loop {
        if input.by_ref().take(8192).read_to_end(&mut bytes)? == 0 {
            return Ok(bytes.is_empty());
        }
        match std::str::from_utf8(&bytes) {
            Ok(_) => bytes.clear(),
            Err(err) if err.error_len().is_none() => {
                bytes.drain(..err.valid_up_to());
            }
            Err(_) => return Ok(false),
        }
    }
}

fn parse(content: impl Read, reference: &str) -> serde_json::Result<SyntaxIndex> {
    let mut input = serde_json::Deserializer::from_reader(content);
    let index = Reader::Packet(reference).deserialize(&mut input)?;
    input.end()?;
    Ok(index)
}

// As with Value::get and Value::as_array, a valid JSON value of the wrong
// shape means a missing field. Invalid JSON must still fail the whole read.
enum Reader<'a> {
    Packet(&'a str),
    Receipts(&'a str),
}

impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = SyntaxIndex;

    fn deserialize<D: Deserializer<'de>>(self, input: D) -> Result<Self::Value, D::Error> {
        input.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Reader<'_> {
    type Value = SyntaxIndex;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a syntax packet or its receipts")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut header = Map::new();
        let mut rows = None;
        while let Some(key) = map.next_key::<String>()? {
            match self {
                Self::Packet(reference) if key == "receipts" => {
                    // Later keys replace earlier values, as in serde_json::Value.
                    rows = map.next_value_seed(Self::Receipts(reference))?.rows;
                }
                Self::Packet(_) => {
                    header.insert(key, map.next_value()?);
                }
                Self::Receipts(_) => {
                    map.next_value::<Value>()?;
                }
            }
        }
        Ok(SyntaxIndex {
            header: Value::Object(header),
            rows,
        })
    }

    fn visit_seq<S: SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        let mut rows = Rows::default();
        let mut index = 0;
        while let Some(receipt) = seq.next_element::<Value>()? {
            if let Self::Receipts(reference) = self {
                collect_receipt_priority(
                    &receipt,
                    index,
                    reference,
                    &mut rows.warnings,
                    &mut rows.priority,
                );
                // A discarded row already has ten predecessors. A stable sort
                // places equally ranked later rows after those predecessors.
                if rows.priority.len() >= PRIORITY_BATCH {
                    rows.priority = rank_review_priority(rows.priority);
                }
            }
            index += 1;
        }
        Ok(SyntaxIndex {
            rows: matches!(self, Self::Receipts(_)).then_some(rows),
            ..SyntaxIndex::default()
        })
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(SyntaxIndex::default())
    }
    fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
        Ok(SyntaxIndex::default())
    }
    fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
        Ok(SyntaxIndex::default())
    }
    fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
        Ok(SyntaxIndex::default())
    }
    fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
        Ok(SyntaxIndex::default())
    }
    fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
        Ok(SyntaxIndex::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::{Context, Result};
    use serde_json::json;

    #[test]
    fn batched_ranking_keeps_early_ties_and_late_winners_with_original_refs() -> Result<()> {
        let signal = |score, reason: String| {
            json!({"category":"call", "severity":"high", "score":score, "kind":"test",
                   "evidence":"sample", "reason":reason})
        };
        // Only the reason differs, which is deliberately outside the sort key.
        let mut receipts = (0..600)
            .map(|i| json!({"path":"src/a.rs", "review_signals":[signal(7, i.to_string())]}))
            .collect::<Vec<_>>();
        receipts.push(Value::Null);
        receipts.push(json!({"path":"src/z.rs", "review_signals":[{},signal(99,"late".into())]}));
        let bytes = serde_json::to_vec(&json!({"receipts":receipts}))?;
        let rows = parse(bytes.as_slice(), "syntax.json")?
            .rows
            .context("array")?;
        assert_eq!(
            rows.warnings,
            [
                "syntax_json receipt 600 is missing path",
                "syntax_json receipt 601 review_signals 0 is missing category",
            ]
        );
        assert!(
            rows.priority.len() < PRIORITY_BATCH,
            "the reader retained all signals"
        );
        let ranked = rank_review_priority(rows.priority);
        assert_eq!(ranked.len(), 10);
        for (i, item) in ranked.iter().enumerate() {
            let (row, signal, reason) = if i == 0 {
                (601, 1, "late".to_owned())
            } else {
                (i - 1, 0, (i - 1).to_string())
            };
            assert_eq!(item.rank, u32::try_from(i + 1)?);
            assert_eq!(item.reason, reason);
            assert_eq!(
                item.refs,
                [format!(
                    "syntax.json#/receipts/{row}/review_signals/{signal}"
                )]
            );
        }
        Ok(())
    }

    #[test]
    fn syntax_index_preserves_json_shape_and_rejects_trailing_data() -> Result<()> {
        let read = |s: &str| parse(s.as_bytes(), "file");
        for value in ["null", "false", "0", "-1", "0.5", r#""text""#, "{}"] {
            let object = format!(r#"{{"receipts":[],"receipts":{value}}}"#);
            assert!(read(&object)?.rows.is_none(), "{value}");
            assert!(read(value)?.rows.is_none());
        }
        assert!(read("[{}]")?.rows.is_none());
        let valid = r#"{"schema":"old","receipts":[{}],"receipts":[],"schema":"new"}"#;
        let parsed = read(valid)?;
        assert_eq!(parsed.header["schema"], "new");
        let rows = parsed.rows.context("last array")?;
        assert!(rows.warnings.is_empty() && rows.priority.is_empty());
        assert!(read(&format!("{valid} []")).is_err());
        assert!(read(r#"{"receipts":[{}]"#).is_err());
        Ok(())
    }

    #[test]
    fn syntax_encoding_check_handles_split_and_incomplete_code_points() -> Result<()> {
        for split in 1..=3 {
            let mut bytes = vec![b'x'; 8192 - split];
            bytes.extend_from_slice(&[0xf0, 0x9f, 0x92, 0xa1]);
            assert!(valid_utf8(bytes.as_slice())?);
            bytes.truncate(8192);
            assert!(!valid_utf8(bytes.as_slice())?);
            bytes.push(b'x');
            assert!(!valid_utf8(bytes.as_slice())?);
        }
        Ok(())
    }

    #[test]
    fn syntax_index_keeps_encoding_diagnostics_after_json_errors() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = Artifact::new(dir.path(), None, None, "syntax.json");
        for (bytes, message) in [
            (b"\xff\xfe{\0".as_slice(), "UTF-16LE"),
            (b"\xfe\xff\0{", "UTF-16BE"),
            (b"bad JSON\n\xbf", "not valid UTF-8"),
            (b"bad JSON", "failed to parse syntax_json"),
        ] {
            std::fs::write(&path.source, bytes)?;
            let err = read(&path, "syntax.json").err().context("invalid input")?;
            assert!(
                err.contains(message) && err.contains("syntax.json"),
                "{err}"
            );
        }
        Ok(())
    }
}
