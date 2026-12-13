//! Selection must agree with the native scanner without reading skipped content.
use super::{Value, common, receipt_paths, scoped, syntax, tempdir};

#[test]
fn syntax_walk_uses_native_globs_and_explicit_root_precedence() -> anyhow::Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/sub"))?;
    for file in ["a.rs", "aa.rs", "sub/b.rs", "sub/c.py", "sub/d.ts"] {
        std::fs::write(root.join("src").join(file), "")?;
    }
    for (glob, expected) in [
        (
            "**/a.rs",
            ["src/aa.rs", "src/sub/b.rs", "src/sub/c.py", "src/sub/d.ts"].as_slice(),
        ),
        ("**/*.rs", ["src/sub/c.py", "src/sub/d.ts"].as_slice()),
        (
            "?a.rs",
            ["src/a.rs", "src/sub/b.rs", "src/sub/c.py", "src/sub/d.ts"].as_slice(),
        ),
        (
            "sub/*.[pt][ys]",
            ["src/a.rs", "src/aa.rs", "src/sub/b.rs"].as_slice(),
        ),
    ] {
        let packet = syntax(root, &["--exclude", glob, "src"])?;
        assert_eq!(receipt_paths(&packet)?, expected, "{glob}");
    }
    let packet = syntax(root, &["--exclude", "**/*.rs", "src/a.rs", "./src/a.rs"])?;
    assert_eq!(receipt_paths(&packet)?, ["src/a.rs"]);
    Ok(())
}

