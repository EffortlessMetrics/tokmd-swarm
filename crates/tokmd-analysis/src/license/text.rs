//! Phrase-based matching for license text.

pub(super) fn match_license_text(text: &str) -> Option<(String, f32)> {
    let lower = text.to_lowercase();
    let mut best = None;

    for pattern in PATTERNS {
        let hits = pattern
            .phrases
            .iter()
            .filter(|phrase| lower.contains(*phrase))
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
        phrases: &[
            "mozilla public license",
            "version 2.0",
            "http://mozilla.org/MPL/2.0/",
        ],
        min_hits: 2,
    },
];
