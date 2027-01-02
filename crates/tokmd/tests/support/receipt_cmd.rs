//! Isolate CLI receipt fixtures from ancestor tokmd.toml and color preferences.
use std::{path::Path, process::Command};

#[path = "scoped.rs"]
mod scoped;

pub(super) fn command(root: &Path) -> Command {
    // --config none only disables tokei discovery. Pin tokmd's own config
    // outside the scanned input so it contributes no additional file.
    let config = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/no-overrides.toml");
    let mut command = scoped::command(root);
    command
        .env("TOKMD_CONFIG", config)
        .env("APPDATA", root)
        .env("LOCALAPPDATA", root)
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR");
    command
}
