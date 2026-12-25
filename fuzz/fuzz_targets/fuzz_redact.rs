//! Exercise the same safe-suffix and hashing rules as the format tests.

#![no_main]
use libfuzzer_sys::fuzz_target;

#[path = "../../crates/tokmd-format/tests/test_redaction_leak.rs"]
mod contract;

const MAX_INPUT_SIZE: usize = 64 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() <= MAX_INPUT_SIZE
        && let Ok(input) = std::str::from_utf8(data)
    {
        contract::check_redaction(input);
    }
});
