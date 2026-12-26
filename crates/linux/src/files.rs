//! Pictures: covers, file previews, app icons and the wallpaper. All are read in a
//! short-lived child process, because decoding takes many times the memory that the
//! small result needs.

use crate::calendar::now;
use crate::event::{Event, Heard, Notify};
use crate::settings::{folder, home};
use crate::web;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader};
use island_core::canvas::Image;
use island_core::look::{STYLES, Style};
use island_core::view::BACKDROP;
use md5::{Digest, Md5};
use resvg::{tiny_skia, usvg};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const ARG: &str = "picture";
/// Covers are kept at this size, enough for the island at 200% scaling.
const ART_SIDE: u32 = 112;
/// Enough for the longest side of a backdrop at 200% scaling.
const PICTURE_SIDE: u32 = 1020;
const MAX_BYTES: usize = 64 * 1024 * 1024;

/// A setting of the desktop, without its quotes.
pub fn setting(schema: &str, key: &str) -> Option<String> {
    let out = Command::new("gsettings")
        .args(["get", schema, key])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim().trim_matches(['\'', '"']);
    (out.status.success() && !text.is_empty()).then(|| text.into())
}

fn desktop() -> String {
    let name = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    name.to_ascii_lowercase()
}

// What the island asks for.

fn picture(args: &[&str]) -> Option<Image> {
    let mut all = vec![ARG];
    all.extend(args);
    unpack(&web::child(&all).ok()?)
}

pub fn load_art(notify: &Notify, address: String) {
    notify.later(move || {
        let image = picture(&["cover", &address]);
        Event::Art(address, image)
    });
}

pub fn load_thumbs(notify: &Notify, paths: Vec<String>, (w, h): (u32, u32)) {
    let ours = notify.clone();
    let mut paths = paths.into_iter();
    let Some(last) = paths.next_back() else { return };
    let one = move |path: String| {
        let image = picture(&["file", &path, &w.to_string(), &h.to_string()]);
        Event::Thumb {
            path,
            image: image.unwrap_or_default(),
        }
    };
    notify.later(move || {
        for path in paths {
            ours.send(one(path));
        }
        one(last)
    });
}

/// Which part of a screen's wallpaper is behind the island, all as shares of the screen's size.
#[derive(Clone, Copy)]
pub struct Spot {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// The screen's width for a height of 1.
    pub shape: f32,
}

pub fn load_wallpaper(notify: &Notify, screen: String, spot: Spot, style: Style) {
    notify.later(move || {
        let place = [spot.x, spot.y, spot.w, spot.h, spot.shape].map(|v| v.to_string());
        let mut args = vec!["wallpaper", style.name()];
        args.extend(place.iter().map(String::as_str));
        Event::Backdrop(screen, picture(&args))
    });
}

pub fn load_picture(notify: &Notify, path: String) {
    notify.later(move || Event::Picture(picture(&["fill", &path])));
}

/// Finds the icon of a notification, and drops it if the person does not want to be
/// disturbed. `side` is that of the icon in pixels.
pub fn load_notice(notify: &Notify, mut heard: Heard, icon: String, side: u32) {
    let ours = notify.clone();
    let work = move || {
        let out = web::child(&[ARG, "notice", &icon, &side.to_string()]);
        // Silent only if it says so. Without an icon it is still news.
        if out.as_ref().is_err_and(|e| e == QUIET) {
            return;
        }
        if heard.icon.is_none() {
            heard.icon = out.ok().and_then(|bytes| unpack(&bytes));
        }
        ours.send(Event::Heard(heard));
    };
    let _ = std::thread::Builder::new().stack_size(128 * 1024).spawn(work);
}

const QUIET: &str = "quiet";

