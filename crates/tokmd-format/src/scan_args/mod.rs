//! Deterministic scan argument construction for receipt metadata.

use std::path::{Path, PathBuf};

use crate::redact::{hash_bytes, receipt_path_hash, redact_receipt_path};
use tokmd_settings::ScanOptions;
use tokmd_types::{RedactMode, ScanArgs};

/// Render an admitted native path with `/` as its directory separator.
fn native_path_label(p: &Path) -> String {
    let path = p.to_string_lossy();
    if std::path::MAIN_SEPARATOR == '\\' {
        path.replace('\\', "/")
    } else {
        path.into_owned()
    }
}

/// Render export strip-prefix metadata using the same native path identity as input labels.
pub fn export_strip_prefix_label(path: &Path, redact: bool) -> String {
    let label = native_path_label(path);
    if redact {
        receipt_path_hash(&label)
    } else {
        label
    }
}

/// Normalize native directory separators and strip leading `./` segments.
#[must_use]
pub fn normalize_scan_input(p: &Path) -> String {
    let label = native_path_label(p);
    // Removing "./" first turns ".//src" into an apparent absolute input.
    // Preserve anchored paths (including UNC prefixes) exactly as supplied.
    let label = if !p.has_root() && label.contains("//") {
        tokmd_io_port::source_path_label(p).unwrap_or(label)
    } else {
        label
    };
    let normalized = label.trim_start_matches("./");
    if normalized.is_empty() {
        ".".to_string()
    } else {
        normalized.to_string()
    }
}

