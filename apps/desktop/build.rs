//! Platform resources and runtime paths for the desktop executable.

fn main() {
    println!("cargo::rerun-if-changed=assets/marginalia.ico");
    // The Swift bridge's own rpath is not inherited by dependent executables.
    #[cfg(target_os = "macos")]
    println!("cargo::rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/marginalia.ico")
        .set("ProductName", "Marginalia")
        .set("FileDescription", "Marginalia")
        .compile()
        .expect("the Windows SDK's resource compiler");
}
