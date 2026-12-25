//! Fetches the calendar feed in a separate process, so that the network and
//! security libraries, and the feed itself, never stay in the island's memory.

use crate::settings::Settings;
use crate::system::{Notify, UiEvent};
use island_core::calendar::{Meeting, decode, encode, upcoming};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use windows::Foundation::Uri;
use windows::Web::Http::Filters::{HttpBaseProtocolFilter, HttpCacheReadBehavior};
use windows::Web::Http::HttpClient;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
use windows::core::{HSTRING, init_mta};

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

fn download(link: &str) -> Result<Vec<Meeting>, String> {
    let fail = |e: windows::core::Error| e.message().trim().to_string();
    let get = || {
        init_mta()?;
        let filter = HttpBaseProtocolFilter::new()?;
        filter
            .CacheControl()?
            .SetReadBehavior(HttpCacheReadBehavior::MostRecent)?;
        let client = HttpClient::Create(&filter)?;
        client
            .GetStringAsync(&Uri::CreateUri(&HSTRING::from(link))?)?
            .join()
    };
    let feed = get().map_err(fail)?.to_string_lossy();
    upcoming(
        &feed,
        now() as i64 / 1000,
        utc_offset_minutes() * 60,
        AHEAD_SECONDS,
    )
}

/// The child process: prints the meetings, or the reason there are none.
pub fn run() -> i32 {
    let result = match Settings::load().calendar {
        Some(link) => download(&link),
        None => Err("no calendar link is saved".into()),
    };
    match result {
        Ok(meetings) => {
            let _ = std::io::stdout().write_all(encode(&meetings).as_bytes());
            0
        }
        Err(reason) => {
            let _ = std::io::stderr().write_all(reason.as_bytes());
            1
        }
    }
}

/// Starts a download. `asked` marks one the person is waiting for.
pub fn refresh(notify: Notify, asked: bool) {
    std::thread::spawn(move || {
        let run = || {
            let program = std::env::current_exe().map_err(|e| e.to_string())?;
            let child = Command::new(program)
                .arg(ARG)
                .creation_flags(CREATE_NO_WINDOW.0)
                .output();
            let out = child.map_err(|e| e.to_string())?;
            if out.status.success() {
                decode(&String::from_utf8_lossy(&out.stdout)).ok_or("the answer was not readable".into())
            } else {
                Err(String::from_utf8_lossy(&out.stderr).into_owned())
            }
        };
        notify.send(UiEvent::Meetings { result: run(), asked });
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
