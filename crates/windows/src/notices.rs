//! The notifications of other programs. Windows gives a program like ours no event
//! for them, but it changes one of its own internal states with each one. Reading
//! them takes a lot of memory, so that happens in a separate process.

use crate::clock::now;
use crate::portraits;
use crate::settings::{read_image, write_image};
use crate::system::{Notify, UiEvent};
use crate::web;
use island_core::state::Pictures;
use serde_json::{Value, json};
use std::ffi::c_void;
use std::time::Duration;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds, UserNotification};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::{PCSTR, Result, init_mta, s, w};

pub const ARG: &str = "notices";
/// A notification has arrived.
pub const WM_NOTICE: u32 = WM_APP + 5;

/// What counts as having just arrived, in milliseconds.
const FRESH: u64 = 10_000;
/// Letters of one text. Windows shows far fewer itself.
const LENGTH: usize = 2_000;

// These have no public names. The programs of others have relied on them since
// Windows 10, and without them the island just stays silent.
const PUBLISHED: u64 = 0x0D83_063E_A3BD_0035;
const DO_NOT_DISTURB: u64 = 0x0D83_063E_A3BF_1C75;

type Changed = unsafe extern "system" fn(u64, u32, *const c_void, *const c_void, *const c_void, u32) -> i32;
type Subscribe = unsafe extern "system" fn(
    *mut *mut c_void,
    u64,
    u32,
    Changed,
    *const c_void,
    *const c_void,
    u32,
    u32,
) -> i32;
type Unsubscribe = unsafe extern "system" fn(*mut c_void) -> i32;
type Query = unsafe extern "system" fn(
    *const u64,
    *const c_void,
    *const c_void,
    *mut u32,
    *mut c_void,
    *mut u32,
) -> i32;

