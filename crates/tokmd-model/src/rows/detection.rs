//! Identify logical in-memory inputs without probing the host filesystem.

use std::path::Path;
use tokei::{Config, LanguageType};

pub(super) fn language(path: &Path, bytes: &[u8], config: &Config) -> Option<LanguageType> {
    // Tokei 14 handles named files before extensions, then opens an
    // extensionless path to read a shebang. Only the first two steps are
    // appropriate here. A synthetic pathname can also name a real file.
    let named = if path.extension().is_some() {
        LanguageType::from_path(path, config)
    } else {
        path.file_name()
            .and_then(|name| extensionless(name.to_str()?))
    };
    named.or_else(|| language_from_in_memory_shebang(bytes))
}

// Tokei has no public filename-only lookup. Mirror its extensionless
// special cases, with parity coverage in in_memory_rows_w82.
fn extensionless(name: &str) -> Option<LanguageType> {
    use LanguageType::*;
    Some(match name.to_lowercase().as_str() {
        "build" | "workspace" | "module" => Bazel,
        "dockerfile" => Dockerfile,
        "justfile" => Just,
        "gnumakefile" | "makefile" => Makefile,
        "pkgbuild" => PacmanMakepkg,
        "rakefile" => Rakefile,
        "sconstruct" | "sconscript" => Scons,
        "snakefile" => Snakemake,
        _ => return None,
    })
}

fn language_from_in_memory_shebang(bytes: &[u8]) -> Option<LanguageType> {
    const READ_LIMIT: usize = 128;

    let first_line = bytes
        .get(..READ_LIMIT)
        .unwrap_or(bytes)
        .split(|b| *b == b'\n')
        .next()?;
    let first_line = std::str::from_utf8(first_line).ok()?;

    let interpreter = first_line.split_whitespace().next()?;
    let direct = LanguageType::list()
        .iter()
        .map(|(lang, _)| *lang)
        .find(|lang| {
            lang.shebangs().contains(&first_line) || lang.shebangs().contains(&interpreter)
        });
    if direct.is_some() {
        return direct;
    }

    let mut words = first_line.split_whitespace();
    if words.next() == Some("#!/usr/bin/env") {
        let interpreter = env_interpreter_token(words)?;
        return language_from_env_interpreter(interpreter);
    }

    None
}

fn env_interpreter_token<'a>(mut words: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    while let Some(word) = words.next() {
        if word.is_empty() || looks_like_env_assignment(word) {
            continue;
        }
        if !word.starts_with('-') {
            return Some(word);
        }
        // Options with an attached value, such as --unset=VAR, consume no
        // extra word. Only these exact spellings take a separate argument.
        if matches!(
            word,
            "-u" | "--unset"
                | "-C"
                | "--chdir"
                | "-P"
                | "--default-path"
                | "-a"
                | "--argv0"
                | "--default-signal"
                | "--ignore-signal"
                | "--block-signal"
        ) {
            words.next();
        }
    }
    None
}

fn looks_like_env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };

    if name.is_empty() {
        return false;
    }

    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };

    if !(first == '_' || first.is_ascii_alphabetic()) {
        return false;
    }

    chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}

fn language_from_env_interpreter(interpreter: &str) -> Option<LanguageType> {
    let token = interpreter
        .rsplit('/')
        .next()
        .unwrap_or(interpreter)
        // Some shells and malformed env invocations can surface "-python3"-style
        // interpreter tokens; strip the leading dash defensively before matching.
        .trim_start_matches('-');

    if token.starts_with("python") {
        return LanguageType::from_file_extension("py");
    }

    match token {
        "bash" | "sh" | "zsh" | "ksh" | "fish" => LanguageType::from_name("Bash"),
        "node" | "nodejs" => LanguageType::from_name("JavaScript"),
        "ruby" => LanguageType::from_name("Ruby"),
        "perl" | "perl5" => LanguageType::from_name("Perl"),
        "php" => LanguageType::from_name("PHP"),
        "pwsh" | "powershell" => LanguageType::from_name("PowerShell"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_like_env_assignment_identifies_valid_names() {
        assert!(looks_like_env_assignment("FOO=bar"));
        assert!(looks_like_env_assignment("_FOO=bar"));
        assert!(looks_like_env_assignment("A_B_C=123"));

        assert!(!looks_like_env_assignment("="));
        assert!(!looks_like_env_assignment("=bar"));
        assert!(!looks_like_env_assignment("1FOO=bar"));
        assert!(!looks_like_env_assignment("FOO-BAR=baz"));
    }

    #[test]
    fn env_interpreter_token_skips_env_arguments() {
        assert_eq!(
            env_interpreter_token(vec!["python"].into_iter()),
            Some("python")
        );

        assert_eq!(
            env_interpreter_token(vec!["FOO=bar", "python"].into_iter()),
            Some("python")
        );

        assert_eq!(
            env_interpreter_token(vec!["-S", "-i", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--split-string", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--ignore-environment", "python"].into_iter()),
            Some("python")
        );

        assert_eq!(
            env_interpreter_token(vec!["-u", "FOO", "-C", "/tmp", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--unset", "FOO", "python"].into_iter()),
            Some("python")
        );

        assert_eq!(
            env_interpreter_token(vec!["--unset=FOO", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--chdir=/tmp", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--default-path=/bin", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--argv0=sh", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--default-signal=SIGINT", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--ignore-signal=SIGINT", "python"].into_iter()),
            Some("python")
        );
        assert_eq!(
            env_interpreter_token(vec!["--block-signal=SIGINT", "python"].into_iter()),
            Some("python")
        );

        assert_eq!(
            env_interpreter_token(vec!["--unknown-flag", "python"].into_iter()),
            Some("python")
        );

        assert_eq!(
            env_interpreter_token(vec!["", "python"].into_iter()),
            Some("python")
        );

        assert_eq!(env_interpreter_token(vec!["FOO=bar"].into_iter()), None);
    }

    #[test]
    fn language_from_env_interpreter_recognizes_supported_aliases() {
        assert_eq!(
            language_from_env_interpreter("/usr/local/bin/python3"),
            LanguageType::from_file_extension("py")
        );
        assert_eq!(
            language_from_env_interpreter("nodejs"),
            LanguageType::from_name("JavaScript")
        );
        assert_eq!(
            language_from_env_interpreter("-bash"),
            LanguageType::from_name("Bash")
        );
        assert_eq!(language_from_env_interpreter("unknown-tool"), None);
    }
}
