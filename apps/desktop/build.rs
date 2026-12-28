//! Gives the Windows program its icon and version.

fn main() {
    println!("cargo::rerun-if-changed=assets/marginalia.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/marginalia.ico")
        .set("ProductName", "Marginalia")
        .set("FileDescription", "Marginalia")
        .compile()
        .expect("the Windows SDK's resource compiler");
}
