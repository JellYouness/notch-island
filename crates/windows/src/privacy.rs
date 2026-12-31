//! Who uses the microphone and the camera. Windows notes it in the registry, for
//! its own sign in the taskbar, and tells us when that changes.

use crate::registry::Key;
use island_core::privacy::program;
use std::ffi::c_void;
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// The use of one of them may have changed. Its number is in the WPARAM.
pub const WM_SENSOR: u32 = WM_APP + 4;

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";
const SENSORS: [&str; 2] = ["microphone", "webcam"];

/// Tells the window about changes for as long as it lives.
pub struct Watch {
    sensors: [Option<Sensor>; 2],
}

struct Sensor {
    key: Key,
    changed: HANDLE,
    wait: HANDLE,
}

unsafe extern "system" fn tell<const I: usize>(window: *mut c_void, _: u8) {
    // SAFETY: a window that is gone makes this call fail, nothing more.
    unsafe {
        let _ = PostMessageW(Some(HWND(window)), WM_SENSOR, WPARAM(I), LPARAM(0));
    }
}

impl Sensor {
    fn new(name: &str, hwnd: HWND, tell: WAITORTIMERCALLBACK) -> Option<Self> {
        let key = Key::open(HKEY_CURRENT_USER, &format!(r"{STORE}\{name}"), KEY_READ)?;
        // SAFETY: the event lives until the wait has ended, see `drop`.
        unsafe {
            let changed = CreateEventW(None, false, false, None).ok()?;
            let mut wait = HANDLE::default();
            let window = Some(hwnd.0.cast_const());
            if RegisterWaitForSingleObject(&mut wait, changed, tell, window, INFINITE, WT_EXECUTEDEFAULT)
                .is_err()
            {
                let _ = CloseHandle(changed);
                return None;
            }
            Some(Self { key, changed, wait })
        }
    }

    /// Asks for the next change. Each one must be asked for.
    fn arm(&self) {
        let what = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
        // SAFETY: both handles are open.
        unsafe {
            let _ = RegNotifyChangeKeyValue(self.key.0, true, what, Some(self.changed), true);
        }
    }

    /// The programs that use it, the latest one first.
    fn users(&self, booted: u64) -> Vec<String> {
        let desktop = Key::open(self.key.0, "NonPackaged", KEY_READ);
        let using = |parent: &Key| -> Vec<(u64, String)> {
            let one = |name: String| {
                let key = Key::open(parent.0, &name, KEY_READ)?;
                let time = |value| key.read::<8>(value).map(u64::from_le_bytes);
                let (start, stop) = (time("LastUsedTimeStart")?, time("LastUsedTimeStop")?);
                // After a power cut Windows never noted the end.
                (stop == 0 && start > booted).then(|| (start, program(&name)))
            };
            parent.names().filter_map(one).collect()
        };
        let mut all = using(&self.key);
        all.extend(desktop.iter().flat_map(using));
        all.sort_unstable();
        all.into_iter().rev().map(|(_, name)| name).collect()
    }
}

impl Drop for Sensor {
    fn drop(&mut self) {
        // SAFETY: waits until the callback is done, and only then closes its event.
        unsafe {
            let _ = UnregisterWaitEx(self.wait, Some(INVALID_HANDLE_VALUE));
            let _ = CloseHandle(self.changed);
        }
    }
}

impl Watch {
    pub fn new(hwnd: HWND) -> Self {
        let watch = Self {
            sensors: [
                Sensor::new(SENSORS[0], hwnd, Some(tell::<0>)),
                Sensor::new(SENSORS[1], hwnd, Some(tell::<1>)),
            ],
        };
        watch.sensors.iter().flatten().for_each(Sensor::arm);
        watch
    }

    /// Call it for every message, before looking who uses them.
    pub fn again(&self, sensor: usize) {
        if let Some(Some(sensor)) = self.sensors.get(sensor) {
            sensor.arm();
        }
    }

    pub fn users(&self) -> [Vec<String>; 2] {
        // SAFETY: plain calls.
        let (now, up) = unsafe { (GetSystemTimeAsFileTime(), GetTickCount64()) };
        let now = (now.dwHighDateTime as u64) << 32 | now.dwLowDateTime as u64;
        let booted = now.saturating_sub(up * 10_000);
        self.sensors
            .each_ref()
            .map(|s| s.as_ref().map(|s| s.users(booted)).unwrap_or_default())
    }
}
