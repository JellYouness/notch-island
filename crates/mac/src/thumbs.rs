//! The pictures Finder shows for files: previews of images, videos and documents, and
//! icons for everything else. Making them loads much of the system, and so does the
//! window for choosing a file. Both happen in a separate process that ends when it is done.

use crate::event::{UiEvent, send};
use block2::RcBlock;
use island_core::canvas::Image;
use objc2::rc::autoreleasepool;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSModalResponseOK, NSOpenPanel};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, kCGColorSpaceSRGB,
};
use objc2_foundation::{NSError, NSString, NSURL};
use objc2_quick_look_thumbnailing::{
    QLThumbnailGenerationRequest, QLThumbnailGenerationRequestRepresentationTypes, QLThumbnailGenerator,
    QLThumbnailRepresentation,
};
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::Duration;

pub const ARG: &str = "thumbs";
pub const PICK_ARG: &str = "pick";
/// A preview that hangs must not keep the process around.
const PATIENCE: Duration = Duration::from_secs(60);
/// Larger than any picture we ask for.
const MAX_SIDE: usize = 1024;

/// How our pixels lie in memory.
pub fn pixel_format() -> CGBitmapInfo {
    CGBitmapInfo(CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0)
}

pub fn color_space() -> Option<objc2_core_foundation::CFRetained<CGColorSpace>> {
    // SAFETY: a constant of the system.
    CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))
}

fn pixels(image: &CGImage) -> Option<Image> {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return None;
    }
    let mut px = vec![0u32; w * h];
    let space = color_space();
    // SAFETY: the context draws into `px`, which outlives it and has its size.
    unsafe {
        let out = px.as_mut_ptr().cast();
        let context = CGBitmapContextCreate(out, w, h, 8, w * 4, space.as_deref(), pixel_format().0)?;
        let all = CGRect::new(CGPoint::ZERO, CGSize::new(w as f64, h as f64));
        CGContext::draw_image(Some(&context), all, Some(image));
    }
    Some(Image { w, h, px })
}

fn picture(path: &str, w: f64, h: f64) -> Option<Image> {
    crate::load("QuickLookThumbnailing");
    let (done, wait) = channel();
    let answer = RcBlock::new(move |made: *mut QLThumbnailRepresentation, _: *mut NSError| {
        // SAFETY: the system passes a picture or nothing.
        let image = unsafe { made.as_ref() }.map(|made| unsafe { made.CGImage() });
        let image = image.and_then(|image| pixels(&image));
        let _ = done.send(image);
    });
    // SAFETY: plain calls. The generator keeps the block until it has called it.
    unsafe {
        let request = QLThumbnailGenerationRequest::initWithFileAtURL_size_scale_representationTypes(
            QLThumbnailGenerationRequest::alloc(),
            &NSURL::fileURLWithPath(&NSString::from_str(path)),
            CGSize::new(w, h),
            1.0,
            QLThumbnailGenerationRequestRepresentationTypes::All,
        );
        let generator = QLThumbnailGenerator::sharedGenerator();
        generator.generateBestRepresentationForRequest_completionHandler(&request, &answer);
    }
    wait.recv_timeout(Duration::from_secs(15)).ok().flatten()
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
    let mut out = std::io::stdout().lock();
    for (i, path) in paths.lines().enumerate() {
        let Some(image) = autoreleasepool(|_| picture(path, w, h)) else {
            continue;
        };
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

/// Reads width, height and pixels.
pub fn read_image(from: &mut impl Read) -> Option<Image> {
    let mut head = [0; 8];
    from.read_exact(&mut head).ok()?;
    let [w, h] =
        [0, 4].map(|at| u32::from_le_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]) as usize);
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
    Some(Image { w, h, px })
}

/// Sends a picture for each path that has one, at most `w` by `h` pixels, wrapped
/// by `event`.
pub fn load(paths: Vec<String>, (w, h): (u32, u32), event: fn(String, Image) -> UiEvent) {
    std::thread::spawn(move || -> std::io::Result<()> {
        let mut child = Command::new(std::env::current_exe()?)
            .args([ARG, &format!("{w}x{h}")])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        if let Some(mut to) = child.stdin.take() {
            // Closing it tells the child that this is all.
            let _ = to.write_all(paths.join("\n").as_bytes());
        }
        if let Some(mut from) = child.stdout.take() {
            let mut line = [0; 4];
            while from.read_exact(&mut line).is_ok() {
                let Some(image) = read_image(&mut from) else { break };
                if let Some(path) = paths.get(u32::from_le_bytes(line) as usize) {
                    send(event(path.clone(), image));
                }
            }
        }
        child.wait().map(|_| ())
    });
}

/// The child process that lets the person choose a file, and prints its path.
pub fn pick(what: Option<&str>) -> i32 {
    let Some(mtm) = MainThreadMarker::new() else {
        return 1;
    };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let panel = NSOpenPanel::openPanel(mtm);
    let message = match what {
        Some("picture") => {
            #[allow(deprecated)]
            panel.setAllowedFileTypes(Some(&objc2_foundation::NSArray::from_retained_slice(&[
                NSString::from_str("public.image"),
            ])));
            "Choose a picture for the island."
        }
        _ => {
            // Their folders begin with a dot.
            panel.setShowsHiddenFiles(true);
            "Choose Claude Code's settings.json, or Codex's config.toml or hooks.json."
        }
    };
    panel.setMessage(Some(&NSString::from_str(message)));
    app.activate();
    if panel.runModal() != NSModalResponseOK {
        return 1;
    }
    match panel.URL().and_then(|url| url.path()) {
        Some(path) => crate::web::answer(Ok(path.to_string())),
        None => 1,
    }
}

fn choose(what: &'static str, event: fn(String) -> UiEvent) {
    std::thread::spawn(move || {
        if let Ok(path) = crate::web::child(&[PICK_ARG, what]) {
            send(event(path));
        }
    });
}

pub fn choose_picture() {
    choose("picture", UiEvent::PictureChosen);
}

pub fn choose_profile() {
    choose("profile", UiEvent::ProfileChosen);
}