fn pack(image: &Image) -> Vec<u8> {
    let sides = [image.w as u32, image.h as u32];
    sides
        .iter()
        .chain(&image.px)
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

fn unpack(bytes: &[u8]) -> Option<Image> {
    let (numbers, _) = bytes.as_chunks::<4>();
    let mut numbers = numbers.iter().map(|b| u32::from_le_bytes(*b));
    let (w, h) = (numbers.next()? as usize, numbers.next()? as usize);
    let px: Vec<u32> = numbers.collect();
    (w > 0 && h > 0 && px.len() == w.checked_mul(h)?).then_some(Image { w, h, px })
}

// The child process.

pub fn run(args: &[String]) -> i32 {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let number = |s: &str| s.parse::<u32>().unwrap_or(0).clamp(1, 2048);
    let image = match args[..] {
        ["cover", address] => cover(address),
        ["file", path, w, h] => preview(Path::new(path), number(w), number(h)),
        ["notice", icon, side] => {
            if quiet() {
                return web::answer(Err(QUIET.into()));
            }
            icon_file(icon, number(side)).and_then(|f| open(&f, Fit::Inside(number(side), number(side))))
        }
        ["fill", path] => open(Path::new(path), Fit::Short(PICTURE_SIDE)).map(|mut image| {
            Style::Picture.tone(&mut image);
            image.covering(BACKDROP)
        }),
        ["wallpaper", style, ref place @ ..] => {
            let place: Vec<f32> = place.iter().filter_map(|p| p.parse().ok()).collect();
            let style = STYLES.into_iter().find(|s| s.name() == style);
            style
                .zip(<[f32; 5]>::try_from(place).ok())
                .and_then(|(style, [x, y, w, h, shape])| {
                    let spot = Spot { x, y, w, h, shape };
                    behind(&open(&wallpaper()?, Fit::Short(1080))?, spot, style)
                })
        }
        _ => None,
    };
    web::answer(image.map(|i| pack(&i)).ok_or("no picture".into()))
}

/// How large a picture has to be.
#[derive(Clone, Copy)]
enum Fit {
    /// Its shorter side.
    Short(u32),
    /// Both sides, at the most.
    Inside(u32, u32),
}

impl Fit {
    fn sides(self, w: u32, h: u32) -> (u32, u32) {
        let (wide, high) = (w.max(1) as f32, h.max(1) as f32);
        let scale = match self {
            Fit::Short(side) => side as f32 / wide.min(high),
            Fit::Inside(w, h) => (w as f32 / wide).min(h as f32 / high),
        };
        // A very long picture would still be very large.
        let side = |v: f32| ((v * scale).round() as u32).clamp(1, 4096);
        (side(wide), side(high))
    }
}

fn premultiplied(image: &DynamicImage) -> Image {
    let rgba = image.to_rgba8();
    let px = rgba.pixels().map(|p| {
        let [r, g, b, a] = p.0.map(u32::from);
        let c = |v: u32| (v * a + 127) / 255;
        a << 24 | c(r) << 16 | c(g) << 8 | c(b)
    });
    Image {
        w: rgba.width() as usize,
        h: rgba.height() as usize,
        px: px.collect(),
    }
}

fn decode(bytes: &[u8], fit: Fit) -> Option<Image> {
    let start = &bytes[..bytes.len().min(1024)];
    if start.windows(4).any(|w| w == b"<svg") || start.starts_with(b"<?xml") || start.starts_with(b"\x1f\x8b")
    {
        return vector(bytes, fit);
    }
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    image.apply_orientation(orientation);
    let (w, h) = fit.sides(image.width(), image.height());
    // Small icons stay as they are, which is sharper than making them larger.
    let grows = w > image.width() && matches!(fit, Fit::Inside(..));
    Some(premultiplied(&if grows {
        image
    } else {
        image.thumbnail_exact(w, h)
    }))
}

fn vector(bytes: &[u8], fit: Fit) -> Option<Image> {
    let tree = usvg::Tree::from_data(bytes, &usvg::Options::default(), &Default::default()).ok()?;
    let size = tree.size();
    let (w, h) = fit.sides(size.width().ceil() as u32, size.height().ceil() as u32);
    let mut map = tiny_skia::Pixmap::new(w, h)?;
    let scale = tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height());
    resvg::render(&tree, scale, &mut map.as_mut());
    let px = map.pixels().iter().map(|p| {
        let c = [p.alpha(), p.red(), p.green(), p.blue()].map(u32::from);
        c[0] << 24 | c[1] << 16 | c[2] << 8 | c[3]
    });
    Some(Image {
        w: w as usize,
        h: h as usize,
        px: px.collect(),
    })
}

