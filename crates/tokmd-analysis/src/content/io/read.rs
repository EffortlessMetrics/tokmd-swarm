//! Bounded file-reading helpers for content analysis.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
#[cfg_attr(not(fuzzing), cfg(any(test, feature = "walk")))]
use std::io::{Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};

fn read_head_from(reader: impl Read, max_bytes: usize, consumed: &mut usize) -> Result<Vec<u8>> {
    // The cap may be usize::MAX even for tiny files. Grow with the bytes read.
    let mut buf = Vec::with_capacity(max_bytes.min(8 * 1024));
    let result = reader.take(max_bytes as u64).read_to_end(&mut buf);
    *consumed = buf.len();
    result?;
    Ok(buf)
}

#[cfg(test)]
fn read_head(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    read_head_counted(path, max_bytes, &mut 0)
}

pub(super) fn read_head_counted(
    path: &Path,
    max_bytes: usize,
    consumed: &mut usize,
) -> Result<Vec<u8>> {
    let mut file =
        File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    read_head_from(&mut file, max_bytes, consumed)
}

#[cfg_attr(not(fuzzing), cfg(any(test, feature = "walk")))]
pub(super) fn read_head_tail(path: &Path, max_bytes: usize) -> Result<Vec<u8>> {
    if max_bytes == 0 {
        return Ok(Vec::new());
    }
    let mut file =
        File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    let size = file
        .metadata()
        .with_context(|| format!("Failed to get metadata for {}", path.display()))?
        .len();
    if size <= max_bytes as u64 {
        return read_head_from(&mut file, max_bytes, &mut 0);
    }

    let half = max_bytes / 2;
    let head_len = half.max(1);
    let tail_len = max_bytes.saturating_sub(head_len);

    let mut head = vec![0u8; head_len];
    file.read_exact(&mut head)?;

    if tail_len == 0 {
        return Ok(head);
    }

    let tail_start = size.saturating_sub(tail_len as u64);
    file.seek(SeekFrom::Start(tail_start))?;
    let mut tail = vec![0u8; tail_len];
    file.read_exact(&mut tail)?;

    head.extend_from_slice(&tail);
    Ok(head)
}

#[cfg(test)]
fn read_lines(path: &Path, max_lines: usize, max_bytes: usize) -> Result<Vec<String>> {
    read_lines_counted(path, max_lines, max_bytes, &mut 0)
}

pub(super) fn read_lines_counted(
    path: &Path,
    max_lines: usize,
    max_bytes: usize,
    consumed: &mut usize,
) -> Result<Vec<String>> {
    if max_lines == 0 || max_bytes == 0 {
        return Ok(Vec::new());
    }
    let file = File::open(path).with_context(|| format!("Failed to open {}", path.display()))?;
    // Limit the file *below* buffering. Charge prefetch, terminators, invalid UTF-8
    // and any partial final line, even when the caller skips a failed read.
    let mut reader =
        BufReader::with_capacity(max_bytes.min(8 * 1024), (&file).take(max_bytes as u64));
    let mut lines = Vec::new();
    while lines.len() < max_lines {
        let mut line = Vec::new();
        let read = reader.read_until(b'\n', &mut line);
        *consumed = max_bytes - reader.get_ref().limit() as usize;
        if read? == 0 {
            break;
        }
        if line.last() == Some(&b'\n') {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
        } else if reader.get_ref().limit() == 0 && file.metadata()?.len() > max_bytes as u64 {
            // Never pass a clipped import to the parser. An unterminated line
            // ending exactly at EOF is complete and must still be included.
            break;
        }
        lines.push(String::from_utf8(line)?);
    }
    Ok(lines)
}

#[cfg(test)]
fn read_text_capped(path: &Path, max_bytes: usize) -> Result<String> {
    read_text_counted(path, max_bytes, &mut 0)
}

