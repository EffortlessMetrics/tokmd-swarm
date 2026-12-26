//! Exercise the xtask binary that Cargo built for this test run. Starting
//! another Cargo build here can replace the executable under a parallel test.
use std::process::Command;
use std::sync::Mutex;

pub(super) fn run_xtask(args: &[&str]) -> std::io::Result<(String, String, bool)> {
    // The docs command runs Cargo for each help block. Within one test
    // binary, concurrent docs probes can replace tokmd mid-launch (ETXTBSY).
    // Other commands, including the launcher replacement test, stay parallel.
    static DOCS: Mutex<()> = Mutex::new(());
    let _docs = if args.first() == Some(&"docs") {
        Some(
            DOCS.lock()
                .map_err(|_| std::io::Error::other("docs test lock poisoned"))?,
        )
    } else {
        None
    };
    let output = Command::new(env!("CARGO_BIN_EXE_xtask"))
        .args(args)
        .current_dir(super::workspace_root())
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    Ok((stdout, stderr, output.status.success()))
}
