//! Launch output probes without inheriting the developer's config or progress settings.
use std::path::Path;
use std::process::Command;

// The caller supplies an empty tokmd.toml in the disposable fixture directory.
pub(super) fn command(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("tokmd"));
    cmd.current_dir(root)
        .env("TOKMD_CONFIG", root.join("tokmd.toml"))
        .env("XDG_CONFIG_HOME", root)
        .env("APPDATA", root)
        .env("NO_COLOR", "1")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .env_remove("TOKMD_PROFILE")
        .env_remove("TOKMD_PROGRESS_EVENTS")
        .env_remove("RUST_BACKTRACE")
        .args(["--no-progress", "--config", "none"])
        .args(args);
    cmd
}
