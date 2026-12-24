//! Source token counting for Halstead analysis.

use std::collections::{BTreeMap, BTreeSet};

use super::operators::Vocabulary;

/// Operators live in the language table. Operands borrow the current source
/// and must be merged before the read budget advances to the next file.
pub(crate) struct FileTokenCounts<'a> {
    pub operators: BTreeMap<&'static str, usize>,
    pub operands: BTreeSet<&'a str>,
    pub total_operators: usize,
    pub total_operands: usize,
}

fn word_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Tokenize source code into operators and operands for Halstead analysis.
pub(super) fn tokenize_for_halstead<'a>(text: &'a str, ops: &Vocabulary) -> FileTokenCounts<'a> {
    let mut operators = BTreeMap::new();
    let mut operands = BTreeSet::new();
    let mut total_operators = 0usize;
    let mut total_operands = 0usize;

    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("//")
            || trimmed.starts_with('#')
            || trimmed.starts_with("/*")
            || trimmed.starts_with('*')
        {
            continue;
        }

        let mut chars = trimmed.chars();
        loop {
            let remaining = chars.as_str();
            let Some(ch) = chars.next() else {
                break;
            };
            if ch.is_whitespace() {
                continue;
            }

            if ch.is_ascii_punctuation() && ch != '_' && ch != '"' && ch != '\'' {
                // Punctuation operators are ASCII and at most four bytes.
                // A following identifier or symbol can begin with any Unicode scalar.
                for byte_idx in (1..=remaining.len().min(4)).rev() {
                    if !remaining.is_char_boundary(byte_idx) {
                        continue;
                    }
                    let candidate = &remaining[..byte_idx];
                    if let Some(&op) = ops.get(candidate) {
                        *operators.entry(op).or_insert(0) += 1;
                        total_operators += 1;
                        for _ in 1..byte_idx {
                            chars.next();
                        }
                        break;
                    }
                }
                continue;
            }

            if word_character(ch) {
                let end = remaining
                    .find(|c| !word_character(c))
                    .unwrap_or(remaining.len());
                let (word, rest) = remaining.split_at(end);
                chars = rest.chars();
                if let Some(&op) = ops.get(word) {
                    *operators.entry(op).or_insert(0) += 1;
                    total_operators += 1;
                } else {
                    operands.insert(word);
                    total_operands += 1;
                }
                continue;
            }

            if ch == '"' || ch == '\'' {
                while let Some(c) = chars.next() {
                    if c == '\\' {
                        chars.next();
                    } else if c == ch {
                        break;
                    }
                }
                total_operands += 1;
                operands.insert("<string>");
            }
        }
    }

    FileTokenCounts {
        operators,
        operands,
        total_operators,
        total_operands,
    }
}
