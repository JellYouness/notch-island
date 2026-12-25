use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // Declares per-monitor scaling and the current look for message boxes.
        embed_manifest(new_manifest("NotchIsland")).expect("the manifest is valid");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
