use tokmd_format::redact::{receipt_path_hash, redact_path, redact_receipt_path, short_hash};

#[test]
fn test_redact_path_leak() {
    for leaked_data in ["super_secret_password_123", "passwd", "secret", "pass1234"] {
        let path = format!("file.{}", leaked_data);
        let redacted = redact_path(&path);
        assert!(
            !redacted.contains(leaked_data),
            "Path redaction leaked extension {leaked_data:?}: {redacted}"
        );
    }
}

#[test]
fn redaction_preserves_known_compound_archive_suffix() {
    let redacted = redact_path("archive.tar.gz");
    assert!(redacted.ends_with(".tar.gz"));
}

#[test]
fn redaction_preserves_only_final_extension_for_unknown_safe_chains() {
    let redacted = redact_path("fixture.json.rs");
    assert!(redacted.ends_with(".rs"));
    assert!(!redacted.ends_with(".json.rs"));
}

#[test]
fn redaction_drops_suffixes_when_final_extension_is_unsafe() {
    let redacted = redact_path("secret.rs.bak");
    assert_eq!(redacted.len(), 16);
    assert!(!redacted.contains(".rs"));
    assert!(!redacted.contains(".bak"));
}

#[test]
fn redaction_normalizes_safe_extension_case() {
    let redacted = redact_path("file.JSON");
    assert!(redacted.ends_with(".json"));
    assert!(!redacted.ends_with(".JSON"));
}

#[test]
fn redaction_normalizes_known_compound_archive_suffix_case() {
    let redacted = redact_path("archive.TAR.GZ");
    assert!(redacted.ends_with(".tar.gz"));
    assert!(!redacted.ends_with(".TAR.GZ"));
}

#[test]
fn strip_prefix_redaction_must_use_short_hash_not_redact_path() {
    let prefix = "src/secret.rs";
    let via_redact_path = redact_path(prefix);
    let via_short_hash = short_hash(prefix);

    assert!(
        via_redact_path.ends_with(".rs"),
        "redact_path preserves a file extension that must not leak for strip_prefix: {via_redact_path}"
    );
    assert_eq!(via_short_hash.len(), 16);
    assert!(!via_short_hash.contains('.'));
    assert_ne!(
        via_redact_path, via_short_hash,
        "strip_prefix redaction must use short_hash semantics, not redact_path"
    );
}

// Keep the expected output vocabulary independent of the production table.
// Review both lists whenever the set of suffixes safe to disclose changes.
const SAFE_EXTENSIONS: &str = "
    astro bash c cc cjs clj cljs cpp cs css csv cxx dart erl ex exs fish fs fsx gif go gz h hpp
    hrl htm html java jpeg jpg js json jsonl jsx kt kts lock lua md mjs otf pdf php pl pm png ps1
    py pyi r rb rs scala scss sh sql svelte svg swift toml ts tsv tsx ttf txt vue wasm webp woff
    woff2 xml yaml yml zsh
";

fn expected_suffix(path: &str) -> Option<&'static str> {
    if path.ends_with('/') {
        return None;
    }
    let file = path
        .rsplit('/')
        .find(|part| !part.is_empty() && *part != ".")?;
    let basename = file.strip_prefix('.').unwrap_or(file);
    let (stem, ext) = basename.rsplit_once('.')?;
    if ext.eq_ignore_ascii_case("gz")
        && stem
            .rsplit_once('.')
            .is_some_and(|(_, part)| part.eq_ignore_ascii_case("tar"))
    {
        return Some("tar.gz");
    }
    SAFE_EXTENSIONS
        .split_ascii_whitespace()
        .find(|safe| safe.eq_ignore_ascii_case(ext))
}

fn expected_output(mut hash: String, path: &str) -> String {
    assert_eq!(hash.len(), 16);
    let is_hex = |b: u8| b.is_ascii_digit() || matches!(b, b'a'..=b'f');
    assert!(hash.bytes().all(is_hex));
    if let Some(ext) = expected_suffix(path) {
        hash.push('.');
        hash.push_str(ext);
    }
    hash
}

// Shared with fuzz_redact. Keep this callable without a property-test runtime.
pub(crate) fn check_redaction(input: &str) {
    let portable = input.replace('\\', "/");
    let windows = input.replace('/', "\\");
    let hash = short_hash(input);
    assert_eq!(hash, short_hash(input));
    assert_eq!(hash, short_hash(&portable));
    assert_eq!(hash, short_hash(&windows));
    let expected = expected_output(hash, &portable);
    let redacted = redact_path(input);
    assert_eq!(redacted, redact_path(input));
    assert_eq!(redacted, expected);
    assert_eq!(redact_path(&portable), expected);
    assert_eq!(redact_path(&windows), expected);
    assert_eq!(redact_receipt_path(&portable), expected);

    // A receipt may already contain a literal backslash in a component.
    let receipt = expected_output(receipt_path_hash(input), input);
    assert_eq!(redact_receipt_path(input), receipt);
}

#[test]
fn redaction_fuzz_contract_covers_every_safe_suffix_and_rejected_names() {
    for ext in SAFE_EXTENSIONS.split_ascii_whitespace() {
        check_redaction(&format!("src/file.{}", ext.to_ascii_uppercase()));
    }
    for path in [
        "",
        ".",
        ".json",
        ".tar.gz",
        "..tar.gz",
        "file.secret",
        "file.RS",
        "file.rs.bak",
        "file.rs.",
        "file.rs/",
        "file.rs/./.",
        "archive.tar.gz",
        "a..TAR.GZ",
        "dir.json/.env",
        "file.ß",
        "名.ＲＳ",
        r"dir.rs\file",
        r"src\.\file.TAR.GZ",
        r"src\file.json\.",
    ] {
        check_redaction(path);
    }
}
