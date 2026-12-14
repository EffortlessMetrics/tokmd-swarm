//! Load only complete syntax inputs selected by the parser registry.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use super::{SyntaxParseOptions, SyntaxParseReceipt, parse_with};

/// Use the same policy as the in-memory parser without reading skipped files.
/// The display label can differ from the filesystem path.
pub fn parse_syntax_file(
    path: &Path,
    label: &str,
    options: SyntaxParseOptions,
) -> io::Result<SyntaxParseReceipt> {
    parse_selected_syntax_file(path, super::normalize_syntax_path(label), None, options)
}

/// The native scanner has already rendered the label. Preserve its literal
/// filename bytes and choose the parser by the target of an explicit alias.
pub fn parse_selected_syntax_file(
    path: &Path,
    label: String,
    original_name: Option<&str>,
    options: SyntaxParseOptions,
) -> io::Result<SyntaxParseReceipt> {
    let file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(io::Error::other("expected a regular syntax input"));
    }
    let bytes = usize::try_from(metadata.len())
        .map_err(|_| io::Error::other("syntax input size is not representable"))?;
    parse_with(label, original_name, bytes, options, || {
        read_source(&file, bytes)
    })
}

fn read_source(file: &File, bytes: usize) -> io::Result<String> {
    // Growth cannot spend more than the admitted size. Reject a partial tree
    // when a source shrinks or grows between observation and parsing.
    let mut source = String::with_capacity(bytes.min(64 * 1024));
    file.take(bytes as u64).read_to_string(&mut source)?;
    if source.len() != bytes || file.metadata()?.len() != bytes as u64 {
        return Err(io::Error::other("syntax input changed size while reading"));
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ast::parse_syntax_receipt;
    use std::io::{Seek, Write};

    #[test]
    fn file_and_memory_receipts_match_on_both_sides_of_the_byte_limit() -> io::Result<()> {
        let source = "fn café() {}";
        let file = tempfile::NamedTempFile::new()?;
        std::fs::write(file.path(), source)?;
        for label in ["ok.rs", "generated/ok.rs", "ok.txt", "vendor/b.py"] {
            for max_bytes in [0, source.len() - 1, source.len(), usize::MAX] {
                for skip_generated_vendor in [true, false] {
                    let options = SyntaxParseOptions {
                        max_bytes,
                        skip_generated_vendor,
                    };
                    assert_eq!(
                        parse_syntax_file(file.path(), label, options)?,
                        parse_syntax_receipt(label, source, options),
                        "{label} with {options:?}"
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn changed_lengths_do_not_admit_incomplete_trees_or_extra_bytes() -> io::Result<()> {
        let mut file = tempfile::tempfile()?;
        file.write_all(b"abcdef")?;
        for recorded in [0, 3, 8] {
            file.rewind()?;
            let Err(err) = read_source(&file, recorded) else {
                return Err(io::Error::other("accepted a changed source"));
            };
            assert!(err.to_string().contains("changed size"));
            assert_eq!(file.stream_position()?, recorded.min(6) as u64);
        }
        Ok(())
    }

    #[test]
    fn advisory_policy_does_not_invoke_the_loader() -> io::Result<()> {
        let options = SyntaxParseOptions {
            max_bytes: 1,
            ..Default::default()
        };
        for (name, size) in [("a.rs", 2), ("b.zip", 1), ("vendor/c.py", 1)] {
            let receipt = parse_with(name.to_owned(), None, size, options, || {
                Err::<String, _>(io::Error::other("read a skipped file"))
            })?;
            assert_eq!(receipt.source_bytes, size);
            assert!(receipt.status.is_advisory());
        }
        Ok(())
    }
}
