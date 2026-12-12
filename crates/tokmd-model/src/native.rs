//! Render native report names for checked file and in-memory receipts.

use std::path::Path;

/// Render a native report path without reinterpreting characters within file names.
pub fn native_report_path(path: &Path, strip_prefix: Option<&Path>) -> std::io::Result<String> {
    let prefix = validated_prefix(strip_prefix)?;
    render_source_path(path, prefix)
}

pub(super) fn validated_prefix(prefix: Option<&Path>) -> std::io::Result<Option<&Path>> {
    prefix
        .map(|value| tokmd_io_port::validate_source_path(value).map(Path::new))
        .transpose()
        .map_err(invalid_source_path)
}

pub(super) fn render_source_path(
    path: &Path,
    strip_prefix: Option<&Path>,
) -> std::io::Result<String> {
    let path = path.strip_prefix(".").unwrap_or(path);
    let relative = strip_prefix.and_then(|prefix| {
        let prefix = prefix.strip_prefix(".").unwrap_or(prefix);
        path.strip_prefix(prefix).ok()
    });
    let path = relative
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(path);

    tokmd_io_port::source_path_label(path).map_err(invalid_source_path)
}

fn invalid_source_path(error: tokmd_io_port::UnsupportedSourcePath) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, error)
}
