//! The pictures of a notification: the app's icon, and the sender's portrait. Only for
//! the short-lived child process that reads notifications.

use crate::system::{decode, decode_bytes};
use crate::thumbs::picture;
use crate::web;
use island_core::canvas::Image;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::Duration;
use windows::ApplicationModel::AppInfo;
use windows::Data::Xml::Dom::{XmlDocument, XmlElement};
use windows::Foundation::{Size, Uri};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::core::{HSTRING, Interface, PCSTR, w};

/// What the island keeps, which is enough for a large screen.
const SIDE: usize = 72;
/// What is asked for, because much of it may be empty.
const ASKED: u32 = 256;
/// Sharp enough on most screens.
const ENOUGH: usize = 32;
/// A portrait is a small file.
const MAX_BYTES: u64 = 8 << 20;
const PATIENCE: Duration = Duration::from_millis(1_500);

/// The app's logo as large as it comes, without the empty space around it or a square
/// behind it.
pub fn icon(app: &str, info: &AppInfo) -> Option<Image> {
    let clean = |i: Image| i.trimmed().bare().trimmed();
    let large = |i: &Image| i.w >= SIDE;
    // A logo that fills a whole square comes last: WhatsApp's own file has a green square
    // that Windows leaves out, and with Spotify it is the other way around.
    let worth = |i: &Image| (!i.is_square(), i.w.min(SIDE));
    let better = |a: Option<Image>, b: Option<Image>| match (a, b) {
        (Some(a), Some(b)) if worth(&b) > worth(&a) => Some(b),
        (a, b) => a.or(b),
    };
    let mut best = unplated(app, info).map(clean);
    if !best.as_ref().is_some_and(|i| large(i) && !i.is_square()) {
        best = better(best, own(info).map(clean));
    }
    // Explorer may have a better one, but puts a colored square behind those of the Store.
    let store = app.contains('!');
    if !best.as_ref().is_some_and(|i| large(i) || store && i.w >= ENOUGH) {
        let path = format!("shell:AppsFolder\\{app}");
        let other = picture(&path, ASKED as i32, ASKED as i32).ok().map(clean);
        best = better(best, other);
    }
    best.map(|i| i.shrunk(SIDE))
}

fn own(info: &AppInfo) -> Option<Image> {
    let side = Size {
        Width: ASKED as f32,
        Height: ASKED as f32,
    };
    let logo = info.DisplayInfo().and_then(|d| d.GetLogo(side));
    let logo = logo.and_then(|l| l.OpenReadAsync()?.join()).ok()?;
    decode(&logo, ASKED).ok()
}

/// The logo that an app from the Store brings for the taskbar, where nothing is behind it.
fn unplated(app: &str, info: &AppInfo) -> Option<Image> {
    let folder = PathBuf::from(info.Package().ok()?.InstalledPath().ok()?.to_string_lossy());
    let manifest = std::fs::read_to_string(folder.join("AppxManifest.xml")).ok()?;
    let document = XmlDocument::new().ok()?;
    let manifest = manifest.trim_start_matches('\u{feff}');
    document.LoadXml(&HSTRING::from(manifest)).ok()?;
    let read = |e: &XmlElement, name: &str| {
        let value = e.GetAttribute(&HSTRING::from(name));
        value.map(|v| v.to_string_lossy()).unwrap_or_default()
    };
    let id = app.split_once('!')?.1;
    let all = document
        .GetElementsByTagName(&HSTRING::from("Application"))
        .ok()?;
    let ours = all
        .into_iter()
        .filter_map(|e| e.cast::<XmlElement>().ok())
        .find(|e| read(e, "Id") == id)?;
    let looks = ours
        .GetElementsByTagName(&HSTRING::from("uap:VisualElements"))
        .ok()?;
    let looks: XmlElement = looks.into_iter().next()?.cast().ok()?;
    let logo = folder.join(read(&looks, "Square44x44Logo"));
    let start = format!("{}.", logo.file_stem()?.to_str()?.to_ascii_lowercase());
    // Such as "Logo.targetsize-256_altform-unplated.png".
    let size = |name: &str| -> Option<u32> {
        let rest = name.strip_prefix(&start)?;
        let other = ["contrast-", "altform-lightunplated"]
            .iter()
            .any(|o| rest.contains(o));
        if other || !rest.contains("altform-unplated") {
            return None;
        }
        let (_, size) = rest.split_once("targetsize-")?;
        size.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()
    };
    let files = std::fs::read_dir(logo.parent()?).ok()?.flatten();
    let best = files
        .filter_map(|f| Some((size(&f.file_name().to_str()?.to_ascii_lowercase())?, f.path())))
        .max_by_key(|f| f.0)?;
    decode_bytes(&std::fs::read(best.1).ok()?, ASKED).ok()
}

/// The picture that a notification shows in place of the app's icon, usually whoever
/// wrote it. Windows does not hand it out with the texts, but keeps it in its own list.
pub fn sender(id: u32, app: &str) -> Option<Image> {
    let (source, round) = portrait(&payload(id)?)?;
    let bytes = if source.starts_with("https://") {
        fetch(source)?
    } else {
        let file = file(&source, app)?;
        let small = std::fs::metadata(&file).ok()?.len() <= MAX_BYTES;
        small.then(|| std::fs::read(file).ok())??
    };
    let image = decode_bytes(&bytes, SIDE as u32).ok()?.shrunk(SIDE);
    Some(if round { image.round() } else { image })
}

