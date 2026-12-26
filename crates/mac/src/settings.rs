//! What survives a restart: the paths on the shelf, the look, the notes and the
//! calendars. The links of calendars give read access to them, so nobody else on this
//! Mac may read the file. Clipboard history is never written to disk.

use island_core::calendar::{CALENDARS, Calendar};
use island_core::feature::Features;
use island_core::look::Look;
use island_core::notes::Note;
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub struct Settings {
    pub shelf: Vec<String>,
    pub calendars: Vec<Calendar>,
    pub look: Look,
    /// The picture behind the island, for the style that shows one.
    pub picture: Option<String>,
    /// The names of the screens with an island, if not only the main one.
    pub screens: Vec<String>,
    /// Settings files of Claude Code and Codex that the person pointed to.
    pub profiles: Vec<String>,
    pub features: Features,
    pub notes: Vec<Note>,
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// Our own folder, which only this account can open.
pub fn folder() -> Option<PathBuf> {
    // A test must not touch the settings of the person at the computer.
    let path = match std::env::var_os("JAZEERA_NOTCH_FOLDER") {
        Some(path) => path.into(),
        None => home()?.join("Library/Application Support/Jazeera Notch"),
    };
    let made = std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path);
    made.ok().map(|_| path)
}

/// Replaces a file in one step, so a crash cannot leave half of it behind. One that is
/// there keeps its permissions, and a new one gets `mode`.
pub fn write_file(path: &Path, text: &str, mode: u32) -> std::io::Result<()> {
    // Follow links, so that a settings file kept elsewhere is not replaced by a copy.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut name = path.clone().into_os_string();
    name.push(".new");
    let _ = std::fs::remove_file(&name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&name)?;
    if let Ok(before) = std::fs::metadata(&path) {
        file.set_permissions(before.permissions())?;
    }
    file.write_all(text.as_bytes())?;
    std::fs::rename(&name, &path)
}

impl Settings {
    pub fn load() -> Self {
        let text = folder()
            .and_then(|p| std::fs::read_to_string(p.join("settings.json")).ok())
            .unwrap_or_default();
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        let strings = |v: &Value| -> Vec<String> {
            let all = v.as_array().into_iter().flatten();
            all.filter_map(|p| p.as_str().map(String::from)).collect()
        };
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let note = |v: Value| {
            Some(Note {
                text: v["text"].as_str()?.into(),
                done: v["done"].as_bool(),
            })
        };
        let calendar = |v: Value| {
            Some(Calendar {
                id: v["id"].as_u64()?,
                name: v["name"].as_str()?.into(),
                link: v["link"].as_str()?.into(),
                color: v["color"].as_u64()? as usize % CALENDARS,
                hidden: v["off"].as_bool()?,
                ..Default::default()
            })
        };
        Self {
            shelf: strings(&v["shelf"]),
            calendars: list(&v["calendars"]).into_iter().filter_map(calendar).collect(),
            look: Look::decode(v["look"].as_str().unwrap_or_default()),
            picture: v["picture"].as_str().map(String::from),
            screens: strings(&v["screens"]),
            profiles: strings(&v["profiles"]),
            features: Features::decode(&strings(&v["off"])),
            notes: list(&v["notes"]).into_iter().filter_map(note).collect(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let folder = folder().ok_or_else(|| std::io::Error::other("its folder could not be made"))?;
        let calendar = |c: &Calendar| json!({ "id": c.id, "name": c.name, "color": c.color, "off": c.hidden, "link": c.link });
        let note = |n: &Note| json!({ "text": n.text, "done": n.done });
        let v = json!({
            "shelf": self.shelf,
            "calendars": self.calendars.iter().map(calendar).collect::<Vec<_>>(),
            "look": self.look.encode(),
            "picture": self.picture,
            "screens": self.screens,
            "profiles": self.profiles,
            "off": self.features.encode(),
            "notes": self.notes.iter().map(note).collect::<Vec<_>>(),
        });
        write_file(&folder.join("settings.json"), &format!("{v:#}\n"), 0o600)
    }
}
