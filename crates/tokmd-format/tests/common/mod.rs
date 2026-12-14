/// Verify the tool version before masking it. Keep the original JSON byte
/// order so the snapshot still checks where the version appears and how the
/// rest of the document is formatted.
pub fn cyclonedx_snapshot(output: &str) -> String {
    const TOOL_VERSION: &str = concat!("\"version\": \"", env!("CARGO_PKG_VERSION"), "\"");
    assert_eq!(
        output.matches(TOOL_VERSION).count(),
        1,
        "expected one CycloneDX tool version matching this build"
    );
    output.replacen(TOOL_VERSION, r#""version": "[tool-version]""#, 1)
}
