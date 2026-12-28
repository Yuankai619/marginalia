//! The ScreenCaptureKit bridge is a static Swift library. Its runtime search path
//! only applies to its own crate. Link its compatibility libraries from the active
//! Xcode toolchain, and load Swift from the operating system in the test binary.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    #[cfg(target_os = "macos")]
    {
        use std::{path::Path, process::Command};

        println!("cargo::rerun-if-env-changed=DEVELOPER_DIR");
        let output = Command::new("xcrun").args(["--find", "swiftc"]).output().expect("xcrun is required");
        assert!(output.status.success(), "cannot find the Swift compiler");
        let compiler = String::from_utf8(output.stdout).expect("invalid Swift compiler path");
        let usr = Path::new(compiler.trim()).ancestors().nth(2).expect("invalid Xcode toolchain");
        println!("cargo::rustc-link-search=native={}", usr.join("lib/swift/macosx").display());
        println!("cargo::rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    }
}