#[cfg_attr(not(fuzzing), cfg(any(test, feature = "walk")))]
pub(super) fn read_text_counted(
    path: &Path,
    max_bytes: usize,
    consumed: &mut usize,
) -> Result<String> {
    let bytes = read_head_counted(path, max_bytes, consumed)?;
    // Charge the raw input, not the UTF-8 replacement characters.
    Ok(String::from_utf8(bytes)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned()))
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Write;

    use super::*;

    #[test]
    fn partial_read_error_charges_already_consumed_bytes() {
        struct Broken;

        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("fixture failure"))
            }
        }

        let mut consumed = 0;
        let result = read_head_from(b"abc".as_slice().chain(Broken), 9, &mut consumed);
        assert!(result.is_err());
        assert_eq!(consumed, 3);
    }

    #[test]
    fn line_cap_charges_buffered_bytes_and_preserves_complete_utf8() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("lines");
        std::fs::write(&path, "a\r\né🙂\nend")?;
        let mut used = 0;
        let lines = read_lines_counted(&path, 1, 6, &mut used)?;
        assert_eq!(lines, ["a"]);
        assert_eq!(used, 6);
        assert_eq!(read_lines(&path, 3, 6)?, ["a"]);
        assert_eq!(read_lines(&path, 3, 10)?, ["a", "é🙂"]);
        assert_eq!(read_lines(&path, 3, 13)?, ["a", "é🙂", "end"]);
        Ok(())
    }

    #[test]
    fn read_head_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("empty");
        File::create(&path).unwrap();

        let bytes = read_head(&path, 10).unwrap();
        assert!(bytes.is_empty());
    }

    #[test]
    fn read_head_small() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("small");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"hello").unwrap();

        let bytes = read_head(&path, 10).unwrap();
        assert_eq!(bytes, b"hello");
    }

    #[test]
    fn read_head_accepts_a_large_limit_for_a_small_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("tiny");
        std::fs::write(&path, b"tiny")?;
        assert_eq!(read_head(&path, usize::MAX)?, b"tiny");
        assert_eq!(read_head_tail(&path, usize::MAX)?, b"tiny");
        assert_eq!(read_text_capped(&path, usize::MAX)?, "tiny");
        Ok(())
    }

    #[test]
    fn read_head_can_grow_to_the_requested_limit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("large");
        let bytes = vec![b'x'; 32 * 1024];
        std::fs::write(&path, &bytes)?;
        let limit = bytes.len() - 1;
        assert_eq!(read_head(&path, limit)?, bytes[..limit]);
        assert_eq!(read_head(&path, 0)?, b"");
        Ok(())
    }

    #[test]
    fn read_head_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("limit");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"hello world").unwrap();

        let bytes = read_head(&path, 5).unwrap();
        assert_eq!(bytes, b"hello");
    }

    #[test]
    fn read_head_tail_small() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("small");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"hello").unwrap();

        let bytes = read_head_tail(&path, 10).unwrap();
        assert_eq!(bytes, b"hello");
    }

    #[test]
    fn read_head_tail_large() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("large");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"0123456789").unwrap();

        let bytes = read_head_tail(&path, 4).unwrap();
        assert_eq!(bytes, b"0189");
    }

    #[test]
    fn read_head_tail_odd() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("odd");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"0123456789").unwrap();

        let bytes = read_head_tail(&path, 5).unwrap();
        assert_eq!(bytes, b"01789");
    }

    #[test]
    fn read_lines_returns_actual_content() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("lines.txt");
        let mut f = File::create(&path).unwrap();
        writeln!(f, "first line").unwrap();
        writeln!(f, "second line").unwrap();
        writeln!(f, "third line").unwrap();

        let lines = read_lines(&path, 10, 10000).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "first line");
        assert_eq!(lines[1], "second line");
        assert_eq!(lines[2], "third line");
    }

    #[test]
    fn read_lines_respects_max_lines_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("many_lines.txt");
        let mut f = File::create(&path).unwrap();
        for i in 0..10 {
            writeln!(f, "line {}", i).unwrap();
        }

        let lines = read_lines(&path, 3, 10000).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], "line 0");
        assert_eq!(lines[1], "line 1");
        assert_eq!(lines[2], "line 2");
    }

    #[test]
    fn read_lines_respects_max_bytes_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("bytes_limited.txt");
        let mut f = File::create(&path).unwrap();
        for i in 0..10 {
            writeln!(f, "line {:04}", i).unwrap();
        }

        let lines = read_lines(&path, 100, 25).unwrap();
        assert_eq!(lines, ["line 0000", "line 0001"]);
    }

    #[test]
    fn read_lines_bytes_accumulate_correctly() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("accumulate.txt");
        let mut f = File::create(&path).unwrap();
        writeln!(f, "12345").unwrap();
        writeln!(f, "67890").unwrap();
        writeln!(f, "abcde").unwrap();
        writeln!(f, "fghij").unwrap();

        let lines = read_lines(&path, 100, 10).unwrap();
        assert_eq!(lines, ["12345"], "line terminators spend the budget");
    }

    #[test]
    fn read_lines_single_line_at_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("single.txt");
        let mut f = File::create(&path).unwrap();
        writeln!(f, "exactlyten").unwrap();

        let lines = read_lines(&path, 1, 10000).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0], "exactlyten");
    }

    #[test]
    fn read_lines_bytes_limit_stops_after_reaching_threshold() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("threshold.txt");
        let mut f = File::create(&path).unwrap();
        writeln!(f, "aaaaa").unwrap();
        writeln!(f, "bbbbb").unwrap();
        writeln!(f, "ccccc").unwrap();

        let lines = read_lines(&path, 100, 9).unwrap();
        assert_eq!(lines, ["aaaaa"]);
    }

    #[test]
    fn read_text_capped_returns_actual_content() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("text.txt");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"Hello, World!").unwrap();

        let text = read_text_capped(&path, 100).unwrap();
        assert_eq!(text, "Hello, World!");
    }

    #[test]
    fn read_text_capped_respects_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("long_text.txt");
        let mut f = File::create(&path).unwrap();
        f.write_all(b"The quick brown fox jumps over the lazy dog")
            .unwrap();

        let text = read_text_capped(&path, 9).unwrap();
        assert_eq!(text, "The quick");
    }
}
