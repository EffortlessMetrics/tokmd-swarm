//! Git's NUL-delimited log never quotes names, even under core.quotePath.
//! Each tformat header starts with an empty field. A directory entry can
//! never have an empty name, so an empty commit is unambiguous as well.
use super::GitCommit;
use anyhow::{Context, Result, ensure};
use std::io::{self, BufRead};

pub(super) const FORMAT: &str = "--pretty=tformat:%x00%ct%x00%ae%x00%H%x00%s";

/// Return whether the caller must terminate the remaining log.
pub(super) fn parse(
    reader: impl BufRead,
    max_commits: Option<usize>,
    max_commit_files: Option<usize>,
) -> Result<(Vec<GitCommit>, bool)> {
    let mut fields = Fields {
        reader,
        buffer: Vec::new(),
    };
    let mut commits = Vec::new();
    let Some(start) = fields.next()? else {
        return Ok((commits, false));
    };
    ensure!(start.is_empty(), "Missing Git log record separator");
    loop {
        if max_commits.is_some_and(|limit| commits.len() >= limit) {
            return Ok((commits, true));
        }
        let timestamp = timestamp(fields.required()?)?;
        // Neither text is a join key, and Git can only transcode it to UTF-8
        // when the commit declares its encoding.
        let author = String::from_utf8_lossy(fields.required()?).into_owned();
        let hash = Some(std::str::from_utf8(fields.required()?)?.to_owned());
        let subject = String::from_utf8_lossy(fields.required()?).into_owned();
        let (files, more) = fields.paths(max_commit_files)?;
        commits.push(GitCommit {
            timestamp,
            author,
            hash,
            subject,
            files,
        });
        if !more {
            return Ok((commits, false));
        }
    }
}

/// Git copies the digits of a committer date, or nothing if it finds none.
/// Use the epoch for a date that is missing or out of range. Any other text
/// means that the reader has lost its place in the stream.
fn timestamp(field: &[u8]) -> Result<i64> {
    ensure!(
        field.iter().all(u8::is_ascii_digit),
        "Invalid git timestamp"
    );
    Ok(std::str::from_utf8(field)?.parse().unwrap_or(0))
}

struct Fields<R> {
    reader: R,
    buffer: Vec<u8>,
}

impl<R: BufRead> Fields<R> {
    fn next(&mut self) -> io::Result<Option<&[u8]>> {
        self.buffer.clear();
        if self.reader.read_until(0, &mut self.buffer)? == 0 {
            return Ok(None);
        }
        if self.buffer.pop() != Some(0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Truncated git log field",
            ));
        }
        Ok(Some(&self.buffer))
    }

    fn required(&mut self) -> Result<&[u8]> {
        self.next()?.context("Truncated git log header")
    }

    /// Git writes exactly one LF between a header and its first pathname.
    /// Consume overflow paths without retaining them. Even a zero file
    /// cap must continue at the next commit boundary.
    /// Skip a name that is not UTF-8. It cannot match an inventory row, and a
    /// lossy copy could alias a real one.
    fn paths(&mut self, limit: Option<usize>) -> Result<(Vec<String>, bool)> {
        let mut files = Vec::new();
        let mut first = true;
        while let Some(path) = self.next()? {
            if path.is_empty() {
                return Ok((files, true));
            }
            let name = if first {
                first = false;
                path.strip_prefix(b"\n")
                    .context("Missing Git path separator")?
            } else {
                path
            };
            ensure!(!name.is_empty(), "Empty Git pathname");
            if limit.is_none_or(|n| files.len() < n)
                && let Ok(name) = std::str::from_utf8(name)
            {
                files.push(name.to_owned());
            }
        }
        Ok((files, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_whitespace_and_empty_commits_under_caps() -> Result<()> {
        let log=b"\x001\x00a|b\x00abc\x00one|two\x00\n\nfirst.rs\x00next\t.rs\x00\x002\x00c\x00def\x00\x00\x003\x00a\x00fed\x00end\x00\nlast \x00";
        let (commits, stop) = parse(log.as_slice(), None, Some(1))?;
        let [first, empty, last] = commits.as_slice() else {
            anyhow::bail!("headers out of sync")
        };
        assert!(!stop);
        assert_eq!(first.author, "a|b");
        assert_eq!(first.subject, "one|two");
        assert_eq!(first.files, ["\nfirst.rs"]);
        assert!(empty.files.is_empty() && empty.subject.is_empty());
        assert_eq!(last.files, ["last "]);
        let (none, stop) = parse(log.as_slice(), Some(0), None)?;
        assert!(none.is_empty() && stop);
        let (one, stop) = parse(log.as_slice(), Some(1), Some(0))?;
        assert!(stop && one.len() == 1 && one.iter().all(|c| c.files.is_empty()));
        Ok(())
    }

    #[test]
    fn odd_names_text_and_dates_leave_the_other_records_intact() -> Result<()> {
        let log = b"\x00\x00\xe9@x\x00abc\x00caf\xe9\x00\nbad-\xff.rs\x00good.rs\x00\x0099999999999999999999\x00a\x00def\x00two\x00\x003\x00b\x00fed\x00three\x00\nlast.rs\x00";
        let (commits, stop) = parse(log.as_slice(), None, Some(1))?;
        let [undated, late, last] = commits.as_slice() else {
            anyhow::bail!("records out of sync: {commits:?}")
        };
        assert!(!stop);
        assert_eq!((undated.timestamp, late.timestamp), (0, 0));
        assert_eq!(undated.author, "\u{fffd}@x");
        assert_eq!(undated.subject, "caf\u{fffd}");
        assert_eq!(undated.files, ["good.rs"]);
        assert_eq!((last.timestamp, last.author.as_str()), (3, "b"));
        assert_eq!(last.files, ["last.rs"]);
        Ok(())
    }

    #[test]
    fn invalid_or_truncated_records_are_never_reinterpreted_as_names() {
        for log in [
            b"\x001\x00author\x00hash".as_slice(),
            b"\x001\x00a\x00b\x00c\x00\nname",
            b"\x001\x00a\x00b\x00c\x00\n\xff",
            b"\x00name\x00a\x00b\x00c\x00",
            b"\x00\xff\x00a\x00b\x00c\x00",
            b"prefix\x00",
            b"\x001\x00a\x00b\x00c\x00file\x00",
        ] {
            assert!(parse(log, None, None).is_err());
        }
    }
}
