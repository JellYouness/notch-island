//! Fetches the calendar feed in a separate process, so that the network and
//! security libraries, and the feed itself, never stay in the island's memory.

use crate::settings::Settings;
use crate::system::{Notify, UiEvent};
use crate::web;
use island_core::calendar::{decode, encode, upcoming};
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

pub const ARG: &str = "calendar";
const AHEAD_SECONDS: i64 = 36 * 3600;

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

/// The child process: prints the meetings, or the reason there are none.
pub fn run() -> i32 {
    let meetings = || {
        let link = Settings::load().calendar.ok_or("no calendar link is saved")?;
        upcoming(
            &web::text(&link)?,
            now() as i64 / 1000,
            utc_offset_minutes() * 60,
            AHEAD_SECONDS,
        )
    };
    web::answer(meetings().map(|m| encode(&m)))
}

/// Starts a download. `asked` marks one the person is waiting for.
pub fn refresh(notify: Notify, asked: bool) {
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