#[test]
fn syntax_keeps_untracked_inputs_and_honors_ignore_switches() -> anyhow::Result<()> {
    if !common::git_available() {
        return Ok(());
    }
    let dir = tempdir()?;
    let root = dir.path();
    common::try_init_git_repo(root)?;
    std::fs::create_dir(root.join("src"))?;
    std::fs::write(root.join("src/main.rs"), "fn main() {}")?;
    std::fs::write(root.join("src/tracked.py"), "x = 1")?;
    common::try_git_add_commit(root, "fixture")?;
    std::fs::write(root.join("src/.tokeignore"), "tracked.py\n")?;
    std::fs::write(root.join("src/.gitignore"), "ignored.ts\n")?;
    for file in [".hidden.rs", "ignored.ts", "new.rs"] {
        std::fs::write(root.join("src").join(file), "")?;
    }
    let ordinary = syntax(root, &["src"])?;
    assert_eq!(receipt_paths(&ordinary)?, ["src/main.rs", "src/new.rs"]);
    let visible = syntax(root, &["--hidden", "--no-ignore", "src"])?;
    let paths = receipt_paths(&visible)?;
    for expected in [
        "src/.hidden.rs",
        "src/ignored.ts",
        "src/tracked.py",
        "src/new.rs",
    ] {
        assert!(
            paths.contains(&expected),
            "missing {expected} among {paths:?}"
        );
    }
    assert_eq!(visible, syntax(root, &["--hidden", "--no-ignore", "src"])?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn syntax_distinguishes_literal_backslashes_and_parses_the_target_under_an_alias()
-> anyhow::Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempdir()?;
    let root = dir.path();
    std::fs::create_dir_all(root.join("src/odd"))?;
    for file in ["src/odd/main.rs", r"src/odd\main.rs"] {
        std::fs::write(root.join(file), "pub fn run() {}")?;
    }
    symlink("src/odd/main.rs", root.join("alias.py"))?;
    let both = syntax(root, &["src"])?;
    assert_eq!(
        receipt_paths(&both)?,
        ["src/odd/main.rs", r"src/odd\main.rs"]
    );
    for args in [
        ["alias.py"].as_slice(),
        ["src/odd/main.rs", "alias.py"].as_slice(),
    ] {
        let packet = syntax(root, args)?;
        assert_eq!(receipt_paths(&packet)?, ["alias.py"]);
        assert_eq!(
            packet
                .pointer("/receipts/0/language")
                .and_then(Value::as_str),
            Some("rust")
        );
        assert_eq!(
            packet.get("status").and_then(Value::as_str),
            Some("complete")
        );
    }
    Ok(())
}

#[test]
fn syntax_keeps_good_roots_and_reports_missing_inputs_once() -> anyhow::Result<()> {
    use anyhow::Context;
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    std::fs::write(root.join("main.rs"), "fn main() {}")?;
    let missing = root.join("missing.rs");
    let result = scoped::command(&root)
        .args(["syntax", "./main.rs"])
        .arg(&missing)
        .arg(&missing)
        .output()?;
    assert!(!result.status.success());
    let packet: Value = serde_json::from_slice(&result.stdout)?;
    assert_eq!(packet.get("status").and_then(Value::as_str), Some("failed"));
    assert_eq!(receipt_paths(&packet)?, ["main.rs"]);
    let errors = packet
        .get("errors")
        .and_then(Value::as_array)
        .context("errors")?;
    assert_eq!(errors.len(), 1);
    assert_eq!(
        errors.first().and_then(Value::as_str),
        Some("syntax input missing: missing.rs")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn syntax_checks_generated_and_vendor_paths_on_both_sides_of_an_alias() -> anyhow::Result<()> {
    use std::os::unix::fs::symlink;

    let dir = tempdir()?;
    let root = dir.path();
    for name in ["vendor", "generated", "ordinary", "src"] {
        std::fs::create_dir(root.join(name))?;
        std::fs::write(root.join(name).join("main.rs"), "fn f() {}")?;
    }
    symlink("vendor", root.join("external"))?;
    symlink("generated", root.join("sdk"))?;
    symlink("vendor/main.rs", root.join("alias.rs"))?;
    symlink("../src/main.rs", root.join("ordinary/api.gen.py"))?;
    for path in ["external", "sdk", "alias.rs", "ordinary/api.gen.py"] {
        let skipped = syntax(root, &[path])?;
        assert_eq!(
            skipped
                .pointer("/receipts/0/status")
                .and_then(Value::as_str),
            Some("skipped_generated_or_vendor"),
            "{path}: {skipped}"
        );
        let active = syntax(root, &["--include-generated-vendor", path])?;
        assert_eq!(
            active.pointer("/receipts/0/status").and_then(Value::as_str),
            Some("complete"),
            "{path}: {active}"
        );
        assert_eq!(
            active
                .pointer("/receipts/0/language")
                .and_then(Value::as_str),
            Some("rust")
        );
        assert_eq!(receipt_paths(&skipped)?, receipt_paths(&active)?);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn syntax_distinguishes_caller_relative_names_from_rooted_namesakes() -> anyhow::Result<()> {
    use anyhow::Context;
    let dir = tempdir()?;
    let root = dir.path().canonicalize()?;
    let cwd = root.join("work");
    let outside = root.join("outside.rs");
    let relative = outside.strip_prefix("/")?;
    let inside = cwd.join(relative);
    std::fs::create_dir_all(inside.parent().context("fixture parent")?)?;
    std::fs::write(&outside, "fn outside() {}")?;
    std::fs::write(&inside, "fn inside() {}")?;
    let external = outside.to_str().context("outside path")?;
    let local = relative.to_str().context("inside path")?;
    let mut expected = ["../outside.rs", local];
    expected.sort_unstable();
    for paths in [[external, local], [local, external]] {
        let result = syntax(&cwd, &paths)?;
        assert_eq!(receipt_paths(&result)?, expected);
    }
    Ok(())
}

#[cfg(all(unix, not(target_vendor = "apple")))]
#[test]
fn unsupported_names_do_not_hide_siblings_or_turn_into_lossy_labels() -> anyhow::Result<()> {
    use anyhow::Context;
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::path::Path;

    let dir = tempdir()?;
    let root = dir.path();
    let bad = OsString::from_vec(b"bad\xff.rs".to_vec());
    std::fs::write(root.join(&bad), "fn bad() {}")?;
    std::fs::write(root.join("good.rs"), "fn good() {}")?;
    let good = Path::new("good.rs");
    let invalid = Path::new(&bad);
    for args in [[good, invalid], [invalid, good], [Path::new("."), good]] {
        let result = scoped::command(root).arg("syntax").args(args).output()?;
        assert_eq!(result.status.code(), Some(1));
        let packet: Value = serde_json::from_slice(&result.stdout)?;
        assert_eq!(receipt_paths(&packet)?, ["good.rs"]);
        assert_eq!(packet.get("status").and_then(Value::as_str), Some("failed"));
        let errors = packet
            .get("errors")
            .and_then(Value::as_array)
            .context("errors")?;
        assert_eq!(errors.len(), 1, "{errors:?}");
        let message = errors
            .first()
            .and_then(Value::as_str)
            .context("diagnostic")?;
        assert!(
            message.contains("626164ff2e7273") && message.contains("Rename"),
            "{message}"
        );
        assert!(!packet.to_string().contains(char::REPLACEMENT_CHARACTER));
    }
    std::fs::rename(root.join(bad), root.join("renamed.rs"))?;
    let packet = syntax(root, &["."])?;
    assert_eq!(receipt_paths(&packet)?, ["good.rs", "renamed.rs"]);
    assert_eq!(
        packet.get("status").and_then(Value::as_str),
        Some("complete")
    );
    Ok(())
}

#[test]
fn syntax_does_not_classify_shared_host_directories_as_source_names() -> anyhow::Result<()> {
    use anyhow::Context;
    let temp = tempdir()?;
    let parent = temp.path().canonicalize()?.join("vendor");
    let cwd = parent.join("work");
    std::fs::create_dir_all(&cwd)?;
    std::fs::create_dir(parent.join("src"))?;
    let target = parent.join("src/main.rs");
    std::fs::write(&target, "fn main() {}")?;
    let absolute = syntax(&cwd, &[target.to_str().context("fixture path")?])?;
    let relative = syntax(&cwd, &["../src/main.rs"])?;
    assert_eq!(relative, absolute);
    assert_eq!(receipt_paths(&relative)?, ["../src/main.rs"]);
    assert_eq!(
        relative.get("status").and_then(Value::as_str),
        Some("complete")
    );

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("../src/main.rs", cwd.join("alias.py"))?;
        let alias = syntax(&cwd, &["alias.py"])?;
        assert_eq!(receipt_paths(&alias)?, ["alias.py"]);
        assert_eq!(
            alias.get("status").and_then(Value::as_str),
            Some("complete")
        );
        assert_eq!(
            alias
                .pointer("/receipts/0/language")
                .and_then(Value::as_str),
            Some("rust")
        );
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn syntax_keeps_readable_roots_after_a_directory_walk_fails() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempdir()?;
    let root = dir.path();
    let locked = root.join("locked");
    std::fs::create_dir(&locked)?;
    std::fs::write(locked.join("private.rs"), "fn hidden() {}")?;
    std::fs::write(root.join("main.rs"), "fn main() {}")?;
    let permissions = locked.metadata()?.permissions();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))?;
    let access = std::fs::read_dir(&locked).map(drop);
    let paths = ["main.rs", "locked", "./main.rs"];
    let result = scoped::command(root).arg("syntax").args(paths).output();
    std::fs::set_permissions(&locked, permissions)?;

    let restored = syntax(root, &paths)?;
    assert_eq!(receipt_paths(&restored)?, ["locked/private.rs", "main.rs"]);
    let result = result?;
    let packet: Value = serde_json::from_slice(&result.stdout)?;
    match access {
        // Privileged runners can enumerate a directory even with mode 000.
        Ok(()) => {
            assert!(result.status.success());
            assert_eq!(packet, restored);
            return Ok(());
        }
        Err(err) => assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied),
    }
    assert_eq!(result.status.code(), Some(1));
    assert_eq!(packet.get("status").and_then(Value::as_str), Some("failed"));
    assert_eq!(receipt_paths(&packet)?, ["main.rs"]);
    assert!(
        packet
            .pointer("/errors/0")
            .and_then(Value::as_str)
            .is_some_and(|err| err.contains("locked"))
    );
    Ok(())
}
