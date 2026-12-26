//! Literal function oracle v1. These are source facts, never parser snapshots.
//! Identities are lexical paths in one fixture. The declaration kind, name and
//! exact source slice distinguish occurrences without claiming name resolution.

use super::{Case, ExpectedFunction, Population};
use tokmd_analysis::ast::AstLanguage::{Python, Rust, Tsx, TypeScript};

// UTF-8 byte offsets are zero-based. Lines and byte columns are one-based.
// Both ranges are end-exclusive. The literal offsets below are for the LF sources.
const fn function(identity: &'static str, bytes: [usize; 2], span: [usize; 4]) -> ExpectedFunction {
    ExpectedFunction {
        identity,
        kind: "function",
        bytes,
        span,
    }
}

pub(super) const RUST: Case = Case {
    path: "fixtures/ast-shadow/rust/qualified-symbols.rs",
    language: Rust,
    blake3: "5654f86dca89894326c6d10346c1051df54e78e2b65a5ffbe518656930823186",
    functions: &[
        function("scope::left::repeat", [23, 37], [1, 24, 1, 38]),
        function("scope::right::repeat", [52, 66], [1, 53, 1, 67]),
        function("<impl First>::repeat", [119, 138], [7, 5, 7, 24]),
        function("<impl Second>::repeat", [160, 179], [11, 5, 11, 24]),
        function("outer", [183, 282], [14, 1, 20, 2]),
        function("outer::nested", [200, 214], [15, 5, 15, 19]),
        function("outer::éclair", [231, 246], [16, 17, 16, 32]),
    ],
    population: Population::Clean {
        ambiguous: Some((("repeat", 1, 1), 1)),
        missing: &[("éclair", 16, 16)],
        extra: &[("ghost", 18, 18)],
    },
};

pub(super) const TYPESCRIPT: Case = Case {
    path: "fixtures/syntax/typescript/qualified_symbols.ts",
    language: TypeScript,
    blake3: "0769cac1e00d18601f967f10272513bbbb6cc971f2214b5f9521a059949636ca",
    functions: &[
        ExpectedFunction {
            kind: "member",
            ..function("First.repeat", [14, 25], [1, 15, 1, 26])
        },
        ExpectedFunction {
            kind: "member",
            ..function("Other.repeat", [42, 53], [1, 43, 1, 54])
        },
        function("outer", [64, 142], [3, 8, 6, 2]),
        function("outer.repeat", [85, 105], [4, 3, 4, 23]),
        function("outer.éclair", [119, 140], [5, 14, 5, 35]),
    ],
    population: Population::Clean {
        ambiguous: Some((("repeat", 1, 1), 0)),
        missing: &[("éclair", 5, 5)],
        extra: &[("ghost", 8, 8)],
    },
};

pub(super) const TSX: Case = Case {
    path: "fixtures/syntax/typescript/qualified_symbols.tsx",
    language: Tsx,
    blake3: "47a4b2e2127fe85edd08c81b6848fd64485b9e19e00e71d116ad326509b88b9e",
    functions: &[
        function("First", [7, 111], [1, 8, 4, 2]),
        function("First.repeat", [28, 67], [2, 3, 2, 42]),
        function("Other", [120, 203], [6, 8, 9, 2]),
        function("Other.repeat", [141, 182], [7, 3, 7, 44]),
    ],
    population: Population::Clean {
        ambiguous: None,
        // The quoted right brace cuts the heuristic range one line short.
        missing: &[("First", 1, 4)],
        extra: &[("First", 1, 3)],
    },
};

pub(super) const PYTHON: Case = Case {
    path: "fixtures/syntax/python/qualified_symbols.py",
    language: Python,
    blake3: "6c6b97ce6aa294cd412ecbc99da63b31fcdecc8ee8dc33b9f251be745faa8bd9",
    functions: &[
        function("First.repeat", [17, 110], [2, 5, 5, 24]),
        function("First.repeat.repeat", [49, 86], [3, 9, 4, 24]),
        function("Other.repeat", [130, 209], [9, 5, 11, 25]),
        function("Other.repeat.éclair", [156, 184], [10, 9, 10, 37]),
    ],
    population: Population::Clean {
        ambiguous: None,
        missing: &[("éclair", 10, 10)],
        extra: &[("ghost", 14, 14)],
    },
};

// The parser may retain the intact prefix. Neither that prefix nor the
// lexical "broken" landmark is part of a clean comparison.
pub(super) const CASES: &[Case] = &[
    RUST,
    TYPESCRIPT,
    TSX,
    PYTHON,
    Case {
        path: "fixtures/ast-shadow/rust/parse-degraded.rs",
        language: Rust,
        blake3: "b29a6285c211318be1d92d217cc04d429bd1b9f31cb4a113a0a37834e09f718d",
        functions: &[function("ok", [0, 14], [1, 1, 1, 15])],
        population: Population::Degraded { broken_line: 3 },
    },
    Case {
        path: "fixtures/ast-shadow/typescript/parse-degraded.ts",
        language: TypeScript,
        blake3: "9adfefd7eafac01af1cfca947981e389da3778c368bbf0fa8e438c0baf47db56",
        functions: &[function("ok", [7, 29], [1, 8, 1, 30])],
        population: Population::Degraded { broken_line: 3 },
    },
    Case {
        path: "fixtures/syntax/typescript/parse_degraded.tsx",
        language: Tsx,
        blake3: "a77eb044d5e2f93d3331d883cec0ca33500112f1def94e7ca1ab4795a20bc104",
        functions: &[function("ok", [7, 42], [1, 8, 1, 43])],
        population: Population::Degraded { broken_line: 3 },
    },
    Case {
        path: "fixtures/ast-shadow/python/parse-degraded.py",
        language: Python,
        blake3: "94a20535b78af5600b8d8ca05c169e99011414a50a4089ef871f68d37d3b1ea2",
        functions: &[function("ok", [0, 26], [1, 1, 2, 9])],
        population: Population::Degraded { broken_line: 5 },
    },
];
