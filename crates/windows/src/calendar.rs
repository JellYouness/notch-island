//! Fetches the calendars in a separate process, so that the network and
//! security libraries, and the calendars themselves, never stay in the island's memory.

use crate::settings::Settings;
use crate::system::{Notify, UiEvent};
use crate::web;
use island_core::calendar::{decode, encode, upcoming};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::{
    FileTimeToSystemTime, GetTimeZoneInformation, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTime,
    TIME_ZONE_INFORMATION,
};

pub const ARG: &str = "calendar";
const AHEAD_SECONDS: i64 = 7 * 24 * 3600;

/// Unix time in milliseconds.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// This computer's offset from UTC, daylight saving included.
pub fn utc_offset_minutes() -> i64 {
    let mut info = TIME_ZONE_INFORMATION::default();
    // SAFETY: fills in a local.
    let season = unsafe { GetTimeZoneInformation(&mut info) };
    let extra = match season {
        1 => info.StandardBias,
        2 => info.DaylightBias,
        _ => 0,
    };
    -i64::from(info.Bias + extra)
}

/// The offset at a Unix time, both in seconds, since the clocks may change before then.
fn offset_at(at: i64) -> i64 {
    // Windows counts tenths of a microsecond since 1601.
    let ticks = ((at + 11_644_473_600) * 10_000_000) as u64;
    let time = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local, mut back) = (SYSTEMTIME::default(), SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: these only read and fill in locals.
    let done = unsafe {
        FileTimeToSystemTime(&time, &mut utc)
            .and_then(|_| SystemTimeToTzSpecificLocalTime(None, &utc, &mut local))
            .and_then(|_| SystemTimeToFileTime(&local, &mut back))
    };
    if done.is_err() {
        return utc_offset_minutes() * 60;
    }
    let local = (back.dwHighDateTime as i64) << 32 | back.dwLowDateTime as i64;
    // Some of the way there and back is rounded to milliseconds.
    (local - ticks as i64).div_euclid(10_000_000)
}

/// The child process: prints what each calendar holds, or why it could not be read.
pub fn run() -> i32 {
    let now = now() as i64 / 1000;
    let all = Settings::load().calendars.into_iter().map(|c| {
        let feed = web::text(&c.link).and_then(|text| upcoming(&text, now, &offset_at, AHEAD_SECONDS));
        (c.id, feed)
    });
    web::answer(Ok(encode(&all.collect::<Vec<_>>())))
}

/// Starts a download. `asked` is a new calendar that the person is waiting for.
pub fn refresh(notify: Notify, asked: Option<u64>) {
    std::thread::spawn(move || {
        let result =
            web::child(&[ARG]).and_then(|text| decode(&text).ok_or("the answer was not readable".into()));
        notify.send(UiEvent::Meetings { result, asked });
    });
}

/// Accepts the kinds of link that calendars hand out.
pub fn clean_link(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("webcal://"))?;
    let plain = !rest.is_empty() && !rest.contains(|c: char| c.is_whitespace() || c.is_control());
    plain.then(|| format!("https://{rest}"))
}