fn open(path: &Path, fit: Fit) -> Option<Image> {
    let info = std::fs::metadata(path).ok()?;
    if !info.is_file() || info.len() > MAX_BYTES as u64 {
        return None;
    }
    let image = std::fs::read(path).ok().and_then(|bytes| decode(&bytes, fit));
    image.or_else(|| borrow(path, fit))
}

/// Lets the desktop's own program read kinds of pictures that we cannot, such as AVIF
/// and JPEG XL.
fn borrow(path: &Path, fit: Fit) -> Option<Image> {
    let kind = path.extension()?.to_str()?.to_ascii_lowercase();
    if !["avif", "heic", "heif", "jxl", "tif", "tiff", "ico", "xpm"].contains(&kind.as_str()) {
        return None;
    }
    let folder = std::env::var_os("XDG_RUNTIME_DIR").map_or(std::env::temp_dir(), PathBuf::from);
    let out = folder.join(format!("jazeera-notch-{}-{}.png", std::process::id(), now()));
    let size = match fit {
        Fit::Short(side) => side * 2,
        Fit::Inside(w, h) => w.max(h),
    };
    let done = Command::new("gdk-pixbuf-thumbnailer")
        .args(["-s", &size.to_string()])
        .args([path, &out])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let bytes = done.ok().and_then(|_| std::fs::read(&out).ok());
    let _ = std::fs::remove_file(&out);
    decode(&bytes?, fit)
}

/// The path that a file address names.
pub fn path_of(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file://")?;
    // A computer's name may stand in front of the path.
    let bytes = &rest.as_bytes()[rest.find('/')?..];
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let code = bytes
            .get(at + 1..at + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match code.and_then(|h| u8::from_str_radix(h, 16).ok()) {
            Some(byte) if bytes[at] == b'%' => {
                out.push(byte);
                at += 3;
            }
            _ => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

/// The address of a file, spelled the way that file browsers do.
pub fn address_of(path: &str) -> String {
    let mut out = String::from("file://");
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/!$&'()*+,;=:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn cover(address: &str) -> Option<Image> {
    let fit = Fit::Short(ART_SIDE);
    if let Some(path) = path_of(address) {
        return open(&path, fit);
    }
    if let Some(data) = address.strip_prefix("data:") {
        return decode(&base64(data.split_once(";base64,")?.1)?, fit);
    }
    let web = address.starts_with("https://") || address.starts_with("http://");
    decode(
        &web.then(|| web::bytes(address, 8 * 1024 * 1024).ok()).flatten()?,
        fit,
    )
}

fn base64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut bits, mut count) = (0u32, 0);
    for b in text.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'=') {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | v as u32;
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    Some(out)
}

/// The preview that the file browser has made, the picture itself, or the icon of its kind.
fn preview(path: &Path, w: u32, h: u32) -> Option<Image> {
    let fit = Fit::Inside(w, h);
    if path.is_dir() {
        return open(&icon_file("folder", w.min(h))?, fit);
    }
    let name = Md5::digest(address_of(path.to_str()?));
    let name: String = name.iter().map(|b| format!("{b:02x}")).collect();
    let made = folder("XDG_CACHE_HOME", ".cache").join("thumbnails");
    let newer = |thumb: &Path| {
        let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        time(thumb) >= time(path)
    };
    for size in ["large", "x-large", "normal"] {
        let thumb = made.join(size).join(format!("{name}.png"));
        if thumb.is_file() && newer(&thumb) {
            return open(&thumb, fit);
        }
    }
    let kind = kind_of(path);
    if kind.starts_with("image/")
        && let Some(image) = open(path, fit)
    {
        return Some(image);
    }
    let own = kind.replace('/', "-");
    let general = general_icon(&kind);
    let class = kind.split('/').next().unwrap_or_default();
    let names = [
        own,
        general,
        format!("{class}-x-generic"),
        "text-x-generic".into(),
    ];
    let file = names.iter().find_map(|n| icon_file(n, w.min(h)));
    open(&file?, fit)
}

/// The folders for shared data, the person's own first.
fn data_folders() -> Vec<PathBuf> {
    let shared = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let shared = if shared.is_empty() {
        "/usr/local/share:/usr/share".into()
    } else {
        shared
    };
    let mut all = vec![folder("XDG_DATA_HOME", ".local/share")];
    all.extend(shared.split(':').map(PathBuf::from));
    all.push("/var/lib/flatpak/exports/share".into());
    all.push(home().join(".local/share/flatpak/exports/share"));
    all.push("/var/lib/snapd/desktop".into());
    all.push("/usr/share".into());
    all
}

/// The kind of a file by its name, as the desktop's own list has it.
fn kind_of(path: &Path) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
    let name = name.unwrap_or_default();
    let list = std::fs::read_to_string("/usr/share/mime/globs2").unwrap_or_default();
    // Weight, kind and pattern. The longest ending wins, as in ".tar.gz".
    let matching = list.lines().filter_map(|l| {
        let mut parts = l.split(':');
        let (weight, kind, pattern) = (parts.next()?, parts.next()?, parts.next()?);
        let fits = match pattern.strip_prefix('*') {
            Some(ending) => name.ends_with(ending),
            None => name == pattern,
        };
        fits.then(|| ((weight.parse::<u32>().unwrap_or(0), pattern.len()), kind))
    });
    let best = matching.max_by_key(|m| m.0);
    best.map_or("application/octet-stream", |b| b.1).into()
}

