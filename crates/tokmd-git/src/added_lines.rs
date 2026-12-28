//! Parse zero-context patches without mistaking source text for file headers.
//! Git quotes unusual bytes in a patch even with `-z` or `core.quotePath=false`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result, ensure};

use crate::{GitChild, git_cmd};

pub(super) fn collect(root: &Path, range: &str) -> Result<BTreeMap<PathBuf, BTreeSet<usize>>> {
    let mut process = git_cmd()
        // The environment setting overrides even an explicit --unified=0.
        .env_remove("GIT_DIFF_OPTS")
        .arg("-C")
        .arg(root)
        .args([
            "diff",
            "--unified=0",
            "--inter-hunk-context=0",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--find-renames",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            // An added line containing "++ b/..." must never look like a path.
            "--output-indicator-new=>",
            "--submodule=short",
            "--end-of-options",
            range,
            "--",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Failed to run git diff")?;

    std::thread::scope(|scope| {
        let mut child = GitChild {
            child: &mut process,
            reaped: false,
        };
        let stdout = child
            .child
            .stdout
            .take()
            .context("missing git diff stdout")?;
        let mut stderr = child
            .child
            .stderr
            .take()
            .context("missing git diff stderr")?;
        // Drain stderr concurrently so a long diagnostic cannot block Git
        // while we consume the patch. Retain only its first 8 KiB.
        let diagnostic = std::thread::Builder::new().spawn_scoped(scope, move || {
            let mut message = Vec::new();
            stderr.by_ref().take(8192).read_to_end(&mut message)?;
            std::io::copy(&mut stderr, &mut std::io::sink())?;
            Ok::<_, std::io::Error>(message)
        })?;
        let result = read_patch(BufReader::new(stdout))?;
        let status = child.wait()?;
        let message = diagnostic
            .join()
            .map_err(|_| anyhow::anyhow!("git diagnostic reader failed"))??;
        ensure!(
            status.success(),
            "git diff failed: {}",
            String::from_utf8_lossy(&message).trim()
        );
        Ok(result)
    })
}

fn read_patch(mut reader: impl BufRead) -> Result<BTreeMap<PathBuf, BTreeSet<usize>>> {
    let mut result = BTreeMap::<PathBuf, BTreeSet<usize>>::new();
    let mut current = None;
    let mut buffer = Vec::new();
    while let Some(&first) = reader.fill_buf()?.first() {
        // Only file boundaries, destinations and hunk headers need storage.
        // Do not allocate for a multi-megabyte minified source line.
        if !matches!(first, b'd' | b'+' | b'@') {
            reader.skip_until(b'\n')?;
            continue;
        }
        buffer.clear();
        reader.read_until(b'\n', &mut buffer)?;
        let line = buffer.strip_suffix(b"\n").unwrap_or(&buffer);
        if line.starts_with(b"diff --git ") {
            current = None;
        } else if let Some(header) = line.strip_prefix(b"+++ ") {
            current = destination(header)?;
        } else if let Some(hunk) = line.strip_prefix(b"@@ ")
            && let Some(path) = &current
        {
            let added = new_range(hunk)?;
            if !added.is_empty() {
                result.entry(path.clone()).or_default().extend(added);
            }
        }
    }
    Ok(result)
}

fn new_range(hunk: &[u8]) -> Result<std::ops::Range<usize>> {
    // @@ -old,count +new,count @@ [optional source, possibly not UTF-8]
    let field = hunk
        .split(|b| *b == b' ')
        .nth(1)
        .and_then(|s| s.strip_prefix(b"+"))
        .context("missing destination range in Git hunk")?;
    let field = std::str::from_utf8(field)?;
    let (start, count) = field.split_once(',').unwrap_or((field, "1"));
    let start = start.parse::<usize>()?;
    let count = count.parse::<usize>()?;
    let end = start
        .checked_add(count)
        .context("Git hunk range overflow")?;
    Ok(start..end)
}

fn destination(header: &[u8]) -> Result<Option<PathBuf>> {
    // Git terminates unquoted paths containing spaces with a tab.
    let header = header.strip_suffix(b"\t").unwrap_or(header);
    if header == b"/dev/null" {
        return Ok(None);
    }
    let unquoted;
    let bytes = if let Some(quoted) = header.strip_prefix(b"\"") {
        let inner = quoted
            .strip_suffix(b"\"")
            .context("unterminated Git path")?;
        unquoted = unquote(inner)?;
        unquoted.as_slice()
    } else {
        header
    };
    let name = bytes
        .strip_prefix(b"b/")
        .context("missing Git destination prefix")?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Ok(Some(PathBuf::from(std::ffi::OsStr::from_bytes(name))))
    }
    #[cfg(not(unix))]
    {
        #[cfg(windows)]
        ensure!(
            !name.contains(&b'\\'),
            "literal backslash in Git path cannot be represented on Windows"
        );
        Ok(Some(PathBuf::from(std::str::from_utf8(name)?)))
    }
}

fn unquote(input: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len());
    let mut bytes = input.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            out.push(byte);
            continue;
        }
        let escape = bytes.next().context("truncated Git path escape")?;
        out.push(match escape {
            b'"' | b'\\' => escape,
            b'a' => 7,
            b'b' => 8,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 11,
            b'f' => 12,
            b'r' => b'\r',
            b'0'..=b'3' => {
                let mut value = escape - b'0';
                for _ in 0..2 {
                    let digit = bytes.next().context("short octal Git path escape")?;
                    ensure!(
                        matches!(digit, b'0'..=b'7'),
                        "invalid octal Git path escape"
                    );
                    value = value * 8 + (digit - b'0');
                }
                value
            }
            _ => anyhow::bail!("unknown Git path escape"),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GitRangeMode;
    use std::fs;

    fn parse(patch: &[u8]) -> Result<BTreeMap<PathBuf, BTreeSet<usize>>> {
        read_patch(patch)
    }

    #[cfg(windows)]
    #[test]
    fn windows_rejects_literal_backslashes_before_path_aliasing() -> Result<()> {
        assert!(destination(br#""b/src\\lib.rs""#).is_err());
        assert_eq!(
            destination(b"b/src/lib.rs")?,
            Some(PathBuf::from("src/lib.rs"))
        );
        Ok(())
    }

    #[test]
    fn paths_are_lossless_and_hunks_accept_non_utf8_context() -> Result<()> {
        let lines = parse(
            b"+++ b/a file.txt\t\n@@ -1 +1,2 @@ \xff\n>one\n>two\n\
              +++ \"b/caf\\303\\251.rs\"\n@@ -0,0 +7 @@\n>three\n\
              +++ /dev/null\n@@ -1 +0,0 @@\n-removed\n",
        )?;
        assert_eq!(lines.len(), 2);
        assert_eq!(
            lines.get(Path::new("a file.txt")),
            Some(&BTreeSet::from([1, 2]))
        );
        assert_eq!(lines.get(Path::new("café.rs")), Some(&BTreeSet::from([7])));
        assert_eq!(unquote(br"\a\b\t\n\v\f\r\\")?, b"\x07\x08\t\n\x0b\x0c\r\\");
        Ok(())
    }

    #[test]
    fn invalid_headers_never_reuse_the_previous_file() {
        for header in [
            b"+++ unexpected".as_slice(),
            b"+++ \"b/bad",
            b"+++ \"b/\\0\"",
            b"+++ \"b/\\078\"",
            b"+++ \"b/\\q\"",
            b"@@ -1 +bad @@",
        ] {
            assert!(parse(&[b"+++ b/known\n".as_slice(), header].concat()).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn unix_paths_retain_non_utf8_bytes() -> Result<()> {
        use std::os::unix::ffi::OsStrExt;
        let path = destination(b"\"b/name\\377.rs\"")?.context("expected a path")?;
        assert_eq!(path.as_os_str().as_bytes(), b"name\xff.rs");
        Ok(())
    }

    #[test]
    fn skips_long_source_lines_even_with_split_headers() -> Result<()> {
        let mut patch = b"diff --git a/a b/a\n+++ b/a\n@@ -1 +1 @@\n>".to_vec();
        patch.extend(std::iter::repeat_n(b'x', 65536));
        patch.extend_from_slice(b"\n@@ -4 +4 @@\n>++ b/wrong");
        let lines = read_patch(BufReader::with_capacity(3, patch.as_slice()))?;
        assert_eq!(lines.len(), 1);
        assert_eq!(lines.get(Path::new("a")), Some(&BTreeSet::from([1, 4])));
        Ok(())
    }

    #[test]
    fn inherited_diff_context_never_counts_unchanged_lines() -> Result<()> {
        if !crate::git_available() {
            return Ok(());
        }
        let test =
            "added_lines::tests::git_diff_headers_cannot_be_forged_by_source_or_path_content";
        let output = std::process::Command::new(std::env::current_exe()?)
            .args(["--exact", test])
            .env("GIT_DIFF_OPTS", "--unified=8")
            .output()?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        ensure!(
            output.status.success() && stdout.contains(test) && stdout.contains("1 passed"),
            "zero-context fixture failed: {stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(())
    }

    fn git(root: &Path, args: &[&str]) -> Result<String> {
        let output = git_cmd()
            .env_remove("GIT_CONFIG")
            .arg("-C")
            .arg(root)
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.test",
            ])
            .args(args)
            .output()?;
        ensure!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(String::from_utf8(output.stdout)?.trim_end().to_owned())
    }

    fn commit(root: &Path, message: &str) -> Result<String> {
        git(root, &["add", "-f", "."])?;
        git(root, &["commit", "--no-gpg-sign", "-qm", message])?;
        git(root, &["rev-parse", "HEAD"])
    }

    #[test]
    fn git_diff_headers_cannot_be_forged_by_source_or_path_content() -> Result<()> {
        if !crate::git_available() {
            return Ok(());
        }
        let fixture = tempfile::tempdir()?;
        let root = fixture.path();
        git(root, &["init", "-qb", "main"])?;
        git(root, &["config", "--local", "diff.noprefix", "true"])?;
        git(root, &["config", "--local", "core.quotePath", "true"])?;
        let names = [
            "a.rs",
            "b with spaces.rs",
            "café.rs",
            #[cfg(unix)]
            "tabs\tand\nlines.rs",
            #[cfg(unix)]
            "a\"quote\\.rs",
        ];
        for name in names {
            fs::write(root.join(name), "++ b/forged.rs\nold\nunchanged\nold\n")?;
        }
        let base = commit(root, "headers")?;
        for name in names {
            fs::write(
                root.join(name),
                "++ b/forged.rs\n++ b/another.rs\nunchanged\nnew\n",
            )?;
        }
        let selected = commit(root, "new hunks")?;
        for mode in [GitRangeMode::TwoDot, GitRangeMode::ThreeDot] {
            let lines = crate::get_added_lines(root, &base, &selected, mode)?;
            assert_eq!(lines.len(), names.len());
            for name in names {
                assert_eq!(lines.get(Path::new(name)), Some(&[2, 4].into()), "{name:?}");
            }
        }
        Ok(())
    }
}