/// A picture from the web, as WhatsApp's are. Windows fetches the same one for its own
/// pop-up. If it takes long, the notification does without.
fn fetch(link: String) -> Option<Vec<u8>> {
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(web::bytes(&link)));
    receive.recv_timeout(PATIENCE).ok()?.ok()
}

/// Where the portrait is, and whether it is meant to be round.
fn portrait(xml: &str) -> Option<(String, bool)> {
    let document = XmlDocument::new().ok()?;
    document.LoadXml(&HSTRING::from(xml)).ok()?;
    let images = document.GetElementsByTagName(&HSTRING::from("image")).ok()?;
    images.into_iter().find_map(|image| {
        let image: XmlElement = image.cast().ok()?;
        let read = |name: &str| {
            image
                .GetAttribute(&HSTRING::from(name))
                .map(|v| v.to_string_lossy())
        };
        let is = |name, value| read(name).is_ok_and(|v| v.eq_ignore_ascii_case(value));
        is("placement", "appLogoOverride").then(|| Some((read("src").ok()?, is("hint-crop", "circle"))))?
    })
}

/// The file on this PC that an address means.
fn file(source: &str, app: &str) -> Option<PathBuf> {
    let plain = |s: &str| Uri::UnescapeComponent(&HSTRING::from(s)).map(|s| s.to_string_lossy());
    let scheme = |name: &str| {
        let start = source.get(..name.len())?;
        start.eq_ignore_ascii_case(name).then(|| &source[name.len()..])
    };
    let path = if let Some(rest) = scheme("ms-appdata:///") {
        let rest = plain(rest).ok()?;
        let (kind, rest) = rest.split_once('/')?;
        let folder = match kind.to_ascii_lowercase().as_str() {
            "local" => "LocalState",
            "roaming" => "RoamingState",
            "temp" => "TempState",
            _ => return None,
        };
        let family = app.split_once('!')?.0;
        let all = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Packages");
        all.join(family).join(folder).join(rest.replace('/', "\\"))
    } else if let Some(rest) = scheme("file:///") {
        PathBuf::from(plain(rest).ok()?.replace('/', "\\"))
    } else {
        PathBuf::from(source)
    };
    is_local(&path).then_some(path)
}

/// On a drive, not on another computer, and without steps back.
fn is_local(path: &Path) -> bool {
    let mut parts = path.components();
    let on_drive = matches!(parts.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)));
    on_drive && path.is_absolute() && parts.all(|p| p != Component::ParentDir)
}

type Open = unsafe extern "system" fn(*const c_char, *mut *mut c_void, c_int, *const c_char) -> c_int;
type Wait = unsafe extern "system" fn(*mut c_void, c_int) -> c_int;
type Prepare = unsafe extern "system" fn(
    *mut c_void,
    *const c_char,
    c_int,
    *mut *mut c_void,
    *mut *const c_char,
) -> c_int;
type Bind = unsafe extern "system" fn(*mut c_void, c_int, i64) -> c_int;
type One = unsafe extern "system" fn(*mut c_void) -> c_int;
type Blob = unsafe extern "system" fn(*mut c_void, c_int) -> *const c_void;
type Bytes = unsafe extern "system" fn(*mut c_void, c_int) -> c_int;

/// The text a notification was made from, out of Windows' list of them. That is a
/// SQLite file, for which Windows has its own reader.
fn payload(id: u32) -> Option<String> {
    const ROW: c_int = 100;
    const READ_ONLY: c_int = 1;
    const QUERY: &CStr = c"SELECT Payload FROM Notification WHERE Id = ?1";
    let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
    let path = folder.join("Microsoft\\Windows\\Notifications\\wpndatabase.db");
    let path = CString::new(path.to_str()?).ok()?;
    // SAFETY: these are the shapes of SQLite's functions. What they open is closed at the
    // end, after the bytes were copied. SQLite takes null for a statement that failed.
    unsafe {
        let library = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let open: Open = function(library, c"sqlite3_open_v2")?;
        let wait: Wait = function(library, c"sqlite3_busy_timeout")?;
        let prepare: Prepare = function(library, c"sqlite3_prepare_v2")?;
        let bind: Bind = function(library, c"sqlite3_bind_int64")?;
        let step: One = function(library, c"sqlite3_step")?;
        let blob: Blob = function(library, c"sqlite3_column_blob")?;
        let bytes: Bytes = function(library, c"sqlite3_column_bytes")?;
        let finalize: One = function(library, c"sqlite3_finalize")?;
        let close: One = function(library, c"sqlite3_close")?;
        let (mut list, mut query) = (std::ptr::null_mut(), std::ptr::null_mut());
        let mut found = None;
        if open(path.as_ptr(), &mut list, READ_ONLY, std::ptr::null()) == 0 {
            wait(list, 300);
            prepare(list, QUERY.as_ptr(), -1, &mut query, std::ptr::null_mut());
            if !query.is_null() && bind(query, 1, id as i64) == 0 && step(query) == ROW {
                let (start, length) = (blob(query, 0), bytes(query, 0));
                if !start.is_null() && length > 0 {
                    let all = std::slice::from_raw_parts(start.cast::<u8>(), length as usize);
                    found = Some(String::from_utf8_lossy(all).into_owned());
                }
            }
            finalize(query);
        }
        close(list);
        found
    }
}

/// # Safety
/// `F` must be the function's shape.
unsafe fn function<F: Copy>(library: HMODULE, name: &CStr) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    // SAFETY: a function's address, which is as large as `F`.
    unsafe {
        let address = GetProcAddress(library, PCSTR(name.as_ptr().cast()))?;
        Some(std::mem::transmute_copy(&address))
    }
}
