//! What is behind the island, for its glass. A copy is taken only while there is
//! something to see, on a thread of its own, because Windows hands it over at the
//! pace of the screen.

use crate::system::{Notify, UiEvent};
use crate::text::bitmap_info;
use island_core::canvas::Image;
use island_core::look::Style;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

/// A part of the screen in pixels.
#[derive(Clone, Copy)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

fn copy(area: Area) -> Result<Image> {
    let Area { x, y, w, h } = area;
    // SAFETY: the bitmap holds w * h 32-bit pixels, which are copied out before it goes.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let mut bits = std::ptr::null_mut();
        let made = CreateDIBSection(Some(dc), &bitmap_info(w, h), DIB_RGB_COLORS, &mut bits, None, 0);
        let image = made.and_then(|bitmap| {
            let old = SelectObject(dc, bitmap.into());
            let copied = BitBlt(dc, 0, 0, w, h, Some(screen), x, y, SRCCOPY);
            let _ = GdiFlush();
            let image = copied.map(|_| Image {
                w: w as usize,
                h: h as usize,
                px: std::slice::from_raw_parts(bits as *const u32, (w * h) as usize).to_vec(),
            });
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            image
        });
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        image
    }
}

/// Sends the glass for `area`, or nothing if the screen could not be copied.
pub fn look(notify: Notify, hwnd: HWND, area: Area, style: Style, scale: f32) {
    let window = hwnd.0 as isize;
    std::thread::spawn(move || {
        let hwnd = HWND(window as *mut _);
        // SAFETY: a call on our own window. The island leaves screen copies for a
        // moment, or the glass would show the island itself. It stays on the screen,
        // and other programs' screenshots at any other time do include it.
        let copied = unsafe {
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).and_then(|_| {
                let _ = DwmFlush();
                let copied = copy(area);
                let _ = SetWindowDisplayAffinity(hwnd, WDA_NONE);
                copied
            })
        };
        let image = copied.ok().map(|screen| style.glaze(&screen, scale));
        notify.send(UiEvent::Glass(image));
    });
}