fn general_icon(kind: &str) -> String {
    let list = std::fs::read_to_string("/usr/share/mime/generic-icons").unwrap_or_default();
    let mut lines = list.lines().filter_map(|l| l.split_once(':'));
    lines
        .find(|l| l.0 == kind)
        .map_or("x-office-document", |l| l.1)
        .into()
}

// Icons. Reference: https://specifications.freedesktop.org/icon-theme-spec/latest/

/// The value of a key in a section of an ini file.
fn ini<'a>(text: &'a str, section: &str, key: &str) -> Option<&'a str> {
    let mut here = false;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix('[') {
            here = name.trim_end_matches(']') == section;
        } else if let Some((k, v)) = line.split_once('=').filter(|_| here)
            && k.trim() == key
        {
            return Some(v.trim());
        }
    }
    None
}

fn theme() -> String {
    if desktop().contains("kde") {
        let file = folder("XDG_CONFIG_HOME", ".config").join("kdeglobals");
        let text = std::fs::read_to_string(file).unwrap_or_default();
        return ini(&text, "Icons", "Theme").unwrap_or("breeze").into();
    }
    let schema = if desktop().contains("cinnamon") {
        "org.cinnamon.desktop.interface"
    } else {
        "org.gnome.desktop.interface"
    };
    setting(schema, "icon-theme").unwrap_or("Adwaita".into())
}

/// The best file for an icon, which is given by name, path or address.
fn icon_file(icon: &str, side: u32) -> Option<PathBuf> {
    if icon.is_empty() {
        return None;
    }
    if let Some(path) = path_of(icon) {
        return Some(path);
    }
    if icon.starts_with('/') {
        return Some(icon.into());
    }
    let folders: Vec<PathBuf> = std::iter::once(home().join(".icons"))
        .chain(data_folders().iter().map(|f| f.join("icons")))
        .collect();
    let mut themes = vec![theme(), "Adwaita".into(), "breeze".into(), "hicolor".into()];
    let mut at = 0;
    while at < themes.len().min(16) {
        let name = themes[at].clone();
        at += 1;
        let index = folders.iter().find_map(|f| {
            let file = f.join(&name).join("index.theme");
            std::fs::read_to_string(file).ok()
        });
        let Some(index) = index else { continue };
        if let Some(file) = in_theme(&index, &name, &folders, icon, side) {
            return Some(file);
        }
        // What a theme lacks is in the ones it builds on, which come next.
        let below = ini(&index, "Icon Theme", "Inherits").unwrap_or_default();
        for (n, parent) in below.split(',').map(str::trim).enumerate() {
            if !parent.is_empty() && !themes.iter().any(|t| t == parent) {
                themes.insert(at + n.min(themes.len() - at), parent.into());
            }
        }
    }
    let endings = ["svg", "png"];
    let loose = data_folders().into_iter().map(|f| f.join("pixmaps"));
    loose
        .flat_map(|f| endings.map(|e| f.join(format!("{icon}.{e}"))))
        .find(|p| p.is_file())
}

