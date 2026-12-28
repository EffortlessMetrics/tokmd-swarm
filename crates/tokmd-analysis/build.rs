fn main() {
    // This script reads no package files. Fixture edits must not rebuild the library.
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(fuzzing)");
}
