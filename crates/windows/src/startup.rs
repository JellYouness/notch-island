//! Starting with Windows, the way that its own list of startup apps knows.

use crate::registry::Key;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use windows::core::Result;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Where Windows notes what the person switched off in its settings.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Jazeera Notch";

pub fn on() -> bool {
    let open = |path| Key::open(HKEY_CURRENT_USER, path, KEY_READ);
    let listed = open(RUN).is_some_and(|k| k.has(NAME));
    // Odd numbers mean off.
    let refused = open(APPROVED).and_then(|k| k.read::<12>(NAME));
    listed && refused.is_none_or(|v| v[0] & 1 == 0)
}

/// This copy of the program takes the place of the one that Windows starts, which may
/// be an older one that was downloaded before.
pub fn follow() {
    let run = Key::open(HKEY_CURRENT_USER, RUN, KEY_READ | KEY_SET_VALUE);
    if let Some(run) = run.filter(|k| k.has(NAME)) {
        let _ = run.write(NAME, &command());
    }
}

fn command() -> String {
    let program = std::env::current_exe().unwrap_or_default();
    format!("\"{}\"", program.display())
}

pub fn set(on: bool) -> Result<()> {
    let open = |path| Key::open(HKEY_CURRENT_USER, path, KEY_READ | KEY_SET_VALUE);
    let Some(run) = open(RUN) else {
        return Err(windows::core::Error::from_thread());
    };
    if let Some(approved) = open(APPROVED).filter(|k| k.has(NAME)) {
        approved.remove(NAME)?;
    }
    if on {
        run.write(NAME, &command())
    } else if run.has(NAME) {
        run.remove(NAME)
    } else {
        Ok(())
    }
}