fn in_theme(index: &str, name: &str, folders: &[PathBuf], icon: &str, side: u32) -> Option<PathBuf> {
    let list = |key| ini(index, "Icon Theme", key).unwrap_or_default().split(',');
    let mut best: Option<(u32, PathBuf)> = None;
    for part in list("Directories")
        .chain(list("ScaledDirectories"))
        .map(str::trim)
    {
        let number = |key| ini(index, part, key).and_then(|v| v.parse::<u32>().ok());
        let Some(size) = number("Size").filter(|_| !part.contains("symbolic")) else {
            continue;
        };
        let size = size * number("Scale").unwrap_or(1);
        let scalable = ini(index, part, "Type") == Some("Scalable");
        // Too small is worse than too large.
        let distance = match size {
            _ if scalable => 0,
            size if size < side => (side - size) * 4,
            size => size - side,
        };
        if best.as_ref().is_some_and(|b| b.0 <= distance) {
            continue;
        }
        let endings = ["svg", "png"];
        let files = folders
            .iter()
            .flat_map(|f| endings.map(|e| f.join(name).join(part).join(format!("{icon}.{e}"))));
        if let Some(file) = files.into_iter().find(|p| p.is_file()) {
            best = Some((distance, file));
        }
    }
    best.map(|b| b.1)
}

/// The desktop entry of an app: its file, by the name without ".desktop".
pub fn entry(app: &str) -> Option<String> {
    let name = app.trim_end_matches(".desktop");
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let files = data_folders()
        .into_iter()
        .map(|f| f.join(format!("applications/{name}.desktop")));
    files.into_iter().find_map(|f| std::fs::read_to_string(f).ok())
}

/// A line of a desktop entry.
pub fn entry_value<'a>(entry: &'a str, key: &str) -> Option<&'a str> {
    ini(entry, "Desktop Entry", key)
}

/// The person has asked their desktop not to show notifications.
fn quiet() -> bool {
    let d = desktop();
    if d.contains("kde") {
        return inhibited() == Some(true);
    }
    let gnome = ["gnome", "unity", "budgie", "pantheon"]
        .iter()
        .any(|n| d.contains(n));
    gnome && setting("org.gnome.desktop.notifications", "show-banners").as_deref() == Some("false")
}

fn inhibited() -> Option<bool> {
    use crate::bus::{Bus, Value};
    const NAME: &str = "org.freedesktop.Notifications";
    let mut bus = Bus::session().ok()?;
    let args = [Value::str(NAME), Value::str("Inhibited")];
    let path = "/org/freedesktop/Notifications";
    let call = bus.call(NAME, path, "org.freedesktop.DBus.Properties", "Get", "ss", &args);
    bus.wait(call)?.arg(0)?.bool()
}

// The wallpaper.

fn wallpaper() -> Option<PathBuf> {
    let d = desktop();
    if d.contains("kde") {
        let file = folder("XDG_CONFIG_HOME", ".config").join("plasma-org.kde.plasma.desktop-appletsrc");
        let text = std::fs::read_to_string(file).ok()?;
        let image = text.lines().find_map(|l| l.strip_prefix("Image="))?;
        let path = path_of(image).unwrap_or(image.into());
        // Plasma's own wallpapers are folders with one file for each size.
        let sizes = path.join("contents/images");
        let largest = |f: PathBuf| {
            let all = std::fs::read_dir(f).ok()?.flatten().map(|e| e.path());
            all.max_by_key(|p| std::fs::metadata(p).map_or(0, |m| m.len()))
        };
        return if sizes.is_dir() {
            largest(sizes)
        } else {
            Some(path)
        };
    }
    let (schema, key) = match d {
        d if d.contains("cinnamon") => ("org.cinnamon.desktop.background", "picture-uri"),
        d if d.contains("mate") => ("org.mate.background", "picture-filename"),
        d if d.contains("sway") || d.contains("hyprland") || d.contains("niri") => return painted(),
        _ => {
            let dark = setting("org.gnome.desktop.interface", "color-scheme");
            let dark = dark.as_deref() == Some("prefer-dark");
            let key = if dark { "picture-uri-dark" } else { "picture-uri" };
            ("org.gnome.desktop.background", key)
        }
    };
    let image = setting(schema, key)?;
    let path = path_of(&image).unwrap_or(image.into());
    if path.extension().is_some_and(|e| e == "xml") {
        // One that changes with the time of day. Any of its pictures is close enough.
        let text = std::fs::read_to_string(&path).ok()?;
        let start = text.find("<file>")? + 6;
        let file = &text[start..start + text[start..].find('<')?];
        return Some(file.trim().into());
    }
    Some(path)
}

