fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // The bindings name many frameworks. One that nothing uses would still be loaded.
        println!("cargo:rustc-link-arg-bins=-Wl,-dead_strip_dylibs");
    }
}
