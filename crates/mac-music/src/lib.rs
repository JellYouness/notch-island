//! Reads what is playing on this Mac, and presses its buttons. Since macOS 15.4 the
//! system answers only programs of its own, so this library is loaded by the Perl that
//! comes with macOS. It writes to standard output: a letter, a length, and then
//! `t` with that many bytes of JSON, or `a` with the width, height and pixels of the
//! cover. It reads one letter for each button, and ends when its input does.
#![cfg(target_os = "macos")]

use block2::{DynBlock, RcBlock};
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFData, CFRunLoop, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality, kCGColorSpaceSRGB,
};
use objc2_foundation::{
    NSData, NSDate, NSDictionary, NSNotification, NSNotificationCenter, NSNumber, NSString,
};
use objc2_image_io::CGImageSource;
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_void};
use std::io::{Read, Write};
use std::ptr::NonNull;
use std::time::{SystemTime, UNIX_EPOCH};

const LIBRARY: &CStr = c"/System/Library/PrivateFrameworks/MediaRemote.framework/MediaRemote";
/// Covers are kept at this size, enough for the island on a sharp screen.
const ART_SIDE: usize = 112;

type Info = NSDictionary<NSString, AnyObject>;
type Queue = *const DispatchQueue;

#[derive(Clone, Copy)]
struct Remote {
    register: unsafe extern "C" fn(Queue),
    info: unsafe extern "C" fn(Queue, &DynBlock<dyn Fn(*mut Info)>),
    playing: unsafe extern "C" fn(Queue, &DynBlock<dyn Fn(u8)>),
    send: unsafe extern "C" fn(i32, *const c_void) -> u8,
}

thread_local! {
    static REMOTE: Cell<Option<Remote>> = const { Cell::new(None) };
    /// A look is on its way already.
    static ASKED: Cell<bool> = const { Cell::new(false) };
    static SAID: RefCell<String> = const { RefCell::new(String::new()) };
    /// Which cover was sent last.
    static COVER: Cell<u64> = const { Cell::new(0) };
}

fn load() -> Option<Remote> {
    // SAFETY: these functions have had these types for as long as the library exists.
    unsafe {
        let library = libc_dlopen(LIBRARY);
        let find = |name: &CStr| NonNull::new(dlsym(library, name.as_ptr().cast())).map(NonNull::as_ptr);
        if library.is_null() {
            return None;
        }
        Some(Remote {
            register: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Queue)>(find(
                c"MRMediaRemoteRegisterForNowPlayingNotifications",
            )?),
            info: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Queue, &DynBlock<dyn Fn(*mut Info)>)>(
                find(c"MRMediaRemoteGetNowPlayingInfo")?,
            ),
            playing: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Queue, &DynBlock<dyn Fn(u8)>)>(
                find(c"MRMediaRemoteGetNowPlayingApplicationIsPlaying")?,
            ),
            send: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(i32, *const c_void) -> u8>(find(
                c"MRMediaRemoteSendCommand",
            )?),
        })
    }
}

unsafe extern "C" {
    fn dlopen(path: *const u8, mode: i32) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const u8) -> *mut c_void;
}

unsafe fn libc_dlopen(path: &CStr) -> *mut c_void {
    // SAFETY: the path ends with a zero.
    unsafe { dlopen(path.as_ptr().cast(), 1) }
}

/// Called by Perl. Returns only if this Mac has no such library.
#[unsafe(no_mangle)]
pub extern "C" fn jazeera_notch_music() {
    let Some(remote) = load() else { return };
    REMOTE.set(Some(remote));
    let main: DispatchRetained<DispatchQueue> = DispatchQueue::main().into();
    let center = NSNotificationCenter::defaultCenter();
    for name in [
        "kMRMediaRemoteNowPlayingInfoDidChangeNotification",
        "kMRMediaRemoteNowPlayingApplicationIsPlayingDidChangeNotification",
        "kMRMediaRemoteNowPlayingApplicationDidChangeNotification",
        "kMRMediaRemoteNowPlayingApplicationClientStateDidChange",
    ] {
        let changed = RcBlock::new(|_: NonNull<NSNotification>| DispatchQueue::main().exec_async(soon));
        let name = NSString::from_str(name);
        // SAFETY: the block needs nothing. The observer lives as long as the program.
        std::mem::forget(unsafe {
            center.addObserverForName_object_queue_usingBlock(Some(&name), None, None, &changed)
        });
    }
    // SAFETY: the queue lives as long as the program.
    unsafe { (remote.register)(&raw const *main) };
    let send = remote.send;
    std::thread::spawn(move || {
        for letter in std::io::stdin().lock().bytes() {
            let command = match letter {
                Ok(b'p') => 2,
                Ok(b'n') => 4,
                Ok(b'b') => 5,
                Ok(_) => continue,
                Err(_) => break,
            };
            DispatchQueue::main().exec_async(move || {
                // SAFETY: plain call.
                unsafe { send(command, std::ptr::null()) };
                soon();
            });
        }
        std::process::exit(0);
    });
    soon();
    CFRunLoop::run();
}

