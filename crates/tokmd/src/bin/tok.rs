#![forbid(unsafe_code)]

use std::io::Write;

fn main() {
    if let Err(err) = tokmd::run() {
        // With 2>&1 the diagnostic may go to the same failed pipe.
        writeln!(std::io::stderr().lock(), "{}", tokmd::format_error(&err)).unwrap_or_default();
        std::process::exit(tokmd::exit_code(&err));
    }
}