/// Construct `ScanArgs` with optional path and exclusion redaction.
#[must_use]
pub fn scan_args(paths: &[PathBuf], global: &ScanOptions, redact: Option<RedactMode>) -> ScanArgs {
    let should_redact = matches!(redact, Some(RedactMode::Paths | RedactMode::All));
    let excluded_redacted = should_redact && !global.excluded.is_empty();

    let mut args = ScanArgs {
        paths: paths.iter().map(|p| normalize_scan_input(p)).collect(),
        excluded: if should_redact {
            global.excluded.iter().map(|p| hash_bytes(p)).collect()
        } else {
            global.excluded.clone()
        },
        excluded_redacted,
        config: global.config,
        hidden: global.hidden,
        no_ignore: global.no_ignore,
        no_ignore_parent: global.no_ignore || global.no_ignore_parent,
        no_ignore_dot: global.no_ignore || global.no_ignore_dot,
        no_ignore_vcs: global.no_ignore || global.no_ignore_vcs,
        treat_doc_strings_as_comments: global.treat_doc_strings_as_comments,
    };

    if should_redact {
        args.paths = args.paths.iter().map(|p| redact_receipt_path(p)).collect();
    }

    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn normalize_scan_input_strips_repeated_dot_slash() {
        let normalized = normalize_scan_input(Path::new("././src/lib.rs"));
        assert_eq!(normalized, "src/lib.rs");
    }

    #[test]
    fn normalize_scan_input_preserves_the_root_kind() {
        for path in [".//src/lib.rs", "././//src//lib.rs", "src//lib.rs"] {
            assert_eq!(normalize_scan_input(Path::new(path)), "src/lib.rs");
        }
        for path in ["/src/lib.rs", "//host/share/lib.rs"] {
            assert_eq!(normalize_scan_input(Path::new(path)), path);
        }
        assert_eq!(normalize_scan_input(Path::new(".///.")), ".");
    }

    #[test]
    fn normalize_scan_input_keeps_dot_for_empty_relative() {
        let normalized = normalize_scan_input(Path::new("./"));
        assert_eq!(normalized, ".");
    }

    #[test]
    fn scan_args_paths_mode_redacts_scan_paths_and_exclusions() {
        let paths = vec![PathBuf::from("src/lib.rs")];
        let scan_options = ScanOptions {
            excluded: vec!["target".to_string()],
            ..Default::default()
        };

        let args = scan_args(&paths, &scan_options, Some(RedactMode::Paths));
        assert_ne!(args.paths[0], "src/lib.rs");
        assert_ne!(args.excluded[0], "target");
        assert!(args.excluded_redacted);
    }

    #[cfg(unix)]
    #[test]
    fn native_input_and_strip_prefix_labels_preserve_literal_backslashes() {
        let paths = [
            PathBuf::from(r"literal\name.rs"),
            PathBuf::from("literal/name.rs"),
        ];
        let plain = scan_args(&paths, &ScanOptions::default(), None);
        assert_eq!(plain.paths, [r"literal\name.rs", "literal/name.rs"]);
        let redacted = scan_args(&paths, &ScanOptions::default(), Some(RedactMode::Paths));
        assert_ne!(redacted.paths[0], redacted.paths[1]);
        assert_ne!(
            export_strip_prefix_label(&paths[0], true),
            export_strip_prefix_label(&paths[1], true)
        );
        assert_eq!(
            export_strip_prefix_label(&paths[0], false),
            r"literal\name.rs"
        );
    }

    #[test]
    fn scan_args_no_ignore_enables_sub_flags() {
        let paths = vec![PathBuf::from(".")];
        let scan_options = ScanOptions {
            no_ignore: true,
            no_ignore_parent: false,
            no_ignore_dot: false,
            no_ignore_vcs: false,
            ..Default::default()
        };

        let args = scan_args(&paths, &scan_options, None);
        assert!(args.no_ignore_parent);
        assert!(args.no_ignore_dot);
        assert!(args.no_ignore_vcs);
    }

    proptest! {
        #[test]
        fn scan_args_preserves_redaction_and_ignore_invariants(
            paths in prop::collection::vec("[a-zA-Z0-9_\\-\\./\\\\]+", 1..10),
            excluded in prop::collection::vec("[a-zA-Z0-9_\\-\\.*]+", 0..5),
            redact_mode in prop::sample::select(vec![
                None,
                Some(RedactMode::None),
                Some(RedactMode::Paths),
                Some(RedactMode::All),
            ]),
            hidden in any::<bool>(),
            no_ignore in any::<bool>(),
            no_ignore_parent in any::<bool>(),
            no_ignore_dot in any::<bool>(),
            no_ignore_vcs in any::<bool>(),
            treat_doc_strings_as_comments in any::<bool>(),
        ) {
            let path_bufs: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
            let scan_options = ScanOptions {
                excluded: excluded.clone(),
                hidden,
                no_ignore,
                no_ignore_parent,
                no_ignore_dot,
                no_ignore_vcs,
                treat_doc_strings_as_comments,
                ..Default::default()
            };

            let args = scan_args(&path_bufs, &scan_options, redact_mode);
            let repeat = scan_args(&path_bufs, &scan_options, redact_mode);

            prop_assert_eq!(&args.paths, &repeat.paths);
            prop_assert_eq!(&args.excluded, &repeat.excluded);
            prop_assert_eq!(args.excluded_redacted, repeat.excluded_redacted);
            prop_assert_eq!(args.config, repeat.config);
            prop_assert_eq!(args.hidden, repeat.hidden);
            prop_assert_eq!(args.no_ignore, repeat.no_ignore);
            prop_assert_eq!(args.no_ignore_parent, repeat.no_ignore_parent);
            prop_assert_eq!(args.no_ignore_dot, repeat.no_ignore_dot);
            prop_assert_eq!(args.no_ignore_vcs, repeat.no_ignore_vcs);
            prop_assert_eq!(
                args.treat_doc_strings_as_comments,
                repeat.treat_doc_strings_as_comments
            );
            prop_assert_eq!(args.paths.len(), paths.len());
            prop_assert_eq!(args.hidden, hidden);
            prop_assert_eq!(args.no_ignore, no_ignore);
            prop_assert_eq!(args.treat_doc_strings_as_comments, treat_doc_strings_as_comments);

            let should_redact = matches!(redact_mode, Some(RedactMode::Paths | RedactMode::All));
            prop_assert_eq!(args.excluded_redacted, should_redact && !excluded.is_empty());

            if should_redact {
                prop_assert_eq!(args.excluded.len(), excluded.len());
                for value in &args.excluded {
                    prop_assert_eq!(value.len(), 16);
                    prop_assert!(value.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
                }
                for path in &args.paths {
                    prop_assert!(!path.contains('/'));
                    prop_assert!(!path.contains('\\'));
                }
            } else {
                let expected_paths: Vec<String> =
                    path_bufs.iter().map(|p| normalize_scan_input(p)).collect();
                prop_assert_eq!(&args.paths, &expected_paths);
                prop_assert_eq!(&args.excluded, &excluded);
                #[cfg(windows)]
                for path in &args.paths {
                    prop_assert!(!path.contains('\\'));
                }
            }

            if no_ignore {
                prop_assert!(args.no_ignore_parent);
                prop_assert!(args.no_ignore_dot);
                prop_assert!(args.no_ignore_vcs);
            } else {
                prop_assert_eq!(args.no_ignore_parent, no_ignore_parent);
                prop_assert_eq!(args.no_ignore_dot, no_ignore_dot);
                prop_assert_eq!(args.no_ignore_vcs, no_ignore_vcs);
            }
        }
    }
}
