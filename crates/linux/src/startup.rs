//! Starting at login, and the entry in the desktop's list of apps.

use crate::settings::{folder, write_file};
use crate::update::program;
use std::path::PathBuf;

const ICON: &[u8] = include_bytes!("../jazeera-notch.png");
const NAME: &str = "jazeera-notch";

fn autostart() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config").join(format!("autostart/{NAME}.desktop"))
}

/// A command line in the way that desktop entries need it.
fn quoted(program: &str) -> String {
    let mut out = String::from("\"");
    for c in program.chars() {
        match c {
            // The entry is read twice, and each time takes away one of these.
            '\\' => out.push_str("\\\\\\\\"),
            '"' | '`' | '$' => out.extend(["\\\\", c.encode_utf8(&mut [0; 4])]),
            '%' => out.push_str("%%"),
            c => out.push(c),
        }
    }
    out + "\""
}

fn entry(program: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Jazeera Notch\n\
         Comment=A small island at the top of the screen\nExec={}\nIcon={NAME}\nTerminal=false\n\
         Categories=Utility;\nStartupNotify=false\n",
        quoted(program)
    )
}

/// Whether the island starts at login. Desktops turn an entry off with a line in it.
pub fn on() -> bool {
    std::fs::read_to_string(autostart()).is_ok_and(|text| {
        !text.lines().any(|l| {
            let l = l.replace(' ', "").to_ascii_lowercase();
            l == "hidden=true" || l == "x-gnome-autostart-enabled=false"
        })
    })
}

pub fn set(on: bool) -> Result<(), String> {
    let result = if on {
        write_file(
            &autostart(),
            entry(&program()?.to_string_lossy()).as_bytes(),
            0o644,
        )
    } else {
        std::fs::remove_file(autostart())
    };
    result.map_err(|e| e.to_string())
}

/// Puts the island into the list of apps, where the person looks for it after quitting,
/// and keeps both entries right when the program has moved.
pub fn register() {
    let Ok(program) = program() else { return };
    // A package brings its own entry.
    if program.starts_with("/usr") || program.starts_with("/opt") {
        return;
    }
    let share = folder("XDG_DATA_HOME", ".local/share");
    let text = entry(&program.to_string_lossy());
    let put = |path: PathBuf, bytes: &[u8]| {
        if std::fs::read(&path).ok().as_deref() != Some(bytes) {
            let _ = write_file(&path, bytes, 0o644);
        }
    };
    put(
        share.join(format!("applications/{NAME}.desktop")),
        text.as_bytes(),
    );
    put(share.join(format!("icons/hicolor/256x256/apps/{NAME}.png")), ICON);
    if on() {
        put(autostart(), text.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn odd_paths_stay_one_word() {
        assert_eq!(quoted("/a b/c"), "\"/a b/c\"");
        assert_eq!(quoted("/50%/$x"), "\"/50%%/\\\\$x\"");
    }
}
