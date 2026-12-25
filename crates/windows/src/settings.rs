//! What survives a restart: the paths on the shelf, the look and the calendars.
//! Their links give read access to them, so these are stored encrypted for
//! this Windows account. Clipboard history is never written to disk.

use island_core::calendar::{CALENDARS, Calendar, name_of};
use island_core::feature::Features;
use island_core::look::Look;
use island_core::notes::Note;
use island_core::state::App;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData};
use windows::core::PCWSTR;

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

fn path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("APPDATA")?)
            .join("NotchIsland")
            .join("settings.json"),
    )
}

/// Replaces a file in one step, so a crash cannot leave half of it behind.
pub fn write_file(path: &Path, text: &str) -> std::io::Result<()> {
    // Follow links, so that a settings file kept elsewhere is not replaced by a copy.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut name = path.clone().into_os_string();
    name.push(".new");
    std::fs::write(&name, text)?;
    std::fs::rename(&name, &path)
}

impl Settings {
    pub fn load() -> Self {
        let text = path()
            .and_then(|p| std::fs::read_to_string(p).ok())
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
                link: decrypt(v["link"].as_str()?)?,
                color: v["color"].as_u64()? as usize % CALENDARS,
                hidden: v["off"].as_bool()?,
                ..Default::default()
            })
        };
        // Up to 0.7 there was only one, without a name.
        let first = v["calendar"].as_str().and_then(decrypt).map(|link| Calendar {
            id: 1,
            name: name_of(&link).into(),
            link,
            ..Default::default()
        });
        // Up to 0.4 there was only one.
        let one = v["screen"].as_str().map(String::from);
        Self {
            shelf: strings(&v["shelf"]),
            calendars: list(&v["calendars"])
                .into_iter()
                .filter_map(calendar)
                .chain(first)
                .collect(),
            look: Look::decode(v["look"].as_str().unwrap_or_default()),
            picture: v["picture"].as_str().map(String::from),
            screens: strings(&v["screens"]).into_iter().chain(one).collect(),
            profiles: strings(&v["profiles"]),
            features: Features::decode(&strings(&v["off"])),
            notes: list(&v["notes"]).into_iter().filter_map(note).collect(),
            apps: list(&v["apps"]).into_iter().filter_map(app).collect(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = path().ok_or_else(|| std::io::Error::other("APPDATA is not set"))?;
        let calendar = |c: &Calendar| json!({ "id": c.id, "name": c.name, "color": c.color, "off": c.hidden, "link": encrypt(&c.link) });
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
        write_file(&path, &format!("{v:#}\n"))
    }
}

/// Copies out and frees what the encryption functions return.
fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    // SAFETY: Windows allocated `cbData` bytes at `pbData` for us to free.
    unsafe {
        let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(blob.pbData.cast())));
        bytes
    }
}

fn encrypt(text: &str) -> Option<String> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: text.len() as u32,
        pbData: text.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input is only read, and outlives the call.
    unsafe { CryptProtectData(&input, PCWSTR::null(), None, None, None, 0, &mut out).ok()? };
    Some(take(out).iter().map(|b| format!("{b:02x}")).collect())
}

fn decrypt(hex: &str) -> Option<String> {
    let byte = |i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    let mut bytes = (0..hex.len()).step_by(2).map(byte).collect::<Option<Vec<u8>>>()?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `encrypt`.
    unsafe { CryptUnprotectData(&input, None, None, None, None, 0, &mut out).ok()? };
    String::from_utf8(take(out)).ok()
}
