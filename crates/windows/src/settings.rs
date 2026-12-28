//! What survives a restart: the paths on the shelf, the look and the calendars.
//! Their links give read access to them, so these are stored encrypted for
//! this Windows account. So are the clipboard history and the past notifications,
//! each in a file of its own, which is there only while the person wants it kept.

use island_core::calendar::{CALENDARS, Calendar, name_of};
use island_core::canvas::Image;
use island_core::feature::Features;
use island_core::look::Look;
use island_core::notes::Note;
use island_core::state::{App, Focus, Notice, Page, Run};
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
    /// The notes were on show, not the things to do.
    pub plain: bool,
    pub focus: Focus,
    /// The page the island was left on.
    pub page: Page,
    /// The apps that have sent notifications.
    pub apps: Vec<App>,
}

fn path(file: &str) -> std::io::Result<PathBuf> {
    let folder = std::env::var_os("APPDATA").ok_or_else(|| std::io::Error::other("APPDATA is not set"))?;
    Ok(PathBuf::from(folder).join("NotchIsland").join(file))
}

const SETTINGS: &str = "settings.json";
const CLIPS: &str = "clipboard.bin";
const NOTICES: &str = "notifications.bin";

/// Replaces a file in one step, so a crash cannot leave half of it behind.
pub fn write_file(path: &Path, content: impl AsRef<[u8]>) -> std::io::Result<()> {
    // Follow links, so that a settings file kept elsewhere is not replaced by a copy.
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut name = path.clone().into_os_string();
    name.push(".new");
    std::fs::write(&name, content)?;
    std::fs::rename(&name, &path)
}

impl Settings {
    pub fn load() -> Self {
        let text = path(SETTINGS)
            .and_then(std::fs::read_to_string)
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
        let f = &v["focus"];
        let focus = Focus {
            on_break: f["break"].as_bool().unwrap_or_default(),
            minutes: f["minutes"].as_u64().unwrap_or(Focus::default().minutes),
            run: match (f["ends"].as_u64(), f["left"].as_u64()) {
                (Some(ends), _) => Run::Running { ends },
                (_, Some(left)) => Run::Paused { left },
                _ => Run::Stopped,
            },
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
            plain: v["plain"].as_bool().unwrap_or_default(),
            focus,
            page: v["page"].as_str().and_then(Page::named).unwrap_or_default(),
            apps: list(&v["apps"]).into_iter().filter_map(app).collect(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = path(SETTINGS)?;
        let (ends, left) = match self.focus.run {
            Run::Running { ends } => (Some(ends), None),
            Run::Paused { left } => (None, Some(left)),
            Run::Stopped => (None, None),
        };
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
            "plain": self.plain,
            "focus": { "minutes": self.focus.minutes, "break": self.focus.on_break, "ends": ends, "left": left },
            "page": self.page.name(),
            "apps": self.apps.iter().map(app).collect::<Vec<_>>(),
        });
        write_file(&path, format!("{v:#}\n"))
    }
}

/// The clipboard history of the last time.
pub fn load_clips() -> Vec<String> {
    serde_json::from_slice(&load_secret(CLIPS)).unwrap_or_default()
}

/// Without any the file goes away too.
pub fn save_clips(clips: &[String]) -> std::io::Result<()> {
    save_secret(CLIPS, (!clips.is_empty()).then(|| json!(clips)))
}

/// The past notifications, and the pictures of their apps.
pub fn load_notices() -> (Vec<Notice>, Vec<(String, Image)>) {
    let v: Value = serde_json::from_slice(&load_secret(NOTICES)).unwrap_or_default();
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let notice = |v: Value| {
        let text = |key: &str| v[key].as_str().map(String::from);
        Some(Notice {
            app: text("app")?,
            name: text("name")?,
            title: text("title")?,
            text: text("text")?,
            at: v["at"].as_u64()?,
        })
    };
    let icon = |v: Value| Some((v["app"].as_str()?.into(), read_image(&v)?));
    (
        list(&v["all"]).into_iter().filter_map(notice).collect(),
        list(&v["icons"]).into_iter().filter_map(icon).collect(),
    )
}

/// Without any the file goes away too.
pub fn save_notices(notices: &[Notice], icons: &[(String, Image)]) -> std::io::Result<()> {
    let notice =
        |n: &Notice| json!({ "app": n.app, "name": n.name, "title": n.title, "text": n.text, "at": n.at });
    let icon = |(app, image): &(String, Image)| {
        let mut v = json!({ "app": app });
        write_image(&mut v, image);
        v
    };
    let used = icons.iter().filter(|i| notices.iter().any(|n| n.app == i.0));
    let all = || {
        json!({
            "all": notices.iter().map(notice).collect::<Vec<_>>(),
            "icons": used.map(icon).collect::<Vec<_>>(),
        })
    };
    save_secret(NOTICES, (!notices.is_empty()).then(all))
}

pub fn write_image(v: &mut Value, image: &Image) {
    (v["w"], v["h"]) = (image.w.into(), image.h.into());
    let pixels = image.px.iter().map(|p| format!("{p:08x}"));
    v["icon"] = pixels.collect::<String>().into();
}

pub fn read_image(v: &Value) -> Option<Image> {
    let (w, h) = (v["w"].as_u64()? as usize, v["h"].as_u64()? as usize);
    let text = v["icon"].as_str()?;
    let pixel = |i| u32::from_str_radix(text.get(i * 8..i * 8 + 8)?, 16).ok();
    let px = (0..w * h).map(pixel).collect::<Option<Vec<u32>>>()?;
    Some(Image { w, h, px })
}

fn load_secret(file: &str) -> Vec<u8> {
    let bytes = path(file).and_then(std::fs::read).unwrap_or_default();
    unprotect(bytes).unwrap_or_default()
}

/// Replaces an encrypted file, or removes it.
fn save_secret(file: &str, content: Option<Value>) -> std::io::Result<()> {
    let path = path(file)?;
    let Some(content) = content else {
        return match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    };
    let secret = protect(content.to_string().as_bytes());
    write_file(&path, secret.ok_or_else(std::io::Error::last_os_error)?)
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

/// Makes it readable for this Windows account only.
fn protect(bytes: &[u8]) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: the input is only read, and outlives the call.
    unsafe { CryptProtectData(&input, PCWSTR::null(), None, None, None, 0, &mut out).ok()? };
    Some(take(out))
}

fn unprotect(mut bytes: Vec<u8>) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_mut_ptr(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe { CryptUnprotectData(&input, None, None, None, None, 0, &mut out).ok()? };
    Some(take(out))
}

fn encrypt(text: &str) -> Option<String> {
    let bytes = protect(text.as_bytes())?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn decrypt(hex: &str) -> Option<String> {
    let byte = |i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    let bytes = (0..hex.len()).step_by(2).map(byte).collect::<Option<_>>()?;
    String::from_utf8(unprotect(bytes)?).ok()
}
