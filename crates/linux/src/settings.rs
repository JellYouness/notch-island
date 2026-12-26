//! What survives a restart: the paths on the shelf, the look, notes and the calendars.
//! The file is only readable for the person whose it is, because a calendar's link
//! gives access to it. Clipboard history is never written to disk.

use island_core::calendar::{CALENDARS, Calendar};
use island_core::feature::Features;
use island_core::look::Look;
use island_core::notes::Note;
use island_core::state::App;
use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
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
    /// The apps that have sent notifications.
    pub apps: Vec<App>,
}

pub fn home() -> PathBuf {
    std::env::home_dir().unwrap_or_else(|| "/".into())
}

/// A folder of the desktop's standard, by its variable and its usual place.
pub fn folder(variable: &str, usual: &str) -> PathBuf {
    let set = std::env::var_os(variable).map(PathBuf::from);
    // The standard says to ignore any other.
    set.filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(usual))
}

fn path() -> PathBuf {
    folder("XDG_CONFIG_HOME", ".config").join("jazeera-notch/settings.json")
}

/// Replaces a file in one step, so a crash cannot leave half of it behind. A new file
/// gets the permissions `mode`, and one that exists keeps its own.
pub fn write_file(path: &Path, bytes: &[u8], mode: u32) -> std::io::Result<()> {
    // Follow links, so that a settings file kept elsewhere is not replaced by a copy.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mode = std::fs::metadata(&path).map_or(mode, |m| m.permissions().mode() & 0o7777);
    let mut name = path.clone().into_os_string();
    name.push(".new");
    // One that was left behind may have other permissions.
    let _ = std::fs::remove_file(&name);
    let mut options = std::fs::OpenOptions::new();
    let mut file = options.write(true).create_new(true).mode(mode).open(&name)?;
    let written = file.write_all(bytes).and_then(|_| {
        file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        std::fs::rename(&name, &path)
    });
    written.inspect_err(|_| drop(std::fs::remove_file(&name)))
}

impl Settings {
    pub fn load() -> Self {
        Self::read(&std::fs::read_to_string(path()).unwrap_or_default())
    }

    fn read(text: &str) -> Self {
        let v: Value = serde_json::from_str(text).unwrap_or_default();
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
        let app = |v: Value| {
            Some(App {
                id: v["id"].as_str()?.into(),
                name: v["name"].as_str()?.into(),
                muted: v["off"].as_bool()?,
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
            apps: list(&v["apps"]).into_iter().filter_map(app).collect(),
        }
    }

    fn write(&self) -> String {
        let calendar = |c: &Calendar| json!({ "id": c.id, "name": c.name, "color": c.color, "off": c.hidden, "link": c.link });
        let note = |n: &Note| json!({ "text": n.text, "done": n.done });
        let app = |a: &App| json!({ "id": a.id, "name": a.name, "off": a.muted });
        let v = json!({
            "shelf": self.shelf,
            "calendars": self.calendars.iter().map(calendar).collect::<Vec<_>>(),
            "look": self.look.encode(),
            "picture": self.picture,
            "screens": self.screens,
            "profiles": self.profiles,
            "off": self.features.encode(),
            "notes": self.notes.iter().map(note).collect::<Vec<_>>(),
            "apps": self.apps.iter().map(app).collect::<Vec<_>>(),
        });
        format!("{v:#}\n")
    }

    pub fn save(&self) -> std::io::Result<()> {
        write_file(&path(), self.write().as_bytes(), 0o600)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_saving() {
        let settings = Settings {
            shelf: vec!["/a b".into()],
            calendars: vec![Calendar {
                id: 7,
                name: "Work".into(),
                link: "https://x.test/a.ics".into(),
                color: 2,
                hidden: true,
                ..Default::default()
            }],
            notes: vec![Note {
                text: "é\n2".into(),
                done: Some(true),
            }],
            screens: vec!["DP-1".into()],
            ..Default::default()
        };
        let text = settings.write();
        assert_eq!(Settings::read(&text).write(), text);
        assert!(Settings::read("not json").shelf.is_empty());
    }

    #[test]
    fn a_new_file_is_private_and_an_old_one_keeps_its_permissions() {
        let folder = std::env::temp_dir().join(format!("jazeera-settings-{}", std::process::id()));
        let file = folder.join("deep/settings.json");
        let mode = || std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        write_file(&file, b"1", 0o600).unwrap();
        assert_eq!(mode(), 0o600);
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        write_file(&file, b"2", 0o600).unwrap();
        assert_eq!((mode(), std::fs::read(&file).unwrap()), (0o644, b"2".to_vec()));
        // A link stays a link.
        let link = folder.join("link.json");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        write_file(&link, b"3", 0o600).unwrap();
        assert!(link.is_symlink());
        assert_eq!(std::fs::read(&file).unwrap(), b"3");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
