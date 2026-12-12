//! Exercise the stdout boundary through the real executable in one test target.

#[path = "cli_stdout/analysis.rs"]
mod analysis;
#[path = "cli_stdout/badge.rs"]
mod badge;
#[path = "cli_stdout/check_ignore.rs"]
mod check_ignore;
#[path = "cli_stdout/commands.rs"]
mod commands;
#[path = "cli_stdout/completions.rs"]
mod completions;
#[path = "cli_stdout/diff.rs"]
mod diff;

#[cfg(feature = "git")]
mod common;

use std::io::{self, Read};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

fn tokmd(root: &std::path::Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_tokmd"));
    for (name, _) in std::env::vars_os() {
        let key = name.to_string_lossy();
        if key.starts_with("TOKMD_") || key.starts_with("GIT_") {
            cmd.env_remove(name);
        }
    }
    let config = root.join("tokmd.toml");
    if config.exists() {
        cmd.env("TOKMD_CONFIG", &config)
            .env("GIT_CONFIG_GLOBAL", &config);
    }
    cmd.current_dir(root)
        .env("XDG_CONFIG_HOME", root)
        .env("APPDATA", root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("NO_COLOR", "1")
        .env_remove("RUST_BACKTRACE")
        .env_remove("CLICOLOR_FORCE")
        .env_remove("FORCE_COLOR")
        .arg("--no-progress")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

fn drain<R: Read>(stream: Option<R>) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    if let Some(mut stream) = stream {
        stream.read_to_end(&mut bytes)?;
    }
    Ok(bytes)
}

fn finish(command: &mut Command) -> io::Result<Output> {
    let mut child = command.spawn()?;
    // Drain while the child runs: HTML/JSON can exceed the pipe's capacity.
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout = std::thread::spawn(move || drain(stdout));
    let stderr = std::thread::spawn(move || drain(stderr));
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait()?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("timed out: {command:?}"),
            ));
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    Ok(Output {
        status,
        stdout: stdout
            .join()
            .map_err(|_| io::Error::other("stdout reader failed"))??,
        stderr: stderr
            .join()
            .map_err(|_| io::Error::other("stderr reader failed"))??,
    })
}
