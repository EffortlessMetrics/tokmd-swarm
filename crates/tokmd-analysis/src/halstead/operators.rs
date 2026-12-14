//! Language support and operator dispatch for Halstead analysis.

mod sets;

use std::collections::BTreeSet;
use std::sync::OnceLock;

pub(super) type Vocabulary = BTreeSet<&'static str>;

struct Language {
    names: &'static [&'static str],
    tokens: &'static [&'static str],
    vocabulary: OnceLock<Vocabulary>,
}

impl Language {
    const fn new(names: &'static [&'static str], tokens: &'static [&'static str]) -> Self {
        Self {
            names,
            tokens,
            vocabulary: OnceLock::new(),
        }
    }
}

fn language(name: &str) -> &'static Language {
    static KNOWN: [Language; 6] = [
        Language::new(&["rust"], sets::RUST),
        Language::new(&["javascript", "typescript"], sets::JAVASCRIPT_TYPESCRIPT),
        Language::new(&["python"], sets::PYTHON),
        Language::new(&["go"], sets::GO),
        Language::new(&["c", "c++", "java", "c#", "php"], sets::C_FAMILY),
        Language::new(&["ruby"], sets::RUBY),
    ];
    static UNKNOWN: Language = Language::new(&[], &[]);
    KNOWN
        .iter()
        .find(|entry| entry.names.iter().any(|s| s.eq_ignore_ascii_case(name)))
        .unwrap_or(&UNKNOWN)
}

/// Share one immutable index per operator table, including across language aliases.
pub(super) fn vocabulary(lang: &str) -> &'static Vocabulary {
    let entry = language(lang);
    entry
        .vocabulary
        .get_or_init(|| entry.tokens.iter().copied().collect())
}

#[cfg(test)]
pub(crate) fn is_halstead_lang(lang: &str) -> bool {
    !vocabulary(lang).is_empty()
}

#[cfg(test)]
pub(crate) fn operators_for_lang(lang: &str) -> &'static [&'static str] {
    language(lang).tokens
}
