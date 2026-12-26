//! Fetches the calendars in a separate process, so that the network and security
//! code, and the calendars themselves, never stay in the island's memory.

use crate::event::{Event, Notify};
use crate::settings::Settings;
use crate::web;
use island_core::calendar::{decode, encode, upcoming};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ARG: &str = "calendar";
const AHEAD_SECONDS: i64 = 7 * 24 * 3600;

/// Unix time in milliseconds.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// The offset from UTC at a Unix time, both in seconds, daylight saving included.
fn offset_at(at: i64) -> i64 {
    // SAFETY: fills in a local, which has only numbers and a pointer in it.
    unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&(at as libc::time_t), &mut local).is_null() {
            return 0;
        }
        local.tm_gmtoff as i64
    }
}

/// This computer's offset from UTC now.
pub fn utc_offset_minutes() -> i64 {
    offset_at(now() as i64 / 1000) / 60
}

/// The child process: prints what each calendar holds, or why it could not be read.
pub fn run() -> i32 {
    let now = now() as i64 / 1000;
    let all = Settings::load().calendars.into_iter().map(|c| {
        let feed = web::text(&c.link).and_then(|text| upcoming(&text, now, &offset_at, AHEAD_SECONDS));
        (c.id, feed)
    });
    web::answer(Ok(encode(&all.collect::<Vec<_>>()).into_bytes()))
}

/// Starts a download. `asked` is a new calendar that the person is waiting for.
pub fn refresh(notify: &Notify, asked: Option<u64>) {
    notify.later(move || {
        let text = web::child_text(&[ARG]);
        let result = text.and_then(|text| decode(&text).ok_or("the answer was not readable".into()));
        Event::Meetings { result, asked }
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