fn function(name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> {
    // SAFETY: this library is in every program.
    unsafe { GetProcAddress(GetModuleHandleW(w!("ntdll.dll")).ok()?, name) }
}

/// Tells the window about each new notification for as long as it lives.
pub struct Watch(*mut c_void);

unsafe extern "system" fn tell(
    _: u64,
    _: u32,
    _: *const c_void,
    window: *const c_void,
    _: *const c_void,
    _: u32,
) -> i32 {
    // SAFETY: a window that is gone makes this call fail, nothing more.
    unsafe {
        let _ = PostMessageW(Some(HWND(window.cast_mut())), WM_NOTICE, WPARAM(0), LPARAM(0));
    }
    0
}

impl Watch {
    pub fn new(hwnd: HWND) -> Option<Self> {
        let subscribe = function(s!("RtlSubscribeWnfStateChangeNotification"))?;
        // Only what comes after this one is news.
        let last = state(PUBLISHED).map_or(0, |s| s.0);
        let mut handle = std::ptr::null_mut();
        // SAFETY: this is the function's shape. It ends in `drop`.
        let status = unsafe {
            let subscribe: Subscribe = std::mem::transmute(subscribe);
            subscribe(&mut handle, PUBLISHED, last, tell, hwnd.0, std::ptr::null(), 0, 0)
        };
        (status == 0).then_some(Self(handle))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some(end) = function(s!("RtlUnsubscribeWnfStateChangeNotification")) {
            // SAFETY: as above, with the handle we got.
            unsafe {
                let end: Unsubscribe = std::mem::transmute(end);
                end(self.0);
            }
        }
    }
}

/// A state's number of changes so far, and its value if it has one.
fn state(name: u64) -> Option<(u32, u32)> {
    let query = function(s!("NtQueryWnfStateData"))?;
    let (mut stamp, mut value, mut size) = (0, 0u32, 4);
    // SAFETY: this is the function's shape, and the buffer has the given size.
    let status = unsafe {
        let query: Query = std::mem::transmute(query);
        let none = std::ptr::null();
        query(&name, none, none, &mut stamp, (&raw mut value).cast(), &mut size)
    };
    (status == 0).then_some((stamp, value))
}

pub struct Heard {
    pub id: u32,
    /// The app's name in Windows, and the one for people.
    pub app: String,
    pub name: String,
    pub title: String,
    pub text: String,
    pub pictures: Pictures,
    /// It has just arrived.
    pub fresh: bool,
    /// Somebody asked for silence.
    pub quiet: bool,
}

/// Looks which notifications there are. `first` is for getting to know the apps only.
pub fn look(notify: Notify, first: bool, asked: bool) {
    std::thread::spawn(move || {
        let args = if first { &[ARG, "first"][..] } else { &[ARG][..] };
        let result = web::child(args).map(|text| text.lines().filter_map(parse).collect());
        notify.send(UiEvent::Heard { result, asked });
    });
}

fn parse(line: &str) -> Option<Heard> {
    let v: Value = serde_json::from_str(line).ok()?;
    let text = |key: &str| v[key].as_str().unwrap_or_default().to_string();
    Some(Heard {
        id: v["id"].as_u64()? as u32,
        app: text("app"),
        name: text("name"),
        title: text("title"),
        text: text("text"),
        pictures: Pictures {
            icon: read_image(&v["icon"]),
            portrait: read_image(&v["portrait"]),
        },
        fresh: v["fresh"].as_bool().unwrap_or(false),
        quiet: v["quiet"].as_bool().unwrap_or(false),
    })
}

/// The child process: prints one notification a line, the oldest first.
pub fn run(first: bool) -> i32 {
    web::answer(list(first).map_err(|e| e.message()))
}

fn list(first: bool) -> Result<String> {
    let _ = init_mta();
    let listener = UserNotificationListener::Current()?;
    if listener.RequestAccessAsync()?.join()? != UserNotificationListenerAccessStatus::Allowed {
        return Err(windows::Win32::Foundation::E_ACCESSDENIED.into());
    }
    let quiet = state(DO_NOT_DISTURB).is_some_and(|s| s.1 != 0);
    let mut lines = Vec::new();
    // Windows says so a moment before the notification is in its list.
    for _ in 0..if first { 1 } else { 6 } {
        lines.clear();
        let mut arrived = false;
        for one in listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
            // Some have lost their app, for example after it was removed.
            if let Ok((line, fresh)) = describe(&one, first, quiet) {
                arrived |= fresh;
                lines.push((one.Id()?, line));
            }
        }
        if arrived {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    lines.sort_by_key(|l| l.0);
    Ok(lines.into_iter().map(|l| l.1 + "\n").collect())
}

/// One line about a notification, and whether it is news.
fn describe(one: &UserNotification, first: bool, quiet: bool) -> Result<(String, bool)> {
    /// From 1601, where Windows starts counting, to 1970.
    const EPOCH: i64 = 11_644_473_600_000;
    let created = (one.CreationTime()?.universal_time / 10_000 - EPOCH).max(0) as u64;
    let fresh = !first && now().saturating_sub(created) < FRESH;
    let app = one.AppInfo()?;
    let shown = app.DisplayInfo()?;
    let mut v = json!({
        "id": one.Id()?,
        "app": app.AppUserModelId()?.to_string_lossy(),
        "name": shown.DisplayName()?.to_string_lossy(),
        "fresh": fresh,
        "quiet": quiet,
    });
    // What the others say is nobody's business.
    if fresh {
        let kind = KnownNotificationBindings::ToastGeneric()?;
        let binding = one.Notification()?.Visual()?.GetBinding(&kind)?;
        let mut texts = Vec::new();
        for text in binding.GetTextElements()? {
            let text = text.Text()?.to_string_lossy();
            let start: String = text.chars().take(LENGTH).collect();
            // Its lines stay apart, without the spaces around them.
            let lines = start
                .lines()
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "));
            let lines: Vec<String> = lines.filter(|l| !l.is_empty()).collect();
            texts.push(lines.join("\n"));
        }
        texts.retain(|t| !t.is_empty());
        let mut texts = texts.into_iter();
        v["title"] = texts.next().unwrap_or_default().into();
        v["text"] = texts.collect::<Vec<_>>().join("\n").into();
        let id = app.AppUserModelId()?.to_string_lossy();
        for (key, image) in [
            ("icon", portraits::icon(&id, &shown)),
            ("portrait", portraits::sender(one.Id()?, &id)),
        ] {
            if let Some(image) = image {
                write_image(&mut v[key], &image);
            }
        }
    }
    Ok((v.to_string(), fresh))
}
