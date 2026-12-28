//! Preserve source lines while excluding Rust comments and literals from scores.

use std::borrow::Cow;

use crate::source_complexity::RustCodeMask;

/// Keep borrowed lines for unmodified input. The mask must run in file order,
/// including any multiline constructs before a function's opening line.
pub(crate) enum CodeLines<'a> {
    Unchanged(&'a str),
    Rust(Vec<Cow<'a, str>>),
}

impl<'a> CodeLines<'a> {
    pub(crate) fn new(text: &'a str, language: &str) -> Self {
        if !matches!(language, "rust" | "rs") || !text.contains(['"', '\'', '/']) {
            return Self::Unchanged(text);
        }

        let mut mask = RustCodeMask::default();
        Self::Rust(text.lines().map(|line| mask.code_only_line(line)).collect())
    }

    pub(crate) fn lines(&self) -> Vec<&str> {
        match self {
            Self::Unchanged(text) => text.lines().collect(),
            Self::Rust(code) => code.iter().map(Cow::as_ref).collect(),
        }
    }
}
