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
        let timestamp = fields
            .required()?
            .parse()
            .context("Invalid git timestamp")?;
        let author = fields.required()?.to_owned();
        let hash = Some(fields.required()?.to_owned());
        let subject = fields.required()?.to_owned();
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

struct Fields<R> {
    reader: R,
    buffer: Vec<u8>,
}

impl<R: BufRead> Fields<R> {
    fn next(&mut self) -> io::Result<Option<&str>> {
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
        std::str::from_utf8(&self.buffer)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    fn required(&mut self) -> Result<&str> {
        self.next()?.context("Truncated git log header")
    }

    /// Git writes exactly one LF between a header and its first pathname.
    /// Consume overflow paths without retaining them. Even a zero file
    /// cap must continue at the next commit boundary.
    fn paths(&mut self, limit: Option<usize>) -> Result<(Vec<String>, bool)> {
        let mut files = Vec::new();
        let mut first = true;
        while let Some(path) = self.next()? {
            if path.is_empty() {
                return Ok((files, true));
            }
            let name = if first {
                first = false;
                path.strip_prefix('\n')
                    .context("Missing Git path separator")?
            } else {
                path
            };
            ensure!(!name.is_empty(), "Empty Git pathname");
            if limit.is_none_or(|n| files.len() < n) {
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
    fn invalid_or_truncated_records_are_never_reinterpreted_as_names() {
        for log in [
            b"\x001\x00author\x00hash".as_slice(),
            b"\x001\x00a\x00b\x00c\x00\n\xff\x00",
            b"prefix\x00",
            b"\x001\x00a\x00b\x00c\x00file\x00",
        ] {
            assert!(parse(log, None, None).is_err());
        }
    }
}
