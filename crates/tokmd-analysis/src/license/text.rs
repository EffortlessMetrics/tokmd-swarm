//! Phrase-based matching for license text.

const MPL_URL: &str = "http://mozilla.org/mpl/2.0/";
const MPL_SECTION: &str = "1.12.";

// MPL 2.0 §1.12 names GPL 2, LGPL 2.1 and AGPL 3 together. Combining those
// references would give the GPL 3 pattern every hit, even in an MPL-only file.
// Remove just that definition, retaining any separate grant before or after it.
fn license_body(lower: String) -> String {
    let Some((intro, sections)) = lower.split_once(MPL_SECTION) else {
        return lower;
    };
    let mut body = String::with_capacity(lower.len());
    body.push_str(intro);
    for section in sections.split(MPL_SECTION) {
        body.push_str(MPL_SECTION);
        body.push_str(after_mpl_definition(section).unwrap_or(section));
    }
    body
}

fn after_mpl_definition(mut text: &str) -> Option<&str> {
    const DEFINITION: &str = "means either the gnu general public license, version 2.0, \
        the gnu lesser general public license, version 2.1, the gnu affero general public \
        license, version 3.0, or any later versions of those licenses.";
    // Keep the heading and body checks equally tolerant of line wrapping.
    let heading = if text.trim_start().starts_with('“') {
        ["“secondary", "license”"]
    } else {
        ["\"secondary", "license\""]
    };
    for word in heading.into_iter().chain(DEFINITION.split_whitespace()) {
        text = text.trim_start();
        // A byte-limited scan can end in the middle of any word.
        if word.starts_with(text) {
            return Some("");
        }
        text = text.strip_prefix(word)?;
        if !text.starts_with(char::is_whitespace) {
            return None;
        }
    }
    Some(text)
}

pub(super) fn match_license_text(text: &str) -> Option<(String, f32)> {
    let lower = license_body(text.to_lowercase());
    let mut best = None;

    for pattern in PATTERNS {
        let hits = pattern
            .phrases
            .iter()
            .filter(|&&phrase| {
                lower.contains(phrase)
                    || (phrase == MPL_URL && lower.contains("https://mozilla.org/mpl/2.0/"))
            })
            .count();
        if hits < pattern.min_hits {
            continue;
        }
        let confidence = 0.6 + 0.4 * (hits as f32 / pattern.phrases.len() as f32);
        if best.is_none_or(|(_, previous)| confidence > previous) {
            best = Some((pattern.spdx, confidence));
        }
    }

    best.map(|(spdx, confidence)| (spdx.to_owned(), confidence))
}

struct LicensePattern {
    spdx: &'static str,
    phrases: &'static [&'static str],
    min_hits: usize,
}

const PATTERNS: &[LicensePattern] = &[
    LicensePattern {
        spdx: "MIT",
        phrases: &[
            "permission is hereby granted, free of charge",
            "the software is provided \"as is\"",
        ],
        min_hits: 1,
    },
    LicensePattern {
        spdx: "Apache-2.0",
        phrases: &[
            "apache license",
            "version 2.0",
            "http://www.apache.org/licenses/",
            "limitations under the license",
        ],
        min_hits: 2,
    },
    LicensePattern {
        spdx: "GPL-3.0-or-later",
        phrases: &[
            "gnu general public license",
            "version 3",
            "any later version",
        ],
        min_hits: 2,
    },
    LicensePattern {
        spdx: "AGPL-3.0-or-later",
        phrases: &[
            "gnu affero general public license",
            "version 3",
            "any later version",
        ],
        min_hits: 2,
    },
    LicensePattern {
        spdx: "BSD-3-Clause",
        phrases: &[
            "redistribution and use in source and binary forms",
            "neither the name of",
            "contributors may be used",
        ],
        min_hits: 2,
    },
    LicensePattern {
        spdx: "BSD-2-Clause",
        phrases: &[
            "redistribution and use in source and binary forms",
            "this software is provided by the copyright holders and contributors \"as is\"",
        ],
        min_hits: 1,
    },
    LicensePattern {
        spdx: "MPL-2.0",
        phrases: &["mozilla public license", "version 2.0", MPL_URL],
        min_hits: 2,
    },
];
