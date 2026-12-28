use tokmd_types::cockpit::Composition;

// Test directories match whole components. Only the basename uses filename
// conventions like test_app.py, ui-test.ts, main_spec.js and parser.test.ts.
fn is_test_source(path: &str) -> bool {
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    parent
        .split('/')
        .any(|dir| matches!(dir, "test" | "tests" | "spec" | "specs" | "__tests__"))
        || stem
            .split(['.', '_', '-'])
            .any(|part| matches!(part, "test" | "tests" | "spec" | "specs"))
}

/// Compute composition metrics.
pub fn compute_composition<S: AsRef<str>>(files: &[S]) -> Composition {
    classify(files, true)
}

// Git paths always use slash separators. A literal backslash is a valid
// filename byte on Unix. Keep mixed separators for the public helper.
#[cfg(feature = "git")]
pub(crate) fn from_git(files: &[crate::FileStat]) -> Composition {
    classify(files, false)
}

fn classify<S: AsRef<str>>(files: &[S], mixed_separators: bool) -> Composition {
    let mut code = 0;
    let mut test = 0;
    let mut docs = 0;
    let mut config = 0;

    for file in files.iter() {
        let mut path = file.as_ref().to_lowercase();
        if mixed_separators && path.contains('\\') {
            path = path.replace('\\', "/");
        }
        if path.ends_with(".rs")
            || path.ends_with(".js")
            || path.ends_with(".ts")
            || path.ends_with(".py")
        {
            if is_test_source(&path) {
                test += 1;
            } else {
                code += 1;
            }
        } else if path.ends_with(".md") || path.contains("/docs/") {
            docs += 1;
        } else if path.ends_with(".toml")
            || path.ends_with(".json")
            || path.ends_with(".yml")
            || path.ends_with(".yaml")
        {
            config += 1;
        }
    }

    let total = (code + test + docs + config) as f64;
    let (code_pct, test_pct, docs_pct, config_pct) = if total > 0.0 {
        (
            code as f64 / total,
            test as f64 / total,
            docs as f64 / total,
            config as f64 / total,
        )
    } else {
        (0.0, 0.0, 0.0, 0.0)
    };

    let test_ratio = if code > 0 {
        test as f64 / code as f64
    } else if test > 0 {
        1.0
    } else {
        0.0
    };

    Composition {
        code_pct,
        test_pct,
        docs_pct,
        config_pct,
        test_ratio,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_composition_mixed_files() {
        let files = vec![
            "src/main.rs",
            "src/lib.rs",
            "tests/test_main.rs",
            "README.md",
            "Cargo.toml",
        ];
        let comp = compute_composition(&files);
        assert!(comp.code_pct > 0.0);
        assert!(comp.test_pct > 0.0);
        assert!(comp.docs_pct > 0.0);
        assert!(comp.config_pct > 0.0);
    }

    #[test]
    fn composition_respects_path_boundaries_for_production_analysis_code() {
        let files = [
            "changelog.d/row-pins.md",
            "crates/review/src/analysis/classify/owner_pin.rs",
            "crates/review/src/analysis/test_grip_evidence/value_contradiction.rs",
            "crates/review/src/analysis/test_grip_evidence/value_contradiction/tuple_guard.rs",
            "crates/review/src/analysis/test_grip_evidence/value_contradiction/tuple_pair.rs",
            "crates/review/tests/literal_row_honesty.rs",
            "docs/specs/pins.md",
        ];
        let composition = compute_composition(&files);
        assert_eq!(composition.code_pct, 4.0 / 7.0);
        assert_eq!(composition.test_pct, 1.0 / 7.0);
        assert_eq!(composition.docs_pct, 2.0 / 7.0);
        assert_eq!(composition.test_ratio, 0.25);
    }

    #[test]
    fn composition_handles_mixed_separators_and_named_tests() {
        let code = [
            "contest/results.py",
            "src/attestation.ts",
            "src/testimony.js",
            "src/customer_testimony.rs",
            "src/embedded__tests__api/entry.ts",
            "src/some_specification.rs",
            r"app\test_support\core.rs",
        ];
        let tests = [
            r"app\Tests\suite.rs",
            "specs/load.py",
            "src/test_routes.py",
            "src/route_spec.js",
            "src/helper.test.ts",
            "src/match.spec.ts",
            "src/widget-test.ts",
            "src/widget-tests.ts",
            "src/widget-spec.js",
            "src/__tests__/widget.js",
            "src/unit_test.rs",
            "src/tests.rs",
            "src/test.rs",
        ];
        assert_eq!(compute_composition(&code).code_pct, 1.0);
        assert_eq!(compute_composition(&tests).test_pct, 1.0);
    }

    #[test]
    fn test_composition_empty_input() {
        let files: Vec<&str> = vec![];
        let comp = compute_composition(&files);
        assert_eq!(comp.code_pct, 0.0);
        assert_eq!(comp.test_pct, 0.0);
        assert_eq!(comp.test_ratio, 0.0);
    }

    #[test]
    fn test_composition_only_code() {
        let files = vec!["src/main.rs", "src/lib.rs"];
        let comp = compute_composition(&files);
        assert_eq!(comp.code_pct, 1.0);
        assert_eq!(comp.test_pct, 0.0);
        assert_eq!(comp.test_ratio, 0.0);
    }

    #[test]
    fn test_composition_test_ratio() {
        let files = vec![
            "src/main.rs",
            "src/lib.rs",
            "tests/test_main.rs",
            "tests/test_lib.rs",
        ];
        let comp = compute_composition(&files);
        // 2 code files, 2 test files -> ratio = 1.0
        assert_eq!(comp.test_ratio, 1.0);
    }

    #[test]
    fn test_composition_only_tests() {
        let files = vec!["tests/test_main.rs", "tests/test_lib.rs"];
        let comp = compute_composition(&files);
        assert_eq!(comp.code_pct, 0.0);
        assert_eq!(comp.test_pct, 1.0);
        // No code files, but tests exist -> test_ratio = 1.0
        assert_eq!(comp.test_ratio, 1.0);
    }
}