/// Small desktops leave the wallpaper to a program of its own, which was told the file.
fn painted() -> Option<PathBuf> {
    let running = std::fs::read_dir("/proc").ok()?.flatten().find_map(|p| {
        let told = std::fs::read(p.path().join("cmdline")).ok()?;
        let told: Vec<String> = told
            .split(|b| *b == 0)
            .map(|a| String::from_utf8_lossy(a).into())
            .collect();
        if !told[0].ends_with("swaybg") {
            return None;
        }
        let at = told.iter().position(|a| a == "-i" || a == "--image")?;
        told.get(at + 1).cloned()
    });
    let kept = || {
        let text =
            std::fs::read_to_string(folder("XDG_CONFIG_HOME", ".config").join("hypr/hyprpaper.conf")).ok()?;
        let line = text.lines().find(|l| l.trim_start().starts_with("wallpaper"))?;
        Some(line.split_once('=')?.1.rsplit(',').next()?.trim().to_string())
    };
    let file = running.or_else(kept)?;
    Some(match file.strip_prefix("~/") {
        Some(rest) => Path::new(&std::env::var_os("HOME")?).join(rest),
        None => file.into(),
    })
}

/// Cuts out what is behind the island, and turns it into glass.
fn behind(wallpaper: &Image, spot: Spot, style: Style) -> Option<Image> {
    // Desktops fill the screen and cut off what is too much.
    let all = wallpaper.covering((spot.shape, 1.0));
    let (w, h) = (all.w as f32, all.h as f32);
    let (cut_w, cut_h) = ((spot.w * w) as usize, (spot.h * h) as usize);
    if cut_w < 16 || cut_h < 16 {
        return None;
    }
    let (left, top) = ((spot.x * w) as i32, (spot.y * h) as i32);
    let at = |v: i32, end: usize| v.clamp(0, end as i32 - 1) as usize;
    let mut px = Vec::with_capacity(cut_w * cut_h);
    for y in 0..cut_h as i32 {
        let row = at(top + y, all.h) * all.w;
        px.extend((0..cut_w as i32).map(|x| all.px[row + at(left + x, all.w)]));
    }
    let cut = Image {
        w: cut_w,
        h: cut_h,
        px,
    };
    Some(style.glaze(&cut, cut_h as f32 / BACKDROP.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_and_paths_match() {
        for path in ["/a b/ü%#?.png", "/plain", "/[x]'(1)"] {
            assert_eq!(path_of(&address_of(path)), Some(path.into()));
        }
        assert_eq!(address_of("/a b/ü"), "file:///a%20b/%C3%BC");
        assert_eq!(path_of("file://host/x"), Some("/x".into()));
        assert_eq!(path_of("https://x/y"), None);
        assert_eq!(path_of("file:///100%"), Some("/100%".into()));
    }

    #[test]
    fn pictures_survive_the_way_between_processes() {
        let image = Image {
            w: 2,
            h: 1,
            px: vec![1, 0xffff_ffff],
        };
        let back = unpack(&pack(&image)).unwrap();
        assert_eq!((back.w, back.h, back.px), (2, 1, image.px));
        assert!(unpack(&[1, 0, 0, 0, 9, 0, 0, 0]).is_none());
        assert_eq!(base64("aGk="), Some(b"hi".to_vec()));
    }

    #[test]
    fn vectors_and_sizes() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"><rect width="8" height="4" fill="red"/></svg>"#;
        let image = decode(svg, Fit::Inside(20, 20)).unwrap();
        assert_eq!((image.w, image.h, image.px[0]), (20, 10, 0xffff_0000));
        assert_eq!(Fit::Short(10).sides(200, 100), (20, 10));
    }

    #[test]
    fn values_come_from_their_own_section() {
        let text = "[A]\nName=1\n[B c]\nName = 2\nX=a=b\n";
        assert_eq!(ini(text, "B c", "Name"), Some("2"));
        assert_eq!(ini(text, "B c", "X"), Some("a=b"));
        assert_eq!(ini(text, "A", "X"), None);
    }
}
