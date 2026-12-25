use embed_manifest::{embed_manifest, new_manifest};
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=jazeera-notch.ico");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
    // Declares per-monitor scaling and the current look for message boxes.
    embed_manifest(new_manifest("NotchIsland")).expect("the manifest is valid");

    // The icon, and what Windows shows as the program's name and version.
    let var = |name| std::env::var(name).expect("cargo sets this");
    let version = var("CARGO_PKG_VERSION");
    let icon = Path::new(&var("CARGO_MANIFEST_DIR")).join("jazeera-notch.ico");
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "FileDescription", "Jazeera Notch"
            VALUE "ProductName", "Jazeera Notch"
            VALUE "FileVersion", "{version}"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 1200
    END
END
"#,
        icon = icon.display().to_string().replace('\\', "/"),
        numbers = version.replace('.', ","),
    );
    let file = Path::new(&var("OUT_DIR")).join("jazeera-notch.rc");
    std::fs::write(&file, script).expect("the build folder can be written to");
    embed_resource::compile(&file, embed_resource::NONE)
        .manifest_required()
        .expect("the resource compiler works");
}
