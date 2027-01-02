//! Static regex patterns for function span detection.

use regex::Regex;
use std::sync::LazyLock;

/// A fixed pattern, compiled on first use.
///
/// A pattern that failed to compile would match nothing, so the unit test
/// below checks every one of them.
pub(super) struct LinePattern(LazyLock<Option<Regex>>);

impl LinePattern {
    pub(super) fn is_match(&self, line: &str) -> bool {
        self.0.as_ref().is_some_and(|regex| regex.is_match(line))
    }
}

pub(super) static PYTHON_DEF: LinePattern = LinePattern(LazyLock::new(|| {
    Regex::new(r"^\s*(async\s+)?def\s+\w+").ok()
}));

pub(super) static JS_FUNCTION: LinePattern = LinePattern(LazyLock::new(|| {
    Regex::new(r"^\s*(export\s+)?(async\s+)?function\s+\w+").ok()
}));

pub(super) static JS_ARROW: LinePattern = LinePattern(LazyLock::new(|| {
    Regex::new(r"^\s*(export\s+)?(const|let|var)\s+\w+\s*=\s*(async\s+)?\([^)]*\)\s*=>").ok()
}));

pub(super) static JS_METHOD: LinePattern = LinePattern(LazyLock::new(|| {
    Regex::new(r"^\s*(async\s+)?\w+\s*\([^)]*\)\s*\{").ok()
}));

pub(super) static GO_FUNC: LinePattern = LinePattern(LazyLock::new(|| {
    Regex::new(r"^\s*func\s+(?:\([^)]*\)\s*)?\w+").ok()
}));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_compiles_and_matches_its_language() {
        for (pattern, line) in [
            (&PYTHON_DEF, "    async def load():"),
            (&JS_FUNCTION, "export async function load() {"),
            (&JS_ARROW, "export const load = async (path) => {"),
            (&JS_METHOD, "  async load(path) {"),
            (&GO_FUNC, "func Load() {"),
            (&GO_FUNC, "func (s *Server) Load() {"),
        ] {
            assert!(pattern.0.is_some(), "pattern for {line:?} must compile");
            assert!(pattern.is_match(line), "{line:?}");
            assert!(!pattern.is_match("let total = 1;"));
        }
    }
}
