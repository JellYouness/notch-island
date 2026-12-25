//! The screens on this computer.

use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::BOOL;

#[derive(Clone, PartialEq)]
pub struct Screen {
    /// Stays the same while the screen is connected to the same place.
    pub name: String,
    pub area: RECT,
    /// Pixels to a logical unit.
    pub scale: f32,
    pub main: bool,
}

impl Screen {
    pub fn width(&self) -> i32 {
        self.area.right - self.area.left
    }

    pub fn height(&self) -> i32 {
        self.area.bottom - self.area.top
    }

    pub fn contains(&self, p: POINT) -> bool {
        let a = &self.area;
        (a.left..a.right).contains(&p.x) && (a.top..a.bottom).contains(&p.y)
    }
}

unsafe extern "system" fn collect(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the vector passed by `all`, which waits for us, and the
    // calls fill in locals.
    unsafe {
        let list = &mut *(list.0 as *mut Vec<Screen>);
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut dpi, mut same) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same);
        if GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
            let end = info.szDevice.iter().position(|c| *c == 0).unwrap_or(0);
            list.push(Screen {
                name: String::from_utf16_lossy(&info.szDevice[..end]),
                area: info.monitorInfo.rcMonitor,
                scale: dpi as f32 / 96.0,
                main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
    }
    true.into()
}

/// Every screen, from left to right. Never empty.
pub fn all() -> Vec<Screen> {
    let mut list: Vec<Screen> = Vec::new();
    // SAFETY: the callback only runs during the call.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut list as isize));
    }
    list.sort_by_key(|s| (s.area.left, s.area.top));
    if list.is_empty() {
        // Between two arrangements there can be none for a moment.
        list.push(Screen {
            name: String::new(),
            area: RECT {
                right: 1920,
                bottom: 1080,
                ..Default::default()
            },
            scale: 1.0,
            main: true,
        });
    }
    list
}