/// Several things change at once, so wait for the last of them.
fn soon() {
    if ASKED.replace(true) {
        return;
    }
    let after = dispatch2::DispatchTime::NOW.time(60_000_000);
    let _ = DispatchQueue::main().after(after, || {
        ASKED.set(false);
        look();
    });
}

fn look() {
    let Some(remote) = REMOTE.get() else { return };
    let info = RcBlock::new(move |info: *mut Info| {
        // SAFETY: the system passes a dictionary or nothing.
        let info = unsafe { Retained::retain(info) };
        let playing = RcBlock::new(move |playing: u8| tell(info.as_deref(), playing != 0));
        // SAFETY: the queue lives as long as the program, and the system copies the block.
        unsafe { (remote.playing)(DispatchQueue::main(), &playing) };
    });
    // SAFETY: as above.
    unsafe { (remote.info)(DispatchQueue::main(), &info) };
}

fn say(kind: u8, length: usize, bytes: &[u8]) {
    let mut out = std::io::stdout().lock();
    let head = [&[kind][..], &(length as u32).to_le_bytes()].concat();
    // Without anybody who reads, there is no reason to go on.
    let said = out
        .write_all(&head)
        .and_then(|_| out.write_all(bytes))
        .and_then(|_| out.flush());
    if said.is_err() {
        std::process::exit(0);
    }
}

fn tell(info: Option<&Info>, playing: bool) {
    let get = |key: &str| {
        let key = NSString::from_str(&format!("kMRMediaRemoteNowPlayingInfo{key}"));
        info?.objectForKey(&key)
    };
    let text = |key| get(key)?.downcast::<NSString>().ok().map(|s| s.to_string());
    let number = |key| get(key)?.downcast::<NSNumber>().ok().map(|n| n.as_f64());
    let thousandths = |seconds: Option<f64>| (seconds.unwrap_or(0.0).max(0.0) * 1000.0) as u64;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let stamp = get("Timestamp").and_then(|t| t.downcast::<NSDate>().ok());
    let title = text("Title").filter(|t| !t.is_empty());
    let track = title.map(|title| {
        serde_json::json!({
            "title": title,
            "artist": text("Artist").unwrap_or_default(),
            "kind": text("MediaType").unwrap_or_default(),
            "playing": playing,
            "duration": thousandths(number("Duration")),
            "position": thousandths(number("ElapsedTime")),
            "as_of": stamp.map_or(now, |t| thousandths(Some(t.timeIntervalSince1970()))),
        })
    });
    let cover = get("ArtworkData").and_then(|d| d.downcast::<NSData>().ok());
    let cover = cover.filter(|_| track.is_some());
    let name = cover.as_ref().map_or(0, |d| fingerprint(d));
    if COVER.replace(name) != name {
        let px = cover.and_then(|d| picture(&d)).unwrap_or_default();
        let side = if px.is_empty() { 0 } else { ART_SIDE as u32 };
        let size = [side, side];
        let bytes: Vec<u8> = size.iter().chain(&px).flat_map(|v| v.to_le_bytes()).collect();
        say(b'a', bytes.len(), &bytes);
    }
    let track = track.map_or("null".into(), |t| t.to_string());
    if SAID.replace(track.clone()) != track {
        say(b't', track.len(), track.as_bytes());
    }
}

fn fingerprint(data: &NSData) -> u64 {
    data.to_vec().iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)
    }) | 1
}

/// The middle of the cover, square and small.
fn picture(data: &NSData) -> Option<Vec<u32>> {
    let data = CFData::from_bytes(&data.to_vec());
    let mut px = vec![0u32; ART_SIDE * ART_SIDE];
    // SAFETY: the context draws into `px`, which outlives it and has its size.
    unsafe {
        let source = CGImageSource::with_data(&data, None)?;
        let image = source.image_at_index(0, None)?;
        let (w, h) = (
            CGImage::width(Some(&image)) as f64,
            CGImage::height(Some(&image)) as f64,
        );
        let format = CGImageByteOrderInfo::Order32Little.0 | CGImageAlphaInfo::PremultipliedFirst.0;
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB));
        let out = px.as_mut_ptr().cast();
        let row = ART_SIDE * 4;
        let context = CGBitmapContextCreate(out, ART_SIDE, ART_SIDE, 8, row, space.as_deref(), format)?;
        CGContext::set_interpolation_quality(Some(&context), CGInterpolationQuality::High);
        let side = ART_SIDE as f64;
        let k = side / w.min(h).max(1.0);
        let size = CGSize::new(w * k, h * k);
        let at = CGPoint::new((side - size.width) / 2.0, (side - size.height) / 2.0);
        CGContext::draw_image(Some(&context), CGRect::new(at, size), Some(&image));
    }
    Some(px)
}
