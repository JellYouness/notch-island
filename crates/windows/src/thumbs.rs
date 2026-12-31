//! The pictures Explorer shows for files: previews of images, videos and documents,
//! and icons for everything else. Making them loads other programs' code, so it
//! happens in a separate process that ends when it is done.

use crate::system::{Notify, UiEvent};
use crate::text::bitmap_info;
use island_core::canvas::Image;
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Shell::*;
use windows::core::{HSTRING, PCWSTR, PWSTR, Result, w};

pub const ARG: &str = "thumbs";
/// A preview handler that hangs must not keep the process around.
const PATIENCE: Duration = Duration::from_secs(60);
/// Larger than any picture we ask for.
const MAX_SIDE: usize = 1024;

pub fn picture(path: &str, w: i32, h: i32) -> Result<Image> {
    // SAFETY: COM calls on this thread's apartment. The bitmap is freed after its
    // pixels were copied into a buffer of its exact size.
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None)?;
        let bitmap = item.GetImage(SIZE { cx: w, cy: h }, SIIGBF_RESIZETOFIT)?;
        let mut info = BITMAP::default();
        let size = size_of::<BITMAP>() as i32;
        GetObjectW(bitmap.into(), size, Some((&raw mut info).cast()));
        let (w, h) = (info.bmWidth.max(0), info.bmHeight.abs());
        let mut px = vec![0u32; (w * h) as usize];
        let dc = CreateCompatibleDC(None);
        let out = Some(px.as_mut_ptr().cast());
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            out,
            &mut bitmap_info(w, h),
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        if lines != h || px.is_empty() {
            return Err(windows::core::Error::from_thread());
        }
        Ok(Image::from_shell(w as usize, h as usize, px))
    }
}

/// The child process. Reads one path a line and answers each picture as soon as it
/// is ready: the line's number, width and height, then the pixels.
pub fn run(size: Option<&str>) {
    let size = size.and_then(|s| s.split_once('x'));
    let Some((Ok(w), Ok(h))) = size.map(|(w, h)| (w.parse(), h.parse())) else {
        return;
    };
    std::thread::spawn(|| {
        std::thread::sleep(PATIENCE);
        std::process::exit(1);
    });
    let mut paths = String::new();
    let _ = std::io::stdin().read_to_string(&mut paths);
    // SAFETY: once, on the thread that makes the calls.
    let _ = unsafe { OleInitialize(None) };
    let mut out = std::io::stdout().lock();
    for (i, path) in paths.lines().enumerate() {
        let Ok(image) = picture(path, w, h) else { continue };
        let head = [i as u32, image.w as u32, image.h as u32];
        let bytes: Vec<u8> = head
            .iter()
            .chain(&image.px)
            .flat_map(|v| v.to_le_bytes())
            .collect();
        if out.write_all(&bytes).and_then(|_| out.flush()).is_err() {
            return;
        }
    }
}

fn read(from: &mut impl Read) -> Option<(usize, Image)> {
    let mut head = [0; 12];
    from.read_exact(&mut head).ok()?;
    let [i, w, h] =
        [0, 4, 8].map(|at| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize);
    if w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let mut bytes = vec![0; w * h * 4];
    from.read_exact(&mut bytes).ok()?;
    let px = bytes
        .as_chunks()
        .0
        .iter()
        .map(|p| u32::from_le_bytes(*p))
        .collect();
    Some((i, Image { w, h, px }))
}

/// Sends a picture for each path that has one, at most `w` by `h` pixels, wrapped
/// by `event`.
pub fn load(notify: Notify, paths: Vec<String>, (w, h): (u32, u32), event: fn(String, Image) -> UiEvent) {
    std::thread::spawn(move || -> std::io::Result<()> {
        let mut child = Command::new(std::env::current_exe()?)
            .args([ARG, &format!("{w}x{h}")])
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        if let Some(mut to) = child.stdin.take() {
            // Closing it tells the child that this is all.
            let _ = to.write_all(paths.join("\n").as_bytes());
        }
        if let Some(mut from) = child.stdout.take() {
            while let Some((i, image)) = read(&mut from) {
                if let Some(path) = paths.get(i) {
                    notify.send(event(path.clone(), image));
                }
            }
        }
        child.wait().map(|_| ())
    });
}

/// The child process that lets the person choose a file, and prints its path.
/// The system's dialog loads a great deal that the island should not keep.
pub fn pick(what: Option<&str>) -> i32 {
    let (filter, title) = if what == Some(PROFILE) {
        (
            w!(
                "Settings of Claude Code or Codex\0settings.json;settings.local.json;hooks.json;config.toml\0"
            ),
            w!("Choose the settings file of the profile"),
        )
    } else {
        (
            w!("Pictures\0*.jpg;*.jpeg;*.png;*.webp;*.bmp;*.gif;*.heic;*.avif\0"),
            w!("Choose a picture for Jazeera Notch"),
        )
    };
    // Profiles are folders in the person's own folder.
    let home = std::env::var_os("USERPROFILE").filter(|_| what == Some(PROFILE));
    let home = home.map(|h| HSTRING::from(h.as_os_str()));
    let mut path = [0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: filter,
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrInitialDir: home.as_ref().map_or(PCWSTR::null(), |h| PCWSTR(h.as_ptr())),
        lpstrTitle: title,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_EXPLORER,
        ..Default::default()
    };
    // SAFETY: every pointer in `dialog` outlives the call.
    let chosen = unsafe {
        let _ = OleInitialize(None);
        GetOpenFileNameW(&mut dialog).as_bool()
    };
    let end = path.iter().position(|c| *c == 0).unwrap_or(0);
    let name = String::from_utf16_lossy(&path[..end]);
    crate::web::answer(chosen.then_some(name).ok_or("nothing was chosen".into()))
}

pub const PICK_ARG: &str = "pick";
const PROFILE: &str = "profile";

pub fn choose_picture(notify: Notify) {
    std::thread::spawn(move || {
        if let Ok(path) = crate::web::child(&[PICK_ARG]) {
            notify.send(UiEvent::PictureChosen(path));
        }
    });
}

pub fn choose_profile(notify: Notify) {
    std::thread::spawn(move || {
        if let Ok(path) = crate::web::child(&[PICK_ARG, PROFILE]) {
            notify.send(UiEvent::ProfileChosen(path));
        }
    });
}
