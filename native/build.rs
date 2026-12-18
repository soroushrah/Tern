//! The window's Info.plist, carried in a development build (the app bundle has its own).

fn main() {
    // the web panel may load plain-http pages (dev servers, staging sites): App Transport Security for web views only.
    // In the app bundle this is in Info.plist; a development build carries it in the program itself.
    #[cfg(target_os = "macos")] {
        let plist = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets/embedded-Info.plist");
        println!("cargo:rerun-if-changed={}", plist.display());
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
    }
    println!("cargo:rerun-if-changed=build.rs");
}
