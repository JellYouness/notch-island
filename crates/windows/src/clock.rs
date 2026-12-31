//! The time now, and where on Earth.

use std::time::{SystemTime, UNIX_EPOCH};
use windows::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};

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
