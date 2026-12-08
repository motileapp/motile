// whisper.cpp's Metal code asks which macOS it runs on, which clang answers with a function of its
// own runtime library. Rust links without that library, so it is added here.
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_METAL");
    let metal = std::env::var_os("CARGO_FEATURE_METAL").is_some();
    if !metal || std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let output = Command::new("clang").arg("--print-runtime-dir").output().expect("clang runs");
    let dir = String::from_utf8(output.stdout).expect("clang names its runtime folder");
    println!("cargo:rustc-link-search=native={}", dir.trim());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
